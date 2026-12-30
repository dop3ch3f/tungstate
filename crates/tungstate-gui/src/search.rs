//! Find any file on the phone by name, from Files home.
//!
//! The index is fed from Android's own media index, which already knows
//! every file and folder in shared storage: reading it is seconds, where
//! walking the disk through Android's storage layer is minutes. Android 11
//! and later number every change, so after the first read only what changed
//! is read again. Deleted files leave no row to read, so a refresh also
//! asks for every id still there and drops the rest.
//!
//! Only while the app is open, and only when asked: the window refreshes
//! when Files home or a search opens, never on a timer.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tungstate_index::{Ask, Hit, KINDS, Kind, MOST, NameIndex, Order, Share};

use crate::{App, smart};

/// Two refreshes closer together than this are one: opening Files home and
/// then a search should not read the phone twice.
const QUIET: Duration = Duration::from_secs(30);

/// The search index and whether it is being filled.
pub(crate) struct Search {
    /// `None` when the cache folder could not hold it; search then says so.
    index: Option<NameIndex>,
    building: AtomicBool,
    /// Names read so far in the refresh under way, for "Reading names…".
    read: AtomicUsize,
    last: Mutex<Option<Instant>>,
}

impl Search {
    /// Opens the index in `cache`. One that will not open is deleted and
    /// started again: it is only ever a copy of what is on the disk.
    pub(crate) fn open(cache: Option<&Path>) -> Self {
        let index = cache.and_then(|dir| {
            let path = dir.join("names.db");
            NameIndex::open(&path).ok().or_else(|| {
                let _ = std::fs::remove_file(&path);
                NameIndex::open(&path)
                    .inspect_err(|error| tracing::warn!(%error, "search index unavailable"))
                    .ok()
            })
        });
        Self {
            index,
            building: AtomicBool::new(false),
            read: AtomicUsize::new(0),
            last: Mutex::new(None),
        }
    }

    fn state(&self, words: bool, looks: bool) -> IndexState {
        IndexState {
            files: self.index.as_ref().and_then(|i| i.len().ok()).unwrap_or(0),
            building: self.building.load(Ordering::Acquire),
            read: self.read.load(Ordering::Relaxed),
            words,
            looks,
        }
    }
}

fn state_of(app: &App) -> IndexState {
    app.search.state(smart::is_on(app), smart::looks_on(app))
}

/// How the index stands, for the search window's waiting line.
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct IndexState {
    files: usize,
    building: bool,
    read: usize,
    /// Smart search is on, so a search also looks inside photos and
    /// documents.
    words: bool,
    /// Finding photos by what they show is on, so a search also asks
    /// `find_looks`.
    looks: bool,
}

/// One match, shaped as a file window's entry.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Match {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    modified: Option<i64>,
    /// For a file found by the words inside it: the words around the match,
    /// each matched word between `tungstate_smart::MARK`s.
    #[serde(skip_serializing_if = "Option::is_none")]
    snippet: Option<String>,
}

impl Match {
    fn new(hit: Hit, snippet: Option<String>) -> Self {
        Self {
            name: hit.name,
            path: hit.path,
            is_dir: hit.folder,
            size: hit.size,
            modified: hit.modified,
            snippet,
        }
    }
}

/// The first matches and how many there are in all.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Matches {
    total: usize,
    entries: Vec<Match>,
}

#[tauri::command]
pub(crate) fn index_state(state: State<'_, App>) -> IndexState {
    state_of(&state)
}

/// Brings the index up to date in the background, unless it is already
/// doing so or did moments ago. Progress arrives as `index://progress`.
#[tauri::command]
pub(crate) fn index_refresh(app: AppHandle, state: State<'_, App>) -> IndexState {
    let search = &state.search;
    let due = {
        let mut last = search
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let due = last.is_none_or(|at| at.elapsed() >= QUIET);
        if due {
            *last = Some(Instant::now());
        }
        due
    };
    // `swap` makes the check and the claim one step, so two windows asking
    // at once start one refresh.
    if search.index.is_some() && due && !search.building.swap(true, Ordering::AcqRel) {
        search.read.store(0, Ordering::Relaxed);
        std::thread::spawn(move || {
            let state = app.state::<App>();
            let search = &state.search;
            if let Some(index) = &search.index
                && let Err(error) = refresh(&app, index, &search.read)
            {
                tracing::warn!(%error, "the search index could not be brought up to date");
            }
            search.building.store(false, Ordering::Release);
            let _ = app.emit("index://progress", state_of(&state));
        });
    }
    state_of(&state)
}

/// Brings the index up to date and waits for it, for smart search, which
/// reads the pictures it lists. Waits out a refresh already under way
/// rather than starting a second. Answers whether it is now complete.
pub(crate) fn bring_up_to_date(app: &AppHandle) -> bool {
    let state = app.state::<App>();
    let search = &state.search;
    let Some(index) = &search.index else {
        return false;
    };
    while search.building.swap(true, Ordering::AcqRel) {
        std::thread::sleep(Duration::from_millis(200));
    }
    search.read.store(0, Ordering::Relaxed);
    let done = refresh(app, index, &search.read)
        .inspect_err(|error| {
            tracing::warn!(%error, "the search index could not be brought up to date");
        })
        .is_ok();
    *search
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
    search.building.store(false, Ordering::Release);
    let _ = app.emit("index://progress", state_of(&state));
    done
}

/// Every file of `kind` the name index lists that `keep` accepts by name,
/// for smart search to read.
pub(crate) fn files_of(
    app: &AppHandle,
    kind: Kind,
    keep: impl Fn(&str) -> bool,
) -> Result<Vec<tungstate_smart::Item>, String> {
    let state = app.state::<App>();
    let index = state
        .search
        .index
        .as_ref()
        .ok_or("Smart search needs the file index, and there was no room for it.")?;
    Ok(index
        .files_of(kind)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|hit| keep(&hit.name))
        .map(|hit| tungstate_smart::Item {
            path: hit.path,
            size: hit.size,
            modified: hit.modified,
        })
        .collect())
}

#[tauri::command(async)]
pub(crate) fn find_names(
    query: String,
    hidden: bool,
    order: String,
    state: State<'_, App>,
) -> Result<Matches, String> {
    let index = state
        .search
        .index
        .as_ref()
        .ok_or("Search isn't available: there was no room for its index.")?;
    let order = Order::parse(&order);
    let named = index
        .find(&Ask {
            query: &query,
            hidden,
            order,
            most: MOST,
        })
        .map_err(|e| e.to_string())?;
    let mut total = named.total;
    let mut found: Vec<(Hit, Option<String>)> =
        named.hits.into_iter().map(|hit| (hit, None)).collect();

    // Files whose words match, once smart search is on. One found by its
    // name is listed once, as a name match.
    if let Some(read) = state.smart.find_words(&state, &query, MOST) {
        let by_name: HashSet<&str> = found.iter().map(|(hit, _)| hit.path.as_str()).collect();
        let fresh: Vec<&str> = read
            .hits
            .iter()
            .map(|hit| hit.path.as_str())
            .filter(|path| !by_name.contains(path))
            .collect();
        let mut snippets: HashMap<&str, &str> = read
            .hits
            .iter()
            .map(|hit| (hit.path.as_str(), hit.snippet.as_str()))
            .collect();
        // Through the name index, so a file deleted or hidden since it was
        // read stays out, and the window gets its size and time as they are.
        let shown = index.at_paths(&fresh, hidden).map_err(|e| e.to_string())?;
        // Exact unless there were more than a thousand: those past it can't be
        // checked against the names without reading them all.
        total += read.total - (read.hits.len() - shown.len());
        let with_words: Vec<(Hit, Option<String>)> = shown
            .into_iter()
            .map(|hit| {
                let snippet = snippets.remove(hit.path.as_str()).map(String::from);
                (hit, snippet)
            })
            .collect();
        found.extend(with_words);
        if found.len() > MOST {
            found.sort_by(|(a, _), (b, _)| order.compare(a, b));
            found.truncate(MOST);
        }
    }
    Ok(Matches {
        total,
        entries: found
            .into_iter()
            .map(|(hit, snippet)| Match::new(hit, snippet))
            .collect(),
    })
}

/// Photos shown in the row above a search's results: a row's worth of
/// scrolling, past which the matches are mostly weak.
const LOOKS_MOST: usize = 24;

/// Photos that show what `query` describes, best first, for the row above
/// the results. Empty while finding photos by what they show is off or has
/// nothing to compare yet. Its own command, so the name list never waits on
/// the photo model.
#[tauri::command(async)]
pub(crate) fn find_looks(
    query: String,
    hidden: bool,
    state: State<'_, App>,
) -> Result<Vec<Match>, String> {
    let index = state
        .search
        .index
        .as_ref()
        .ok_or("Search isn't available: there was no room for its index.")?;
    let Some(hits) = state.smart.find_looks(&state, &query, LOOKS_MOST) else {
        return Ok(Vec::new());
    };
    let paths: Vec<&str> = hits.iter().map(|hit| hit.path.as_str()).collect();
    // As with words: a photo deleted or hidden since stays out.
    Ok(index
        .at_paths(&paths, hidden)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|hit| Match::new(hit, None))
        .collect())
}

/// One group of photos, for its tile on Files home.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PhotoGroup {
    /// `pets`, `food`…
    key: &'static str,
    /// How many photos are in it.
    count: usize,
    /// The photo that shows it most clearly, for the tile.
    cover: String,
}

/// The groups photos fall into by what they show, each with a count and a
/// cover; only groups with photos, in a fixed order. Empty while finding
/// photos by what they show is off.
#[tauri::command(async)]
pub(crate) fn photo_groups(state: State<'_, App>) -> Vec<PhotoGroup> {
    let Some(shown) = state.smart.shown(&state) else {
        return Vec::new();
    };
    tungstate_smart::Group::ALL
        .into_iter()
        .filter_map(|group| {
            let of = shown.iter().filter(|s| s.group == group);
            let count = of.clone().count();
            let cover = of.max_by(|a, b| a.score.total_cmp(&b.score))?;
            Some(PhotoGroup {
                key: group.key(),
                count,
                cover: cover.path.clone(),
            })
        })
        .collect()
}

/// The photos in one group, clearest first.
#[tauri::command(async)]
pub(crate) fn photo_group(
    key: String,
    hidden: bool,
    state: State<'_, App>,
) -> Result<Vec<Match>, String> {
    let index = state
        .search
        .index
        .as_ref()
        .ok_or("Search isn't available: there was no room for its index.")?;
    let group = tungstate_smart::Group::from_key(&key).ok_or("There's no such group.")?;
    let Some(shown) = state.smart.shown(&state) else {
        return Ok(Vec::new());
    };
    let mut of: Vec<&tungstate_smart::Shown> = shown.iter().filter(|s| s.group == group).collect();
    of.sort_by(|a, b| b.score.total_cmp(&a.score));
    let paths: Vec<&str> = of.iter().map(|s| s.path.as_str()).collect();
    // A photo deleted since smart search last ran stays out.
    Ok(index
        .at_paths(&paths, hidden)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|hit| Match::new(hit, None))
        .collect())
}

/// The storage map shows this many folders one by one; past it, a tile would
/// be too thin to tap, so the rest are drawn as one.
const MAP_MOST: usize = 40;

/// One block on the storage map.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Block {
    name: String,
    path: String,
    bytes: u64,
    files: u64,
    /// The kind with the most bytes, for the block's colour.
    mostly: &'static str,
    /// Bytes of each kind, by name, for the block's details.
    kinds: Vec<(&'static str, u64)>,
}

impl From<&Share> for Block {
    fn from(share: &Share) -> Self {
        Self {
            name: share.name.clone(),
            path: share.path.clone(),
            bytes: share.bytes,
            files: share.files,
            mostly: share.mostly().name(),
            kinds: KINDS
                .iter()
                .zip(share.kinds)
                .filter(|&(_, bytes)| bytes > 0)
                .map(|(k, bytes)| (k.name(), bytes))
                .collect(),
        }
    }
}

/// A folder on the storage map: its whole, and its parts.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct FolderMap {
    total: Block,
    folders: Vec<Block>,
    loose: Block,
    rest: Block,
    rest_count: usize,
}

/// What `path`'s space is made of, from the name index.
#[tauri::command(async)]
pub(crate) fn map_folder(path: String, state: State<'_, App>) -> Result<FolderMap, String> {
    let index = state
        .search
        .index
        .as_ref()
        .ok_or("The storage map isn't available: there was no room for its index.")?;
    let sizes = index.sizes(&path, MAP_MOST).map_err(|e| e.to_string())?;
    Ok(FolderMap {
        total: Block::from(&sizes.total),
        folders: sizes.folders.iter().map(Block::from).collect(),
        loose: Block::from(&sizes.loose),
        rest: Block::from(&sizes.rest),
        rest_count: sizes.rest_count,
    })
}

/// Reads what changed since the last refresh into the index.
#[cfg(target_os = "android")]
fn refresh(app: &AppHandle, index: &NameIndex, read: &AtomicUsize) -> Result<(), String> {
    use std::collections::HashSet;
    use tauri_plugin_photos::{NamesArgs, PhotosExt};
    use tungstate_index::Named;

    const PAGE: u32 = 2000;
    let photos = app.photos();
    let had = !index.is_empty().map_err(|e| e.to_string())?;
    let mut since: i64 = index
        .marked("generation")
        .map_err(|e| e.to_string())?
        .and_then(|g| g.parse().ok())
        .unwrap_or(-1);
    let mut newest = since;
    let mut after = 0;
    let mut checked_version = false;
    loop {
        let page = photos
            .names(NamesArgs {
                since,
                after,
                limit: PAGE,
            })
            .map_err(|e| e.to_string())?;
        if !checked_version {
            checked_version = true;
            // Android rebuilt its index: every id now names some other file,
            // so start over. The page in hand was filtered by the old
            // numbering and is read again.
            if index
                .marked("version")
                .map_err(|e| e.to_string())?
                .as_deref()
                != Some(&page.version)
            {
                index.clear().map_err(|e| e.to_string())?;
                index
                    .mark("version", &page.version)
                    .map_err(|e| e.to_string())?;
                if since >= 0 {
                    since = -1;
                    newest = -1;
                    continue;
                }
            }
        }
        let Some(last) = page.rows.last() else { break };
        after = last.id;
        let batch: Vec<Named> = page
            .rows
            .iter()
            .map(|r| Named {
                key: r.id.to_string(),
                path: r.path.clone(),
                name: r.name.clone(),
                folder: r.folder,
                size: r.size,
                modified: (r.modified_ms > 0).then_some(r.modified_ms),
            })
            .collect();
        newest = page
            .rows
            .iter()
            .map(|r| r.generation)
            .fold(newest, i64::max);
        index.put(&batch).map_err(|e| e.to_string())?;
        read.fetch_add(batch.len(), Ordering::Relaxed);
        let _ = app.emit("index://progress", state_of(&app.state::<App>()));
        if page.rows.len() < PAGE as usize {
            break;
        }
    }
    // A deleted file leaves no changed row behind; only the ids that are
    // still there can say it went. A first build has nothing to drop.
    if had {
        let alive: HashSet<String> = photos
            .name_ids()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|id| id.to_string())
            .collect();
        index.keep_only(&alive).map_err(|e| e.to_string())?;
    }
    if newest >= 0 {
        index
            .mark("generation", &newest.to_string())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Nothing feeds it off Android yet; a desktop will walk its folders.
#[cfg(not(target_os = "android"))]
#[allow(clippy::unnecessary_wraps)] // the Android version can fail
fn refresh(_app: &AppHandle, _index: &NameIndex, _read: &AtomicUsize) -> Result<(), String> {
    Ok(())
}
