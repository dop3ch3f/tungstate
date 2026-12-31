//! Tungstate's desktop window.
//!
//! Everything the command line can do is reachable here, because the point of
//! the window is not having to know the command line.
//!
//! The engine is synchronous and the window is not, so a run happens on its own
//! thread and reports back through Tauri events. See `bridge` for the joins.

// Tauri's command macro deserialises arguments and hands them over owned, and
// `State` must be taken by value for the macro to wire it up. Clippy reads that
// as waste; it is the framework's calling convention and cannot be borrowed.
#![allow(clippy::needless_pass_by_value)]

mod bridge;
mod clouds;
mod discover;
mod dupes;
mod entitlement;
mod fileops;
mod following;
mod freeup;
mod keepalive;
mod ledger;
mod network;
mod previews;
mod search;
mod smart;
mod sync;
mod tools;
mod volumes;
mod watching;

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
// `ends` is the shared reading of a composite location string. It lives in the
// journal crate because that crate owns `Endpoint` and `Connection`, and
// because the command line was already using every line of it.
use tungstate_execute::thumbs::Thumbs;
use tungstate_journal::{
    ConflictAction, Connection, ConnectionSettings, Endpoint, Journal, JournalError, Link, Locator,
    NewConnection, NewLink, Op, OpStatus, Order, Purpose, Scheme, SourcePolicy, VerifyLevel, ends,
};
use tungstate_secret::{EnvOverride, KeyringStore, SecretStore, connection_key};
use tungstate_transfer::{IdenticalAction, Stop, Summary, Transfer};

use crate::bridge::lock_ledger;
use crate::keepalive::Errand;

use bridge::{Answer, ConflictChannel, EventProgress, Reply, WindowResolver};

/// Shared state for the whole window.
mod govern;

struct App {
    journal: Journal,
    conflicts: ConflictChannel,
    cancel: Arc<Stop>,
    /// The duplicate scan in flight, so it can be stopped. Its own flag
    /// rather than the transfer's: stopping a scan must not stop a drain.
    scan: dupes::Scan,
    /// Transfers the worker has not reached yet, and whether a worker exists
    /// to reach them. Shared rather than moved into the worker, which is the
    /// whole of what lets a transfer be queued behind one already in flight.
    queue: RunQueue<Arc<Job>>,
    /// The transfer the worker is on. Only the worker writes it.
    running_job: Mutex<Option<Arc<Job>>>,
    /// Numbers transfers, so the window can name one to take out of the queue.
    next_job: AtomicU64,
    /// The folder watcher, and what it has done since the window opened.
    watcher: Arc<watching::Watching>,
    /// Where small pictures of what a scan found are kept.
    ///
    /// `None` when the cache directory could not be made, which costs pictures
    /// and nothing else: the scan still runs and the rows still list.
    thumbs: Option<Thumbs>,
    /// Pictures of files for the phone's file lists and viewer.
    previews: previews::Previews,
    /// A ceiling on how many files move at once, when one has been asked for.
    ///
    /// Raises the number the governor climbs towards; it does not skip the
    /// handshake, and it does not stop tungstate backing off if the far side
    /// objects. Zero means "no ceiling asked for", which is the normal case.
    at_once_ceiling: AtomicUsize,
    /// Syncs asked for, running one after another.
    syncing: sync::Syncing,
    /// Syncs kept in step while the window is open, and what each member is
    /// doing.
    following: following::Following,
    /// Held while a transfer or a sync decides whether it may start, so the
    /// two cannot both find the other idle and start writing to one folder.
    gate: Mutex<()>,
    /// Free up space on a phone: its run, and what that run proved safe.
    freeup: freeup::FreeUp,
    /// Every file of the transfer running now, kept beside its events for a
    /// window shown again after a phone paused it (`transfer_ledger`).
    ledger: Arc<Mutex<ledger::Ledger>>,
    /// How the last transfer ended, for a window that missed its `done`.
    ended: Mutex<Option<Ended>>,
    /// Whether the tools may run: the phone's trial and purchase.
    paid: entitlement::Paid,
    /// Every file's name on the phone, for the search on Files home.
    search: search::Search,
    /// What is in each photo, read on the phone, for smart search.
    smart: smart::Smart,
    /// The photo tools' run, and the originals it was told to replace.
    tools: tools::Tools,
}

/// Work waiting for a worker, and whether a worker is there to take it.
///
/// The two facts live together because they have to be decided together. A
/// worker finishes when it finds the queue empty, and a submission starts a
/// worker when it finds none running; if those two read each other outside a
/// lock, a transfer submitted at the wrong moment is accepted by nobody and
/// sits there for ever.
struct RunQueue<T> {
    waiting: Mutex<VecDeque<T>>,
    /// Only ever written while `waiting` is held. That is the invariant the
    /// whole type rests on, and why this is not a bare `AtomicBool` on `App`.
    running: AtomicBool,
}

impl<T> RunQueue<T> {
    fn new() -> Self {
        Self {
            waiting: Mutex::new(VecDeque::new()),
            running: AtomicBool::new(false),
        }
    }

    /// Add work. `true` when the caller has to start a worker, `false` when
    /// one is already running and will reach it.
    fn submit(&self, items: impl IntoIterator<Item = T>) -> bool {
        let mut waiting = lock(&self.waiting);
        waiting.extend(items);
        !self.running.swap(true, Ordering::SeqCst)
    }

    /// The next piece of work, or `None` having recorded that the worker is
    /// finished. Called only by the worker.
    fn next(&self) -> Option<T> {
        let mut waiting = lock(&self.waiting);
        let next = waiting.pop_front();
        if next.is_none() {
            self.running.store(false, Ordering::SeqCst);
        }
        next
    }

    /// Drop everything still waiting, without ending the worker.
    fn clear(&self) {
        lock(&self.waiting).clear();
    }

    /// Give up being the worker, leaving anything waiting for the next one.
    /// The panic path: a submission afterwards starts a fresh worker.
    fn stand_down(&self) {
        let _waiting = lock(&self.waiting);
        self.running.store(false, Ordering::SeqCst);
    }

    fn waiting(&self) -> usize {
        lock(&self.waiting).len()
    }

    /// Everything waiting, in the order it will be taken.
    fn waiting_list(&self) -> Vec<T>
    where
        T: Clone,
    {
        lock(&self.waiting).iter().cloned().collect()
    }

    /// Take one waiting item out before the worker reaches it. `None` when
    /// nothing waiting matches, which includes one the worker already took.
    fn remove(&self, which: impl Fn(&T) -> bool) -> Option<T> {
        let mut waiting = lock(&self.waiting);
        let at = waiting.iter().position(which)?;
        waiting.remove(at)
    }

    fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// Become the worker without queueing anything, for a caller that does
    /// the work itself on its own thread. `false` when a worker is already
    /// running. Released by `stand_down`.
    fn claim(&self) -> bool {
        let _waiting = lock(&self.waiting);
        !self.running.swap(true, Ordering::SeqCst)
    }
}

/// Take a lock, ignoring poisoning.
///
/// A panic in a worker leaves the queue poisoned, and refusing every later
/// transfer because of it would turn one bad run into a dead window. What is
/// behind it is a list of links, which a panic cannot leave half-written.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One transfer as the window started it: a direction, or both directions of
/// an exchange, taken one after the other.
struct Job {
    id: u64,
    links: Vec<Link>,
    /// Files and bytes, counted from the source while it waits.
    measured: Mutex<Option<(usize, u64)>>,
}

/// A transfer in the queue, as the window lists it.
#[derive(Debug, Clone, Serialize)]
struct JobView {
    id: u64,
    /// The saved pair's name; a one-off transfer from the browser has none.
    name: Option<String>,
    source: String,
    destination: String,
    /// Both ways at once, from ticks in both panes.
    exchange: bool,
    removes_originals: bool,
    /// Unknown until counted, which a waiting transfer is soon after joining.
    files: Option<usize>,
    bytes: Option<u64>,
}

impl JobView {
    fn of(job: &Job, journal: &Journal) -> Self {
        let first = &job.links[0];
        let measured = *lock(&job.measured);
        Self {
            id: job.id,
            name: first.saved.then(|| first.name.clone()),
            source: ends::describe(&first.source, journal),
            destination: ends::describe(&first.destination, journal),
            exchange: job.links.len() > 1,
            removes_originals: job
                .links
                .iter()
                .any(|link| link.source_policy != SourcePolicy::Keep),
            files: measured.map(|(files, _)| files),
            bytes: measured.map(|(_, bytes)| bytes),
        }
    }
}

/// What is running and what waits behind it, in order.
#[derive(Debug, Clone, Serialize)]
struct QueueView {
    running: Option<JobView>,
    waiting: Vec<JobView>,
}

fn queue_view(state: &App) -> QueueView {
    // Waiting first: the worker takes a job off the list and only then marks
    // it running, so reading in the other order can miss it altogether. This
    // way it is at worst seen in both places, and dropped from the second.
    let waiting = state.queue.waiting_list();
    let running = lock(&state.running_job).clone();
    let running_id = running.as_ref().map(|job| job.id);
    QueueView {
        running: running.map(|job| JobView::of(&job, &state.journal)),
        waiting: waiting
            .iter()
            .filter(|job| Some(job.id) != running_id)
            .map(|job| JobView::of(job, &state.journal))
            .collect(),
    }
}

/// Tell the window the queue changed. Fired on every change, so it never has
/// to poll.
fn announce_queue(app: &AppHandle) {
    let _ = app.emit("transfer://queue", queue_view(&app.state::<App>()));
}

/// A link as the window shows it.
#[derive(Debug, Serialize)]
struct LinkView {
    name: String,
    source: String,
    destination: String,
    source_policy: String,
    verify: String,
    order: String,
    on_conflict: String,
    cooldown_secs: u64,
}

impl LinkView {
    /// Needs the journal because a remote end is stored as an id, and the name
    /// is what the window has to show.
    fn of(link: &Link, journal: &Journal) -> Self {
        Self {
            name: link.name.clone(),
            source: ends::describe(&link.source, journal),
            destination: ends::describe(&link.destination, journal),
            source_policy: link.source_policy.as_str().to_string(),
            verify: link.verify.as_str().to_string(),
            order: link.order.as_str().to_string(),
            on_conflict: link.on_conflict.as_str().to_string(),
            cooldown_secs: link.cooldown.as_secs(),
        }
    }
}

/// Open the machine journal, honouring the test override.
///
/// `TUNGSTATE_JOURNAL` is the same seam the command line has had since slice
/// 4b, and it is here for the same reason: without it, exercising the window
/// means writing to the real database on the machine doing the exercising.
/// Walking through a drain by hand should not leave connections and links in
/// the journal a person actually keeps their history in.
fn open_journal() -> tungstate_journal::Result<Journal> {
    if let Some(path) = std::env::var_os("TUNGSTATE_JOURNAL") {
        return Journal::open(Path::new(&path));
    }
    #[cfg(mobile)]
    return Journal::open(
        &phone_dirs()
            .ok_or(JournalError::NoStateDir)?
            .data
            .join("journal.db"),
    );
    #[cfg(desktop)]
    Journal::open_default()
}

/// A phone app's own folders, which only Tauri knows, recorded once at startup.
///
/// `directories` finds nothing on Android and a folder iOS will not let an app
/// write to, so on a phone every lookup of the app's folders reads these.
#[cfg(mobile)]
struct PhoneDirs {
    data: PathBuf,
    cache: PathBuf,
}

#[cfg(mobile)]
static PHONE_DIRS: std::sync::OnceLock<PhoneDirs> = std::sync::OnceLock::new();

#[cfg(mobile)]
fn phone_dirs() -> Option<&'static PhoneDirs> {
    PHONE_DIRS.get()
}

/// Where smart search keeps its models and what it has read: the app's data
/// folder, not the cache, because both take a long time to get back.
fn smart_dir() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TUNGSTATE_JOURNAL") {
        return Path::new(&path).parent().map(|dir| dir.join("smart"));
    }
    #[cfg(mobile)]
    return phone_dirs().map(|dirs| dirs.data.join("smart"));
    #[cfg(desktop)]
    directories::ProjectDirs::from("dev", "tungstate", tungstate_journal::APP_DIR)
        .map(|dirs| dirs.data_dir().join("smart"))
}

/// Where small pictures live between scans.
///
/// The operating system's own cache directory, so it is somewhere a person
/// already understands and somewhere the system may clear without asking.
/// `TUNGSTATE_JOURNAL` moves it too, for the same reason it moves the journal:
/// walking through the window by hand should leave nothing behind.
fn cache_dir() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TUNGSTATE_JOURNAL") {
        return Path::new(&path).parent().map(Path::to_path_buf);
    }
    #[cfg(mobile)]
    return phone_dirs().map(|dirs| dirs.cache.clone());
    #[cfg(desktop)]
    directories::ProjectDirs::from("dev", "tungstate", tungstate_journal::APP_DIR)
        .map(|dirs| dirs.cache_dir().to_path_buf())
}

/// One small picture, by the name a scan gave it.
fn serve_picture(thumbs: Option<&Thumbs>, path: &str) -> tauri::http::Response<Vec<u8>> {
    let name = path.trim_start_matches('/');
    // One path component and nothing else. A name with a slash or a dot-dot in
    // it is not a name this wrote, and serving it would let the window read any
    // file it can spell.
    let safe = !name.is_empty() && !name.contains('/') && !name.contains("..");
    let bytes = thumbs
        .filter(|_| safe)
        .and_then(|thumbs| std::fs::read(thumbs.at_name(name)).ok());
    match bytes {
        Some(bytes) => tauri::http::Response::builder()
            .header("Content-Type", "image/jpeg")
            .header("Cache-Control", "no-cache")
            .body(bytes)
            .unwrap_or_else(|_| empty_picture()),
        None => empty_picture(),
    }
}

/// What the picture scheme answers with when there is no picture.
///
/// An empty body with a plain status rather than an error page: the window
/// asked for a thumbnail, and "there isn't one" is a normal answer that the
/// row already knows how to draw around.
fn empty_picture() -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(404)
        .body(Vec::new())
        .unwrap_or_default()
}

/// Where passwords are kept. One store for the life of the window.
///
/// Always wrapped in [`EnvOverride`], so `TUNGSTATE_SECRET_<NAME>` supplies a
/// password without the keychain being touched at all — which is what makes a
/// walkthrough against a throwaway server possible without leaving a
/// credential behind on the machine running it.
fn secrets() -> impl SecretStore {
    EnvOverride(KeyringStore::new())
}

/// One end of a link as a backend, through the factory rather than by
/// assuming the local filesystem.
fn backend_for(
    end: &Endpoint,
    journal: &Journal,
) -> std::result::Result<Box<dyn tungstate_backend::Backend>, String> {
    tungstate_backend_opendal::open(end, journal, &secrets()).map_err(describe)
}

/// One journal entry as the window shows it.
#[derive(Debug, Serialize)]
struct OpView {
    id: i64,
    status: String,
    kind: String,
    source: Option<String>,
    destination: Option<String>,
    size: Option<u64>,
    hash: Option<String>,
    link: Option<String>,
    note: Option<String>,
    started_at: i64,
}

impl OpView {
    /// Needs the journal for the same reason [`LinkView::of`] does: a remote
    /// end is stored as an id, and "inbox/a.mp4" is not an answer to "where
    /// did this file go?".
    fn of(op: &Op, journal: &Journal) -> Self {
        Self {
            id: op.id.0,
            status: match op.status {
                OpStatus::Intended => "interrupted",
                OpStatus::Committed => "ok",
                OpStatus::Failed => "failed",
                OpStatus::Skipped => "skipped",
            }
            .to_string(),
            kind: format!("{:?}", op.kind).to_lowercase(),
            source: op.source.as_ref().map(|l| ends::place(l, journal)),
            destination: op.destination.as_ref().map(|l| ends::place(l, journal)),
            size: op.size,
            hash: op.hash.clone(),
            link: op.link.clone(),
            note: op.note.clone(),
            started_at: op.started_at,
        }
    }
}

/// What the window sends to create a link.
#[derive(Debug, Deserialize)]
struct NewLinkForm {
    name: String,
    source: String,
    destination: String,
    source_policy: String,
    verify: String,
    order: String,
    on_conflict: String,
    cooldown_secs: u64,
}

/// Totals as the window shows them.
#[derive(Debug, Clone, Serialize)]
struct SummaryView {
    transferred: u64,
    already_present: u64,
    skipped: u64,
    quarantined: u64,
    failed: u64,
    bytes: u64,
    recovered: u64,
    pruned: u64,
    cancelled: bool,
    destination_lost: bool,
    /// The far side stopped answering, as opposed to turning out to be other
    /// storage. Always with `destination_lost`.
    unreachable: bool,
    failures: Vec<FailureView>,
}

#[derive(Debug, Clone, Serialize)]
struct FailureView {
    path: String,
    reason: String,
}

impl From<&Summary> for SummaryView {
    fn from(summary: &Summary) -> Self {
        Self {
            transferred: summary.transferred,
            already_present: summary.already_present,
            skipped: summary.skipped,
            quarantined: summary.quarantined,
            failed: summary.failed,
            bytes: summary.bytes,
            recovered: summary.recovered,
            pruned: summary.pruned,
            cancelled: summary.cancelled,
            destination_lost: summary.destination_lost,
            unreachable: summary.unreachable,
            failures: summary
                .failures
                .iter()
                .map(|failure| FailureView {
                    path: failure.path.display().to_string(),
                    reason: failure.reason.clone(),
                })
                .collect(),
        }
    }
}

// --- governed folders -----------------------------------------------------
//
// The window's half of the second half. The engine keeps its vocabulary; these
// hand the screen plain words, because somebody opening this app has a messy
// folder rather than a mental model of a reconciliation controller.

#[tauri::command]
fn governed(state: State<'_, App>) -> Result<Vec<govern::FolderView>, String> {
    let folders = state.journal.folders().map_err(describe)?;
    Ok(folders
        .into_iter()
        .map(|folder| {
            let root = govern::target_of(&folder, &state.journal);
            // A folder on this machine is read now, so a broken policy shows
            // in the list rather than only after clicking into it. One on a
            // connection is asked when opened: a list must not dial a NAS.
            let (has_rules, broken) = if folder.connection.is_some() {
                (None, None)
            } else {
                match govern::open(&root, &state.journal) {
                    Ok(spot) if govern::has_rules(&spot) => {
                        (Some(true), govern::rules_at(&spot).err())
                    }
                    _ => (Some(false), None),
                }
            };
            govern::FolderView {
                broken,
                name: folder.name,
                root,
                has_rules,
            }
        })
        .collect())
}

/// Whether a folder has rules yet, asked when one on a connection is opened.
#[tauri::command(async)]
fn folder_has_rules(root: String, state: State<'_, App>) -> Result<bool, String> {
    let spot = govern::open(&root, &state.journal)?;
    Ok(govern::has_rules(&spot))
}

#[tauri::command(async)]
fn govern_folder(root: String, state: State<'_, App>) -> Result<(), String> {
    let spot = govern::open(&root, &state.journal)?;
    if !spot
        .backend
        .stat(Path::new(""))
        .is_ok_and(|meta| meta.is_dir)
    {
        return Err(format!("{root} is not a folder"));
    }
    state
        .journal
        .add_folder_at(&spot.end, &govern::label_for(&root))
        .map(|_| ())
        .map_err(describe)
}

#[tauri::command]
fn forget_folder(root: String, state: State<'_, App>) -> Result<(), String> {
    let end = tungstate_journal::ends::parse_end(&root, None, &state.journal)
        .map_err(|error| error.to_string())?;
    state.journal.remove_folder_at(&end).map_err(describe)
}

#[tauri::command]
fn layouts() -> Vec<govern::LayoutView> {
    govern::layouts()
}

#[tauri::command(async)]
fn give_rules(root: String, layout: String, state: State<'_, App>) -> Result<(), String> {
    govern::write_layout(&govern::open(&root, &state.journal)?, &layout)
}

/// Read the shape a folder already has, without changing anything.
///
/// `async` here and on the four commands below: a plain command runs on the
/// main thread on macOS, and these walk the whole folder, so the window froze.
#[tauri::command(async)]
fn learn_folder(root: String, state: State<'_, App>) -> Result<govern::LearnedView, String> {
    govern::learn(&govern::open(&root, &state.journal)?)
}

/// What every starting layout would do to this folder, side by side.
#[tauri::command(async)]
fn compare_folder(
    root: String,
    state: State<'_, App>,
) -> Result<Vec<tungstate_core::compare::Outcome>, String> {
    govern::compare(
        &govern::open(&root, &state.journal)?,
        &state.smart.shows(&state),
        smart::looks_on(&state),
    )
}

#[tauri::command(async)]
fn rules_text(root: String, state: State<'_, App>) -> Result<String, String> {
    govern::rules_text(&govern::open(&root, &state.journal)?)
}

#[tauri::command(async)]
fn folder_preview(root: String, state: State<'_, App>) -> Result<govern::PreviewView, String> {
    govern::preview(
        &govern::open(&root, &state.journal)?,
        &state.journal,
        &state.smart.shows(&state),
    )
}

#[tauri::command(async)]
fn tidy_folder(root: String, state: State<'_, App>) -> Result<govern::TidyDone, String> {
    state.paid.require(&state.journal)?;
    let spot = govern::open(&root, &state.journal)?;

    // Close the books on anything a dead process left in flight, before
    // planning against a journal that still describes a world that stopped
    // being true.
    tungstate_execute::resolve_interrupted_on(
        spot.backend.as_ref(),
        &state.journal,
        spot.end.connection,
        &spot.end.path.to_string_lossy(),
    )
    .map_err(|e| e.to_string())?;

    let (_, snapshot, plan) = govern::plan_for(&spot, &state.smart.shows(&state))?;
    if plan.ops.is_empty() {
        return Ok(govern::TidyDone {
            moved: 0,
            skipped: 0,
            failed: 0,
            already_tidy: true,
        });
    }
    // The one refusal the window keeps, because it is a bug in the rules
    // rather than a judgement about scale: the blast radius is shown in the
    // preview the user just read, and a window that drew two trees has already
    // had the conversation `--yes` exists to force.
    if !plan.settles {
        return Err(format!(
            "these rules never settle: tidying would leave {} file(s) still wanting to move.              A rename that reads {{name}} and adds to it renders differently once the file is              renamed. Fix the rule first.",
            plan.unsettled.len()
        ));
    }

    let applied = tungstate_execute::apply_at(
        tungstate_journal::Purpose::Tidy,
        &plan,
        &snapshot,
        spot.backend.as_ref(),
        &state.journal,
        &spot.end,
    )
    .map_err(|e| e.to_string())?;

    Ok(govern::TidyDone {
        moved: govern::files_moved(&plan, applied.skipped.len(), applied.failed.len()),
        skipped: applied.skipped.len(),
        failed: applied.failed.len(),
        already_tidy: false,
    })
}

/// Look for duplicates under `target`, which may be a folder or
/// `connection:folder`.
///
/// Reports progress as it goes: a drive scan takes minutes, and a window that
/// says nothing for minutes looks hung. Async, like every command that walks
/// a folder.
#[tauri::command(async)]
fn find_duplicates(
    target: String,
    similar: bool,
    // Over a connection: also download what has no preview, which the window
    // only asks for once the person has seen how much that is.
    fetch: Option<bool>,
    app: AppHandle,
    state: State<'_, App>,
) -> Result<dupes::FoundView, String> {
    let reporter = app.clone();
    let mut watcher = move |progress: &dupes::ScanProgress| {
        // Dropped rather than raised: a window that cannot hear progress is
        // not a reason to abandon a scan that is working.
        let _ = reporter.emit("dupes://progress", progress);
    };
    dupes::scan(
        &target,
        similar,
        fetch.unwrap_or(false),
        &state.journal,
        &state.scan,
        state.thumbs.as_ref(),
        &mut watcher,
    )
}

/// Put back what a clearing set aside.
///
/// Not the folder half's `put_back`: that one needs a `.tungstate/policy.toml`
/// and this window scans folders that have none.
#[tauri::command(async)]
fn undo_duplicates(target: String, plan: i64, state: State<'_, App>) -> Result<usize, String> {
    dupes::put_back(&target, plan, &state.journal)
}

/// Whether folders are being kept in order, and what has happened.
#[tauri::command]
fn watch_state(state: State<'_, App>) -> Result<watching::WatchView, String> {
    let on = watching::wanted(&state.journal)?;
    Ok(state.watcher.view(on))
}

/// Turn watching on or off, and remember which.
///
/// Turning it on starts a loop at once rather than waiting for the next
/// launch: a switch that does nothing until you restart is a switch people
/// stop believing.
#[tauri::command]
fn set_watching(on: bool, app: AppHandle, state: State<'_, App>) -> Result<(), String> {
    watching::remember(&state.journal, on)?;
    if on {
        begin_watching(&app, &state.watcher);
    } else {
        state.watcher.halt();
    }
    Ok(())
}

/// Start the watcher when the window opens, unless it has been turned off.
///
/// Here rather than lazily from a screen: the folder is meant to be kept in
/// order whether or not anybody is looking at the page that says so.
fn begin_watching_if_wanted(app: &AppHandle, watcher: &Arc<watching::Watching>) {
    let wanted = open_journal()
        .ok()
        .and_then(|journal| watching::wanted(&journal).ok());
    if wanted == Some(true) {
        begin_watching(app, watcher);
    }
}

/// Start the watcher, with the window as its audience.
fn begin_watching(app: &AppHandle, watcher: &Arc<watching::Watching>) {
    let Ok(journal) = open_journal() else {
        return;
    };
    let reporter = app.clone();
    watching::start(watcher, journal, move |notice| {
        // Dropped rather than raised: a window that cannot hear the watcher is
        // not a reason to stop keeping folders in order.
        let _ = reporter.emit("watch://noticed", notice);
    });
}

/// One past tidy or duplicate clean-up, as a history row draws it.
#[derive(Debug, Clone, Serialize)]
struct PastView {
    /// What `put_back` and `undo_duplicates` take.
    plan: i64,
    /// The folder's root.
    root: String,
    /// The folder's name on screen: its governed name, or else its last part.
    name: String,
    /// Milliseconds since the epoch.
    applied_at: i64,
    /// Files moved or set aside. Not directories, not failures.
    files: u64,
    bytes: u64,
    /// Already put back.
    undone: bool,
    /// Can still be put back. False once undone, or for anything trashed.
    undoable: bool,
}

/// How many past runs a section lists. A screen, not an archive: History has
/// the rest.
const PAST_SHOWN: usize = 50;

/// The body of [`past_tidies`] and [`past_cleanups`], without `State`.
fn past_for(journal: &Journal, purpose: Purpose) -> Result<Vec<PastView>, String> {
    let names: std::collections::HashMap<String, String> = journal
        .folders()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|folder| (govern::target_of(&folder, journal), folder.name))
        .collect();
    let past = journal
        .past_plans(purpose, PAST_SHOWN)
        .map_err(|error| error.to_string())?;
    Ok(past
        .into_iter()
        .map(|one| {
            // The target Put it back opens: `nas:media` for a folder on a
            // connection, so the row reaches the same place it was tidied.
            let root = match one.plan.connection {
                None => one.plan.folder.clone(),
                Some(id) => journal.connection_by_id(id).map_or_else(
                    |_| one.plan.folder.clone(),
                    |c| format!("{}:{}", c.name, one.plan.folder),
                ),
            };
            PastView {
                plan: one.plan.id.0,
                name: names
                    .get(&root)
                    .cloned()
                    .unwrap_or_else(|| govern::label_for(&root)),
                undoable: one.plan.is_undoable(),
                undone: one.plan.is_undone(),
                root,
                applied_at: one.plan.applied_at,
                files: one.files,
                bytes: one.bytes,
            }
        })
        .collect())
}

/// Tidies, newest first, for Organize's own history.
#[tauri::command]
fn past_tidies(state: State<'_, App>) -> Result<Vec<PastView>, String> {
    past_for(&state.journal, Purpose::Tidy)
}

/// Duplicate clean-ups, newest first, for Duplicates' own history.
#[tauri::command]
fn past_cleanups(state: State<'_, App>) -> Result<Vec<PastView>, String> {
    past_for(&state.journal, Purpose::Duplicates)
}

// --- syncs ------------------------------------------------------------------

/// Every sync.
#[tauri::command]
fn list_syncs(state: State<'_, App>) -> Result<Vec<sync::SyncView>, String> {
    sync::list(&state.journal)
}

/// Make a sync. Refused as data the window words.
#[tauri::command(async)]
fn make_sync(
    form: sync::NewSyncForm,
    state: State<'_, App>,
    app: AppHandle,
) -> Result<sync::SyncView, sync::RefusedView> {
    let made = sync::make(&state.journal, &form)?;
    following::restart(&app);
    Ok(made)
}

/// Change how a sync behaves from its next run on.
#[tauri::command]
fn change_sync(
    name: String,
    settings: sync::SettingsForm,
    state: State<'_, App>,
    app: AppHandle,
) -> Result<sync::SyncView, sync::RefusedView> {
    let changed = sync::change(&state.journal, &name, &settings)?;
    following::restart(&app);
    Ok(changed)
}

/// Add a member: a folder here, or `connection:path`.
#[tauri::command(async)]
fn add_sync_member(
    name: String,
    end: String,
    called: Option<String>,
    state: State<'_, App>,
    app: AppHandle,
) -> Result<sync::SyncView, sync::RefusedView> {
    let added = sync::add_member(&state.journal, &name, &end, called.as_deref())?;
    following::restart(&app);
    Ok(added)
}

/// Take a member out. Its files stay where they are.
#[tauri::command]
fn remove_sync_member(
    name: String,
    member: String,
    state: State<'_, App>,
    app: AppHandle,
) -> Result<sync::SyncView, String> {
    let left = sync::remove_member(&state.journal, &name, &member)?;
    following::restart(&app);
    Ok(left)
}

/// Remove a sync. Every member's files stay where they are.
#[tauri::command]
fn remove_sync(name: String, state: State<'_, App>, app: AppHandle) -> Result<(), String> {
    state
        .journal
        .sync_by_name(&name)
        .and_then(|sync| state.journal.remove_sync(sync.id))
        .map_err(describe)?;
    following::restart(&app);
    Ok(())
}

/// Which syncs are kept in step, what each member is doing, and which have
/// stopped to ask.
#[tauri::command]
fn following_state(state: State<'_, App>) -> following::FollowingView {
    state.following.view()
}

/// A held sync has been looked at: keep it in step again.
#[tauri::command]
fn resume_following(name: String, state: State<'_, App>, app: AppHandle) {
    state.following.resume(&name);
    let _ = app.emit("sync://following", state.following.view());
}

/// What would be cut short by restarting into an update, as data: the window
/// words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Blocker {
    Transfer,
    Sync,
}

/// Whether anything that writes files is running. Generic so a test can hand
/// it two bare queues rather than a whole app.
fn blocker<A, B>(transfers: &RunQueue<A>, syncs: &RunQueue<B>) -> Option<Blocker> {
    if transfers.is_running() {
        Some(Blocker::Transfer)
    } else if syncs.is_running() {
        Some(Blocker::Sync)
    } else {
        None
    }
}

/// Clear the way to restart into an update: `null` when nothing is writing,
/// and then syncs kept in step are stopped too, so no run starts behind the
/// restart. Checked and stopped under the gate every run takes, so nothing
/// slips in between the two.
#[tauri::command]
fn ready_to_restart(state: State<'_, App>) -> Option<Blocker> {
    let _gate = lock(&state.gate);
    let busy = blocker(&state.queue, &state.syncing.queue);
    if busy.is_none() {
        state.following.halt();
    }
    busy
}

/// The update did not happen after all: keep syncs in step again.
#[tauri::command]
fn not_restarting(app: AppHandle) {
    following::restart(&app);
}

/// What a run would do, changing nothing. Reads every member, so async.
#[tauri::command(async)]
fn preview_sync(
    name: String,
    ask: Option<sync::Ask>,
    state: State<'_, App>,
) -> Result<sync::SyncPreviewView, String> {
    sync::preview(&state.journal, &name, ask.unwrap_or_default())
}

/// Run what was previewed. Refused, as a `sync://error`, if the run would now
/// do something other than the preview said.
#[tauri::command]
fn run_sync(
    name: String,
    ask: Option<sync::Ask>,
    expected: String,
    confirmed: bool,
    app: AppHandle,
) -> Result<sync::QueuedView, String> {
    let state = app.state::<App>();
    state.paid.require(&state.journal)?;
    sync::submit(
        &app,
        sync::Job {
            name,
            ask: ask.unwrap_or_default(),
            expected,
            confirmed,
        },
    )
}

/// Stop the sync in flight after the file in hand, or at once.
#[tauri::command]
fn stop_sync(now: bool, state: State<'_, App>) {
    if now {
        state.syncing.stop.now();
    } else {
        state.syncing.stop.after_this_file();
    }
}

/// Sync runs, newest first, for the section's own history.
#[tauri::command]
fn past_syncs(state: State<'_, App>) -> Result<Vec<sync::PastSyncView>, String> {
    sync::past(&state.journal)
}

/// Put a run back on every member.
#[tauri::command(async)]
fn put_back_sync(
    name: String,
    plan: i64,
    state: State<'_, App>,
) -> Result<sync::UndoneView, String> {
    sync::put_back(&state.journal, &name, plan)
}

/// The places scanned before, newest first.
#[tauri::command]
fn recent_scans(state: State<'_, App>) -> Result<Vec<String>, String> {
    dupes::recent(&state.journal)
}

/// Stop the scan that is running, if one is.
#[tauri::command]
fn stop_finding_duplicates(state: State<'_, App>) {
    state.scan.stop();
}

/// Deal with the copies the person ticked.
///
/// `paths` are copies, not groups: every checkbox on screen is its own copy.
/// Anything matched on samples is confirmed byte for byte first, and the
/// engine refuses ticks that would leave a group with nothing.
#[tauri::command(async)]
fn clear_duplicates(
    target: String,
    paths: Vec<String>,
    similar: bool,
    extras: String,
    state: State<'_, App>,
) -> Result<dupes::ClearedView, String> {
    state.paid.require(&state.journal)?;
    let extras = match extras.as_str() {
        "set-aside" => tungstate_core::dupes::Extras::SetAside,
        "trash" => tungstate_core::dupes::Extras::Trash,
        other => return Err(format!("`{other}` is not a choice: set-aside or trash")),
    };
    dupes::clear(
        &target,
        &paths,
        similar,
        extras,
        &state.journal,
        &state.scan,
    )
}

/// What the person said should happen to extra copies, if they have said.
#[tauri::command]
fn duplicate_action(state: State<'_, App>) -> Result<Option<String>, String> {
    state
        .journal
        .setting(dupes::ACTION_SETTING)
        .map_err(describe)
}

/// Remember what should happen to extra copies.
#[tauri::command]
fn set_duplicate_action(action: String, state: State<'_, App>) -> Result<(), String> {
    if !matches!(action.as_str(), "set-aside" | "trash") {
        return Err(format!("`{action}` is not a choice: set-aside or trash"));
    }
    state
        .journal
        .remember_setting(dupes::ACTION_SETTING, &action)
        .map_err(describe)
}

#[tauri::command(async)]
fn put_back(root: String, plan: i64, state: State<'_, App>) -> Result<govern::PutBackDone, String> {
    let spot = govern::open(&root, &state.journal)?;
    let policy = govern::rules_at(&spot)?;
    let fresh =
        tungstate_attrs::survey(spot.backend.as_ref(), &policy).map_err(|e| e.to_string())?;
    let undone = tungstate_execute::undo_at(
        tungstate_journal::plans::PlanId(plan),
        &fresh,
        spot.backend.as_ref(),
        &state.journal,
        &spot.end,
    )
    .map_err(|e| e.to_string())?;
    // Same trap as `tidy_folder`: `undone.done` counts operations, and undoing
    // a plan also recreates the directories it emptied and removes the ones it
    // made. Only the renames moved a file, so only they are worth counting.
    let files = state
        .journal
        .ops_for_plan(tungstate_journal::plans::PlanId(plan))
        .map_or(undone.done, |ops| {
            ops.iter()
                .filter(|o| o.kind == tungstate_journal::OpKind::Rename)
                .count()
        });
    Ok(govern::PutBackDone { files })
}

#[cfg(desktop)]
#[tauri::command]
async fn pick_folder(app: AppHandle) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt as _;
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog().file().pick_folder(move |chosen| {
        let _ = tx.send(chosen);
    });
    let chosen = rx
        .recv()
        .map_err(|_| "the folder chooser closed".to_string())?;
    Ok(chosen.and_then(|p| p.into_path().ok()))
}

// The dialog plugin has no folder chooser on phones. Picking a folder there
// needs the platform's own grant (security-scoped on iOS, SAF on Android).
#[cfg(mobile)]
#[tauri::command]
async fn pick_folder() -> Result<Option<PathBuf>, String> {
    Err("choosing a folder is not on phones yet".into())
}

#[tauri::command]
fn list_links(state: State<'_, App>) -> Result<Vec<LinkView>, String> {
    state
        .journal
        .links()
        .map(|links| {
            links
                .iter()
                .map(|link| LinkView::of(link, &state.journal))
                .collect()
        })
        .map_err(describe)
}

#[tauri::command]
fn create_link(form: NewLinkForm, state: State<'_, App>) -> Result<(), String> {
    let source_policy = SourcePolicy::parse(&form.source_policy)
        .ok_or("choose whether originals are deleted, trashed, or kept")?;
    let verify =
        VerifyLevel::parse(&form.verify).ok_or("verification must be size, hash, or readback")?;
    let order = Order::parse(&form.order).ok_or("that ordering is not one I know")?;
    let on_conflict =
        ConflictAction::parse(&form.on_conflict).ok_or("that conflict action is not one I know")?;

    let route = resolve_route(&form.source, &form.destination, &state.journal)?;
    refuse_impossible(&route, source_policy, on_conflict)?;

    // Through the backend rather than `Path::is_dir`: for a remote the
    // question is whether the far side has a directory there, and this
    // machine's filesystem has no opinion on that. Catching it here rather
    // than at the first file means the mistake is visible while the form is
    // still on screen.
    let source_backend = backend_for(&route.source, &state.journal)?;
    if !source_backend.stat(Path::new("")).map_err(describe)?.is_dir {
        return Err(format!("{} is not a folder", form.source));
    }

    if route.source.connection == route.destination.connection {
        if route.source.path == route.destination.path {
            return Err("source and destination are the same folder".to_string());
        }
        if route.destination.path.starts_with(&route.source.path) {
            return Err(
                "the destination is inside the source, which would drain into itself".to_string(),
            );
        }
    }

    state
        .journal
        .create_link(&NewLink {
            name: form.name,
            source: route.source,
            destination: route.destination,
            source_policy,
            verify,
            order,
            on_conflict,
            cooldown: Duration::from_secs(form.cooldown_secs),
            saved: true,
        })
        .map(|_| ())
        .map_err(describe)
}

/// A connection as the window shows it.
///
/// `Connection` is not `Serialize` — the journal crate has no serde dependency
/// and does not want one — so this is the same `*View` pattern `LinkView` and
/// `OpView` use.
///
/// `encrypted` and `networked` are derived here rather than in TypeScript. The
/// answer comes from `Scheme::is_encrypted`, which is the one place in the
/// program that knows, and a second implementation in the front end would be a
/// second thing to get wrong about a warning that matters.
#[derive(Debug, Serialize)]
struct ConnectionView {
    name: String,
    scheme: String,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    root: String,
    options: BTreeMap<String, String>,
    encrypted: bool,
    networked: bool,
    /// Why this connection will refuse every write, when it will.
    ///
    /// Derived in Rust rather than tested for in the template, so the CLI and
    /// the window cannot come to different conclusions about the same row.
    rootless: Option<&'static str>,
    /// What crosses the network unencrypted, as advice, when anything does.
    clear: Option<&'static str>,
    /// Where it points, as a person would say it.
    place: String,
    /// The last check from either surface, if there has been one.
    last_check: Option<CheckView>,
}

#[derive(Debug, Clone, Serialize)]
struct CheckView {
    at: i64,
    ok: bool,
    note: String,
}

impl From<Connection> for ConnectionView {
    fn from(connection: Connection) -> Self {
        let clear = ConnectionSettings::from(&connection).in_the_clear();
        Self {
            place: place_of(&connection),
            name: connection.name,
            scheme: connection.scheme.as_str().to_string(),
            host: connection.host,
            port: connection.port,
            username: connection.username,
            rootless: connection.scheme.rootless_warning(&connection.root),
            root: connection.root,
            options: connection.options,
            encrypted: clear.is_none(),
            clear,
            networked: connection.scheme.is_networked(),
            last_check: connection.last_check.map(|check| CheckView {
                at: check.at,
                ok: check.ok,
                note: check.note,
            }),
        }
    }
}

/// Where a connection points, in the words its kind uses: a bucket for S3, a
/// share on a server for SMB, a folder on a server for FTP, a web address
/// for `WebDAV`.
fn place_of(connection: &Connection) -> String {
    let inside = |root: &str| {
        let root = root.trim().trim_matches(['/', '\\']);
        if root.is_empty() {
            String::new()
        } else {
            format!(" › {root}")
        }
    };
    let host = connection.host.as_deref().unwrap_or("");
    match connection.scheme {
        Scheme::Fs => connection.root.clone(),
        Scheme::S3 => {
            let bucket = connection
                .options
                .get(tungstate_journal::option::BUCKET)
                .map_or("", String::as_str);
            let at = connection
                .options
                .get(tungstate_journal::option::ENDPOINT)
                .map_or_else(Default::default, |endpoint| {
                    let bare = endpoint.split("://").nth(1).unwrap_or(endpoint);
                    format!(" at {}", bare.trim_end_matches('/'))
                });
            format!("bucket {bucket}{at}{}", inside(&connection.root))
        }
        Scheme::Smb | Scheme::Ftp | Scheme::Ftps | Scheme::Sftp => {
            format!("{host}{}", inside(&connection.root))
        }
        // The URL without its scheme, as a person would say it.
        Scheme::WebDav => {
            let endpoint = connection
                .options
                .get(tungstate_journal::option::ENDPOINT)
                .map_or("", String::as_str);
            let bare = endpoint.split("://").nth(1).unwrap_or(endpoint);
            format!("{}{}", bare.trim_end_matches('/'), inside(&connection.root))
        }
    }
}

/// What the window sends to add or edit a connection.
///
/// `name` is present on an edit and ignored there: the command takes the name
/// it is editing separately, because a rename would have to move the keychain
/// entry too and [`ConnectionSettings`] deliberately cannot express one.
#[derive(Debug, Deserialize)]
struct ConnectionForm {
    name: String,
    scheme: String,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    root: String,
    options: BTreeMap<String, String>,
}

impl ConnectionForm {
    /// The settings, refused with every reason at once if they would not work.
    fn checked(&self) -> std::result::Result<ConnectionSettings, String> {
        let settings = self.settings()?;
        let problems = settings.problems();
        if problems.is_empty() {
            Ok(settings)
        } else {
            Err(problems
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(". "))
        }
    }

    fn settings(&self) -> std::result::Result<ConnectionSettings, String> {
        Ok(ConnectionSettings {
            scheme: Scheme::parse(&self.scheme)
                .ok_or_else(|| format!("`{}` is not a kind of connection", self.scheme))?,
            // A blank field in a form is an empty string, not a missing value,
            // and an empty hostname is a hostname nothing can connect to.
            host: blank_to_none(self.host.as_deref()),
            port: self.port,
            username: blank_to_none(self.username.as_deref()),
            root: self.root.clone(),
            options: self.options.clone(),
        })
    }
}

fn blank_to_none(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

/// What a reachability check found, for the row to report.
#[derive(Debug, Serialize)]
struct ProbeView {
    entries: usize,
    /// Which directory those entries were in. "reachable, 18 entries" is
    /// useless when the 18 are the server's own `/bin` because the root was
    /// left at its default, so the count never travels without it.
    root: String,
    /// The first few names, for the same reason the count travels with the
    /// root: whether those entries are your folders or the server's own is the
    /// question, and a number cannot answer it.
    names: Vec<String>,
    /// Whether the root will accept a file. `None` for a connection on this
    /// machine, where there is no far side to refuse one.
    accepts_files: Option<bool>,
    /// An SFTP server waiting to be trusted, instead of anything found. The
    /// window shows its fingerprint and asks; nothing was listed.
    server: Option<ServerView>,
}

/// A server's identity, for the person to agree to.
#[derive(Debug, Serialize)]
struct ServerView {
    /// As in `SHA256:…`, to compare with what the server itself shows.
    fingerprint: String,
    /// What is kept with the connection once trusted.
    key: String,
    /// It is not the key trusted before.
    changed: bool,
}

#[tauri::command]
fn list_connections(state: State<'_, App>) -> Result<Vec<ConnectionView>, String> {
    state
        .journal
        .connections()
        .map(|connections| connections.into_iter().map(Into::into).collect())
        .map_err(describe)
}

/// Add a connection, and store its password if the protocol has one.
///
/// The secret crosses the Tauri IPC as a plain `String`. That boundary is
/// in-process on localhost with the CSP locked to `'self'`, and a form has no
/// alternative to offer. It is never put in a `tracing` field, and the Vue side
/// clears its ref after submitting.
#[tauri::command]
fn add_connection(
    form: ConnectionForm,
    secret: Option<String>,
    state: State<'_, App>,
) -> Result<(), String> {
    let settings = form.checked()?;
    state
        .journal
        .create_connection(&NewConnection {
            name: form.name.clone(),
            scheme: settings.scheme,
            host: settings.host,
            port: settings.port,
            username: settings.username,
            root: settings.root,
            options: settings.options,
        })
        .map_err(describe)?;

    // The row is already written, so a keychain failure says plainly what did
    // and did not happen rather than leaving the user to guess.
    if settings.scheme.authenticates()
        && let Some(secret) = secret.filter(|s| !s.is_empty())
        && let Err(error) = secrets().set(&connection_key(&form.name), &secret)
    {
        return Err(format!(
            "`{}` was saved, but its password was not: {}",
            form.name,
            describe(error)
        ));
    }
    Ok(())
}

#[tauri::command]
fn update_connection(
    name: String,
    form: ConnectionForm,
    state: State<'_, App>,
) -> Result<(), String> {
    state
        .journal
        .update_connection(&name, &form.checked()?)
        .map_err(describe)?;
    // The open backend still points where the old settings did.
    state.previews.forget(&name);
    Ok(())
}

/// What would stop these settings working, one sentence each. Empty when
/// they are worth testing. The same answers `connection add` gives.
#[tauri::command]
fn settings_problems(form: ConnectionForm) -> Vec<String> {
    match form.settings() {
        Ok(settings) => settings
            .problems()
            .iter()
            .map(ToString::to_string)
            .collect(),
        Err(why) => vec![why],
    }
}

/// Replace the stored password.
///
/// Offered unconditionally rather than only when one is missing: reading a
/// keychain item from an unsigned binary prompts on macOS, so asking "does
/// this have a password?" would put a system dialog on screen just to decide
/// how to draw a button.
#[tauri::command]
fn set_connection_password(
    name: String,
    secret: String,
    state: State<'_, App>,
) -> Result<(), String> {
    // Looked up first so a typo names itself rather than writing a keychain
    // entry nothing will ever read.
    state.journal.connection_by_name(&name).map_err(describe)?;
    state.previews.forget(&name);
    let key = connection_key(&name);
    // A blank answer removes the password rather than storing an empty one,
    // which would be a credential that exists and always fails.
    let store = secrets();
    if secret.is_empty() {
        store.delete(&key).map_err(describe)
    } else {
        store.set(&key, &secret).map_err(describe)
    }
}

/// Check a connection is reachable, without transferring anything.
///
/// A listing of the root, never a write: proving we can reach a NAS must not
/// leave a file in it.
// `async`, as are `test_settings` and `browse`: each is a network round trip,
// and a plain command runs on the window's own thread, which froze the
// phone app for the whole of an SMB sign-in.
#[tauri::command(async)]
fn test_connection(name: String, state: State<'_, App>) -> Result<ProbeView, String> {
    let connection = state.journal.connection_by_name(&name).map_err(describe)?;
    let found = probe_view(&connection, &secrets());
    // Written down whichever way it went, so the list can say when it was
    // last checked, and `connection list` agrees.
    let (ok, note) = match &found {
        Ok(ProbeView {
            server: Some(server),
            ..
        }) => (
            false,
            if server.changed {
                "the server's key has changed since it was trusted".to_string()
            } else {
                "the server has not been trusted yet".to_string()
            },
        ),
        Ok(view) if view.accepts_files == Some(false) => {
            (false, format!("{} lists but refuses files", view.root))
        }
        Ok(view) => (
            true,
            format!(
                "{} in {}",
                plural(view.entries, "thing", "things"),
                view.root
            ),
        ),
        Err(why) => (false, why.clone()),
    };
    if let Err(error) = state.journal.record_check(&name, ok, &note) {
        tracing::warn!(error = %describe(error), "a connection check was not recorded");
    }
    found
}

/// Check settings that have not been saved, as the form stands.
///
/// With the password typed into the form, or, when editing and none was
/// typed, the one already in the keychain. Nothing is written anywhere.
#[tauri::command(async)]
fn test_settings(form: ConnectionForm, secret: Option<String>) -> Result<ProbeView, String> {
    let connection = unsaved(&form)?;
    with_secret(&connection, secret, |store| probe_view(&connection, store))
}

/// The folders inside `path` on a server whose settings are not saved yet,
/// sorted by name, for a folder to be chosen before saving.
///
/// What the phone's FTP form lists after sign-in: an FTP connection with no
/// folder starts at the server's own `/`, which rarely takes files, so one
/// is picked and saved with the connection instead. Only lists; nothing is
/// written.
#[tauri::command(async)]
fn settings_folders(
    form: ConnectionForm,
    secret: Option<String>,
    path: String,
) -> Result<Vec<String>, String> {
    let connection = unsaved(&ConnectionForm { root: path, ..form })?;
    let listed = with_secret(&connection, secret, |store| {
        tungstate_backend_opendal::probe(&connection, store).map_err(describe)
    })?;
    Ok(folder_names(&listed))
}

/// A connection built from a form, checked but not saved.
fn unsaved(form: &ConnectionForm) -> Result<Connection, String> {
    let settings = form.checked()?;
    Ok(Connection {
        id: tungstate_journal::ConnectionId(0),
        name: form.name.trim().to_string(),
        scheme: settings.scheme,
        host: settings.host,
        port: settings.port,
        username: settings.username,
        root: settings.root,
        options: settings.options,
        created_at: 0,
        last_check: None,
    })
}

/// Runs `go` with the password typed into a form, held in memory only, or,
/// when none was typed, with the keychain (a saved connection's own).
fn with_secret<T>(
    connection: &Connection,
    secret: Option<String>,
    go: impl FnOnce(&dyn SecretStore) -> Result<T, String>,
) -> Result<T, String> {
    match secret.filter(|typed| !typed.is_empty()) {
        Some(typed) => {
            let held = tungstate_secret::MemoryStore::new();
            held.set(&connection_key(&connection.name), &typed)
                .map_err(describe)?;
            go(&held)
        }
        None => go(&secrets()),
    }
}

/// The names of the folders in a listing, sorted as a person reads them.
fn folder_names(listed: &[tungstate_backend::Entry]) -> Vec<String> {
    let mut names: Vec<String> = listed
        .iter()
        .filter(|entry| entry.meta.is_dir)
        .filter_map(|entry| entry.path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    // `sort_by_cached_key` lowercases each name once, not once per comparison.
    names.sort_by_cached_key(|name| name.to_lowercase());
    names
}

/// List a connection's root, and ask whether it takes a file.
fn probe_view(connection: &Connection, store: &dyn SecretStore) -> Result<ProbeView, String> {
    let root = if connection.root.is_empty() {
        "/".to_string()
    } else {
        connection.root.clone()
    };
    let found = match tungstate_backend_opendal::probe(connection, store) {
        Ok(found) => found,
        // Not a failure to report but a question to ask, so it travels as
        // data the window can put a Trust button on.
        Err(tungstate_backend_opendal::OpenError::Backend(
            tungstate_backend::BackendError::HostUnknown {
                fingerprint, key, ..
            },
        )) => return Ok(waiting(root, fingerprint, key, false)),
        Err(tungstate_backend_opendal::OpenError::Backend(
            tungstate_backend::BackendError::HostKeyChanged {
                fingerprint, key, ..
            },
        )) => return Ok(waiting(root, fingerprint, key, true)),
        Err(error) => return Err(describe(error)),
    };
    let names = found
        .iter()
        .take(12)
        .map(|entry| {
            let name = entry
                .path
                .file_name()
                .unwrap_or(entry.path.as_os_str())
                .to_string_lossy();
            if entry.meta.is_dir {
                format!("{name}/")
            } else {
                name.into_owned()
            }
        })
        .collect();
    // Listing and writing are different permissions, and only one of them is
    // what a drain needs. Asked once here rather than by every file in a run.
    let accepts_files = if connection.scheme.is_networked() {
        Some(tungstate_backend_opendal::probe_writable(connection, store).map_err(describe)?)
    } else {
        None
    };
    Ok(ProbeView {
        entries: found.len(),
        root,
        names,
        accepts_files,
        server: None,
    })
}

/// A check that stopped at a server nobody has trusted yet.
fn waiting(root: String, fingerprint: String, key: String, changed: bool) -> ProbeView {
    ProbeView {
        entries: 0,
        root,
        names: Vec::new(),
        accepts_files: None,
        server: Some(ServerView {
            fingerprint,
            key,
            changed,
        }),
    }
}

/// Keep a server's key with a saved connection, once the person has agreed
/// it is theirs. The next check then goes in.
#[tauri::command]
fn trust_server(name: String, key: String, state: State<'_, App>) -> Result<(), String> {
    let connection = state.journal.connection_by_name(&name).map_err(describe)?;
    let mut settings = tungstate_journal::ConnectionSettings::from(&connection);
    settings
        .options
        .insert(tungstate_journal::option::HOST_KEY.to_string(), key);
    state
        .journal
        .update_connection(&name, &settings)
        .map_err(describe)
}

/// What still uses a connection, so Delete can say before it is pressed.
#[derive(Debug, Serialize)]
struct UsesView {
    pairs: Vec<String>,
    syncs: Vec<String>,
    unfinished: Vec<String>,
    /// Organized folders on it, by their path there.
    folders: Vec<String>,
    /// Past operations that name it; they do not stop it going.
    history: usize,
}

#[tauri::command]
fn connection_uses(name: String, state: State<'_, App>) -> Result<UsesView, String> {
    let connection = state.journal.connection_by_name(&name).map_err(describe)?;
    let uses = state
        .journal
        .connection_uses(connection.id)
        .map_err(describe)?;
    Ok(UsesView {
        pairs: uses.pairs,
        syncs: uses.syncs,
        unfinished: uses.unfinished,
        folders: uses.folders,
        history: uses.history,
    })
}

/// Forget a connection, and the password that went with it. `"deleted"`, or
/// `"retired"` when History still names it and so it was put away instead.
#[tauri::command]
fn remove_connection(name: String, state: State<'_, App>) -> Result<&'static str, String> {
    state.previews.forget(&name);
    let removal = match state.journal.remove_connection(&name) {
        Ok(removal) => removal,
        // The window asks `connection_uses` first and names them; this is the
        // answer for a use that appeared in between.
        Err(JournalError::ConnectionInUse(_)) => {
            return Err(format!(
                "`{name}` is still used by a saved pair, a sync or an unfinished transfer."
            ));
        }
        Err(other) => return Err(describe(other)),
    };
    // A password left behind would be read by the next connection to take this
    // name, which is not a credential anyone meant to reuse.
    secrets().delete(&connection_key(&name)).map_err(describe)?;
    Ok(match removal {
        tungstate_journal::Removal::Deleted => "deleted",
        tungstate_journal::Removal::Retired => "retired",
    })
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// One row in a browser pane.
#[derive(Debug, Serialize)]
struct EntryView {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    modified: Option<i64>,
}

/// A directory listing, with everything a pane needs to draw itself.
#[derive(Debug, Serialize)]
struct Listing {
    path: String,
    parent: Option<String>,
    entries: Vec<EntryView>,
}

/// A shortcut offered in the location bar.
#[derive(Debug, Serialize)]
struct Place {
    label: String,
    path: String,
    /// A cloud drive's folder, which the picker lists under its own heading
    /// and whose online-only files are never read just to look.
    cloud: bool,
}

/// Where the two panes were last pointed.
///
/// Reopening the app in the folders you left is table stakes for a file
/// browser, and it means a long drain can be resumed without re-navigating.
#[derive(Debug, Default, Serialize, Deserialize)]
struct PaneState {
    left: Option<String>,
    right: Option<String>,
}

fn pane_state_path() -> Option<PathBuf> {
    #[cfg(mobile)]
    return phone_dirs().map(|dirs| dirs.data.join("panes.json"));
    #[cfg(desktop)]
    directories::ProjectDirs::from("", "", tungstate_journal::APP_DIR)
        .map(|d| d.data_dir().join("panes.json"))
}

#[tauri::command]
fn last_panes(state: State<'_, App>) -> PaneState {
    let saved: PaneState = pane_state_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    PaneState {
        left: saved.left.and_then(|at| still_open(&at, &state.journal)),
        right: saved.right.and_then(|at| still_open(&at, &state.journal)),
    }
}

/// Where a remembered pane can still open, if anywhere.
///
/// The file outlives what it names: a folder gets deleted, or the journal is
/// swapped for one without that connection, and the window used to open on a
/// raw error. A local folder falls back to its nearest parent that exists. A
/// connection is kept only if the journal knows it; whether its folder is
/// still there is not asked, because that is a network call at launch.
fn still_open(at: &str, journal: &Journal) -> Option<String> {
    let end = ends::parse_end(at, None, journal).ok()?;
    if end.connection.is_some() {
        return Some(at.to_string());
    }
    end.path
        .ancestors()
        .find(|dir| dir.is_dir())
        .map(|dir| dir.display().to_string())
}

#[tauri::command]
fn remember_panes(panes: PaneState) {
    // Losing this is a cosmetic annoyance, never a correctness problem, so a
    // failure here is not worth interrupting the user for.
    if let Some(path) = pane_state_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string(&panes) {
            let _ = std::fs::write(path, raw);
        }
    }
}

#[tauri::command]
fn places(state: State<'_, App>) -> Vec<Place> {
    let mut places = Vec::new();
    if let Some(home) = directories_home() {
        for (label, sub) in [
            ("Home", ""),
            ("Desktop", "Desktop"),
            ("Documents", "Documents"),
            ("Downloads", "Downloads"),
            ("Movies", "Movies"),
        ] {
            let path = if sub.is_empty() {
                home.clone()
            } else {
                home.join(sub)
            };
            if path.is_dir() {
                places.push(Place {
                    label: label.to_string(),
                    path: path.display().to_string(),
                    cloud: false,
                });
            }
        }
    }
    // Mounted volumes are where a NAS appears once Finder has connected to it.
    #[cfg(target_os = "macos")]
    if let Ok(volumes) = std::fs::read_dir("/Volumes") {
        let mut mounted: Vec<_> = volumes
            .flatten()
            .filter(|e| e.path().is_dir())
            // `.timemachine` and its like are the system's own mounts, hidden
            // in Finder, and the first of them became the default pane.
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            // The boot volume is already reachable as /; listing it as a
            // "volume" only invites someone to drain their own system disk.
            // It is a link to / from /Volumes, so ask where it leads.
            .filter(|e| std::fs::canonicalize(e.path()).map_or(true, |real| real != Path::new("/")))
            .map(|e| Place {
                label: e.file_name().to_string_lossy().into_owned(),
                path: e.path().display().to_string(),
                cloud: false,
            })
            .collect();
        mounted.sort_by(|a, b| a.label.cmp(&b.label));
        places.append(&mut mounted);
    }
    // Cloud drives whose app is installed: a drive without a browser sign-in.
    if let Some(home) = directories_home() {
        places.extend(clouds::cloud_folders(&home).into_iter().map(|c| Place {
            label: c.label,
            path: c.path.display().to_string(),
            cloud: true,
        }));
    }
    // Last, and on every platform. A connection is the route that works when
    // the mount does not — and it is the only entry Windows and Linux get,
    // where the volume scan above contributes nothing at all.
    //
    // `name:` is the connection's root written the way `parse_end` reads it,
    // so this needs no new shape: a place is still a label and a location.
    if let Ok(connections) = state.journal.connections() {
        places.extend(connections.into_iter().map(|connection| Place {
            path: format!("{}:", connection.name),
            label: connection.name,
            cloud: false,
        }));
    }
    places
}

fn directories_home() -> Option<PathBuf> {
    directories::UserDirs::new().map(|d| d.home_dir().to_path_buf())
}

/// List a directory for one side of the browser.
///
/// `path` is a composite location — `/Users/me/Videos` or `nas:inbox/2026` —
/// read by the same parser the command line uses, so a pane and a link spec
/// cannot disagree about what a string means.
#[tauri::command(async)]
fn browse(path: String, hidden: Option<bool>, state: State<'_, App>) -> Result<Listing, String> {
    listing_for(&path, hidden.unwrap_or(false), &state.journal)
}

/// The body of [`browse`], without the `State` wrapper.
///
/// Split out so it can be tested: a `#[tauri::command]` needs an `AppHandle` to
/// call, and this is the function where a mistake about what a location string
/// means actually shows up.
fn listing_for(path: &str, hidden: bool, journal: &Journal) -> Result<Listing, String> {
    let end = ends::parse_end(path, None, journal).map_err(describe)?;
    // Canonical rather than whatever was typed: `nas:inbox/` and `nas:inbox`
    // are the same place, and every child built below hangs off this one
    // string.
    let here = ends::describe(&end, journal);

    // A backend rooted at the directory being shown, so the same path rules
    // that protect a transfer also apply to browsing.
    let backend = tungstate_backend_opendal::open(&end, journal, &secrets()).map_err(describe)?;

    let mut entries: Vec<EntryView> = backend
        .read_dir(Path::new(""))
        .map_err(describe)?
        .into_iter()
        .filter(|entry| !entry.meta.is_symlink)
        .map(|entry| {
            let name = entry.path.display().to_string();
            EntryView {
                path: ends::join_display(&here, &name),
                is_dir: entry.meta.is_dir,
                size: entry.meta.len,
                modified: entry.meta.modified.and_then(|t| {
                    t.duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .and_then(|d| i64::try_from(d.as_millis()).ok())
                }),
                name,
            }
        })
        .filter(|entry| hidden || !entry.name.starts_with('.'))
        .collect();

    // Folders first, then by name, which is what every file browser does and
    // what the eye expects.
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(Listing {
        parent: ends::parent_display(&here),
        path: here,
        entries,
    })
}

/// One direction of a transfer: what goes from where to where.
#[derive(Debug, Clone, Deserialize)]
struct Leg {
    source: String,
    destination: String,
    /// Names relative to `source`.
    names: Vec<String>,
}

/// What the browser sends to move or copy.
///
/// Two legs means an exchange: what is ticked on the left goes right while what
/// is ticked on the right goes left, run one after the other so each is
/// journaled and resumable on its own.
#[derive(Debug, Deserialize)]
struct TransferRequest {
    legs: Vec<Leg>,
    source_policy: String,
    verify: String,
    on_conflict: String,
    /// The order files are taken in. Absent means largest-first, which is what
    /// this was hard-coded to before the dialog could say.
    #[serde(default)]
    order: Option<String>,
    /// Seconds a file must have been untouched. Absent means none: the user is
    /// looking at these files and chose them, so there is nothing to wait for.
    #[serde(default)]
    cooldown_secs: Option<u64>,
    /// When set, the pair is remembered and can be run again later.
    save_as: Option<String>,
}

/// The settings a validated transfer request resolves to.
struct Plan {
    source: Endpoint,
    destination: Endpoint,
    source_policy: SourcePolicy,
    verify: VerifyLevel,
    on_conflict: ConflictAction,
    order: Order,
    cooldown: Duration,
}

/// The parts of a transfer only the journal can answer: which places the two
/// ends are in, and what the destination's protocol is able to do.
///
/// Resolved once and passed in so [`plan_transfer`] stays a pure function of
/// its inputs, which is what makes it testable without a journal or a keychain.
struct Route {
    source: Endpoint,
    destination: Endpoint,
    /// `None` when the destination is this machine.
    destination_scheme: Option<Scheme>,
}

/// Read a leg's two composite location strings and look up what they name.
fn resolve_route(
    source: &str,
    destination: &str,
    journal: &Journal,
) -> std::result::Result<Route, String> {
    let source = ends::parse_end(source, None, journal).map_err(describe)?;
    let destination = ends::parse_end(destination, None, journal).map_err(describe)?;
    let destination_scheme = destination
        .connection
        .map(|id| journal.connection_by_id(id).map(|c| c.scheme))
        .transpose()
        .map_err(describe)?;
    Ok(Route {
        source,
        destination,
        destination_scheme,
    })
}

/// The two refusals the CLI makes when a link is created, made here too.
///
/// The window must not be able to create a link the command line would reject;
/// the two surfaces are the same product and a rule that holds in only one of
/// them is a rule nobody can rely on. Both are about the destination's
/// protocol rather than its path, which is why they need [`Route`] and not
/// just the endpoints.
fn refuse_impossible(
    route: &Route,
    source_policy: SourcePolicy,
    on_conflict: ConflictAction,
) -> std::result::Result<(), String> {
    // `trash::delete` drives this desktop's trash and knows nothing about a
    // remote. Remote trash (`.tungstate-trash/`, DESIGN.md §4) is a later
    // slice, so say so now rather than at the first file.
    if source_policy == SourcePolicy::Trash && route.source.is_remote() {
        return Err(
            "moving originals to the trash needs a source on this machine, and this \
                    one is on a connection. Choose to delete them once verified, or to leave \
                    them alone."
                .to_string(),
        );
    }

    // `replace` keeps the file already there by moving it aside first, and
    // moving needs rename, which FTP does not give us. Refused here rather
    // than at the first clash, halfway through a drain.
    if on_conflict == ConflictAction::Replace
        && route
            .destination_scheme
            .is_some_and(|scheme| !scheme.can_rename())
    {
        return Err(
            "this destination cannot move the file already there aside, so replacing \
                    it is not something it can promise. Use set aside, keep both, or leave \
                    that one here."
                .to_string(),
        );
    }

    Ok(())
}

/// Check a request from the window before anything touches the disk.
///
/// Kept separate from the command so it can be tested. The nesting check is the
/// one that matters: draining a folder into its own subfolder would feed the
/// walk its own output.
fn plan_transfer(
    request: &TransferRequest,
    leg: &Leg,
    route: Route,
) -> std::result::Result<Plan, String> {
    let source_policy = SourcePolicy::parse(&request.source_policy)
        .ok_or("choose what happens to the originals")?;
    let verify = VerifyLevel::parse(&request.verify).ok_or("unknown verification level")?;
    let on_conflict =
        ConflictAction::parse(&request.on_conflict).ok_or("unknown conflict action")?;
    let order = match request.order.as_deref() {
        None => Order::LargestFirst,
        Some(text) => Order::parse(text).ok_or("unknown order")?,
    };
    let cooldown = Duration::from_secs(request.cooldown_secs.unwrap_or(0));

    if leg.names.is_empty() {
        return Err("nothing is selected".to_string());
    }

    refuse_impossible(&route, source_policy, on_conflict)?;
    let Route {
        source,
        destination,
        ..
    } = route;

    // Scoped to one place on purpose. Path containment says nothing across two
    // different connections: `inbox` on the NAS is not inside `inbox` here, and
    // refusing that pair would block the ordinary drain.
    if source.connection == destination.connection {
        if source.path == destination.path {
            return Err("those are the same folder".to_string());
        }
        if destination.path.starts_with(&source.path) {
            return Err(
                "the destination is inside the source, which would copy into itself".to_string(),
            );
        }
        if source.path.starts_with(&destination.path) {
            return Err(
                "the source is inside the destination, which would copy into itself".to_string(),
            );
        }
    }

    Ok(Plan {
        source,
        destination,
        source_policy,
        verify,
        on_conflict,
        order,
        cooldown,
    })
}

/// What a transfer would do, for the dialog to show before anything happens.
#[derive(Debug, Serialize)]
struct PreviewView {
    /// Names ticked on both sides, which would clash in both directions.
    overlapping: Vec<String>,
    fresh: u64,
    same_size: u64,
    clashes: u64,
    too_recent: u64,
    bytes: u64,
    removes_originals: bool,
    items: Vec<ProspectView>,
}

#[derive(Debug, Serialize)]
struct ProspectView {
    path: String,
    size: u64,
    /// move, check, clash or hold.
    outcome: &'static str,
    existing: Option<u64>,
    /// Which leg this belongs to, so an exchange can be read at a glance.
    towards: &'static str,
}

/// What running a saved link would do, without doing any of it.
///
/// Its own command rather than a case inside `preview_transfer`: that one
/// takes the ticked files and the settings from the dialog, and a saved link
/// is the opposite — it already carries both, and the selection it remembers
/// is the one to honour.
#[tauri::command]
fn preview_link(name: String, state: State<'_, App>) -> Result<PreviewView, String> {
    let link = state.journal.link_by_name(&name).map_err(describe)?;
    let source = backend_for(&link.source, &state.journal)?;
    let destination = backend_for(&link.destination, &state.journal)?;

    // The batch it was asked to move, where it has one. No rows means the
    // whole root, which is what a saved folder-pair means.
    let chosen = state.journal.files_for(link.id).map_err(describe)?;
    let only = (!chosen.is_empty()).then_some(chosen);

    let preview = tungstate_transfer::preview(
        &link,
        source.as_ref(),
        destination.as_ref(),
        only.as_deref(),
    )
    .map_err(describe)?;

    Ok(PreviewView {
        overlapping: Vec::new(),
        fresh: preview.fresh,
        same_size: preview.same_size,
        clashes: preview.clashes,
        too_recent: preview.too_recent,
        bytes: preview.bytes,
        removes_originals: preview.removes_originals,
        items: preview.items.iter().map(prospect_view).collect(),
    })
}

#[tauri::command]
fn preview_transfer(
    request: TransferRequest,
    state: State<'_, App>,
) -> Result<PreviewView, String> {
    let mut view = PreviewView {
        fresh: 0,
        same_size: 0,
        clashes: 0,
        too_recent: 0,
        bytes: 0,
        removes_originals: false,
        overlapping: overlapping_names(&request.legs),
        items: Vec::new(),
    };

    for leg in &request.legs {
        let route = resolve_route(&leg.source, &leg.destination, &state.journal)?;
        let plan = plan_transfer(&request, leg, route)?;

        // A throwaway link carrying the chosen settings. Nothing is stored: a
        // preview must not leave a trace any more than it moves a file.
        let link = Link {
            id: tungstate_journal::LinkId(0),
            name: String::from("preview"),
            source: plan.source.clone(),
            destination: plan.destination.clone(),
            source_policy: plan.source_policy,
            verify: plan.verify,
            order: plan.order,
            on_conflict: plan.on_conflict,
            cooldown: plan.cooldown,
            saved: false,
            deleted_at: None,
        };

        let source = backend_for(&plan.source, &state.journal)?;
        let destination = backend_for(&plan.destination, &state.journal)?;
        let names: Vec<PathBuf> = leg.names.iter().map(PathBuf::from).collect();
        let preview =
            tungstate_transfer::preview(&link, source.as_ref(), destination.as_ref(), Some(&names))
                .map_err(describe)?;

        view.fresh += preview.fresh;
        view.same_size += preview.same_size;
        view.clashes += preview.clashes;
        view.too_recent += preview.too_recent;
        view.bytes += preview.bytes;
        view.removes_originals |= preview.removes_originals;
        view.items.extend(preview.items.iter().map(|item| {
            let (outcome, existing) = match &item.prospect {
                tungstate_transfer::Prospect::Fresh => ("move", None),
                tungstate_transfer::Prospect::SameSize { existing } => ("check", Some(*existing)),
                tungstate_transfer::Prospect::Clash { existing } => ("clash", Some(*existing)),
                tungstate_transfer::Prospect::TooRecent => ("hold", None),
            };
            ProspectView {
                path: item.path.display().to_string(),
                size: item.size,
                outcome,
                existing,
                towards: if leg.source == request.legs[0].source {
                    "forward"
                } else {
                    "back"
                },
            }
        }));
    }

    Ok(view)
}

/// One prospect as the window shows it.
///
/// `towards` is "forward" here: a saved link has one direction, and the
/// distinction only means something for the two legs of an exchange.
fn prospect_view(item: &tungstate_transfer::Prospective) -> ProspectView {
    let (outcome, existing) = match item.prospect {
        tungstate_transfer::Prospect::Fresh => ("move", None),
        tungstate_transfer::Prospect::SameSize { existing } => ("check", Some(existing)),
        tungstate_transfer::Prospect::Clash { existing } => ("clash", Some(existing)),
        tungstate_transfer::Prospect::TooRecent => ("hold", None),
    };
    ProspectView {
        path: item.path.display().to_string(),
        size: item.size,
        outcome,
        existing,
        towards: "forward",
    }
}

/// Names ticked on both sides at once.
///
/// Worth naming in the preview: such a file clashes in both directions, and the
/// result of resolving it twice is rarely what anyone intended.
fn overlapping_names(legs: &[Leg]) -> Vec<String> {
    if legs.len() < 2 {
        return Vec::new();
    }
    let first: std::collections::BTreeSet<&String> = legs[0].names.iter().collect();
    legs[1]
        .names
        .iter()
        .filter(|n| first.contains(n))
        .cloned()
        .collect()
}

#[tauri::command]
fn start_transfer(request: TransferRequest, app: AppHandle) -> Result<Accepted, String> {
    start_transfer_inner(request, app).inspect_err(|error| {
        // Also in the log, so a terminal run or a bug report carries the
        // reason without anyone having to read it off the screen.
        tracing::error!(%error, "a transfer could not be started");
    })
}

fn start_transfer_inner(request: TransferRequest, app: AppHandle) -> Result<Accepted, String> {
    if request.legs.is_empty() {
        return Err("nothing is selected".to_string());
    }
    let state = app.state::<App>();
    state.paid.require(&state.journal)?;

    // Validate every leg before creating anything, so a bad second leg cannot
    // leave a half-configured exchange behind.
    let plans: Vec<Plan> = request
        .legs
        .iter()
        .map(|leg| {
            resolve_route(&leg.source, &leg.destination, &state.journal)
                .and_then(|route| plan_transfer(&request, leg, route))
        })
        .collect::<std::result::Result<_, _>>()?;

    // Saving only makes sense for a single direction: a link is one source and
    // one destination, and an exchange is two of them.
    let saved = request.save_as.is_some() && plans.len() == 1;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let mut names = Vec::new();
    for (index, plan) in plans.iter().enumerate() {
        let name = match (&request.save_as, saved) {
            (Some(chosen), true) => chosen.clone(),
            _ => format!("browser-{stamp}-{index}"),
        };
        state
            .journal
            .create_link(&NewLink {
                name: name.clone(),
                source: plan.source.clone(),
                destination: plan.destination.clone(),
                source_policy: plan.source_policy,
                verify: plan.verify,
                order: plan.order,
                on_conflict: plan.on_conflict,
                // Defaults to none when the dialog does not say: the user is
                // looking at these files and chose them, so there is no reason
                // to hold back something written moments ago.
                cooldown: plan.cooldown,
                saved,
            })
            .map_err(describe)?;

        // Written down, not carried in memory. A selection that only exists
        // in a worker thread dies with the process, and a resumed run with
        // nothing to consult walks the whole source root instead of the batch.
        let created = state.journal.link_by_name(&name).map_err(describe)?;
        let chosen: Vec<PathBuf> = request.legs[index]
            .names
            .iter()
            .map(PathBuf::from)
            .collect();
        state
            .journal
            .set_files(created.id, &chosen)
            .map_err(describe)?;

        names.push(name);
    }

    spawn_run(&app, names)
}

#[tauri::command]
fn history(path: String, state: State<'_, App>) -> Result<Vec<OpView>, String> {
    state
        .journal
        .history(&tungstate_journal::resolve_for_lookup(
            std::path::Path::new(&path),
        ))
        .map(|ops| {
            ops.iter()
                .map(|op| OpView::of(op, &state.journal))
                .collect()
        })
        .map_err(describe)
}

#[tauri::command]
fn whereis(target: String, state: State<'_, App>) -> Result<Vec<OpView>, String> {
    // A BLAKE3 digest is 64 hex characters and no real path looks like one.
    let is_hash = target.len() == 64 && target.chars().all(|c| c.is_ascii_hexdigit());
    let locator = if is_hash {
        Locator::Hash(&target)
    } else {
        Locator::Path(std::path::Path::new(&target))
    };
    state
        .journal
        .whereis(&locator)
        .map(|ops| {
            ops.iter()
                .map(|op| OpView::of(op, &state.journal))
                .collect()
        })
        .map_err(describe)
}

#[tauri::command]
fn recent(state: State<'_, App>) -> Result<Vec<OpView>, String> {
    state
        .journal
        .recent(200)
        .map(|ops| {
            ops.iter()
                .map(|op| OpView::of(op, &state.journal))
                .collect()
        })
        .map_err(describe)
}

/// Files sitting in a link's quarantine folder, waiting for a decision.
///
/// Through the destination backend, because that is how the engine put them
/// there. This used to walk `std::fs` against `link.destination.path`, which
/// for a remote link is a connection-relative path resolved against this
/// machine's working directory — so it found nothing and reported "nothing is
/// set aside" however many files there were.
#[tauri::command]
fn quarantined(link: String, state: State<'_, App>) -> Result<Vec<String>, String> {
    let link = state.journal.link_by_name(&link).map_err(describe)?;
    let destination = backend_for(&link.destination, &state.journal)?;
    tungstate_transfer::quarantined(destination.as_ref())
        .map(|paths| paths.iter().map(|p| p.display().to_string()).collect())
        .map_err(describe)
}

/// A run that was begun and never finished, as the window shows it.
#[derive(Debug, Serialize)]
struct InterruptedView {
    link: String,
    source: String,
    destination: String,
    files: usize,
    bytes: u64,
    /// The first few filenames, so the banner can say what rather than only
    /// how many.
    names: Vec<String>,
    /// A Move rather than a Copy, so it can be called what it was.
    removes_originals: bool,
}

#[tauri::command]
fn interrupted(state: State<'_, App>) -> Result<Vec<InterruptedView>, String> {
    state
        .journal
        .interrupted()
        .map(|runs| {
            runs.iter()
                .map(|run| InterruptedView {
                    link: run.link.name.clone(),
                    source: ends::describe(&run.link.source, &state.journal),
                    destination: ends::describe(&run.link.destination, &state.journal),
                    files: run.ops.len(),
                    bytes: run.bytes(),
                    names: run
                        .ops
                        .iter()
                        .filter_map(|op| op.source.as_ref())
                        .map(|l| l.path.display().to_string())
                        .take(5)
                        .collect(),
                    removes_originals: run.link.source_policy != SourcePolicy::Keep,
                })
                .collect()
        })
        .map_err(describe)
}

/// Finish an interrupted run. Works for a one-off browser link, which is the
/// case that would otherwise be unreachable: `list_links` hides unsaved links.
#[tauri::command]
fn resume_interrupted(link: String, app: AppHandle) -> Result<Accepted, String> {
    spawn_run(&app, vec![link])
}

/// Abandon an interrupted run and reclaim what it left at the destination.
#[tauri::command]
fn discard_interrupted(link: String, state: State<'_, App>) -> Result<u64, String> {
    let found = state.journal.link_by_name(&link).map_err(describe)?;
    let destination = backend_for(&found.destination, &state.journal)?;
    tungstate_transfer::discard(&found, destination.as_ref(), &state.journal)
        .map(|removed| removed.bytes)
        .map_err(describe)
}

#[tauri::command]
fn cancel_run(state: State<'_, App>) {
    state.cancel.after_this_file();
}

/// Put the run down where it is, mid-file.
///
/// Separate command rather than an argument to `cancel_run` because they are
/// different promises and the window says so: this one abandons whatever is
/// being written. What it leaves is what a killed process leaves, so the
/// interrupted-run banner picks it up with Resume and Clean up already
/// attached — the kill switch needs no recovery of its own.
#[tauri::command]
fn stop_now(state: State<'_, App>) {
    state.cancel.now();
}

#[tauri::command]
fn resolve_conflict(
    action: String,
    apply_to_all: bool,
    state: State<'_, App>,
) -> Result<(), String> {
    let action = ConflictAction::parse(&action).ok_or("that conflict action is not one I know")?;
    if state.conflicts.reply(Reply {
        answer: Answer::Conflict(action),
        apply_to_all,
    }) {
        Ok(())
    } else {
        Err("nothing is waiting for that answer any more".to_string())
    }
}

/// Answer "an identical copy is already there — may the original here go?".
#[tauri::command]
fn resolve_identical(
    remove: bool,
    apply_to_all: bool,
    state: State<'_, App>,
) -> Result<(), String> {
    let action = if remove {
        IdenticalAction::DeleteOriginal
    } else {
        IdenticalAction::KeepOriginal
    };
    if state.conflicts.reply(Reply {
        answer: Answer::Identical(action),
        apply_to_all,
    }) {
        Ok(())
    } else {
        Err("nothing is waiting for that answer any more".to_string())
    }
}

/// Remove a link, keeping any history that refers to it.
///
/// Returns whether the row went or was retired, so the window can say which
/// happened rather than implying the record is gone when it is not.
/// An archive as the window shows it. Mirrors `Archive` in the journal.
#[derive(Debug, Serialize)]
struct ArchiveView {
    name: String,
    archived_at: i64,
    size: u64,
    /// `None` when the file cannot be read. Shown rather than hidden: an
    /// archive that will not open is exactly what someone needs to know about.
    links: Option<usize>,
    connections: Option<usize>,
    operations: Option<usize>,
}

impl From<tungstate_journal::Archive> for ArchiveView {
    fn from(archive: tungstate_journal::Archive) -> Self {
        Self {
            name: archive.name,
            archived_at: archive.archived_at,
            size: archive.size,
            links: archive.summary.map(|s| s.links),
            connections: archive.summary.map(|s| s.connections),
            operations: archive.summary.map(|s| s.operations),
        }
    }
}

#[tauri::command]
fn archives(state: State<'_, App>) -> Result<Vec<ArchiveView>, String> {
    state
        .journal
        .archives()
        .map(|found| found.into_iter().map(Into::into).collect())
        .map_err(describe)
}

/// Archive everything and start again empty. Returns the archive's name.
#[tauri::command]
fn reset_storage(state: State<'_, App>) -> Result<String, String> {
    refuse_while_running(&state)?;
    state.journal.reset().map_err(describe)
}

/// Bring an archive back. Returns the name the current state was put under,
/// so the window can say that this is reversible rather than claim it.
#[tauri::command]
fn restore_archive(name: String, state: State<'_, App>) -> Result<String, String> {
    refuse_while_running(&state)?;
    state.journal.restore(&name).map_err(describe)
}

#[tauri::command]
fn forget_archive(name: String, state: State<'_, App>) -> Result<(), String> {
    state.journal.forget_archive(&name).map_err(describe)
}

/// Ask for a file to write an export to, or `None` if the user cancelled.
///
/// The picker runs in Rust rather than through the dialog plugin's JavaScript
/// half, which would mean a new npm dependency for two calls. The plugin is
/// already here for the Rust side.
#[tauri::command]
async fn pick_save_file(suggested: String, app: AppHandle) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt as _;
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .set_file_name(&suggested)
        .add_filter("JSON", &["json"])
        .save_file(move |chosen| {
            let _ = tx.send(chosen);
        });
    let chosen = rx
        .recv()
        .map_err(|_| "the file picker closed unexpectedly")?;
    Ok(chosen.and_then(|p| p.into_path().ok()))
}

/// Ask for a file to read an export from, or `None` if the user cancelled.
#[tauri::command]
async fn pick_open_file(app: AppHandle) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt as _;
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .add_filter("JSON", &["json"])
        .pick_file(move |chosen| {
            let _ = tx.send(chosen);
        });
    let chosen = rx
        .recv()
        .map_err(|_| "the file picker closed unexpectedly")?;
    Ok(chosen.and_then(|p| p.into_path().ok()))
}

/// Write an export to a path the user chose.
#[tauri::command]
fn export_storage(path: PathBuf, state: State<'_, App>) -> Result<(), String> {
    let document = state.journal.export().map_err(describe)?;
    let text =
        serde_json::to_string_pretty(&document).expect("an export is plain data and always prints");
    std::fs::write(&path, text).map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// Read an export back in. Refuses unless the journal is empty.
#[tauri::command]
fn import_storage(path: PathBuf, state: State<'_, App>) -> Result<usize, String> {
    refuse_while_running(&state)?;
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let document = serde_json::from_str(&raw)
        .map_err(|e| format!("{} is not readable JSON: {e}", path.display()))?;
    state.journal.import(&document).map_err(describe)
}

/// Refuse to move the ground under a run that is going.
///
/// The journal is what a running transfer writes its intent to; swapping it
/// mid-flight would leave the run unable to record what it did.
fn refuse_while_running(state: &State<'_, App>) -> Result<(), String> {
    if state.queue.is_running() {
        return Err("a transfer is running; wait for it or stop it first".to_string());
    }
    Ok(())
}

#[tauri::command]
fn remove_link(name: String, state: State<'_, App>) -> Result<bool, String> {
    state
        .journal
        .remove_link(&name)
        .map(|removal| removal == tungstate_journal::Removal::Retired)
        .map_err(describe)
}

/// Ask for at most `files` at once, or `0` to stop asking.
///
/// Deliberately a property of the window rather than of a link: it is a
/// judgement about this network right now, the same way `--parallel` is a flag
/// on a run rather than a field on a link.
#[tauri::command]
fn set_at_once(files: usize, state: State<'_, App>) {
    // Capped rather than refused. A number nobody could have meant is a slip,
    // and the governor would reject it by handshake anyway.
    state
        .at_once_ceiling
        .store(files.min(64), Ordering::Relaxed);
}

#[tauri::command]
fn run_link(name: String, app: AppHandle) -> Result<Accepted, String> {
    let state = app.state::<App>();
    state.paid.require(&state.journal)?;
    spawn_run(&app, vec![name])
}

/// Where this person stands with the trial and the purchase, asked of the
/// store afresh. Async: the store's answer arrives on the main thread.
#[tauri::command(async)]
fn unlock_status(state: State<'_, App>) -> Result<entitlement::UnlockView, String> {
    state.paid.refresh(&state.journal)
}

/// Starts the free day; asking again never moves its start.
#[tauri::command(async)]
fn start_trial(state: State<'_, App>) -> Result<entitlement::UnlockView, String> {
    state.paid.start_trial(&state.journal)
}

/// Shows the store's own sheet for the lifetime purchase.
#[tauri::command(async)]
fn buy_tungstate(state: State<'_, App>) -> Result<entitlement::UnlockView, String> {
    state.paid.buy(&state.journal)
}

/// Asks the store for anything this store account bought before.
#[tauri::command(async)]
fn restore_purchases(state: State<'_, App>) -> Result<entitlement::UnlockView, String> {
    state.paid.restore(&state.journal)
}

/// Free up space and the photo tools hold the transfer queue without working
/// through it, so a transfer queued meanwhile would wait for a worker that
/// never comes.
fn queue_held_by(state: &App) -> Option<&'static str> {
    if state.freeup.running() {
        Some("Free up space is running; move files when it has finished")
    } else if state.tools.running() {
        Some("The photo tools are running; move files when they have finished")
    } else {
        None
    }
}

/// Queue a transfer, starting the worker if none is running.
///
/// One worker takes transfers in the order they arrived, and each transfer's
/// legs one after the other: two legs of an exchange can touch the same names,
/// and running them at once would race. Each leg is its own link, so each is
/// journaled and resumable on its own terms.
fn spawn_run(app: &AppHandle, links: Vec<String>) -> Result<Accepted, String> {
    let state = app.state::<App>();

    // Resolved before anything is queued, so a bad name is refused here rather
    // than halfway through a run that has already started moving files.
    let mut wanted = Vec::with_capacity(links.len());
    for name in &links {
        wanted.push(state.journal.link_by_name(name).map_err(describe)?);
    }
    if wanted.is_empty() {
        return Err("nothing to transfer".into());
    }
    let job = Arc::new(Job {
        id: state.next_job.fetch_add(1, Ordering::Relaxed) + 1,
        links: wanted,
        measured: Mutex::new(None),
    });

    let _gate = lock(&state.gate);
    if state.syncing.queue.is_running() {
        return Err("a sync is running; move files when it has finished".into());
    }
    if let Some(why) = queue_held_by(&state) {
        return Err(why.into());
    }

    // The lock is held across the push *and* the decision to start a worker.
    // That is the whole correctness argument: a worker only ever clears
    // `running` while holding this same lock, so it cannot decide it has
    // finished in the window between this push and this check.
    if !state.queue.submit([Arc::clone(&job)]) {
        let waiting = state.queue.waiting();
        announce_queue(app);
        measure_later(app, job.clone());
        return Ok(Accepted {
            started: false,
            waiting,
            job: job.id,
        });
    }

    state.cancel.clear();
    let replies = state.conflicts.open();
    let cancel = Arc::clone(&state.cancel);
    keepalive::ask_to_notify(app);

    let worker = app.clone();
    // The engine is synchronous and will block for as long as the drain takes.
    // Its own thread keeps the window responsive throughout.
    std::thread::spawn(move || {
        let state = worker.state::<App>();
        // Clears `running` however this thread ends, including a panic. Set
        // with a plain store at the end, one panic would leave the flag stuck
        // true and every later Move would be refused with "a transfer is
        // already running" — for the rest of the session, with no way back
        // but restarting the app.
        let _guard = RunGuard(worker.clone());
        let mut resolver = WindowResolver::new(worker.clone(), replies, ConflictAction::Quarantine);
        let mut progress =
            EventProgress::new(worker.clone()).with_ledger(Arc::clone(&state.ledger));

        // `next` is what ends the run: it hands back `None` only after it has
        // recorded that this worker is finished, under the lock that a
        // submission takes to decide whether to start one.
        while let Some(job) = state.queue.next() {
            // Stop means the queue as well, including a Stop pressed between
            // two transfers.
            if cancel.asked() {
                break;
            }
            *lock(&state.running_job) = Some(Arc::clone(&job));
            let view = JobView::of(&job, &state.journal);
            // A phone keeps this going with the screen off; dropped with
            // `progress` when the queue is done, or the thread panics.
            progress.keep_alive(
                &cancel,
                Errand::transfer(view.removes_originals, &view.destination),
            );

            let (total, failure) = loop {
                lock_ledger(&state.ledger).begin(job.id);
                // Every file event from here to this job's `done` or `error`
                // is this job's, which is how the window keeps each in its own
                // row. Sent again after a wait, which starts the window's
                // ledger over for the run that picks up from the journal.
                let _ = worker.emit("transfer://job", JobView::of(&job, &state.journal));
                announce_queue(&worker);

                let (total, failure) = run_job(&job, &state, &mut resolver, &mut progress, &cancel);
                let waits = total.unreachable && may_wait_for(&job) && !cancel.asked();
                if !waits || !wait_until_back(&worker, &job, &state, &cancel, &mut progress) {
                    break (total, failure);
                }
            };

            *lock(&state.running_job) = None;
            let ended = Ended {
                job: job.id,
                rows: lock_ledger(&state.ledger).finish(),
                summary: failure.is_none().then(|| SummaryView::from(&total)),
                problem: failure.clone(),
            };
            *lock(&state.ended) = Some(ended);
            let _ = match failure {
                Some(message) => worker.emit(
                    "transfer://error",
                    JobFailed {
                        job: job.id,
                        message,
                    },
                ),
                None => worker.emit(
                    "transfer://done",
                    JobDone {
                        job: job.id,
                        summary: SummaryView::from(&total),
                    },
                ),
            };
            // A failure, or a far side that vanished, is that transfer's: the
            // next one may be going somewhere else entirely, so it still runs.
            if total.cancelled || cancel.asked() {
                break;
            }
        }

        // Every `break` above is a stop, and a stop has to mean the queue as
        // well. Leaving work behind would have the next unrelated Move quietly
        // run whatever Stop was pressed on.
        state.queue.clear();
        announce_queue(&worker);
    });

    announce_queue(app);
    Ok(Accepted {
        started: true,
        waiting: 0,
        job: job.id,
    })
}

/// Every leg of one transfer, in turn. The combined total, and the reason it
/// ended early if it did.
fn run_job(
    job: &Job,
    state: &App,
    resolver: &mut WindowResolver,
    progress: &mut EventProgress,
    cancel: &Arc<Stop>,
) -> (Summary, Option<String>) {
    let mut total = Summary::default();
    for link in &job.links {
        // Per link rather than per transfer: each leg carries its own rule.
        resolver.follow_conflict_rule(link.on_conflict);

        let ends = backend_for(&link.source, &state.journal).and_then(|source| {
            backend_for(&link.destination, &state.journal).map(|dest| (source, dest))
        });
        let (source, destination) = match ends {
            Ok(pair) => pair,
            Err(message) => return (total, Some(message)),
        };
        let mut transfer = Transfer::new(
            link,
            source.as_ref(),
            destination.as_ref(),
            &state.journal,
            resolver,
            progress,
        )
        .cancellable(Arc::clone(cancel));
        let ceiling = state.at_once_ceiling.load(Ordering::Relaxed);
        if ceiling > 0 {
            transfer = transfer.parallel(ceiling);
        }

        match transfer.run() {
            Ok(summary) => {
                let stop = summary.cancelled || summary.destination_lost;
                accumulate(&mut total, summary);
                if stop {
                    break;
                }
            }
            Err(error) => return (total, Some(describe(error))),
        }
    }
    (total, None)
}

/// Count a waiting transfer's files on a thread of its own, and tell the
/// window. A count that fails leaves the size unknown, which is all it costs.
fn measure_later(app: &AppHandle, job: Arc<Job>) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<App>();
        let mut files = 0;
        let mut bytes = 0;
        for link in &job.links {
            let counted = backend_for(&link.source, &state.journal).and_then(|source| {
                let chosen = state.journal.files_for(link.id).map_err(describe)?;
                let only = (!chosen.is_empty()).then_some(chosen);
                tungstate_transfer::measure(source.as_ref(), only.as_deref()).map_err(describe)
            });
            match counted {
                Ok((n, size)) => {
                    files += n;
                    bytes += size;
                }
                Err(error) => {
                    tracing::debug!(%error, job = job.id, "could not count a waiting transfer");
                    return;
                }
            }
        }
        *lock(&job.measured) = Some((files, bytes));
        announce_queue(&app);
    });
}

/// What happened to a submission: a new run, or a place in the queue.
#[derive(Debug, Serialize)]
struct Accepted {
    /// True when this call started the worker, which is when the window may
    /// clear the progress it is showing.
    started: bool,
    /// Transfers waiting, this one included, behind the one running.
    waiting: usize,
    /// This transfer, as the queue and its events name it.
    job: u64,
}

/// One transfer's totals, when it ends.
#[derive(Debug, Clone, Serialize)]
struct JobDone {
    job: u64,
    #[serde(flatten)]
    summary: SummaryView,
}

/// One transfer that could not carry on.
#[derive(Debug, Clone, Serialize)]
struct JobFailed {
    job: u64,
    message: String,
}

/// How a transfer ended, kept for a window that was not listening then.
#[derive(Debug, Clone, Serialize)]
struct Ended {
    job: u64,
    /// Every file as it ended, for a window that saw none of it end.
    rows: Vec<ledger::LedgerRow>,
    summary: Option<SummaryView>,
    problem: Option<String>,
}

/// What the window asks for when it is shown again: the running transfer's
/// files, whether it is waiting for a connection, and how the last one ended.
#[derive(Debug, Serialize)]
struct LedgerView {
    job: Option<u64>,
    rows: Vec<ledger::LedgerRow>,
    /// Waiting since then, in milliseconds since the epoch.
    waiting: Option<i64>,
    ended: Option<Ended>,
}

/// The transfer as the engine knows it, for a window that a phone paused in
/// the background and that may have missed its events.
#[tauri::command]
fn transfer_ledger(state: State<'_, App>) -> LedgerView {
    let (job, rows, waiting) = {
        let ledger = lock_ledger(&state.ledger);
        (ledger.job(), ledger.rows().to_vec(), ledger.waiting())
    };
    LedgerView {
        job,
        rows,
        waiting,
        ended: lock(&state.ended).clone(),
    }
}

/// Whether a run that lost an end may wait for it rather than end.
///
/// For a connection: it either answers again or it does not, and a NAS that
/// comes back is the NAS. On a phone too, whose own storage cannot unmount.
/// Never for a desktop folder: an unmounted volume's mount point comes back
/// as an empty folder on the boot disk, and filling that is what the lost
/// destination check exists to prevent.
fn may_wait_for(job: &Job) -> bool {
    cfg!(mobile)
        || job
            .links
            .iter()
            .all(|link| link.destination.connection.is_some())
}

/// How long a run waits for a connection to answer again before it ends as
/// it would have: long enough for a router restart or a walk back into range.
const WAIT_AT_MOST: std::time::Duration = std::time::Duration::from_mins(30);

/// Waits for every end of `job` to answer again, asking at 5, 10, 20 and then
/// every 30 seconds. True when they do; false on Stop or after
/// [`WAIT_AT_MOST`]. The notification and the window say it is waiting
/// meanwhile, and Stop on either is heard within a second.
fn wait_until_back(
    app: &AppHandle,
    job: &Job,
    state: &App,
    cancel: &Arc<Stop>,
    progress: &mut EventProgress,
) -> bool {
    let since = watching::now_millis();
    lock_ledger(&state.ledger).wait(Some(since));
    let _ = app.emit(
        "transfer://waiting",
        WaitingEvent {
            job: job.id,
            since: Some(since),
        },
    );
    progress.pulse(true);

    let began = std::time::Instant::now();
    let mut gap = std::time::Duration::from_secs(5);
    let back = loop {
        // In small steps, so Stop is not left waiting behind a long sleep.
        let until = std::time::Instant::now() + gap;
        while std::time::Instant::now() < until {
            if cancel.asked() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
            progress.pulse(false);
        }
        if cancel.asked() || began.elapsed() >= WAIT_AT_MOST {
            break false;
        }
        let answers = |end: &Endpoint| {
            backend_for(end, &state.journal).is_ok_and(|backend| backend.root_token().is_ok())
        };
        if job
            .links
            .iter()
            .all(|link| answers(&link.source) && answers(&link.destination))
        {
            tracing::info!(job = job.id, "both ends answer again; carrying on");
            break true;
        }
        gap = (gap * 2).min(std::time::Duration::from_secs(30));
    };

    lock_ledger(&state.ledger).wait(None);
    let _ = app.emit(
        "transfer://waiting",
        WaitingEvent {
            job: job.id,
            since: None,
        },
    );
    back
}

/// A transfer waiting for a connection to answer, or (`since: None`) done
/// waiting.
#[derive(Debug, Clone, Serialize)]
struct WaitingEvent {
    job: u64,
    since: Option<i64>,
}

/// Transfers waiting to run, and the one running.
#[tauri::command]
fn transfer_queue(state: State<'_, App>) -> QueueView {
    queue_view(&state)
}

/// Take a transfer out of the queue before it starts. `false` when it has
/// already started or finished, since there is then nothing to take out.
#[tauri::command]
fn remove_from_queue(job: u64, app: AppHandle) -> bool {
    let removed = app
        .state::<App>()
        .queue
        .remove(|waiting| waiting.id == job)
        .is_some();
    if removed {
        announce_queue(&app);
    }
    removed
}

/// Releases the "a transfer is running" flag however the worker thread ends.
///
/// `Drop` runs while a thread unwinds, so this holds even if the engine or a
/// backend panics. The alternative — a store at the end of the happy path —
/// turns one panic into a window that refuses every transfer until it is
/// restarted.
struct RunGuard(AppHandle);

impl Drop for RunGuard {
    fn drop(&mut self) {
        let state = self.0.state::<App>();
        state.conflicts.close();
        *lock(&state.running_job) = None;
        state.queue.stand_down();
    }
}

/// Fold one leg's result into the running total for the whole operation.
fn accumulate(total: &mut Summary, leg: Summary) {
    total.transferred += leg.transferred;
    total.already_present += leg.already_present;
    total.skipped += leg.skipped;
    total.quarantined += leg.quarantined;
    total.failed += leg.failed;
    total.bytes += leg.bytes;
    total.recovered += leg.recovered;
    total.pruned += leg.pruned;
    total.cancelled |= leg.cancelled;
    total.destination_lost |= leg.destination_lost;
    total.unreachable |= leg.unreachable;
    total.failures.extend(leg.failures);
}

/// Render an error and everything underneath it.
///
/// The top line alone is rarely enough; the cause is where the answer is.
fn describe(error: impl std::error::Error) -> String {
    use std::fmt::Write as _;

    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        // write! into a String cannot fail, and swallowing the Result keeps the
        // signature honest: rendering an error must not itself be fallible.
        let _ = write!(message, ": {cause}");
        source = cause.source();
    }
    message
}

/// What to tell someone whose journal will not open, before any window exists.
#[cfg(desktop)]
#[derive(Debug, PartialEq, Eq)]
struct Problem {
    title: &'static str,
    detail: String,
    /// A journal from a newer version is fixed by installing that version.
    offer_download: bool,
}

/// Where a newer version can be downloaded.
#[cfg(desktop)]
const LATEST_RELEASE: &str = "https://github.com/dop3ch3f/tungstate/releases/latest";

#[cfg(desktop)]
fn startup_problem(error: &JournalError) -> Problem {
    match error {
        JournalError::TooNew { .. } => Problem {
            title: "Tungstate needs updating",
            detail: format!(
                "Your history was saved by a newer version of Tungstate, so this \
                 copy can't read it. Nothing has been changed.\n\n\
                 Install the latest version from {LATEST_RELEASE} to carry on."
            ),
            offer_download: true,
        },
        other => Problem {
            title: "Tungstate couldn't open its history",
            detail: format!("{}\n\nNothing has been changed.", describe(other)),
            offer_download: false,
        },
    }
}

/// Say what went wrong in a native dialog, since there is no window yet.
///
/// Launched from Finder or the Start menu there is no terminal either, so
/// without this the app would vanish without a word.
#[cfg(desktop)]
fn show_startup_problem(problem: &Problem) {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

    const DOWNLOAD: &str = "Download the latest";
    let buttons = if problem.offer_download {
        MessageButtons::OkCancelCustom(DOWNLOAD.into(), "Quit".into())
    } else {
        MessageButtons::OkCustom("Quit".into())
    };
    // Out of date is not broken: a warning, not the red stop sign.
    let level = if problem.offer_download {
        MessageLevel::Warning
    } else {
        MessageLevel::Error
    };
    let answer = MessageDialog::new()
        .set_level(level)
        .set_title(problem.title)
        .set_description(&problem.detail)
        .set_buttons(buttons)
        .show();
    if answer == MessageDialogResult::Custom(DOWNLOAD.into()) {
        open_in_browser(LATEST_RELEASE);
    }
}

/// Best effort: if no browser opens, the dialog has already given the address.
#[cfg(desktop)]
fn open_in_browser(url: &str) {
    use std::process::Command;

    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = Command::new("xdg-open");
    let _ = command.arg(url).status();
}

/// The window's shared state, around a journal that is already open.
fn new_app(journal: Journal, watcher: Arc<watching::Watching>) -> App {
    App {
        journal,
        conflicts: ConflictChannel::default(),
        cancel: Arc::new(Stop::new()),
        scan: dupes::Scan::default(),
        watcher,
        thumbs: cache_dir().and_then(|dir| Thumbs::at(&dir.join("thumbnails")).ok()),
        previews: previews::Previews::new(cache_dir().as_deref()),
        queue: RunQueue::new(),
        running_job: Mutex::new(None),
        next_job: AtomicU64::new(0),
        at_once_ceiling: AtomicUsize::new(0),
        syncing: sync::Syncing::default(),
        following: following::Following::default(),
        gate: Mutex::new(()),
        freeup: freeup::FreeUp::default(),
        ledger: Arc::default(),
        ended: Mutex::new(None),
        paid: entitlement::Paid::default(),
        search: search::Search::open(cache_dir().as_deref()),
        smart: smart::Smart::open(smart_dir()),
        tools: tools::Tools::default(),
    }
}

/// Open the journal and run the window until it closes.
///
/// A library function rather than `main` because iOS and Android start the app
/// through the entry point the attribute generates, not through a binary.
///
/// # Panics
/// If the window cannot start at all; there is nothing to show an error in.
// Long because it lists every command the window can call, one per line.
#[allow(clippy::too_many_lines)]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            // Ours at info, everybody else's at warn. A media decoder narrates
            // every atom of a container it does not like, and a corrupt mp4
            // would otherwise fill somebody's terminal with a library's
            // internal monologue. RUST_LOG still overrides all of it.
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,tungstate=info".into()),
        )
        .init();

    // Desktop opens the journal before the window, so a failure is reported
    // before anything is drawn. A phone only learns where its folders are
    // once Tauri is running, so it opens the journal in `setup` instead.
    #[cfg(desktop)]
    let journal = match open_journal() {
        Ok(journal) => journal,
        Err(error) => {
            // No journal means no history and no crash recovery, so there is
            // nothing safe to do. Fail loudly, in a dialog as well as on the
            // terminal, rather than half-working.
            eprintln!("tungstate could not open its journal: {}", describe(&error));
            show_startup_problem(&startup_problem(&error));
            std::process::exit(1);
        }
    };

    let watcher: Arc<watching::Watching> = Arc::default();

    let builder = tauri::Builder::default()
        // Small pictures reach the window over their own scheme rather than
        // inside a command's answer: fifty photographs as base64 is most of a
        // megabyte of JSON on every redraw, and this is a file on disk being
        // asked for by name. Read through the app's state because a phone
        // only has its cache folder once `setup` has run.
        //
        // `/f?p=…` is a picture of any file, made on demand, which can take a
        // network read; it is answered on a blocking thread so the window's
        // own thread never waits on a NAS.
        .register_asynchronous_uri_scheme_protocol("thumb", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_owned();
            let query = request.uri().query().map(str::to_owned);
            tauri::async_runtime::spawn_blocking(move || {
                let response = if let ("/f", Some(query)) = (path.as_str(), query) {
                    previews::serve(&app, &query)
                } else {
                    let state = app.try_state::<App>();
                    serve_picture(state.as_ref().and_then(|app| app.thumbs.as_ref()), &path)
                };
                responder.respond(response);
            });
        })
        // Deliberately no close handler. The window and the run are the same
        // thing until slice 10 puts the engine in a daemon, and pretending
        // otherwise — hiding the window so a drain continues invisibly — buys
        // a half-daemon with no way back on a platform without a dock icon.
        // Closing stops the drain, which is safe: the operation stays
        // `intended`, and the next launch offers to finish or clear it.
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_photos::init())
        .plugin(tauri_plugin_purchases::init());
    // Updates come from the latest tagged release, signed by a key whose
    // public half is in tauri.conf.json; the window asks before any. Phones
    // are updated by their store, which forbids an app replacing itself.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());
    #[cfg(desktop)]
    let builder = builder.manage(new_app(journal, Arc::clone(&watcher)));
    builder
        .setup(move |app| {
            #[cfg(mobile)]
            {
                let paths = app.path();
                // Set once, before anything opens the journal; a second
                // `setup` cannot happen, so a failed `set` cannot either.
                let _ = PHONE_DIRS.set(PhoneDirs {
                    data: paths.app_data_dir()?,
                    cache: paths.app_cache_dir()?,
                });
                app.manage(new_app(open_journal()?, Arc::clone(&watcher)));
            }
            let handle = app.handle().clone();
            app.state::<App>()
                .paid
                .install(entitlement::store_for(&handle));
            // Asked off the main thread: the store answers on it.
            std::thread::spawn(move || {
                let state = handle.state::<App>();
                if let Err(error) = state.paid.refresh(&state.journal) {
                    tracing::warn!(%error, "the store could not be asked at launch");
                }
            });
            begin_watching_if_wanted(&app.handle().clone(), &watcher);
            following::restart(app.handle());
            smart::opened(app.handle());
            Ok(())
        })
        // Smart search reads while the app is open; a run started by hand
        // carries on behind the lock screen, the rest stop with the app.
        .on_window_event(|window, event| {
            #[cfg(mobile)]
            match event {
                tauri::WindowEvent::Suspended => smart::suspended(window.app_handle()),
                tauri::WindowEvent::Resumed => smart::resumed(window.app_handle()),
                _ => {}
            }
            #[cfg(desktop)]
            let _ = (window, event);
        })
        .invoke_handler(tauri::generate_handler![
            network::discover,
            search::index_state,
            search::index_refresh,
            search::find_names,
            search::find_looks,
            search::photo_groups,
            search::photo_group,
            search::map_folder,
            smart::smart_state,
            smart::smart_switch,
            smart::smart_looks,
            smart::smart_wifi_only,
            smart::smart_build,
            smart::smart_pause,
            smart::smart_remove,
            smart::smart_remove_looks,
            previews::fetch_copy,
            network::connection_shares,
            freeup::free_up_start,
            freeup::free_up_findings,
            volumes::volumes,
            fileops::make_folder,
            fileops::rename_entry,
            fileops::delete_entries,
            fileops::clear_files,
            freeup::free_up_stop,
            freeup::free_up_clear,
            tools::photo_tools_start,
            tools::photo_tools_answer,
            tools::photo_tools_stop,
            tools::photo_tools_status,
            tools::photo_tools_replace,
            unlock_status,
            start_trial,
            buy_tungstate,
            restore_purchases,
            transfer_queue,
            remove_from_queue,
            settings_problems,
            test_settings,
            settings_folders,
            trust_server,
            connection_uses,
            governed,
            govern_folder,
            forget_folder,
            layouts,
            give_rules,
            folder_has_rules,
            learn_folder,
            compare_folder,
            rules_text,
            folder_preview,
            tidy_folder,
            put_back,
            pick_folder,
            find_duplicates,
            stop_finding_duplicates,
            recent_scans,
            past_tidies,
            past_cleanups,
            list_syncs,
            make_sync,
            change_sync,
            add_sync_member,
            remove_sync_member,
            remove_sync,
            preview_sync,
            run_sync,
            stop_sync,
            past_syncs,
            put_back_sync,
            following_state,
            resume_following,
            ready_to_restart,
            not_restarting,
            undo_duplicates,
            watch_state,
            set_watching,
            clear_duplicates,
            duplicate_action,
            set_duplicate_action,
            list_links,
            create_link,
            run_link,
            remove_link,
            set_at_once,
            archives,
            reset_storage,
            restore_archive,
            forget_archive,
            export_storage,
            import_storage,
            pick_save_file,
            pick_open_file,
            browse,
            places,
            last_panes,
            remember_panes,
            start_transfer,
            preview_transfer,
            preview_link,
            cancel_run,
            stop_now,
            resolve_conflict,
            resolve_identical,
            history,
            whereis,
            recent,
            quarantined,
            interrupted,
            resume_interrupted,
            transfer_ledger,
            discard_interrupted,
            list_connections,
            add_connection,
            update_connection,
            set_connection_password,
            test_connection,
            remove_connection,
        ])
        .run(tauri::generate_context!())
        .expect("the window could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_journal_from_a_newer_version_asks_for_the_update_instead_of_vanishing() {
        let problem = startup_problem(&JournalError::TooNew {
            found: 15,
            known: 14,
        });

        assert!(problem.offer_download);
        assert_eq!(problem.title, "Tungstate needs updating");
        assert!(problem.detail.contains(LATEST_RELEASE));
        assert!(problem.detail.contains("Nothing has been changed"));
    }

    #[test]
    fn any_other_journal_failure_says_why_and_offers_no_download() {
        let problem = startup_problem(&JournalError::NoStateDir);

        assert!(!problem.offer_download);
        assert_eq!(problem.title, "Tungstate couldn't open its history");
        assert!(
            problem
                .detail
                .starts_with(&JournalError::NoStateDir.to_string())
        );
    }

    /// A form for a folder on this machine: it lists the way a server does,
    /// through the same factory, without one.
    fn here() -> ConnectionForm {
        ConnectionForm {
            name: "here".to_string(),
            scheme: "fs".to_string(),
            host: None,
            port: None,
            username: None,
            root: String::new(),
            options: BTreeMap::new(),
        }
    }

    #[test]
    fn choosing_a_folder_lists_only_folders_in_name_order() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["photos", "Backups", "music"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();

        let got = settings_folders(here(), None, dir.path().display().to_string()).unwrap();

        assert_eq!(got, ["Backups", "music", "photos"]);
    }

    #[test]
    fn choosing_a_folder_that_is_not_there_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone").display().to_string();

        assert!(settings_folders(here(), None, gone).is_err());
    }

    fn leg(source: &str, destination: &str) -> Leg {
        Leg {
            source: source.to_string(),
            destination: destination.to_string(),
            names: vec!["a.mp4".to_string()],
        }
    }

    fn request(legs: Vec<Leg>) -> TransferRequest {
        TransferRequest {
            legs,
            source_policy: "delete".to_string(),
            verify: "hash".to_string(),
            on_conflict: "quarantine".to_string(),
            order: None,
            cooldown_secs: None,
            save_as: None,
        }
    }

    /// Both ends on this machine, which is what every path-containment case
    /// below is about. Built by hand rather than through `resolve_route`: that
    /// one needs a journal, and none of these rules do.
    fn local(leg: &Leg) -> Route {
        Route {
            source: Endpoint::local(&leg.source),
            destination: Endpoint::local(&leg.destination),
            destination_scheme: None,
        }
    }

    /// A connection id nothing looks up. Only its identity matters here: what
    /// the guard compares is whether two ends are in the *same* place.
    fn place(n: i64) -> tungstate_journal::ConnectionId {
        tungstate_journal::ConnectionId(n)
    }

    #[test]
    fn an_ordinary_transfer_is_accepted() {
        let r = request(vec![leg("/tmp/from", "/tmp/to")]);
        assert!(plan_transfer(&r, &r.legs[0], local(&r.legs[0])).is_ok());
    }

    #[test]
    fn a_folder_cannot_drain_into_itself() {
        // Either nesting direction feeds the walk its own output.
        for (from, to) in [
            ("/tmp/videos", "/tmp/videos"),
            ("/tmp/videos", "/tmp/videos/archive"),
            ("/tmp/videos/archive", "/tmp/videos"),
        ] {
            let r = request(vec![leg(from, to)]);
            assert!(
                plan_transfer(&r, &r.legs[0], local(&r.legs[0])).is_err(),
                "`{from}` -> `{to}` should have been refused"
            );
        }
    }

    #[test]
    fn a_sibling_with_a_shared_prefix_is_still_fine() {
        // starts_with on paths compares components, so `videos-old` is not
        // inside `videos`. A naive string prefix check would refuse this.
        let r = request(vec![leg("/tmp/videos", "/tmp/videos-old")]);
        assert!(plan_transfer(&r, &r.legs[0], local(&r.legs[0])).is_ok());
    }

    #[test]
    fn an_empty_selection_is_refused() {
        let mut r = request(vec![leg("/tmp/from", "/tmp/to")]);
        r.legs[0].names.clear();
        assert!(plan_transfer(&r, &r.legs[0], local(&r.legs[0])).is_err());
    }

    #[test]
    fn unknown_settings_are_refused_rather_than_guessed() {
        let mut r = request(vec![leg("/tmp/from", "/tmp/to")]);
        r.source_policy = "obliterate".to_string();
        assert!(plan_transfer(&r, &r.legs[0], local(&r.legs[0])).is_err());

        let mut r = request(vec![leg("/tmp/from", "/tmp/to")]);
        r.verify = "vibes".to_string();
        assert!(plan_transfer(&r, &r.legs[0], local(&r.legs[0])).is_err());
    }

    #[test]
    fn both_legs_of_an_exchange_are_validated() {
        // A bad second leg must be caught before the first creates anything.
        let r = request(vec![
            leg("/tmp/left", "/tmp/right"),
            leg("/tmp/right", "/tmp/right/inside"),
        ]);
        assert!(plan_transfer(&r, &r.legs[0], local(&r.legs[0])).is_ok());
        assert!(plan_transfer(&r, &r.legs[1], local(&r.legs[1])).is_err());
    }

    #[test]
    fn two_different_places_are_never_nested_in_each_other() {
        // `inbox` on the NAS is not inside `/Users/me/inbox`, and path
        // containment cannot tell. Refusing this pair would block the drain
        // the whole program exists for.
        let r = request(vec![leg("nas:inbox", "/Users/me/inbox")]);
        let route = Route {
            source: Endpoint::remote(place(1), "inbox"),
            destination: Endpoint::local("/Users/me/inbox"),
            destination_scheme: None,
        };
        assert!(plan_transfer(&r, &r.legs[0], route).is_ok());
    }

    #[test]
    fn one_place_can_still_drain_into_itself() {
        // The other half of the same rule: within one connection, containment
        // means exactly what it means locally.
        let r = request(vec![leg("nas:inbox", "nas:inbox/2026")]);
        let route = Route {
            source: Endpoint::remote(place(1), "inbox"),
            destination: Endpoint::remote(place(1), "inbox/2026"),
            destination_scheme: Some(Scheme::Ftp),
        };
        assert!(plan_transfer(&r, &r.legs[0], route).is_err());
    }

    #[test]
    fn originals_on_a_connection_cannot_go_to_the_trash() {
        // This desktop's trash knows nothing about a NAS, and there is no
        // remote trash yet. Said while the dialog is open, not at the first
        // file.
        let mut r = request(vec![leg("nas:inbox", "/Users/me/inbox")]);
        r.source_policy = "trash".to_string();
        let route = Route {
            source: Endpoint::remote(place(1), "inbox"),
            destination: Endpoint::local("/Users/me/inbox"),
            destination_scheme: None,
        };
        assert!(plan_transfer(&r, &r.legs[0], route).is_err());

        // The same policy with a local source is the ordinary case.
        let r = request(vec![leg("/Users/me/inbox", "nas:inbox")]);
        let route = Route {
            source: Endpoint::local("/Users/me/inbox"),
            destination: Endpoint::remote(place(1), "inbox"),
            destination_scheme: Some(Scheme::Ftp),
        };
        assert!(plan_transfer(&r, &r.legs[0], route).is_ok());
    }

    #[test]
    fn replace_is_refused_where_nothing_can_be_moved_aside() {
        // Replace keeps the file already there by renaming it first, and FTP
        // gives us no rename. The CLI refuses this at link creation; so does
        // the window, or the two surfaces disagree about the same link.
        let mut r = request(vec![leg("/Users/me/inbox", "nas:inbox")]);
        r.on_conflict = "replace".to_string();
        let route = Route {
            source: Endpoint::local("/Users/me/inbox"),
            destination: Endpoint::remote(place(1), "inbox"),
            destination_scheme: Some(Scheme::Ftp),
        };
        assert!(plan_transfer(&r, &r.legs[0], route).is_err());

        // A destination that can rename takes it.
        let route = Route {
            source: Endpoint::local("/Users/me/inbox"),
            destination: Endpoint::remote(place(1), "inbox"),
            destination_scheme: Some(Scheme::Fs),
        };
        assert!(plan_transfer(&r, &r.legs[0], route).is_ok());
    }

    /// A journal with one `fs` connection rooted at a real directory.
    ///
    /// `fs` because it is the scheme that needs no password: the whole point is
    /// to walk a *connection* rather than a local path, and no test in this
    /// workspace may touch the developer's keychain.
    fn journal_over(root: &std::path::Path) -> Journal {
        let journal = Journal::open_in_memory().unwrap();
        journal
            .create_connection(&tungstate_journal::NewConnection {
                name: "nas".to_string(),
                scheme: Scheme::Fs,
                host: None,
                port: None,
                username: None,
                root: root.display().to_string(),
                options: BTreeMap::new(),
            })
            .unwrap();
        journal
    }

    #[test]
    fn a_connection_root_lists_its_children_as_connection_paths() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("inbox")).unwrap();
        std::fs::write(home.path().join("a.mp4"), b"x").unwrap();
        let journal = journal_over(home.path());

        let listing = listing_for("nas:", false, &journal).unwrap();

        assert_eq!(listing.path, "nas:", "the root writes as a bare name");
        assert_eq!(
            listing.parent, None,
            "there is nothing above a connection's root, so Up is disabled"
        );
        // Folders first, then by name — and every child is a location the
        // pane can be handed straight back.
        let paths: Vec<&str> = listing.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["nas:inbox", "nas:a.mp4"]);
    }

    #[test]
    fn walking_into_a_connection_and_back_out_again_round_trips() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("inbox/2026")).unwrap();
        std::fs::write(home.path().join("inbox/2026/holiday.mp4"), b"x").unwrap();
        let journal = journal_over(home.path());

        // Down two levels, taking each child's own path as the next location,
        // which is exactly what a double-click in the pane does.
        let first_child = |at: &str| {
            listing_for(at, false, &journal).unwrap().entries[0]
                .path
                .clone()
        };
        let inbox = first_child("nas:");
        assert_eq!(inbox, "nas:inbox");
        let year = first_child(&inbox);
        assert_eq!(year, "nas:inbox/2026");

        let deep = listing_for(&year, false, &journal).unwrap();
        assert_eq!(deep.entries[0].path, "nas:inbox/2026/holiday.mp4");

        // And back up, one Up-button click at a time, to the root and no
        // further.
        assert_eq!(deep.parent.as_deref(), Some("nas:inbox"));
        let up = listing_for(deep.parent.as_deref().unwrap(), false, &journal).unwrap();
        assert_eq!(up.parent.as_deref(), Some("nas:"));
        assert_eq!(listing_for("nas:", false, &journal).unwrap().parent, None);
    }

    #[test]
    fn hidden_files_are_listed_only_when_asked_for() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(".nomedia"), b"").unwrap();
        std::fs::write(home.path().join("a.jpg"), b"x").unwrap();
        let journal = Journal::open_in_memory().unwrap();
        let at = home.path().display().to_string();

        let names = |hidden| -> Vec<String> {
            listing_for(&at, hidden, &journal)
                .unwrap()
                .entries
                .into_iter()
                .map(|e| e.name)
                .collect()
        };
        assert_eq!(names(false), ["a.jpg"]);
        assert_eq!(names(true), [".nomedia", "a.jpg"]);
    }

    #[test]
    fn a_local_pane_still_lists_native_paths() {
        // The other half: nothing about this slice may change what a local
        // pane shows, and a local child must read the way this machine spells
        // a path.
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("a.mp4"), b"x").unwrap();
        let journal = Journal::open_in_memory().unwrap();

        let listing = listing_for(&home.path().display().to_string(), false, &journal).unwrap();
        assert_eq!(
            listing.entries[0].path,
            home.path().join("a.mp4").display().to_string()
        );
        assert!(listing.parent.is_some(), "a temp dir has a parent");
    }

    #[test]
    fn a_past_run_is_named_the_way_its_folder_is_named_on_screen() {
        // A governed folder keeps the name it was given; a folder only ever
        // scanned for duplicates has none, so it is called by its last part.
        let journal = Journal::open_in_memory().unwrap();
        journal.add_folder("/home/me/dl", "Downloads").unwrap();
        journal
            .begin_plan_for("/home/me/dl", "s", None, true, Some(Purpose::Tidy))
            .unwrap();
        journal
            .begin_plan_for("/home/me/Pictures", "s", None, true, Some(Purpose::Tidy))
            .unwrap();

        let names: Vec<String> = past_for(&journal, Purpose::Tidy)
            .unwrap()
            .into_iter()
            .map(|past| past.name)
            .collect();
        assert_eq!(names, ["Pictures", "Downloads"], "newest first");
        assert!(past_for(&journal, Purpose::Duplicates).unwrap().is_empty());
    }

    #[test]
    fn a_remembered_folder_that_was_deleted_opens_at_its_parent() {
        // The pane used to open on "No such file or directory".
        let home = tempfile::tempdir().unwrap();
        let gone = home.path().join("ChatExport").join("video_files");
        let journal = Journal::open_in_memory().unwrap();

        assert_eq!(
            still_open(&gone.display().to_string(), &journal),
            Some(home.path().display().to_string())
        );
        assert_eq!(
            still_open(&home.path().display().to_string(), &journal),
            Some(home.path().display().to_string()),
            "a folder that is still there is left alone"
        );
    }

    #[test]
    fn a_remembered_connection_this_journal_does_not_have_is_dropped() {
        // Another journal's connection, or one since removed. Dropped, so the
        // pane opens on its ordinary default rather than on an error.
        let journal = Journal::open_in_memory().unwrap();
        assert_eq!(still_open("Area51:media", &journal), None);
    }

    #[test]
    fn browsing_a_connection_that_does_not_exist_says_which_one() {
        // The typo case. Answering with an empty listing, or with a local
        // directory literally named `nsa:inbox`, would both be worse than
        // saying the name is unknown.
        let journal = Journal::open_in_memory().unwrap();
        let error = listing_for("nsa:inbox", false, &journal).unwrap_err();
        assert!(error.contains("nsa"), "the message names the typo: {error}");
    }

    #[test]
    fn a_name_ticked_on_both_sides_is_reported() {
        // It would clash in both directions, and resolving it twice is rarely
        // what anyone meant.
        let mut r = request(vec![
            leg("/tmp/left", "/tmp/right"),
            leg("/tmp/right", "/tmp/left"),
        ]);
        r.legs[0].names = vec!["shared.mp4".into(), "onlyleft.mp4".into()];
        r.legs[1].names = vec!["shared.mp4".into(), "onlyright.mp4".into()];

        assert_eq!(overlapping_names(&r.legs), vec!["shared.mp4".to_string()]);
    }

    #[test]
    fn one_direction_has_nothing_to_overlap_with() {
        let r = request(vec![leg("/tmp/left", "/tmp/right")]);
        assert_eq!(overlapping_names(&r.legs), [] as [std::string::String; 0]);
    }

    // ---------------------------------------------------------------------
    // RunQueue: adding work to a transfer that is already going

    #[test]
    fn the_first_submission_starts_a_worker_and_later_ones_do_not() {
        let queue = RunQueue::new();
        assert!(
            queue.submit(["a"]),
            "nobody is running, so somebody must start"
        );
        assert!(
            !queue.submit(["b"]),
            "a worker exists, so a second one would race it over the same files"
        );
        assert_eq!(queue.waiting(), 2);

        assert_eq!(queue.next(), Some("a"));
        assert_eq!(queue.next(), Some("b"));
        // Draining is what ends the worker, and only then may one start again.
        assert_eq!(queue.next(), None);
        assert!(queue.submit(["c"]));
    }

    #[test]
    fn work_added_while_the_worker_is_mid_run_is_picked_up_without_a_new_worker() {
        let queue = RunQueue::new();
        assert!(queue.submit(["a"]));
        let first = queue.next();
        assert_eq!(first, Some("a"));

        // The worker is between files here: it has taken one and not yet asked
        // for another. This is the whole feature.
        assert!(!queue.submit(["b"]), "the running worker should take it");
        assert_eq!(queue.next(), Some("b"));
    }

    #[test]
    fn a_stop_empties_the_queue_but_leaves_the_worker_to_finish_reporting() {
        let queue = RunQueue::new();
        queue.submit(["a", "b", "c"]);
        assert_eq!(queue.next(), Some("a"));
        queue.clear();
        assert_eq!(queue.waiting(), 0);
        // Still the worker until it says otherwise, so a Move arriving now
        // does not start a second one alongside the one winding down.
        assert!(!queue.submit(["d"]));
    }

    #[test]
    fn the_waiting_list_is_in_the_order_things_will_run() {
        let queue = RunQueue::new();
        queue.submit(["a", "b", "c"]);
        assert_eq!(queue.waiting_list(), ["a", "b", "c"]);
        assert_eq!(queue.next(), Some("a"));
        // The one taken is running, not waiting.
        assert_eq!(queue.waiting_list(), ["b", "c"]);
    }

    #[test]
    fn a_waiting_transfer_can_be_taken_out_and_the_rest_keep_their_order() {
        let queue = RunQueue::new();
        queue.submit(["a", "b", "c", "d"]);
        assert_eq!(queue.next(), Some("a"));

        assert_eq!(queue.remove(|item| *item == "c"), Some("c"));
        assert_eq!(queue.waiting_list(), ["b", "d"]);
        // Already running, or never there: nothing to take out.
        assert_eq!(queue.remove(|item| *item == "a"), None);
        assert_eq!(queue.remove(|item| *item == "z"), None);

        assert_eq!(queue.next(), Some("b"));
        assert_eq!(queue.next(), Some("d"));
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn taking_out_the_last_waiting_transfer_leaves_the_worker_to_finish() {
        // Removing is not stopping: the worker still owns the queue until it
        // finds it empty, so a Move arriving now does not start a second one.
        let queue = RunQueue::new();
        queue.submit(["a", "b"]);
        assert_eq!(queue.next(), Some("a"));
        assert_eq!(queue.remove(|item| *item == "b"), Some("b"));
        assert!(!queue.submit(["c"]));
        assert_eq!(queue.next(), Some("c"));
    }

    #[test]
    fn standing_down_leaves_the_work_for_whoever_comes_next() {
        // The panic path. Losing the queue would be worse than running it
        // late, and the flag has to clear or the window refuses everything
        // for the rest of the session.
        let queue = RunQueue::new();
        queue.submit(["a", "b"]);
        queue.next();
        queue.stand_down();

        assert_eq!(queue.waiting(), 1);
        assert!(queue.submit(["c"]), "a new worker is needed");
        assert_eq!(queue.next(), Some("b"));
        assert_eq!(queue.next(), Some("c"));
    }

    #[test]
    fn a_run_that_claims_the_queue_keeps_others_out_until_it_stands_down() {
        // What keeping a sync in step does: it runs on its own thread, so it
        // claims the queue rather than queueing work for a worker.
        let queue: RunQueue<u8> = RunQueue::new();
        assert!(queue.claim());
        assert!(!queue.claim(), "a second claim is refused");
        assert!(
            !queue.submit([1]),
            "a pressed run waits rather than starting a worker"
        );
        queue.stand_down();
        assert!(queue.claim(), "free again once it stands down");
    }

    #[test]
    fn an_update_waits_while_a_transfer_or_a_sync_is_writing() {
        let transfers: RunQueue<u8> = RunQueue::new();
        let syncs: RunQueue<u8> = RunQueue::new();
        assert_eq!(blocker(&transfers, &syncs), None);
        // A sync kept in step claims the queue rather than submitting to it.
        assert!(syncs.claim());
        assert_eq!(blocker(&transfers, &syncs), Some(Blocker::Sync));
        assert!(transfers.submit([1]));
        assert_eq!(blocker(&transfers, &syncs), Some(Blocker::Transfer));
        assert_eq!(transfers.next(), Some(1));
        assert_eq!(transfers.next(), None);
        syncs.stand_down();
        assert_eq!(blocker(&transfers, &syncs), None, "free once both are done");
    }

    #[test]
    fn no_submission_is_ever_accepted_by_nobody() {
        // The race the lock exists for. A worker deciding it is finished and a
        // submission deciding somebody is already running must never both
        // conclude "not my problem", or that work sits there for ever.
        //
        // Run as a real contest rather than as an argument: submitters hammer
        // a worker that is constantly draining to empty, and every item has to
        // come out exactly once.
        const SUBMITTERS: usize = 4;
        const EACH: usize = 250;

        let queue: Arc<RunQueue<usize>> = Arc::new(RunQueue::new());
        let taken = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new(AtomicBool::new(false));

        std::thread::scope(|scope| {
            for worker in 0..SUBMITTERS {
                let queue = Arc::clone(&queue);
                let taken = Arc::clone(&taken);
                let done = Arc::clone(&done);
                scope.spawn(move || {
                    for i in 0..EACH {
                        let item = worker * EACH + i;
                        if queue.submit([item]) {
                            // We are the worker. Drain until empty, exactly as
                            // the real one does, then stop being the worker.
                            while let Some(got) = queue.next() {
                                lock(&taken).push(got);
                            }
                        }
                    }
                    if worker == 0 {
                        done.store(true, Ordering::SeqCst);
                    }
                });
            }
        });

        // Whatever the interleaving left behind belongs to nobody now, so
        // drain it the way a fresh submission would.
        if queue.submit(std::iter::empty()) {
            while let Some(got) = queue.next() {
                lock(&taken).push(got);
            }
        }
        assert!(done.load(Ordering::SeqCst));

        let mut got = lock(&taken).clone();
        got.sort_unstable();
        let expected: Vec<usize> = (0..SUBMITTERS * EACH).collect();
        assert_eq!(got, expected, "every submission must be taken exactly once");
    }
}
