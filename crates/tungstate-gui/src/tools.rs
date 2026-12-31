//! The photo tools as a run the person starts: shrink, resize, convert to
//! JPG or remove location for a set of photos, each new file saved next to
//! its original.
//!
//! Shrink, resize and remove location ask, for each photo, whether to keep
//! or replace the original, until told to do the same for the rest. Nothing
//! is replaced during the run: the originals to replace are kept here, and
//! [`photo_tools_replace`] removes them afterwards through Android's own
//! delete prompt, which needs the app on screen.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_photos::PhotosExt;
use tungstate_tools::{Outcome, Outside, Side, Skip, Task};
use tungstate_transfer::Stop;

use crate::keepalive::{Errand, Keepalive};
use crate::ledger::Counts;
use crate::{App, cache_dir, lock};

/// How often the window hears how far a run is.
const TELL_EVERY: Duration = Duration::from_millis(250);
/// Photos one run takes. A selection is made by hand; past this it isn't.
const MOST_PHOTOS: usize = 20_000;

/// A tool as the window names it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Tool {
    Shrink,
    Resize { side: SideName },
    Jpeg,
    Location,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SideName {
    Large,
    Medium,
    Small,
}

impl Tool {
    fn task(self) -> Task {
        match self {
            Self::Shrink => Task::Shrink,
            Self::Resize { side } => Task::Resize(match side {
                SideName::Large => Side::Large,
                SideName::Medium => Side::Medium,
                SideName::Small => Side::Small,
            }),
            Self::Jpeg => Task::ToJpeg,
            Self::Location => Task::NoLocation,
        }
    }

    /// Converting keeps both: a HEIC is the better copy to keep, the JPEG
    /// the one that opens everywhere.
    fn asks(self) -> bool {
        !matches!(self, Self::Jpeg)
    }

    fn title(self) -> &'static str {
        match self {
            Self::Shrink => "Shrinking photos",
            Self::Resize { .. } => "Resizing photos",
            Self::Jpeg => "Converting photos to JPG",
            Self::Location => "Removing location from photos",
        }
    }
}

/// Keep the original, or replace it with the new file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub(crate) struct Choice {
    replace: bool,
    /// Do the same for every photo after this one.
    all: bool,
}

/// The question the run is waiting on.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Ask {
    original: String,
    made: String,
    before: u64,
    after: u64,
    /// Photos still to go after this one, for "do the same for the other N".
    left: usize,
}

/// Where a run is.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Tick {
    done: usize,
    count: usize,
    current: String,
    saved: u64,
}

/// How a run ended.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Ran {
    made: usize,
    /// Bytes the new files saved against their originals.
    saved: u64,
    /// Photos left alone, by why (`already-small`, `no-location`…).
    skipped: BTreeMap<&'static str, usize>,
    failed: usize,
    problem: Option<String>,
    /// Originals the person chose to replace, waiting for the delete prompt.
    to_replace: usize,
    stopped: bool,
    /// The first new file, to show it.
    first: Option<String>,
}

/// After the delete prompt.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Replaced {
    count: usize,
    kept: usize,
    /// `false` on Android 10 and earlier, which can't be asked.
    supported: bool,
}

#[derive(Default)]
struct Talk {
    asking: Option<Ask>,
    answer: Option<Choice>,
}

#[derive(Default)]
pub(crate) struct Tools {
    stop: Arc<Stop>,
    running: AtomicBool,
    talk: Mutex<Talk>,
    answered: Condvar,
    tick: Mutex<Tick>,
    /// The last run's end, for a window that was asleep when it came.
    ended: Mutex<Option<Ran>>,
    /// (original, new file) pairs to replace. Kept here, so nothing the
    /// window says can widen what gets deleted.
    to_replace: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl Tools {
    pub(crate) fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
}

/// What the window needs after being away: is a run going, is it waiting
/// on a question, and how did the last one end.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    running: bool,
    asking: Option<Ask>,
    tick: Tick,
    ended: Option<Ran>,
}

/// Starts a run over `paths` (local photos). Paid. Reports through
/// `tools://progress`, `tools://ask` and `tools://done`.
#[tauri::command]
pub(crate) fn photo_tools_start(
    tool: Tool,
    paths: Vec<String>,
    app: AppHandle,
) -> Result<(), String> {
    let state = app.state::<App>();
    state.paid.require(&state.journal)?;
    let paths = chosen(paths)?;
    let scratch = cache_dir()
        .ok_or("this phone gave Tungstate nowhere to work")?
        .join("tools");
    std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
    {
        let _gate = lock(&state.gate);
        if state.syncing.queue.is_running() {
            return Err("a sync is running; use the photo tools when it has finished".into());
        }
        // The transfer slot, because the notification that keeps a run
        // going with the screen off is the transfers' one.
        if !state.queue.claim() {
            return Err("a transfer is running; use the photo tools when it has finished".into());
        }
        state.tools.running.store(true, Ordering::SeqCst);
    }
    let tools = &state.tools;
    tools.stop.clear();
    *lock(&tools.talk) = Talk::default();
    *lock(&tools.ended) = None;
    *lock(&tools.tick) = Tick {
        count: paths.len(),
        ..Tick::default()
    };
    lock(&tools.to_replace).clear();

    crate::keepalive::ask_to_notify(&app);
    let worker = app.clone();
    std::thread::spawn(move || {
        let guard = Guard(worker.clone());
        let ran = run(&worker, tool, &paths, &scratch);
        let _ = std::fs::remove_dir_all(&scratch);
        let state = worker.state::<App>();
        *lock(&state.tools.ended) = Some(ran.clone());
        drop(guard);
        let _ = worker.emit("tools://done", &ran);
    });
    Ok(())
}

/// The window's answer to `tools://ask`.
#[tauri::command]
pub(crate) fn photo_tools_answer(choice: Choice, state: tauri::State<'_, App>) {
    let mut talk = lock(&state.tools.talk);
    if talk.asking.is_some() {
        talk.answer = Some(choice);
        state.tools.answered.notify_all();
    }
}

/// Finish the photo in hand, then stop. What was made stays.
#[tauri::command]
pub(crate) fn photo_tools_stop(state: tauri::State<'_, App>) {
    state.tools.stop.after_this_file();
    state.tools.answered.notify_all();
}

#[tauri::command]
pub(crate) fn photo_tools_status(state: tauri::State<'_, App>) -> Status {
    let tools = &state.tools;
    Status {
        running: tools.running(),
        asking: lock(&tools.talk).asking.clone(),
        tick: lock(&tools.tick).clone(),
        ended: lock(&tools.ended).clone(),
    }
}

/// Removes the originals the person chose to replace, through Android's
/// delete prompt, then gives each new file its original's name. Only ever
/// the pairs the last run kept.
///
/// Async so the wait for the person's answer is off the main thread, which
/// the prompt needs.
#[tauri::command(async)]
pub(crate) fn photo_tools_replace(app: AppHandle) -> Result<Replaced, String> {
    let state = app.state::<App>();
    if state.tools.running() {
        return Err("the photo tools are still running".into());
    }
    let pairs = std::mem::take(&mut *lock(&state.tools.to_replace));
    if pairs.is_empty() {
        return Ok(Replaced {
            count: 0,
            kept: 0,
            supported: true,
        });
    }
    let photos = app.photos();
    let ids = photos
        .photo_ids(
            pairs
                .iter()
                .map(|(original, _)| original.to_string_lossy().into_owned())
                .collect(),
        )
        .map_err(|e| e.to_string())?;
    let known: Vec<String> = ids.into_iter().filter(|id| !id.is_empty()).collect();
    let answer = photos.remove(&known).map_err(|e| e.to_string())?;
    let mut touched = Vec::new();
    let mut replaced = 0;
    for (original, made) in &pairs {
        if original.exists() {
            continue;
        }
        replaced += 1;
        let now = tungstate_tools::settle(made, original).unwrap_or_else(|_| made.clone());
        touched.extend([original, made, &now].map(|p| p.to_string_lossy().into_owned()));
    }
    let _ = photos.media_scan(touched);
    Ok(Replaced {
        count: replaced,
        kept: pairs.len() - replaced,
        supported: answer.supported,
    })
}

/// Local files only, each once, in the order chosen.
fn chosen(paths: Vec<String>) -> Result<Vec<PathBuf>, String> {
    if paths.len() > MOST_PHOTOS {
        return Err(format!("choose at most {MOST_PHOTOS} photos at a time"));
    }
    let mut seen = std::collections::HashSet::new();
    let paths: Vec<PathBuf> = paths
        .into_iter()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && seen.insert(p.clone()))
        .collect();
    if paths.is_empty() {
        return Err("choose photos on this phone first".into());
    }
    Ok(paths)
}

/// What a run needs from around it: somewhere to say how far it is, and
/// someone to ask. The app's is [`Window`]; tests script their own.
trait Around {
    fn tell(&mut self, tick: &Tick);
    /// `None` when the run was stopped while waiting for an answer.
    fn ask(&mut self, ask: Ask) -> Option<Choice>;
    fn stopped(&self) -> bool;
}

/// What a run leaves: how it went, the originals to replace (paired with
/// their new files), and every new file.
struct Worked {
    ran: Ran,
    to_replace: Vec<(PathBuf, PathBuf)>,
    made: Vec<PathBuf>,
}

/// The run itself: each photo in turn, asking about the original until
/// told to do the same for the rest.
fn work(tool: Tool, paths: &[PathBuf], outside: Outside<'_>, around: &mut impl Around) -> Worked {
    let mut worked = Worked {
        ran: Ran::default(),
        to_replace: Vec::new(),
        made: Vec::new(),
    };
    let ran = &mut worked.ran;
    let mut always: Option<bool> = None;
    let count = paths.len();
    for (done, path) in paths.iter().enumerate() {
        if around.stopped() {
            ran.stopped = true;
            break;
        }
        around.tell(&Tick {
            done,
            count,
            current: name_of(path),
            saved: ran.saved,
        });
        let made = match tungstate_tools::make(path, tool.task(), outside) {
            Ok(Outcome::Made(made)) => made,
            Ok(Outcome::Skipped(why)) => {
                *ran.skipped.entry(skip_key(why)).or_default() += 1;
                continue;
            }
            Err(trouble) => {
                ran.failed += 1;
                ran.problem
                    .get_or_insert_with(|| format!("{}: {trouble}", name_of(path)));
                continue;
            }
        };
        ran.made += 1;
        ran.saved += made.before.saturating_sub(made.after);
        ran.first
            .get_or_insert_with(|| made.path.to_string_lossy().into_owned());
        worked.made.push(made.path.clone());
        if !tool.asks() {
            continue;
        }
        let replace = if let Some(replace) = always {
            replace
        } else {
            let ask = Ask {
                original: name_of(path),
                made: name_of(&made.path),
                before: made.before,
                after: made.after,
                left: count - done - 1,
            };
            let Some(choice) = around.ask(ask) else {
                ran.stopped = true;
                break;
            };
            if choice.all {
                always = Some(choice.replace);
            }
            choice.replace
        };
        if replace {
            worked.to_replace.push((path.clone(), made.path));
        }
    }
    worked.ran.to_replace = worked.to_replace.len();
    around.tell(&Tick {
        done: count,
        count,
        current: String::new(),
        saved: worked.ran.saved,
    });
    worked
}

fn run(app: &AppHandle, tool: Tool, paths: &[PathBuf], scratch: &Path) -> Ran {
    let state = app.state::<App>();
    let tools = &state.tools;
    let photos = app.photos();
    let decode_to = scratch.join("pixels.rgba");
    // HEIC: Android decodes it; the engine takes it from there.
    let outside = |path: &Path| -> Result<RgbaImage, String> {
        let size = photos
            .decode(&path.to_string_lossy(), &decode_to)
            .map_err(|e| e.to_string())?;
        let pixels = std::fs::read(&decode_to).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&decode_to);
        RgbaImage::from_raw(size.width, size.height, pixels)
            .ok_or_else(|| "the phone's decoder gave the wrong number of pixels".to_string())
    };
    let keep = Keepalive::begin(
        app,
        Arc::clone(&tools.stop),
        Errand {
            title: tool.title().into(),
            far_side: String::new(),
        },
    );
    let mut window = Window {
        app,
        tools,
        keep,
        last: Instant::now()
            .checked_sub(TELL_EVERY)
            .unwrap_or_else(Instant::now),
    };
    let worked = work(tool, paths, &outside, &mut window);
    lock(&tools.to_replace).clone_from(&worked.to_replace);
    // Galleries and the name index learn of the new files now, not the next
    // time Android happens to look.
    let _ = photos.media_scan(
        worked
            .made
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
    );
    worked.ran
}

/// The app around a run: the window by events, the notification by the
/// keepalive, and the state a window reads when it comes back.
struct Window<'a> {
    app: &'a AppHandle,
    tools: &'a Tools,
    keep: Keepalive,
    last: Instant,
}

impl Around for Window<'_> {
    fn tell(&mut self, tick: &Tick) {
        let end = tick.done == tick.count;
        self.keep.pulse(&counts(tick), false, end);
        if end || self.last.elapsed() >= TELL_EVERY {
            self.last = Instant::now();
            let _ = self.app.emit("tools://progress", tick);
        }
        *lock(&self.tools.tick) = tick.clone();
    }

    /// Asks the window and waits for its answer or for Stop, keeping the
    /// notification (and its Stop button) alive meanwhile.
    fn ask(&mut self, ask: Ask) -> Option<Choice> {
        let tools = self.tools;
        {
            let mut talk = lock(&tools.talk);
            talk.asking = Some(ask.clone());
            talk.answer = None;
        }
        let _ = self.app.emit("tools://ask", &ask);
        loop {
            let talk = lock(&tools.talk);
            let (mut talk, _) = tools
                .answered
                .wait_timeout_while(talk, Duration::from_millis(500), |t| {
                    t.answer.is_none() && !tools.stop.asked()
                })
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(choice) = talk.answer.take() {
                talk.asking = None;
                return Some(choice);
            }
            if tools.stop.asked() {
                talk.asking = None;
                return None;
            }
            drop(talk);
            self.keep.pulse(&counts(&lock(&tools.tick)), false, false);
        }
    }

    fn stopped(&self) -> bool {
        self.tools.stop.asked()
    }
}

/// The notification's bar counts photos, not bytes.
fn counts(tick: &Tick) -> Counts {
    Counts {
        files: tick.count,
        settled: tick.done,
        bytes: tick.done as u64,
        total: tick.count as u64,
        current: (!tick.current.is_empty()).then(|| tick.current.clone()),
    }
}

fn skip_key(why: Skip) -> &'static str {
    match why {
        Skip::AlreadySmall => "already-small",
        Skip::AlreadyThatSize => "already-that-size",
        Skip::NoLocation => "no-location",
        Skip::AlreadyJpeg => "already-jpeg",
        Skip::SeeThrough => "see-through",
        Skip::LocationNotHere => "location-not-here",
        Skip::NotAPhoto => "not-a-photo",
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Ends the run however its thread ends, a panic included.
struct Guard(AppHandle);

impl Drop for Guard {
    fn drop(&mut self) {
        let state = self.0.state::<App>();
        let _gate = lock(&state.gate);
        state.tools.running.store(false, Ordering::SeqCst);
        lock(&state.tools.talk).asking = None;
        state.queue.stand_down();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::VecDeque;

    /// Answers from a script; `None` is Stop pressed while asked.
    #[derive(Default)]
    struct Script {
        answers: VecDeque<Option<Choice>>,
        asked: Vec<Ask>,
    }

    impl Around for Script {
        fn tell(&mut self, _: &Tick) {}
        fn ask(&mut self, ask: Ask) -> Option<Choice> {
            self.asked.push(ask);
            self.answers
                .pop_front()
                .expect("asked more often than the script says")
        }
        fn stopped(&self) -> bool {
            false
        }
    }

    fn replace(all: bool) -> Choice {
        Choice { replace: true, all }
    }

    fn keep() -> Choice {
        Choice {
            replace: false,
            all: false,
        }
    }

    /// Photos as a phone saves them: big enough and fine enough to shrink.
    fn photos(dir: &Path, n: usize) -> Vec<PathBuf> {
        let mut seed = 7u32;
        (0..n)
            .map(|i| {
                let picture = image::RgbImage::from_fn(320, 240, |x, y| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    let noise = u8::try_from(seed >> 26).unwrap();
                    image::Rgb([
                        u8::try_from(x % 190).unwrap() + noise,
                        u8::try_from(y % 190).unwrap() + noise,
                        noise,
                    ])
                });
                let path = dir.join(format!("IMG_{i}.jpg"));
                let mut out = std::fs::File::create(&path).unwrap();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 98)
                    .encode_image(&picture)
                    .unwrap();
                path
            })
            .collect()
    }

    fn no_outside(_: &Path) -> Result<RgbaImage, String> {
        Err("no decoder".into())
    }

    #[test]
    fn replace_for_all_is_asked_once_and_covers_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let paths = photos(dir.path(), 3);
        let mut script = Script {
            answers: [Some(replace(true))].into(),
            ..Script::default()
        };

        let worked = work(Tool::Shrink, &paths, &no_outside, &mut script);

        assert_eq!(script.asked.len(), 1);
        assert_eq!(script.asked[0].left, 2, "do the same for the other 2");
        assert_eq!(worked.ran.made, 3);
        assert_eq!(worked.ran.to_replace, 3);
        let originals: Vec<_> = worked
            .to_replace
            .iter()
            .map(|(original, _)| original.clone())
            .collect();
        assert_eq!(originals, paths);
        assert!(
            paths.iter().all(|p| p.exists()),
            "nothing is deleted during the run"
        );
    }

    #[test]
    fn without_do_the_same_each_photo_is_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let paths = photos(dir.path(), 3);
        let mut script = Script {
            answers: [Some(keep()), Some(replace(false)), Some(keep())].into(),
            ..Script::default()
        };

        let worked = work(Tool::Shrink, &paths, &no_outside, &mut script);

        assert_eq!(script.asked.len(), 3);
        assert_eq!(worked.to_replace.len(), 1);
        assert_eq!(worked.to_replace[0].0, paths[1]);
    }

    #[test]
    fn stop_while_asked_ends_the_run_and_replaces_nothing_more() {
        let dir = tempfile::tempdir().unwrap();
        let paths = photos(dir.path(), 3);
        let mut script = Script {
            answers: [Some(replace(false)), None].into(),
            ..Script::default()
        };

        let worked = work(Tool::Shrink, &paths, &no_outside, &mut script);

        assert!(worked.ran.stopped);
        assert_eq!(
            worked.ran.made, 2,
            "the photo in hand was made before the question"
        );
        assert_eq!(worked.to_replace.len(), 1);
        assert_eq!(worked.made.len(), 2);
    }

    #[test]
    fn converting_never_asks_and_skips_are_counted_by_why() {
        let dir = tempfile::tempdir().unwrap();
        let heic = dir.path().join("IMG_9.HEIC");
        std::fs::write(&heic, b"\0\0\0\x18ftypheic\0\0\0\0mif1heic").unwrap();
        let jpeg = photos(dir.path(), 1).remove(0);
        let outside = |_: &Path| Ok(RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255])));
        let mut script = Script::default();

        let worked = work(Tool::Jpeg, &[heic, jpeg], &outside, &mut script);

        assert!(script.asked.is_empty());
        assert_eq!(worked.ran.made, 1);
        assert_eq!(worked.ran.skipped.get("already-jpeg"), Some(&1));
        assert_eq!(worked.ran.to_replace, 0);
    }

    #[test]
    fn the_window_names_a_tool_and_only_converting_keeps_both_without_asking() {
        let resize: Tool = serde_json::from_str(r#"{"kind":"resize","side":"medium"}"#).unwrap();
        assert_eq!(resize.task(), Task::Resize(Side::Medium));
        let jpeg: Tool = serde_json::from_str(r#"{"kind":"jpeg"}"#).unwrap();
        assert!(!jpeg.asks());
        for asks in [r#"{"kind":"shrink"}"#, r#"{"kind":"location"}"#] {
            assert!(serde_json::from_str::<Tool>(asks).unwrap().asks(), "{asks}");
        }
        assert!(
            serde_json::from_str::<Tool>(r#"{"kind":"resize"}"#).is_err(),
            "a size must be chosen"
        );
    }

    #[test]
    fn only_photos_on_this_phone_are_taken_each_once() {
        // An absolute path on whatever runs the test; `/sdcard` has no drive on Windows.
        let root = std::env::temp_dir();
        let a = root.join("DCIM").join("Camera").join("a.jpg");
        let c = root.join("Pictures").join("c.heic");
        let text = |p: &PathBuf| p.to_string_lossy().into_owned();
        let chosen = chosen(vec![
            text(&a),
            "Area51:Photos/b.jpg".into(),
            text(&a),
            text(&c),
        ])
        .unwrap();
        assert_eq!(chosen, [a, c]);
    }
}
