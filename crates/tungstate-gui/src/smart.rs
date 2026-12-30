//! Smart search on the phone: reading every document and photo (fetching the
//! text reader for photos first), searching what was read, and the Settings
//! rows that switch it on, start it and pause it.
//!
//! Finding photos by what they show is a second switch with its own, much
//! bigger download (the photo model). While it is on, each photo is looked
//! at as well as read, in the same visit.
//!
//! Reading happens in two ways, never on a schedule:
//! - while the app is open and smart search is on, until it goes to the
//!   background or is paused;
//! - by hand, with Build index now, which keeps it going with the screen off
//!   and shows it in the shade with a Pause button.
//!
//! Either way it is one run on one thread, which saves each file's words as
//! it goes (`tungstate_smart::run`), so stopping it loses nothing.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

use image::RgbImage;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_photos::{Notice, PhotosExt};
use tungstate_index::Kind;
use tungstate_smart::models::Model;
use tungstate_smart::{
    Due, Ended, Found, Item, LookHit, Missed, Pass, PhotoLooks, Progress, Reading, Shown,
    SmartError, SmartIndex, Sorter, Source, TextReader, WordLooks, documents, models,
    picture_readings,
};

use crate::{App, lock, search};

const ON: &str = "smart.on";
const LOOKS_ON: &str = "smart.looks";
const WIFI_ONLY: &str = "smart.wifi_only";
const PAUSED: &str = "smart.paused";

/// Fewer letters than this say too little to find a photo by.
const LOOKS_LEAST: usize = 3;

/// The window hears how far at most this often while reading: a photo takes
/// a fraction of a second, and redrawing Settings for each would be waste.
const TELL_EVERY: Duration = Duration::from_millis(300);

/// Smart search's files, and the run under way.
pub(crate) struct Smart {
    /// `None` when the data folder could not be found; smart search then
    /// says so rather than running.
    dir: Option<PathBuf>,
    index: Option<SmartIndex>,
    /// A run (fetching, then reading) is under way. Claimed with `swap`, so
    /// two starts at once make one run.
    busy: AtomicBool,
    /// The run's stop flag, new for each run, so a stop meant for one run
    /// can never stop the next.
    stop: Mutex<Arc<AtomicBool>>,
    /// Asked to start while the last run was stopping: go again when it has.
    again: AtomicBool,
    /// Started by hand: kept going with the screen off and shown in the
    /// shade. Begun the moment it is asked for, while the app is surely in
    /// front: Android refuses to start that from the background, and the
    /// first photo can be seconds away behind a refresh of the name index.
    keep: Mutex<Option<Keep>>,
    now: Mutex<Now>,
    told: Mutex<Option<Instant>>,
    /// The way to the text half of the photo model, for searches. It lives
    /// on a thread of its own, as its tokenizer can't be shared between
    /// threads: started on the first search, and ended (the 65 MB let go)
    /// when the app leaves the screen, by dropping this.
    words: Mutex<Option<mpsc::Sender<WordsAsk>>>,
}

/// Words to turn into a search vector, and where to send it.
type WordsAsk = (String, mpsc::Sender<tungstate_smart::Result<Vec<f32>>>);

/// What the run is doing, for the window.
#[derive(Debug, Clone, Default)]
struct Now {
    doing: Doing,
    /// Model bytes in hand while fetching.
    got: u64,
    /// What is being fetched is the photo model, not the text reader.
    fetching_looks: bool,
    progress: Progress,
    problem: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Doing {
    #[default]
    Idle,
    Fetching,
    Reading,
}

/// Everything Settings shows about smart search.
// Flat, one field per thing a row shows; the window reads it as such.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SmartState {
    on: bool,
    wifi_only: bool,
    paused: bool,
    doing: Doing,
    /// The run was started by hand and carries on with the screen off.
    kept: bool,
    /// Model bytes in hand, and needed in all.
    got: u64,
    need: u64,
    /// Photos and documents read, of all of them.
    done: usize,
    total: usize,
    /// Why it is not running, in the window's words.
    problem: Option<String>,
    /// What its files take, for removing them.
    bytes: u64,
    /// Finding photos by what they show is switched on.
    looks: bool,
    /// Photo model bytes in hand, and needed in all.
    looks_got: u64,
    looks_need: u64,
    /// The download under way is the photo model's.
    fetching_looks: bool,
}

impl Smart {
    pub(crate) fn open(dir: Option<PathBuf>) -> Self {
        let index = dir.as_deref().and_then(|dir| {
            std::fs::create_dir_all(dir).ok()?;
            SmartIndex::open(&dir.join("smart.db"))
                .inspect_err(|error| tracing::warn!(%error, "smart search index unavailable"))
                .ok()
        });
        Self {
            dir,
            index,
            busy: AtomicBool::new(false),
            stop: Mutex::new(Arc::new(AtomicBool::new(false))),
            again: AtomicBool::new(false),
            keep: Mutex::new(None),
            now: Mutex::new(Now::default()),
            told: Mutex::new(None),
            words: Mutex::new(None),
        }
    }

    /// Photos that show what `query` describes, best first, while finding
    /// them that way is on. `None` when it is off, the query is too short,
    /// or nothing has been looked at yet.
    pub(crate) fn find_looks(&self, app: &App, query: &str, most: usize) -> Option<Vec<LookHit>> {
        let query = query.trim();
        if !looks_on(app) || query.chars().count() < LOOKS_LEAST {
            return None;
        }
        let index = self.index.as_ref()?;
        // Before loading 65 MB of model for nothing to compare against.
        if !index.has_looks().unwrap_or(false) {
            return None;
        }
        let (reply, answer) = mpsc::channel();
        self.words_thread()?.send((query.to_owned(), reply)).ok()?;
        // No answer means the model would not load; that thread has ended
        // and logged why, and the next search tries again.
        let search = answer
            .recv()
            .ok()?
            .inspect_err(|error| tracing::warn!(%error, "reading a search for photos failed"))
            .ok()?;
        index
            .looks_like(&search, most)
            .inspect_err(|error| tracing::warn!(%error, "searching photos failed"))
            .ok()
    }

    /// Every photo in a group, while finding photos by what they show is on.
    pub(crate) fn shown(&self, app: &App) -> Option<Arc<Vec<Shown>>> {
        static SORTER: LazyLock<Sorter> = LazyLock::new(Sorter::default);
        if !looks_on(app) {
            return None;
        }
        self.index
            .as_ref()?
            .sorted(&SORTER)
            .inspect_err(|error| tracing::warn!(%error, "sorting photos failed"))
            .ok()
    }

    /// What each photo shows, by path, for Organise; empty while finding
    /// photos by what they show is off.
    pub(crate) fn shows(&self, app: &App) -> crate::govern::Shows {
        self.shown(app).map_or_else(Default::default, |shown| {
            shown
                .iter()
                .map(|s| (s.path.clone(), s.group.key()))
                .collect()
        })
    }

    /// The way to the text half of the photo model, starting its thread if
    /// need be. Searches queue on it, so quick typing loads it once.
    fn words_thread(&self) -> Option<mpsc::Sender<WordsAsk>> {
        let dir = self.dir.clone()?;
        let mut words = lock(&self.words);
        if let Some(ask) = words.as_ref() {
            return Some(ask.clone());
        }
        if !models::missing(&dir, &models::LOOKS).is_empty() {
            return None;
        }
        let (ask, asks) = mpsc::channel::<WordsAsk>();
        std::thread::Builder::new()
            .name("photo-search".into())
            .spawn(move || {
                let model = match WordLooks::load(&dir) {
                    Ok(model) => model,
                    Err(error) => {
                        tracing::warn!(%error, "the photo model would not load");
                        return;
                    }
                };
                // Ends when every sender has gone, dropping the model.
                for (query, reply) in asks {
                    let _ = reply.send(model.search(&query));
                }
            })
            .inspect_err(|error| tracing::warn!(%error, "could not start photo search"))
            .ok()?;
        *words = Some(ask.clone());
        Some(ask)
    }

    /// Lets go of the text half of the photo model; the next search loads
    /// it again. Its thread ends once any search in hand is answered.
    fn drop_word_looks(&self) {
        let words = lock(&self.words).take();
        drop(words);
    }

    /// Files whose words match `query`, best first, while smart search is
    /// on. `None` when it is off or has nothing to search.
    pub(crate) fn find_words(&self, app: &App, query: &str, most: usize) -> Option<Found> {
        if !is_on(app) {
            return None;
        }
        self.index
            .as_ref()?
            .find(query, most)
            .inspect_err(|error| tracing::warn!(%error, "searching read words failed"))
            .ok()
    }

    fn halt(&self) {
        lock(&self.stop).store(true, Ordering::Release);
    }

    /// Waits for a halted run to finish, which is after the photo in hand,
    /// well inside the ten seconds allowed.
    fn wait_out(&self) {
        let waited = Instant::now();
        while self.busy.load(Ordering::Acquire) && waited.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn kept(&self) -> bool {
        lock(&self.keep).is_some()
    }

    /// No longer kept going with the screen off; the notification goes.
    fn unkeep(&self) {
        // Taken out first, so the phone is told outside the lock.
        let keep = lock(&self.keep).take();
        drop(keep);
    }

    fn set(&self, change: impl FnOnce(&mut Now)) {
        change(&mut lock(&self.now));
    }

    /// Changes what the window is told, and tells it unless it heard moments ago.
    fn tell(&self, app: &AppHandle, change: impl FnOnce(&mut Now)) {
        self.set(change);
        let mut told = lock(&self.told);
        if told.is_none_or(|at| at.elapsed() >= TELL_EVERY) {
            *told = Some(Instant::now());
            drop(told);
            let _ = app.emit("smart://progress", self.state(&app.state::<App>(), None));
        }
    }

    /// Settings' view of it. `progress` is a fresh count when the caller has
    /// one; otherwise the run's last.
    fn state(&self, app: &App, progress: Option<Progress>) -> SmartState {
        let now = lock(&self.now).clone();
        let progress = progress.unwrap_or(now.progress);
        let (got, looks_got, bytes) = self.dir.as_deref().map_or((0, 0, 0), |dir| {
            let got = models::have(dir, &models::TEXT);
            let looks_got = models::have(dir, &models::LOOKS);
            // An empty index is a few pages of table layout, not something
            // worth offering to remove.
            let read = self
                .index
                .as_ref()
                .is_some_and(|index| !index.is_empty().unwrap_or(true));
            let index = if read { index_bytes(dir) } else { 0 };
            (got, looks_got, got + looks_got + index)
        });
        // While fetching, the download's own count is the fresh one.
        let fetching = now.doing == Doing::Fetching;
        SmartState {
            on: flag(app, ON, false),
            wifi_only: flag(app, WIFI_ONLY, true),
            paused: flag(app, PAUSED, false),
            doing: now.doing,
            kept: self.kept(),
            got: if fetching && !now.fetching_looks {
                now.got
            } else {
                got
            },
            need: models::total(&models::TEXT),
            done: progress.done,
            total: progress.total,
            problem: now.problem,
            bytes,
            looks: flag(app, LOOKS_ON, false),
            looks_got: if fetching && now.fetching_looks {
                now.got
            } else {
                looks_got
            },
            looks_need: models::total(&models::LOOKS),
            fetching_looks: fetching && now.fetching_looks,
        }
    }
}

fn index_bytes(dir: &Path) -> u64 {
    ["smart.db", "smart.db-wal"]
        .iter()
        .filter_map(|name| std::fs::metadata(dir.join(name)).ok())
        .map(|meta| meta.len())
        .sum()
}

fn flag(app: &App, key: &str, default: bool) -> bool {
    app.journal
        .setting(key)
        .ok()
        .flatten()
        .map_or(default, |value| value == "1")
}

fn set_flag(app: &App, key: &str, on: bool) -> Result<(), String> {
    app.journal
        .remember_setting(key, if on { "1" } else { "0" })
        .map_err(|e| e.to_string())
}

/// Smart search is switched on.
pub(crate) fn is_on(app: &App) -> bool {
    flag(app, ON, false)
}

/// Smart search, and finding photos by what they show, are both on.
pub(crate) fn looks_on(app: &App) -> bool {
    is_on(app) && flag(app, LOOKS_ON, false)
}

/// The passes each photo needs: its words, and what it shows if that is on.
fn photo_passes(app: &App) -> &'static [Pass] {
    if looks_on(app) {
        &[Pass::Text, Pass::Looks]
    } else {
        &[Pass::Text]
    }
}

/// Smart search wants to be reading whenever the app is open.
fn wanted(app: &App) -> bool {
    flag(app, ON, false) && !flag(app, PAUSED, false)
}

#[tauri::command(async)]
pub(crate) fn smart_state(app: AppHandle, state: State<'_, App>) -> SmartState {
    let smart = &state.smart;
    // While reading, the run's own count is the fresh one.
    let fresh = (!smart.busy.load(Ordering::Acquire))
        .then(|| count(&app))
        .flatten();
    smart.state(&state, fresh)
}

/// How far reading has got, from the name index as it stands, without
/// changing anything.
fn count(app: &AppHandle) -> Option<Progress> {
    let (pictures, documents) = items(app).ok()?;
    let state = app.state::<App>();
    let index = state.smart.index.as_ref()?;
    let (_, photos) = index.due(&pictures, photo_passes(&state)).ok()?;
    let (_, docs) = index.due(&documents, &[Pass::Text]).ok()?;
    Some(photos + docs)
}

/// The photos and the documents smart search reads, as the name index lists
/// them now.
fn items(app: &AppHandle) -> Result<(Vec<Item>, Vec<Item>), String> {
    Ok((
        search::files_of(app, Kind::Image, |_| true)?,
        search::files_of(app, Kind::Document, documents::readable)?,
    ))
}

#[tauri::command(async)]
pub(crate) fn smart_switch(
    on: bool,
    app: AppHandle,
    state: State<'_, App>,
) -> Result<SmartState, String> {
    set_flag(&state, ON, on)?;
    if on {
        set_flag(&state, PAUSED, false)?;
        start(&app, false);
    } else {
        state.smart.unkeep();
        state.smart.halt();
        state.smart.set(|now| now.problem = None);
    }
    Ok(smart_state(app.clone(), state))
}

/// Finding photos by what they show, on or off. A run under way starts
/// again, so it fetches the photo model and looks at photos, or stops doing
/// so, at once.
#[tauri::command(async)]
pub(crate) fn smart_looks(
    on: bool,
    app: AppHandle,
    state: State<'_, App>,
) -> Result<SmartState, String> {
    set_flag(&state, LOOKS_ON, on)?;
    if !on {
        state.smart.drop_word_looks();
    }
    if wanted(&state) {
        state.smart.halt();
        start(&app, false);
    }
    Ok(smart_state(app.clone(), state))
}

/// Removes the photo model and what it saw, once finding photos by what
/// they show is off. The words read stay.
#[tauri::command(async)]
pub(crate) fn smart_remove_looks(
    app: AppHandle,
    state: State<'_, App>,
) -> Result<SmartState, String> {
    let smart = &state.smart;
    if looks_on(&state) {
        return Err("Turn off finding photos by what they show first.".into());
    }
    // A run may be fetching it, if the switch went off moments ago.
    smart.halt();
    smart.wait_out();
    if let Some(dir) = &smart.dir {
        models::remove(dir, &models::LOOKS);
    }
    smart.drop_word_looks();
    if let Some(index) = &smart.index {
        index.forget_looks().map_err(|e| e.to_string())?;
    }
    if wanted(&state) {
        start(&app, false);
    }
    Ok(smart_state(app.clone(), state))
}

#[tauri::command(async)]
pub(crate) fn smart_wifi_only(
    on: bool,
    app: AppHandle,
    state: State<'_, App>,
) -> Result<SmartState, String> {
    set_flag(&state, WIFI_ONLY, on)?;
    // It may have been waiting for exactly this.
    if !on && wanted(&state) {
        start(&app, false);
    }
    Ok(smart_state(app.clone(), state))
}

/// Build index now: read everything left, carrying on with the screen off.
#[tauri::command(async)]
pub(crate) fn smart_build(app: AppHandle, state: State<'_, App>) -> Result<SmartState, String> {
    set_flag(&state, PAUSED, false)?;
    crate::keepalive::ask_to_notify(&app);
    start(&app, true);
    Ok(smart_state(app.clone(), state))
}

/// Pause: stop after the photo in hand, and stay stopped until asked again,
/// even when the app is next opened.
#[tauri::command(async)]
pub(crate) fn smart_pause(app: AppHandle, state: State<'_, App>) -> Result<SmartState, String> {
    pause(&state)?;
    Ok(smart_state(app.clone(), state))
}

fn pause(state: &App) -> Result<(), String> {
    set_flag(state, PAUSED, true)?;
    state.smart.unkeep();
    state.smart.halt();
    Ok(())
}

/// Removes the models and everything read, once smart search is off.
#[tauri::command(async)]
pub(crate) fn smart_remove(app: AppHandle, state: State<'_, App>) -> Result<SmartState, String> {
    let smart = &state.smart;
    if flag(&state, ON, false) {
        return Err("Turn smart search off first.".into());
    }
    smart.halt();
    smart.wait_out();
    if let Some(dir) = &smart.dir {
        models::remove(dir, &models::TEXT);
        models::remove(dir, &models::LOOKS);
    }
    smart.drop_word_looks();
    if let Some(index) = &smart.index {
        index.clear().map_err(|e| e.to_string())?;
    }
    smart.set(|now| *now = Now::default());
    Ok(smart_state(app.clone(), state))
}

/// The app has opened: read while it is open, if wanted.
pub(crate) fn opened(app: &AppHandle) {
    if wanted(&app.state::<App>()) {
        start(app, false);
    }
}

/// The app went to the background. A run started by hand carries on; one
/// that only reads while the app is open stops.
#[cfg(mobile)]
pub(crate) fn suspended(app: &AppHandle) {
    let smart = &app.state::<App>().smart;
    if !smart.kept() {
        smart.halt();
    }
    smart.drop_word_looks();
}

/// The app came back to the front.
#[cfg(mobile)]
pub(crate) fn resumed(app: &AppHandle) {
    opened(app);
}

/// Starts a run unless one is under way. `kept` asks for it, or the run
/// already going, to carry on with the screen off.
fn start(app: &AppHandle, kept: bool) {
    let state = app.state::<App>();
    let smart = &state.smart;
    if kept {
        let mut keep = lock(&smart.keep);
        if keep.is_none() {
            *keep = Some(Keep::begin(app, lock(&smart.now).progress));
        }
    }
    if smart.busy.swap(true, Ordering::AcqRel) {
        // Under way. If it is on its way out, go again once it has stopped.
        if lock(&smart.stop).load(Ordering::Acquire) {
            smart.again.store(true, Ordering::Release);
        }
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    *lock(&smart.stop) = Arc::clone(&stop);
    smart.set(|now| now.problem = None);
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("smart-search".into())
        .spawn(move || {
            let state = app.state::<App>();
            let smart = &state.smart;
            let problem = match work(&app, &stop) {
                Ok(()) => None,
                Err(problem) => {
                    tracing::info!(problem, "smart search stopped");
                    Some(problem)
                }
            };
            smart.set(|now| {
                now.doing = Doing::Idle;
                now.problem = problem;
            });
            // A run asked for while this one stopped inherits its keep, so
            // Build index now pressed during a stop still carries on behind
            // the lock screen.
            let again = smart.again.swap(false, Ordering::AcqRel) && wanted(&state);
            if !again {
                smart.unkeep();
            }
            smart.busy.store(false, Ordering::Release);
            let _ = app.emit("smart://progress", smart_state(app.clone(), state.clone()));
            if again {
                start(&app, false);
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start smart search");
        smart.unkeep();
        smart.busy.store(false, Ordering::Release);
    }
}

/// One run: read every document not read; fetch the text reader, and the
/// photo model if that is on, when missing; then read, and look at, every
/// photo not done. `Err` is a problem to show; being stopped is not one.
fn work(app: &AppHandle, stop: &AtomicBool) -> Result<(), String> {
    let state = app.state::<App>();
    let smart = &state.smart;
    let (Some(dir), Some(index)) = (&smart.dir, &smart.index) else {
        return Err("Smart search couldn't make room for its files on this phone.".into());
    };

    let (pictures, documents) = fresh_items(app, index)?;
    let (docs_due, docs_done) = index
        .due(&documents, &[Pass::Text])
        .map_err(|e| e.to_string())?;
    let (mut photos_due, mut photos_done) = index
        .due(&pictures, photo_passes(&state))
        .map_err(|e| e.to_string())?;
    let mut so_far = docs_done + photos_done;
    smart.tell(app, |now| {
        now.doing = Doing::Reading;
        now.progress = so_far;
    });

    // Documents first: they need no download and take moments each, so
    // search finds them while the text reader is still on its way.
    if !docs_due.is_empty() {
        let read = |due: &Due| {
            documents::read(Path::new(&due.item.path), due.item.size)
                .map(|text| vec![Reading::Text(text)])
        };
        let (ended, left) = read_all(app, index, &docs_due, so_far, read, stop)?;
        if ended == Ended::Stopped {
            return Ok(());
        }
        so_far = left;
    }
    if photos_due.is_empty() || stop.load(Ordering::Acquire) {
        return Ok(());
    }

    if !fetched(app, dir, false, stop)? {
        return Ok(());
    }
    let mut reader = TextReader::load(dir).map_err(|error| {
        // A file that passed its hash yet will not load is not worth
        // keeping: fetching it again is the only way forward.
        models::remove(dir, &models::TEXT);
        error.to_string()
    })?;

    // The photo model is optional to this run: if it can't be had now, the
    // photos' words are still read, and Settings says why the rest waits.
    let mut waiting = None;
    let mut looker = None;
    if photos_due
        .iter()
        .any(|due| due.passes.contains(&Pass::Looks))
    {
        match fetched(app, dir, true, stop) {
            Ok(false) => return Ok(()),
            Ok(true) => match PhotoLooks::load(dir) {
                Ok(looks) => looker = Some(looks),
                Err(error) => {
                    models::remove(dir, &models::LOOKS);
                    waiting = Some(error.to_string());
                }
            },
            Err(why) => waiting = Some(why),
        }
        if looker.is_none() {
            // Counted again as words only, so this run's count can finish.
            let before = photos_done.done;
            (photos_due, photos_done) = index
                .due(&pictures, &[Pass::Text])
                .map_err(|e| e.to_string())?;
            so_far.done = so_far.done - before + photos_done.done;
        }
    }

    let source = PhoneSource {
        app,
        out: dir.join("reading.jpg"),
    };
    let read = picture_readings(
        &source,
        &mut reader,
        looker
            .as_mut()
            .map(|l| l as &mut dyn tungstate_smart::Looker),
    );
    let (ended, _) = read_all(app, index, &photos_due, so_far, read, stop)?;
    let _ = std::fs::remove_file(&source.out);
    if ended == Ended::Stopped {
        return Ok(());
    }
    tracing::info!(
        documents = docs_due.len(),
        photos = photos_due.len(),
        "smart search read everything"
    );
    waiting.map_or(Ok(()), Err)
}

/// Makes sure the text reader, or with `looks` the photo model, is here,
/// fetching it if it may. `Ok(false)` if stopped while fetching; `Err` says
/// why it can't be had now.
fn fetched(app: &AppHandle, dir: &Path, looks: bool, stop: &AtomicBool) -> Result<bool, String> {
    let (set, what): (&[Model], _) = if looks {
        (&models::LOOKS, "the photo model")
    } else {
        (&models::TEXT, "the text reader")
    };
    if models::missing(dir, set).is_empty() {
        return Ok(true);
    }
    let state = app.state::<App>();
    let smart = &state.smart;
    let network = app.photos().network().unwrap_or_default();
    if !network.online {
        return Err(format!("Waiting for a connection to download {what}"));
    }
    if network.metered && flag(&state, WIFI_ONLY, true) {
        return Err(format!("Waiting for Wi-Fi to download {what}"));
    }
    smart.tell(app, |now| {
        now.doing = Doing::Fetching;
        now.fetching_looks = looks;
        now.got = models::have(dir, set);
    });
    let result = models::fetch(models::HOST, dir, set, stop, |got| {
        smart.tell(app, |now| now.got = got);
    });
    smart.tell(app, |now| {
        now.doing = Doing::Reading;
        now.fetching_looks = false;
    });
    match result {
        Ok(()) => Ok(true),
        Err(SmartError::Stopped) => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

/// Reads each of `due` with `read`, telling the window and the notification
/// as it goes, and pausing if Pause was pressed in the shade.
fn read_all(
    app: &AppHandle,
    index: &SmartIndex,
    due: &[Due],
    so_far: Progress,
    read: impl FnMut(&Due) -> Result<Vec<Reading>, Missed>,
    stop: &AtomicBool,
) -> Result<(Ended, Progress), String> {
    let state = app.state::<App>();
    let smart = &state.smart;
    tungstate_smart::run(index, due, so_far, read, stop, |tick| {
        smart.tell(app, |now| now.progress = tick.progress);
        let paused = lock(&smart.keep)
            .as_mut()
            .is_some_and(|keep| keep.pulse(tick.progress));
        if paused {
            // Pressed in the shade. Outside the lock: pausing takes it.
            let _ = pause(&state);
        }
    })
    .map_err(|e| e.to_string())
}

/// Every photo and document, with the name index brought up to date first,
/// and files deleted since the last run forgotten. Forgetting only follows a
/// refresh that worked: a half-filled name index would otherwise wipe out
/// hours of reading.
fn fresh_items(app: &AppHandle, index: &SmartIndex) -> Result<(Vec<Item>, Vec<Item>), String> {
    let refreshed = search::bring_up_to_date(app);
    let (pictures, documents) = items(app)?;
    if refreshed && !(pictures.is_empty() && documents.is_empty()) {
        let all: Vec<Item> = pictures.iter().chain(&documents).cloned().collect();
        index.forget_others(&all).map_err(|e| e.to_string())?;
    }
    Ok((pictures, documents))
}

/// Pictures, shrunk by the phone's own decoders, or opened from disk on a
/// desktop.
struct PhoneSource<'a> {
    #[cfg_attr(desktop, allow(dead_code))]
    app: &'a AppHandle,
    /// Where the phone writes each shrunk copy, one at a time.
    #[cfg_attr(desktop, allow(dead_code))]
    out: PathBuf,
}

impl Source for PhoneSource<'_> {
    fn open(&self, picture: &Item) -> Result<RgbImage, Missed> {
        #[cfg(mobile)]
        {
            use tauri::plugin::mobile::PluginInvokeError;
            match self
                .app
                .photos()
                .thumbnail(&picture.path, tungstate_smart::READ_AT, &self.out)
            {
                Ok(()) => {}
                // The phone says "never" when every way to a picture failed.
                Err(tauri_plugin_photos::Error::PluginInvoke(
                    PluginInvokeError::InvokeRejected(r),
                )) if r.code.as_deref() == Some("never") => {
                    return Err(Missed::ForGood(r.message.unwrap_or_default()));
                }
                Err(e) => return Err(Missed::Later(e.to_string())),
            }
            image::open(&self.out)
                .map(|image| tungstate_smart::fit(image.into_rgb8()))
                .map_err(|e| Missed::ForGood(e.to_string()))
        }
        #[cfg(desktop)]
        {
            image::open(&picture.path)
                .map(|image| tungstate_smart::fit(image.into_rgb8()))
                .map_err(|e| Missed::ForGood(e.to_string()))
        }
    }
}

/// Keeps a run started by hand going with the screen off, and shows it in
/// the shade. Dropping it takes the notification away.
struct Keep {
    app: AppHandle,
    last: Instant,
}

impl Keep {
    fn begin(app: &AppHandle, progress: Progress) -> Self {
        if let Err(error) = app.photos().reading_began(&notice(progress)) {
            tracing::debug!(%error, "smart search runs without a notification");
        }
        Self {
            app: app.clone(),
            last: Instant::now(),
        }
    }

    /// Updates the notification once a second; answers whether Pause was
    /// pressed there.
    fn pulse(&mut self, progress: Progress) -> bool {
        if self.last.elapsed() < Duration::from_secs(1) {
            return false;
        }
        self.last = Instant::now();
        self.app
            .photos()
            .reading_progress(&notice(progress))
            .unwrap_or(false)
    }
}

impl Drop for Keep {
    fn drop(&mut self) {
        let _ = self.app.photos().reading_ended();
    }
}

fn notice(progress: Progress) -> Notice {
    let permille = (progress.done.saturating_mul(1000))
        .checked_div(progress.total)
        .map_or(0, |p| u32::try_from(p).unwrap_or(1000));
    Notice {
        title: "Reading for smart search".into(),
        text: format!("{} of {}", progress.done, progress.total),
        permille: permille.min(1000),
        waiting: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notification_counts_and_never_overruns() {
        let n = notice(Progress {
            done: 250,
            total: 1000,
        });
        assert_eq!(n.text, "250 of 1000");
        assert_eq!(n.permille, 250);
        assert_eq!(notice(Progress::default()).permille, 0);
    }
}
