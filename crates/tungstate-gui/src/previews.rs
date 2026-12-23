//! Looking at files before opening them: small pictures for file lists, a
//! screen-sized one for the viewer, and a copy of a file on a connection that
//! the phone can open.
//!
//! Pictures are asked for over the `thumb:` scheme as `/f?p=<location>&s=<edge>`
//! and kept in their own cache folder, named by the file's path, size and
//! modification time, so an edited file gets a new picture.
//!
//! How each is made:
//! - **On this phone**: Android's own decoders, through the photos plugin, so
//!   HEIC, video frames, app icons, song covers and PDF pages all work, and
//!   text files are drawn as a page.
//! - **On a connection**: the preview a camera stores inside the photo's first
//!   few dozen kilobytes. A photo without one is fetched whole, up to a limit,
//!   and shrunk here. Videos and songs are read in part (see [`peek`]).
//! - **Anywhere**: RAW photos, SVG drawings and the covers inside EPUB, comic
//!   and Office files are read here, in Rust.
//! - **On desktop**: no Android decoders, so pictures, RAW, SVG and covers.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tungstate_backend::{Backend, Meta};
use tungstate_execute::thumbs::Thumbs;
use tungstate_journal::Journal;
use tungstate_journal::ends::connection_prefix;

use crate::{App, describe, secrets};

mod peek;
use peek::{Kind, kind_of};

/// The edge a list asks for, and the most a viewer may.
const LIST_EDGE: u32 = 256;
const MOST_EDGE: u32 = 1600;
/// The cache's ceiling. A 256 px JPEG is about 15 KB, so this is some twenty
/// thousand list pictures, or a few hundred viewer-sized ones.
const MOST_CACHED: u64 = 300 * 1024 * 1024;
/// Trim the cache after this many new pictures, not on every one.
const TRIM_EVERY: usize = 200;
/// The biggest photo on a connection fetched whole for want of an embedded
/// preview. A camera's original is rarely more; a 200 MB panorama is skipped.
const MOST_FETCHED: u64 = 40 * 1024 * 1024;
/// Pictures made from connections at once. Each holds a network read open,
/// and an SMB server answers requests on one connection in turn anyway.
const AT_ONCE_REMOTE: usize = 3;
/// How long a picture from a connection waits for its turn before the window
/// is told to ask again. A server that has stopped answering holds a turn for
/// as long as its connection takes to give up, and every ask behind it would
/// otherwise hold a thread waiting.
const TURN_WAIT: Duration = Duration::from_secs(10);
/// When to ask again after a connection could not be reached.
const UNREACHED_AFTER_SECS: u64 = 15;
/// The longest a request for a picture waits on it being made. Android's web
/// view drops an answer that takes 30 s, and a 4K clip on a NAS, or a decoder
/// trying several ways, can take longer; the picture goes on being made, and
/// the window is told to ask again.
const ANSWER_WITHIN: Duration = Duration::from_secs(8);
const STILL_MAKING_SECS: u64 = 2;

/// What the pictures need between requests.
pub struct Previews {
    cache: Option<Thumbs>,
    /// Where copies of connection files are put to be opened.
    opened: Option<PathBuf>,
    /// One open backend per connection, by name. An SMB sign-in is several
    /// round trips, and a folder of photos asks for dozens of pictures.
    backends: Mutex<HashMap<String, Arc<dyn Backend>>>,
    remote: Gate,
    made: AtomicUsize,
    misses: Mutex<Misses>,
    making: Jobs<Made>,
}

impl Previews {
    pub fn new(cache_dir: Option<&Path>) -> Self {
        let opened = cache_dir.map(|dir| dir.join("opened"));
        // Copies opened in an earlier session are not wanted any more; the
        // app that showed them has long since read them.
        if let Some(dir) = &opened {
            let _ = std::fs::remove_dir_all(dir);
        }
        Self {
            cache: cache_dir.and_then(|dir| Thumbs::at(&dir.join("pictures")).ok()),
            opened,
            backends: Mutex::new(HashMap::new()),
            remote: Gate::new(AT_ONCE_REMOTE),
            made: AtomicUsize::new(0),
            misses: Mutex::new(Misses::load(
                cache_dir.map(|dir| dir.join("pictures").join(MISSES_FILE)),
                now_secs(),
            )),
            making: Jobs::default(),
        }
    }

    /// Forgets the open backend for a connection, after its settings or
    /// password change or it is removed.
    pub fn forget(&self, connection: &str) {
        if let Ok(mut open) = self.backends.lock() {
            open.remove(connection);
        }
    }

    fn backend(&self, name: &str, journal: &Journal) -> Result<Arc<dyn Backend>, String> {
        if let Some(open) = self
            .backends
            .lock()
            .ok()
            .and_then(|open| open.get(name).cloned())
        {
            return Ok(open);
        }
        let end = tungstate_journal::ends::parse_end(&format!("{name}:"), None, journal)
            .map_err(describe)?;
        let fresh: Arc<dyn Backend> = Arc::from(
            tungstate_backend_opendal::open(&end, journal, &secrets()).map_err(describe)?,
        );
        if let Ok(mut open) = self.backends.lock() {
            open.insert(name.to_owned(), Arc::clone(&fresh));
        }
        Ok(fresh)
    }

    /// A file's details through the connection's open backend, opening a
    /// fresh one if the kept one fails: an SMB server ends a session left
    /// idle, and every picture asked through it after that would fail.
    fn reach(
        &self,
        connection: &str,
        at: &Path,
        journal: &Journal,
    ) -> Result<(Arc<dyn Backend>, Meta), NoPicture> {
        let unreached = |_| NoPicture::After(UNREACHED_AFTER_SECS);
        let kept = self.backend(connection, journal).map_err(unreached)?;
        stat_or_reopen(kept, at, || {
            self.forget(connection);
            self.backend(connection, journal)
        })
        .map_err(unreached)
    }
}

/// `at`'s details through `kept`, or through a fresh backend from `reopen`
/// when `kept` fails, answering with whichever backend worked.
fn stat_or_reopen(
    kept: Arc<dyn Backend>,
    at: &Path,
    reopen: impl FnOnce() -> Result<Arc<dyn Backend>, String>,
) -> Result<(Arc<dyn Backend>, Meta), String> {
    if let Ok(meta) = kept.stat(at) {
        return Ok((kept, meta));
    }
    let fresh = reopen()?;
    let meta = fresh.stat(at).map_err(describe)?;
    Ok((fresh, meta))
}

/// Why a picture could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Miss {
    /// Every way was tried and none can make one: a clip no decoder here
    /// reads, a document with no cover. Not tried again until the file
    /// changes, or a week has passed.
    Never,
    /// Not now: a decoder that was busy or took too long, a file that would
    /// not open.
    Later,
    /// The connection failed part-way. As [`Miss::Later`], and its open
    /// backend is dropped so the next try connects afresh.
    Unreached,
}

/// What the window is told when there is no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoPicture {
    /// There will not be one; don't ask again.
    Never,
    /// Ask again in this many seconds.
    After(u64),
}

/// Where pictures that can never be made are listed between sessions, in the
/// pictures folder. Not a `.jpg`, so trimming the cache leaves it alone.
const MISSES_FILE: &str = "never.txt";
/// How long "never" lasts: a system update may bring the codec a clip needs.
const NEVER_FOR_SECS: u64 = 7 * 24 * 3600;
/// Waits before each try again after a "not now", in seconds. One more miss
/// after the last gives up for this session.
const LATER_STEPS: [u64; 3] = [15, 60, 300];
/// The most remembered of each kind before the oldest half goes.
const MOST_MISSES: usize = 10_000;

/// Pictures that could not be made, by cache name. The name holds the file's
/// size and time, so a changed file is a new name and is tried afresh.
///
/// One clip the S24 could not decode was asked for hundreds of times a minute
/// and kept every decoder busy, so failures must be remembered. But a failure
/// for want of a free decoder or a working connection says nothing about the
/// file, and remembering it for the session left good videos on their badge.
/// Hence two kinds: "never", kept on disk, and "not now", tried again later.
#[derive(Debug, Default)]
struct Misses {
    /// Name → when it was found to have no picture, in seconds since the epoch.
    never: HashMap<String, u64>,
    /// Name → misses so far, and the second it may be tried again.
    later: HashMap<String, (usize, u64)>,
    /// Missed "not now" too often; left alone until the app starts again.
    given_up: HashSet<String>,
    /// Where `never` is kept between sessions.
    file: Option<PathBuf>,
}

impl Misses {
    /// The "never" list kept in `file`, without what has expired by `now`.
    fn load(file: Option<PathBuf>, now: u64) -> Self {
        let mut never = HashMap::new();
        if let Some(text) = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) {
            for line in text.lines() {
                if let Some((name, at)) = line.split_once(' ')
                    && let Ok(at) = at.parse::<u64>()
                    && now.saturating_sub(at) < NEVER_FOR_SECS
                {
                    never.insert(name.to_owned(), at);
                }
            }
        }
        Self {
            never,
            file,
            ..Self::default()
        }
    }

    /// What to answer without trying, if `name` is to be left alone now.
    fn check(&mut self, name: &str, now: u64) -> Option<NoPicture> {
        if self.given_up.contains(name) {
            return Some(NoPicture::Never);
        }
        if let Some(&at) = self.never.get(name) {
            if now.saturating_sub(at) < NEVER_FOR_SECS {
                return Some(NoPicture::Never);
            }
            self.never.remove(name);
        }
        match self.later.get(name) {
            Some(&(_, next)) if next > now => Some(NoPicture::After(next - now)),
            _ => None,
        }
    }

    fn made(&mut self, name: &str) {
        self.later.remove(name);
    }

    /// Records a miss, and says what to answer.
    fn missed(&mut self, name: &str, miss: Miss, now: u64) -> NoPicture {
        if miss == Miss::Never {
            self.later.remove(name);
            if self.never.len() >= MOST_MISSES {
                self.forget_oldest_never();
            }
            self.never.insert(name.to_owned(), now);
            self.write();
            return NoPicture::Never;
        }
        let misses = self.later.get(name).map_or(0, |&(n, _)| n) + 1;
        if let Some(&wait) = LATER_STEPS.get(misses - 1) {
            if self.later.len() >= MOST_MISSES {
                self.later.clear();
            }
            self.later.insert(name.to_owned(), (misses, now + wait));
            return NoPicture::After(wait);
        }
        // Not written down: nothing showed the file itself is at fault.
        self.later.remove(name);
        if self.given_up.len() >= MOST_MISSES {
            self.given_up.clear();
        }
        self.given_up.insert(name.to_owned());
        NoPicture::Never
    }

    fn forget_oldest_never(&mut self) {
        let mut by_age: Vec<(u64, String)> =
            self.never.drain().map(|(name, at)| (at, name)).collect();
        by_age.sort_unstable();
        let keep = by_age.split_off(by_age.len() / 2);
        self.never = keep.into_iter().map(|(at, name)| (name, at)).collect();
    }

    /// Rewrites the file whole. A miss for good is rare (a few broken clips),
    /// so this is cheaper than it looks, and never leaves a half-written list.
    fn write(&self) {
        let Some(file) = &self.file else { return };
        let mut text = String::with_capacity(self.never.len() * 40);
        for (name, at) in &self.never {
            text.push_str(name);
            text.push(' ');
            text.push_str(&at.to_string());
            text.push('\n');
        }
        let part = file.with_extension("part");
        if std::fs::write(&part, text).is_ok() {
            let _ = std::fs::rename(&part, file);
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

type Made = Result<Vec<u8>, NoPicture>;

/// Work running on threads of its own, by key, so asking twice for the same
/// thing joins the first ask rather than starting it again, and an asker can
/// stop waiting without stopping the work.
struct Jobs<T> {
    running: Arc<Mutex<HashMap<String, Arc<Job<T>>>>>,
}

struct Job<T> {
    done: Mutex<Option<T>>,
    ready: Condvar,
}

impl<T> Default for Jobs<T> {
    fn default() -> Self {
        Self {
            running: Arc::default(),
        }
    }
}

impl<T: Clone + Send + 'static> Jobs<T> {
    /// `work`'s answer, if it comes within `wait`; else `None`, and `work`
    /// carries on. Joins work already running under `key`, in which case
    /// this `work` is not run.
    fn within(
        &self,
        key: String,
        wait: Duration,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (job, fresh) = {
            let mut running = locked(&self.running);
            if let Some(job) = running.get(&key) {
                (Arc::clone(job), false)
            } else {
                let job = Arc::new(Job {
                    done: Mutex::new(None),
                    ready: Condvar::new(),
                });
                running.insert(key.clone(), Arc::clone(&job));
                (job, true)
            }
        };
        if fresh {
            let (mine, running) = (Arc::clone(&job), Arc::clone(&self.running));
            std::thread::spawn(move || {
                let answer = work();
                // Out of the list first: an ask after this finds the cache.
                locked(&running).remove(&key);
                *locked(&mine.done) = Some(answer);
                mine.ready.notify_all();
            });
        }
        let (done, _) = job
            .ready
            .wait_timeout_while(locked(&job.done), wait, |done| done.is_none())
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        done.clone()
    }
}

/// A lock, still taken if a thread panicked holding it: what it guards is
/// only ever replaced whole.
fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A counting semaphore: std has none, and this is all of one.
struct Gate {
    free: Mutex<usize>,
    freed: Condvar,
}

impl Gate {
    const fn new(n: usize) -> Self {
        Self {
            free: Mutex::new(n),
            freed: Condvar::new(),
        }
    }

    /// A turn, or `None` if none came free within `wait`.
    fn enter_within(&self, wait: Duration) -> Option<Pass<'_>> {
        let free = self
            .free
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (mut free, _) = self
            .freed
            .wait_timeout_while(free, wait, |free| *free == 0)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *free == 0 {
            return None;
        }
        *free -= 1;
        Some(Pass(self))
    }
}

struct Pass<'a>(&'a Gate);

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        let mut free = self
            .0
            .free
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *free += 1;
        self.0.freed.notify_one();
    }
}

use peek::ending;

/// Whether the window may have a picture of this local file.
///
/// An absolute path with no `..` in it. On a phone, also only shared storage
/// and the app's own cache, which is all a file window can show; on desktop
/// the window can already browse anywhere, so the kind check is the limit.
fn allowed_local(path: &Path, cache_dir: Option<&Path>) -> bool {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    if cfg!(mobile) {
        return on_shared_storage(path) || cache_dir.is_some_and(|dir| path.starts_with(dir));
    }
    true
}

/// `/sdcard` counts too: it is the only name for shared storage that holds
/// for every Android user, and older recent folders are kept under it.
fn on_shared_storage(path: &Path) -> bool {
    path.starts_with("/storage") || path.starts_with("/sdcard")
}

/// The edge asked for, held to what a list or a viewer needs.
fn edge(asked: Option<u32>) -> u32 {
    asked.unwrap_or(LIST_EDGE).clamp(64, MOST_EDGE)
}

/// `p` and `s` from a query string, percent-decoded.
fn query(raw: &str) -> (Option<String>, Option<u32>) {
    let mut path = None;
    let mut size = None;
    for pair in raw.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "p" => path = percent_decode(value),
            "s" => size = value.parse().ok(),
            _ => {}
        }
    }
    (path, size)
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Answers one `thumb:` request for a file's picture. Blocking: call it off
/// the window's thread.
pub fn serve<R: Runtime>(app: &AppHandle<R>, raw_query: &str) -> tauri::http::Response<Vec<u8>> {
    let (Some(path), size) = query(raw_query) else {
        return no_picture();
    };
    let Some(state) = app.try_state::<App>() else {
        return no_picture();
    };
    let edge = edge(size);
    let maker = app.clone();
    let made = state
        .previews
        .making
        .within(format!("e{edge}:{path}"), ANSWER_WITHIN, move || {
            let state = maker.state::<App>();
            let began = std::time::Instant::now();
            let made = picture(&maker, &state, &path, edge);
            // What the phone's own log can't say: why a file shows its badge.
            let took = began.elapsed();
            if made.is_err() || took > Duration::from_secs(5) {
                let answer = made.as_ref().map(Vec::len);
                tracing::info!("picture of {path} at {edge}: {answer:?} in {took:.1?}");
            }
            made
        });
    match made {
        None => still_making(),
        Some(Ok(bytes)) => tauri::http::Response::builder()
            // JPEG mostly; an SVG is served as itself.
            .header("Content-Type", peek::content_type(&bytes))
            // Named by size and mtime, so a cached answer is never stale.
            .header("Cache-Control", "max-age=86400")
            // The phone's lists fetch() these to keep them in memory, and the
            // page's origin is not this scheme's.
            .header("Access-Control-Allow-Origin", "*")
            .body(bytes)
            .unwrap_or_else(|_| no_picture()),
        Some(Err(NoPicture::Never)) => no_picture(),
        Some(Err(NoPicture::After(secs))) => try_later(secs),
    }
}

/// "There is no picture", readable by the lists' `fetch()` as well as by an
/// `<img>`. Without the header the fetch fails as a cross-origin error, and
/// the row asks a second time through an `<img>` to learn the same thing.
fn no_picture() -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(404)
        .header("Access-Control-Allow-Origin", "*")
        .body(Vec::new())
        .unwrap_or_default()
}

/// "Still being made; ask again shortly". Not a miss: the window does not
/// count it against the file.
fn still_making() -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(202)
        .header("Retry-After", STILL_MAKING_SECS.to_string())
        .header("Access-Control-Allow-Origin", "*")
        .header("Access-Control-Expose-Headers", "Retry-After")
        .body(Vec::new())
        .unwrap_or_default()
}

/// "No picture yet; ask again in `secs` seconds". The window keeps the
/// file's mark meanwhile and asks again only if the row is still showing.
fn try_later(secs: u64) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(503)
        .header("Retry-After", secs.to_string())
        .header("Access-Control-Allow-Origin", "*")
        .header("Access-Control-Expose-Headers", "Retry-After")
        .body(Vec::new())
        .unwrap_or_default()
}

fn picture<R: Runtime>(
    app: &AppHandle<R>,
    state: &App,
    location: &str,
    edge: u32,
) -> Result<Vec<u8>, NoPicture> {
    let previews = &state.previews;
    let cache = previews.cache.as_ref().ok_or(NoPicture::Never)?;
    let remote = if location.starts_with("content:") {
        None
    } else {
        connection_prefix(location)
    };

    // The photo library's own address for a photo, which Free up lists by.
    // Checked first: `content:` would otherwise read as a connection's name.
    // An id is never reused for another photo, so it needs no size or mtime.
    if location.starts_with("content://media/") {
        if !cfg!(mobile) {
            return Err(NoPicture::Never);
        }
        let name = Thumbs::name(&format!("e{edge}"), location, 0, None);
        if let Ok(bytes) = std::fs::read(cache.at_name(&name)) {
            return Ok(bytes);
        }
        let bytes = remembering(previews, &name, || {
            make_local(app, cache, Path::new(location), &name, edge, How::Auto)
        })?;
        let _ = cache.keep(&name, &bytes);
        return Ok(bytes);
    }

    let kind = kind_of(location);
    if kind == Kind::None {
        return Err(NoPicture::Never);
    }
    let (name, bytes) = match remote {
        None => {
            let path = Path::new(location);
            if !allowed_local(path, crate::cache_dir().as_deref()) {
                return Err(NoPicture::Never);
            }
            let meta = std::fs::metadata(path).map_err(|_| NoPicture::Never)?;
            let mtime = modified_ms(meta.modified().ok());
            let name = Thumbs::name(&format!("e{edge}"), location, meta.len(), mtime);
            if let Ok(bytes) = std::fs::read(cache.at_name(&name)) {
                return Ok(bytes);
            }
            let made = remembering(previews, &name, || {
                local_kind(app, cache, path, &name, edge, kind)
            })?;
            (name, made)
        }
        Some((connection, inside)) => {
            let at = Path::new(inside.trim_start_matches('/'));
            let _turn = previews
                .remote
                .enter_within(TURN_WAIT)
                .ok_or(NoPicture::After(5))?;
            let (backend, meta) = previews.reach(connection, at, &state.journal)?;
            let mtime = modified_ms(meta.modified);
            let name = Thumbs::name(&format!("e{edge}"), location, meta.len, mtime);
            if let Ok(bytes) = std::fs::read(cache.at_name(&name)) {
                return Ok(bytes);
            }
            let far = Far {
                backend: backend.as_ref(),
                at,
                len: meta.len,
            };
            let made = remembering(previews, &name, || {
                let made = remote_kind(app, cache, &far, &name, edge, kind);
                if made == Err(Miss::Unreached) {
                    previews.forget(connection);
                }
                made
            })?;
            (name, made)
        }
    };
    let _ = cache.keep(&name, &bytes);
    if previews.made.fetch_add(1, Ordering::Relaxed) % TRIM_EVERY == TRIM_EVERY - 1 {
        let dir = cache.clone();
        std::thread::spawn(move || dir.trim(MOST_CACHED));
    }
    Ok(bytes)
}

/// Runs `make` unless `name` is to be left alone for now, and remembers how
/// it went.
fn remembering(
    previews: &Previews,
    name: &str,
    make: impl FnOnce() -> Result<Vec<u8>, Miss>,
) -> Result<Vec<u8>, NoPicture> {
    let misses = || {
        previews
            .misses
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    if let Some(answer) = misses().check(name, now_secs()) {
        return Err(answer);
    }
    // Not under the lock: a picture can take seconds to make.
    match make() {
        Ok(picture) => {
            misses().made(name);
            Ok(picture)
        }
        Err(miss) => Err(misses().missed(name, miss, now_secs())),
    }
}

fn modified_ms(at: Option<std::time::SystemTime>) -> Option<i64> {
    at.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
}

/// How the phone's decoders are to read a file handed to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// By its kind, as its ending says.
    Auto,
    /// As text, drawn as a page.
    Text,
    /// A video holding only its first frames: take the first one, never a
    /// frame from the middle, which is not there.
    Start,
}

impl How {
    #[cfg_attr(not(mobile), allow(dead_code))]
    const fn word(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Text => "text",
            Self::Start => "start",
        }
    }
}

/// A picture of a file on this device, by the phone's decoders.
#[allow(unused_variables)]
fn make_local<R: Runtime>(
    app: &AppHandle<R>,
    cache: &Thumbs,
    path: &Path,
    name: &str,
    edge: u32,
    how: How,
) -> Result<Vec<u8>, Miss> {
    #[cfg(mobile)]
    {
        let out = cache.at_name(&format!("{name}.part"));
        let made = tauri_plugin_photos::PhotosExt::photos(app).thumbnail_as(
            &path.to_string_lossy(),
            edge,
            &out,
            how.word(),
        );
        let bytes = match made {
            Ok(()) => std::fs::read(&out).map_err(|_| Miss::Later),
            Err(e) => {
                tracing::debug!("no picture of {}: {e}", path.display());
                Err(miss_of(&e))
            }
        };
        let _ = std::fs::remove_file(&out);
        bytes
    }
    #[cfg(desktop)]
    {
        if how != How::Auto || kind_of(&path.to_string_lossy()) != Kind::Picture {
            return Err(Miss::Never);
        }
        tungstate_likeness::look(path, tungstate_likeness::Kind::Picture, true)
            .ok()
            .and_then(|look| look.thumb)
            .ok_or(Miss::Never)
    }
}

/// The phone's code says "never" when every way to a picture ran and none
/// could make one; anything else (a time limit, a busy decoder, an older
/// build that does not say) is only "not now".
#[cfg(mobile)]
fn miss_of(e: &tauri_plugin_photos::Error) -> Miss {
    use tauri::plugin::mobile::PluginInvokeError;
    match e {
        tauri_plugin_photos::Error::PluginInvoke(PluginInvokeError::InvokeRejected(r))
            if r.code.as_deref() == Some("never") =>
        {
            Miss::Never
        }
        _ => Miss::Later,
    }
}

/// Reading failed: not the file's fault, or not yet known to be.
fn later<E>(_: E) -> Miss {
    Miss::Later
}

/// Reading through a connection failed.
fn unreached<E>(_: E) -> Miss {
    Miss::Unreached
}

/// A picture of a local file, each kind its own way.
fn local_kind<R: Runtime>(
    app: &AppHandle<R>,
    cache: &Thumbs,
    path: &Path,
    name: &str,
    edge: u32,
    kind: Kind,
) -> Result<Vec<u8>, Miss> {
    let head = |len: u64| -> Result<Vec<u8>, Miss> {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut std::io::Read::take(std::fs::File::open(path).map_err(later)?, len),
            &mut bytes,
        )
        .map_err(later)?;
        Ok(bytes)
    };
    match kind {
        Kind::Raw => match raw_picture(&head(peek::RAW_HEAD)?, edge) {
            Some(picture) => Ok(picture),
            // Android decodes DNG itself, should the RAW carry no JPEG.
            None => make_local(app, cache, path, name, edge, How::Auto),
        },
        Kind::Svg => {
            if std::fs::metadata(path).map_err(later)?.len() > peek::MOST_SVG {
                return Err(Miss::Never);
            }
            Some(head(peek::MOST_SVG)?)
                .filter(|b| peek::is_svg(b))
                .ok_or(Miss::Never)
        }
        Kind::Zipped => {
            let file = std::fs::File::open(path).map_err(later)?;
            peek::picture_in_zip(file, &path.to_string_lossy())
                .and_then(|cover| peek::decode(&cover))
                .map(|cover| peek::shrink(&cover, edge))
                .ok_or(Miss::Never)
        }
        Kind::Text => make_local(app, cache, path, name, edge, How::Text),
        Kind::Sound => match tag_picture(&head(peek::tag_len(&head(16)?))?, edge) {
            Some(cover) => Ok(cover),
            None => make_local(app, cache, path, name, edge, How::Auto),
        },
        Kind::Picture | Kind::Moving | Kind::Installer | Kind::Pdf => {
            make_local(app, cache, path, name, edge, How::Auto)
        }
        Kind::None => Err(Miss::Never),
    }
}

/// A file on a connection, and its length.
struct Far<'a> {
    backend: &'a dyn Backend,
    at: &'a Path,
    len: u64,
}

/// A picture of a file on a connection, reading as little of it as each kind
/// allows.
fn remote_kind<R: Runtime>(
    app: &AppHandle<R>,
    cache: &Thumbs,
    far: &Far<'_>,
    name: &str,
    edge: u32,
    kind: Kind,
) -> Result<Vec<u8>, Miss> {
    let Far { backend, at, len } = *far;
    // Written under the cache folder with the file's own ending, so the
    // phone's decoder knows what it is looking at, and removed after.
    let scratch = |what: &str, end: &str| cache.at_name(&format!("{name}.{what}.{end}"));
    let via_scratch = |file: &Path, how: How, written: Result<(), Miss>| {
        let bytes = written.and_then(|()| make_local(app, cache, file, name, edge, how));
        let _ = std::fs::remove_file(file);
        bytes
    };
    let end = ending(&at.to_string_lossy());
    match kind {
        Kind::Picture => make_remote(app, cache, far, name, edge),
        Kind::Raw => raw_picture(
            &backend.read_prefix(at, peek::RAW_HEAD).map_err(unreached)?,
            edge,
        )
        .ok_or(Miss::Never),
        Kind::Svg => {
            if len > peek::MOST_SVG {
                return Err(Miss::Never);
            }
            Some(backend.read_prefix(at, peek::MOST_SVG).map_err(unreached)?)
                .filter(|b| peek::is_svg(b))
                .ok_or(Miss::Never)
        }
        // A read that failed and a file with no cover look alike from here,
        // so this is only ever "not now": a few tries, then left alone.
        Kind::Zipped => {
            peek::picture_in_zip(peek::Ranged::new(backend, at, len), &at.to_string_lossy())
                .and_then(|cover| peek::decode(&cover))
                .map(|cover| peek::shrink(&cover, edge))
                .ok_or(Miss::Later)
        }
        Kind::Text => {
            let file = scratch("head", "txt");
            let head = backend
                .read_prefix(at, peek::TEXT_HEAD)
                .map_err(unreached)?;
            via_scratch(&file, How::Text, std::fs::write(&file, head).map_err(later))
        }
        Kind::Sound
            if let Some(cover) = backend
                .read_prefix(at, 16)
                .ok()
                .and_then(|first| backend.read_prefix(at, peek::tag_len(&first)).ok())
                .and_then(|h| tag_picture(&h, edge)) =>
        {
            Ok(cover)
        }
        Kind::Moving | Kind::Sound => {
            let file = scratch("part", &end);
            let pieces = peek::pieces_needed(backend, at, len, kind);
            let how = if kind == Kind::Moving {
                How::Start
            } else {
                How::Auto
            };
            via_scratch(
                &file,
                how,
                peek::sparse_copy(backend, at, len, &pieces, &file).map_err(unreached),
            )
        }
        Kind::Pdf | Kind::Installer => {
            if len > MOST_FETCHED {
                return Err(Miss::Never);
            }
            let file = scratch("whole", &end);
            via_scratch(
                &file,
                How::Auto,
                fetch_whole(backend, at, &file).map_err(unreached),
            )
        }
        Kind::None => Err(Miss::Never),
    }
}

/// A RAW's picture: the JPEG it carries, big enough for `edge` if it has one
/// that big, else the camera's small preview from its EXIF.
fn raw_picture(head: &[u8], edge: u32) -> Option<Vec<u8>> {
    // Half the edge is sharp enough, and spares decoding a 24 MP original.
    peek::jpeg_inside(head, edge / 2)
        .map(|picture| peek::shrink(&picture, edge))
        .or_else(|| tungstate_likeness::preview::from_head(head, true).and_then(|shot| shot.thumb))
}

/// A song's cover from its tag, shrunk to `edge`.
fn tag_picture(head: &[u8], edge: u32) -> Option<Vec<u8>> {
    Some(peek::shrink(
        &peek::decode(&peek::cover_in_tag(head)?)?,
        edge,
    ))
}

fn fetch_whole(backend: &dyn Backend, at: &Path, into: &Path) -> std::io::Result<()> {
    let mut from = backend.open_read(at).map_err(std::io::Error::other)?;
    let mut to = std::fs::File::create(into)?;
    std::io::copy(&mut from, &mut to)?;
    Ok(())
}

/// A picture of a photo on a connection: its embedded preview for a list,
/// or the whole photo, shrunk, when there is none or the viewer wants more.
fn make_remote<R: Runtime>(
    app: &AppHandle<R>,
    cache: &Thumbs,
    far: &Far<'_>,
    name: &str,
    edge: u32,
) -> Result<Vec<u8>, Miss> {
    let Far { backend, at, len } = *far;
    if edge <= LIST_EDGE {
        let head = backend
            .read_prefix(at, tungstate_likeness::preview::HEAD_BYTES)
            .map_err(unreached)?;
        if let Some(thumb) =
            tungstate_likeness::preview::from_head(&head, true).and_then(|shot| shot.thumb)
        {
            return Ok(thumb);
        }
    }
    if len > MOST_FETCHED {
        return Err(Miss::Never);
    }
    let whole = cache.at_name(&format!("{name}.whole.{}", ending(&at.to_string_lossy())));
    let bytes = fetch_whole(backend, at, &whole)
        .map_err(unreached)
        .and_then(|()| make_local(app, cache, &whole, name, edge, How::Auto));
    let _ = std::fs::remove_file(&whole);
    bytes
}

/// How far a copy of a connection file has come.
#[derive(Debug, Clone, Serialize)]
struct Fetching<'a> {
    path: &'a str,
    done: u64,
    total: u64,
}

/// Copies a file from a connection into the app's cache, for opening it in
/// the viewer or another app, and answers with the copy's path. Sends
/// `fetch://progress` as it goes. A copy already made this session is used
/// again when the file has not changed size.
#[tauri::command(async)]
pub fn fetch_copy<R: Runtime>(app: AppHandle<R>, path: String) -> Result<String, String> {
    let state = app.state::<App>();
    let Some((connection, inside)) = connection_prefix(&path) else {
        return Err(format!("{path} is not on a connection"));
    };
    let dir = state
        .previews
        .opened
        .clone()
        .ok_or("this phone gave the app no cache folder")?;
    let backend = state.previews.backend(connection, &state.journal)?;
    let at = Path::new(inside.trim_start_matches('/'));
    let meta = backend.stat(at).map_err(describe)?;
    let file_name = at.file_name().ok_or("that is a connection, not a file")?;
    // A folder per connection file, so two `cover.jpg`s don't collide, and
    // the copy keeps its own name for whatever app opens it.
    let key = Thumbs::name("opened", &path, meta.len, modified_ms(meta.modified));
    let into = dir.join(key.trim_end_matches(".jpg"));
    let copy = into.join(file_name);
    if std::fs::metadata(&copy).is_ok_and(|m| m.len() == meta.len) {
        return Ok(copy.display().to_string());
    }
    std::fs::create_dir_all(&into).map_err(describe)?;
    let part = into.join(".part");
    let mut from = backend.open_read(at).map_err(describe)?;
    let mut to = std::fs::File::create(&part).map_err(describe)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = std::io::Read::read(&mut from, &mut buf).map_err(describe)?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut to, &buf[..n]).map_err(describe)?;
        done += n as u64;
        let _ = app.emit(
            "fetch://progress",
            Fetching {
                path: &path,
                done,
                total: meta.len,
            },
        );
    }
    drop(to);
    std::fs::rename(&part, &copy).map_err(describe)?;
    Ok(copy.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_is_decoded() {
        let (path, size) = query("p=%2Fstorage%2Femulated%2F0%2FDCIM%2Fa%20b.jpg&s=1600");
        assert_eq!(path.as_deref(), Some("/storage/emulated/0/DCIM/a b.jpg"));
        assert_eq!(size, Some(1600));
    }

    #[test]
    fn a_broken_escape_is_no_path() {
        assert_eq!(query("p=%zz").0, None);
        assert_eq!(query("p=%2").0, None);
    }

    #[test]
    fn the_edge_is_held_to_what_a_screen_needs() {
        assert_eq!(edge(None), LIST_EDGE);
        assert_eq!(edge(Some(20_000)), MOST_EDGE);
        assert_eq!(edge(Some(1)), 64);
    }

    #[test]
    fn dot_dot_and_relative_paths_are_refused() {
        assert!(!allowed_local(
            Path::new("/storage/emulated/0/../../data/x.jpg"),
            None
        ));
        assert!(!allowed_local(Path::new("DCIM/x.jpg"), None));
    }

    /// Every video in Samsung's Secure Folder was refused as outside storage.
    #[test]
    fn another_android_users_storage_is_shared_storage() {
        for path in [
            "/storage/emulated/0/DCIM/a.mp4",
            "/storage/emulated/150/Movies/a.mp4",
            "/storage/1A2B-3C4D/a.mp4",
            "/sdcard/Movies/a.mp4",
        ] {
            assert!(on_shared_storage(Path::new(path)), "{path}");
        }
        for path in ["/data/data/x.mp4", "/sdcardish/a.mp4", "/storages/a.mp4"] {
            assert!(!on_shared_storage(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn kinds_without_a_picture_are_not_asked_for() {
        assert_eq!(kind_of("/a/backup.zip"), Kind::None);
        assert_eq!(kind_of("/a/clip.mp4"), Kind::Moving);
    }

    #[test]
    fn a_picture_that_can_never_be_made_is_not_tried_again() {
        let previews = Previews::new(None);
        let mut tries = 0;
        for _ in 0..5 {
            assert_eq!(
                remembering(&previews, "e256-broken", || {
                    tries += 1;
                    Err(Miss::Never)
                }),
                Err(NoPicture::Never)
            );
        }
        assert_eq!(tries, 1);
        let made = remembering(&previews, "e256-fine", || Ok(vec![1]));
        assert_eq!(made, Ok(vec![1]));
    }

    #[test]
    fn not_now_is_tried_again_later_then_given_up_for_the_session() {
        let mut misses = Misses::default();
        let mut now = 1_000;
        for wait in LATER_STEPS {
            assert_eq!(misses.check("clip", now), None, "free to try");
            assert_eq!(
                misses.missed("clip", Miss::Later, now),
                NoPicture::After(wait)
            );
            assert_eq!(
                misses.check("clip", now + 1),
                Some(NoPicture::After(wait - 1))
            );
            now += wait;
        }
        assert_eq!(misses.missed("clip", Miss::Later, now), NoPicture::Never);
        assert_eq!(
            misses.check("clip", now + NEVER_FOR_SECS * 2),
            Some(NoPicture::Never)
        );
        assert!(
            misses.never.is_empty(),
            "a session's give-up is not written down"
        );
    }

    #[test]
    fn a_picture_made_after_a_miss_starts_the_count_again() {
        let mut misses = Misses::default();
        misses.missed("clip", Miss::Later, 0);
        misses.missed("clip", Miss::Later, 20);
        misses.made("clip");
        assert_eq!(misses.check("clip", 21), None);
        assert_eq!(
            misses.missed("clip", Miss::Unreached, 21),
            NoPicture::After(LATER_STEPS[0])
        );
    }

    #[test]
    fn never_is_kept_between_sessions_for_a_week() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(MISSES_FILE);
        let mut misses = Misses::load(Some(file.clone()), 5_000);
        misses.missed("broken", Miss::Never, 5_000);
        misses.missed("busy", Miss::Later, 5_000);

        let mut again = Misses::load(Some(file.clone()), 6_000);
        assert_eq!(again.check("broken", 6_000), Some(NoPicture::Never));
        assert_eq!(again.check("busy", 6_000), None, "not now is not kept");

        let mut next_week = Misses::load(Some(file), 5_000 + NEVER_FOR_SECS);
        assert_eq!(next_week.check("broken", 5_000 + NEVER_FOR_SECS), None);
    }

    #[test]
    fn the_never_list_keeps_its_newest_half_when_full() {
        let mut misses = Misses::default();
        for i in 0..MOST_MISSES as u64 {
            misses.missed(&format!("n{i}"), Miss::Never, i);
        }
        misses.missed("last", Miss::Never, MOST_MISSES as u64);
        assert_eq!(misses.never.len(), MOST_MISSES / 2 + 1);
        assert!(!misses.never.contains_key("n0"));
        assert!(misses.never.contains_key("last"));
    }

    #[test]
    fn a_connection_that_stopped_answering_is_opened_afresh() {
        use tungstate_backend::local::LocalBackend;
        let gone = tempfile::tempdir().unwrap();
        let dead: Arc<dyn Backend> = Arc::new(LocalBackend::new(gone.path().join("unmounted")));
        let live = tempfile::tempdir().unwrap();
        std::fs::write(live.path().join("clip.mp4"), b"1234").unwrap();
        let root = live.path().to_path_buf();
        let (_, meta) = stat_or_reopen(dead, Path::new("clip.mp4"), || {
            Ok(Arc::new(LocalBackend::new(root)) as Arc<dyn Backend>)
        })
        .unwrap();
        assert_eq!(meta.len, 4);
    }

    #[test]
    fn the_gate_lets_only_so_many_through() {
        let gate = Arc::new(Gate::new(2));
        let inside = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let (gate, inside, most) =
                    (Arc::clone(&gate), Arc::clone(&inside), Arc::clone(&most));
                std::thread::spawn(move || {
                    let _pass = gate.enter_within(Duration::from_secs(30)).expect("a turn");
                    let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    inside.fetch_sub(1, Ordering::SeqCst);
                })
            })
            .collect();
        for w in workers {
            w.join().expect("worker");
        }
        assert!(most.load(Ordering::SeqCst) <= 2);
    }

    #[test]
    fn slow_work_goes_on_after_the_asker_stops_waiting_and_is_joined_not_redone() {
        let jobs: Jobs<u32> = Jobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let counted = Arc::clone(&runs);
        let first = jobs.within("clip".into(), Duration::from_millis(20), move || {
            counted.fetch_add(1, Ordering::SeqCst);
            rx.recv().ok();
            7
        });
        assert_eq!(first, None, "still being made");
        let counted = Arc::clone(&runs);
        let joiner = std::thread::spawn({
            let jobs = Jobs {
                running: Arc::clone(&jobs.running),
            };
            move || {
                jobs.within("clip".into(), Duration::from_secs(30), move || {
                    counted.fetch_add(1, Ordering::SeqCst);
                    0
                })
            }
        });
        std::thread::sleep(Duration::from_millis(50));
        tx.send(()).unwrap();
        assert_eq!(joiner.join().unwrap(), Some(7));
        assert_eq!(runs.load(Ordering::SeqCst), 1, "made once");
        assert_eq!(
            jobs.within("clip".into(), Duration::from_secs(5), || 8),
            Some(8),
            "a later ask after it ended starts afresh"
        );
    }

    #[test]
    fn a_turn_that_does_not_come_is_not_waited_for_forever() {
        let gate = Gate::new(1);
        let _held = gate.enter_within(Duration::ZERO).expect("the one turn");
        assert!(gate.enter_within(Duration::from_millis(20)).is_none());
    }
}
