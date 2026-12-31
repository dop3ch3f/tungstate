// Every call the window can make into the engine, in one place.
//
// Grouped by the question being asked, the way `docs/SEAM.md` groups them.
// Nothing here formats, words or decides anything: a command sends arguments
// and returns data. Every fallible one rejects with a bare sentence, because
// that is what `Result<T, String>` becomes on this side.

import { invoke } from "@tauri-apps/api/core";
import type * as T from "./types";

export const folders = {
  governed: () => invoke<T.FolderView[]>("governed"),
  govern: (root: string) => invoke<void>("govern_folder", { root }),
  forget: (root: string) => invoke<void>("forget_folder", { root }),
  layouts: () => invoke<T.LayoutView[]>("layouts"),
  /** Writes a first draft. Refuses if the folder already has rules; the window
   *  never edits a policy, because the file lives in the folder and is meant
   *  to be committed. */
  giveRules: (root: string, layout: string) => invoke<void>("give_rules", { root, layout }),
  rulesText: (root: string) => invoke<string>("rules_text", { root }),
  /** Both of these take a bare path and need no registration, which is what
   *  lets somebody point at a folder and be shown their own files before they
   *  have learned a single word of this app's vocabulary. */
  learn: (root: string) => invoke<T.Learned>("learn_folder", { root }),
  compare: (root: string) => invoke<T.Outcome[]>("compare_folder", { root }),
  preview: (root: string) => invoke<T.PreviewView>("folder_preview", { root }),
  /** Whether a folder has rules yet; asked when one on a connection opens. */
  hasRules: (root: string) => invoke<boolean>("folder_has_rules", { root }),
  tidy: (root: string) => invoke<T.TidyDone>("tidy_folder", { root }),
  /** Takes any plan id: `PreviewView.undoable` for the latest, `past()` for
   *  older ones. See `docs/SEAM.md`, safety property 2. */
  putBack: (root: string, plan: number) => invoke<T.PutBackDone>("put_back", { root, plan }),
  pick: () => invoke<string | null>("pick_folder"),
  /** Past tidies, newest first. Each one's `plan` is what `putBack` takes. */
  past: () => invoke<T.PastRun[]>("past_tidies"),
};

export const dupes = {
  /** Walks the whole of `target`, which may be a folder or `connection:folder`.
   *  Emits `dupes://progress` as it goes; a long one is expected. */
  /** `fetch`: over a connection, also download what has no preview. */
  find: (target: string, similar: boolean, fetch = false) =>
    invoke<T.Found>("find_duplicates", { target, similar, fetch }),
  stop: () => invoke<void>("stop_finding_duplicates"),
  /** Where scans have been pointed before, newest first. */
  recent: () => invoke<string[]>("recent_scans"),
  /** Takes copies, not groups: every checkbox on screen is its own copy.
   *  Anything matched on samples is confirmed byte for byte first, and the
   *  engine refuses a set of ticks that would empty a group. */
  clear: (target: string, paths: string[], similar: boolean, extras: string) =>
    invoke<T.Cleared>("clear_duplicates", { target, paths, similar, extras }),
  /** Puts back what a clearing set aside. Its own command, because the folder
   *  half's needs a policy file and this window scans folders without one. */
  putBack: (target: string, plan: number) =>
    invoke<number>("undo_duplicates", { target, plan }),
  /** What the person said should happen to extra copies, if they have said. */
  action: () => invoke<string | null>("duplicate_action"),
  rememberAction: (action: string) => invoke<void>("set_duplicate_action", { action }),
  /** Past clean-ups, newest first. Each one's `plan` is what `putBack` takes. */
  past: () => invoke<T.PastRun[]>("past_cleanups"),
};

export const syncs = {
  list: () => invoke<T.SyncView[]>("list_syncs"),
  /** Rejects with a `SyncRefused`, not a sentence: the window words it. */
  make: (form: T.NewSyncForm) => invoke<T.SyncView>("make_sync", { form }),
  change: (name: string, settings: T.SyncSettingsForm) =>
    invoke<T.SyncView>("change_sync", { name, settings }),
  addMember: (name: string, end: string, called: string | null) =>
    invoke<T.SyncView>("add_sync_member", { name, end, called }),
  removeMember: (name: string, member: string) =>
    invoke<T.SyncView>("remove_sync_member", { name, member }),
  remove: (name: string) => invoke<void>("remove_sync", { name }),
  /** Reads every member, so it can take a while on a network. */
  preview: (name: string, ask: T.SyncAsk | null) =>
    invoke<T.SyncPreview>("preview_sync", { name, ask }),
  /** Takes the preview's fingerprint: a run that would now do something else
   *  is refused, with a `sync://error`, rather than carried out unseen. */
  run: (name: string, ask: T.SyncAsk | null, expected: string, confirmed: boolean) =>
    invoke<T.SyncQueued>("run_sync", { name, ask, expected, confirmed }),
  stop: (now: boolean) => invoke<void>("stop_sync", { now }),
  past: () => invoke<T.PastSync[]>("past_syncs"),
  putBack: (name: string, plan: number) => invoke<T.SyncUndone>("put_back_sync", { name, plan }),
  /** Which syncs are kept in step, each member's state, and which stopped to ask. */
  following: () => invoke<T.FollowingView>("following_state"),
  /** A held sync has been looked at: keep it in step again. */
  resume: (name: string) => invoke<void>("resume_following", { name }),
};

export const watcher = {
  state: () => invoke<T.WatchState>("watch_state"),
  /** Starts or stops a loop at once, rather than at the next launch. */
  set: (on: boolean) => invoke<void>("set_watching", { on }),
};

export const history = {
  recent: () => invoke<T.Op[]>("recent"),
  ofPath: (path: string) => invoke<T.Op[]>("history", { path }),
  /** Takes a path spelled any way a person might type it, or a BLAKE3 digest. */
  whereis: (target: string) => invoke<T.Op[]>("whereis", { target }),
  quarantined: (link: string) => invoke<string[]>("quarantined", { link }),
};

export const transfers = {
  /** `hidden`: also list names starting with a dot. */
  browse: (path: string, hidden = false) => invoke<T.Listing>("browse", { path, hidden }),
  places: () => invoke<T.Place[]>("places"),
  lastPanes: () => invoke<{ left: string | null; right: string | null }>("last_panes"),
  rememberPanes: (panes: { left: string | null; right: string | null }) =>
    invoke<void>("remember_panes", { panes }),
  preview: (request: T.TransferRequest) => invoke<T.Preview>("preview_transfer", { request }),
  /** Started, or placed in the queue behind the one running. */
  start: (request: T.TransferRequest) => invoke<T.Accepted>("start_transfer", { request }),
  queue: () => invoke<T.QueueView>("transfer_queue"),
  /** False when it had already started, so there was nothing to take out. */
  removeFromQueue: (job: number) => invoke<boolean>("remove_from_queue", { job }),
  cancel: () => invoke<void>("cancel_run"),
  stopNow: () => invoke<void>("stop_now"),
  setAtOnce: (files: number) => invoke<void>("set_at_once", { files }),
  resolveConflict: (action: string, applyToAll: boolean) =>
    invoke<void>("resolve_conflict", { action, applyToAll }),
  resolveIdentical: (remove: boolean, applyToAll: boolean) =>
    invoke<void>("resolve_identical", { remove, applyToAll }),
  interrupted: () => invoke<T.InterruptedRun[]>("interrupted"),
  resume: (link: string) => invoke<T.Accepted>("resume_interrupted", { link }),
  /** Returns the bytes it freed. */
  discard: (link: string) => invoke<number>("discard_interrupted", { link }),
  /** The engine's own account of the running transfer, for a window a phone
   *  paused in the background. */
  ledger: () => invoke<T.LedgerView>("transfer_ledger"),
};

export const links = {
  list: () => invoke<T.Link[]>("list_links"),
  create: (form: T.NewLink) => invoke<void>("create_link", { form }),
  run: (name: string) => invoke<T.Accepted>("run_link", { name }),
  preview: (name: string) => invoke<T.Preview>("preview_link", { name }),
  /** True when the link was retired rather than deleted: its history survives. */
  remove: (name: string) => invoke<boolean>("remove_link", { name }),
};

export const connections = {
  list: () => invoke<T.Connection[]>("list_connections"),
  add: (form: T.ConnectionForm, secret: string | null) =>
    invoke<void>("add_connection", { form, secret }),
  update: (name: string, form: T.ConnectionForm) =>
    invoke<void>("update_connection", { name, form }),
  setPassword: (name: string, secret: string) =>
    invoke<void>("set_connection_password", { name, secret }),
  test: (name: string) => invoke<T.Probe>("test_connection", { name }),
  /** Check settings that are not saved yet. Without a secret, a saved
   *  connection's own password is used. */
  testSettings: (form: T.ConnectionForm, secret: string | null) =>
    invoke<T.Probe>("test_settings", { form, secret }),
  /** The folders inside `path` on settings not saved yet, by name. Without a
   *  secret, a saved connection's own password is used. Only lists. */
  folders: (form: T.ConnectionForm, secret: string | null, path: string) =>
    invoke<string[]>("settings_folders", { form, secret, path }),
  /** What would stop these settings working, one sentence each. */
  problems: (form: T.ConnectionForm) => invoke<string[]>("settings_problems", { form }),
  uses: (name: string) => invoke<T.ConnectionUses>("connection_uses", { name }),
  /** Keep an SFTP server's key with a saved connection, once agreed. */
  trust: (name: string, key: string) => invoke<void>("trust_server", { name, key }),
  /** Retired, rather than deleted, when History still names it. */
  remove: (name: string) => invoke<"deleted" | "retired">("remove_connection", { name }),
};

export const storage = {
  archives: () => invoke<T.ArchiveView[]>("archives"),
  /** Returns the archive the previous state was put under. */
  reset: () => invoke<string>("reset_storage"),
  restore: (name: string) => invoke<string>("restore_archive", { name }),
  forget: (name: string) => invoke<void>("forget_archive", { name }),
  export: (path: string) => invoke<void>("export_storage", { path }),
  /** Returns the number of rows read. */
  import: (path: string) => invoke<number>("import_storage", { path }),
  pickSaveFile: (suggested: string) => invoke<string | null>("pick_save_file", { suggested }),
  pickOpenFile: () => invoke<string | null>("pick_open_file"),
};

export const updates = {
  /** `null` when nothing is writing files, and then syncs kept in step are
   *  stopped too, so nothing starts behind the restart. Otherwise what is
   *  running, which the window waits for. */
  readyToRestart: () => invoke<T.Blocker | null>("ready_to_restart"),
  /** The restart is off: keep syncs in step again. */
  notRestarting: () => invoke<void>("not_restarting"),
};

/** The phone's photo library. Every call fails on desktop, which has none. */
export const photos = {
  access: () => invoke<T.PhotoAccess>("plugin:photos|access"),
  /** Shows the system's own question; answers once it is answered. */
  ask: () => invoke<T.PhotoAccess>("plugin:photos|ask"),
  summary: (filter: T.PhotoFilter) => invoke<T.PhotoSummary>("plugin:photos|summary", { filter }),
};

/** The phone's own storage, for the Files tab. Every call fails on desktop
 *  except `volumes`, which answers with the home folder. */
export const phone = {
  volumes: () => invoke<T.Volume[]>("volumes"),
  /** All files access: what a file manager needs on Android 11 and later. */
  filesAccess: () => invoke<T.PhotoAccess>("plugin:photos|files_access"),
  /** Opens the system's page for it; answers once the person is back. */
  askFiles: () => invoke<T.PhotoAccess>("plugin:photos|ask_files"),
  categories: () => invoke<T.Categories>("plugin:photos|categories"),
  /** Every file in a category, or with `first`, only that many in `order`. */
  categoryFiles: (category: T.Category, first?: number, order?: T.Order) =>
    invoke<T.StoredFile[]>("plugin:photos|category_files", { category, first, order }),
  /** The system's share sheet, for files on this phone. */
  share: (paths: string[]) => invoke<void>("plugin:photos|share", { paths }),
  /** Opens a file on this phone in the app that handles its kind. */
  open: (path: string) => invoke<void>("plugin:photos|open", { path }),
  /** Opens an https page in the phone's browser. */
  visit: (url: string) => invoke<void>("plugin:photos|visit", { url }),
  /** Dark or light status bar icons, for the theme the app wears. */
  bars: (dark: boolean) => invoke<void>("plugin:photos|bars", { dark }),
  /** How much of the screen the status and navigation bars cover. */
  insets: () => invoke<T.Insets>("plugin:photos|insets"),
  /** Size, length and codecs of a photo, video or song on this phone. */
  mediaInfo: (path: string) => invoke<T.MediaInfo>("plugin:photos|media_info", { path }),
  /** Copies a file on a connection into the app's cache and answers with the
   *  copy's path, for the viewer or another app. Emits `fetch://progress`. */
  fetchCopy: (path: string) => invoke<string>("fetch_copy", { path }),
};

/** Every file's name on the phone, for the search on Files home. */
export const search = {
  state: () => invoke<T.IndexState>("index_state"),
  /** Brings the index up to date in the background, unless it did moments
   *  ago; `index://progress` follows as it reads. */
  refresh: () => invoke<T.IndexState>("index_refresh"),
  /** Names with every typed word starting a word in them, folders first,
   *  at most a thousand, picked in `order`. */
  find: (query: string, hidden: boolean, order: T.Order) => invoke<T.Matches>("find_names", { query, hidden, order }),
  /** Photos that show what the words describe, best first; empty unless
   *  finding photos by what they show is on. */
  looks: (query: string, hidden: boolean) => invoke<T.Entry[]>("find_looks", { query, hidden }),
  /** The groups photos fall into by what they show, with a count and a
   *  cover each; empty unless finding photos by what they show is on. */
  groups: () => invoke<T.PhotoGroup[]>("photo_groups"),
  /** The photos in one group, clearest first. */
  group: (key: T.PhotoGroupKey, hidden: boolean) => invoke<T.Entry[]>("photo_group", { key, hidden }),
  /** What a folder's space is made of, from the same index. */
  map: (path: string) => invoke<T.FolderMap>("map_folder", { path }),
};

/** Smart search: reading what is in each photo, on the phone. Changes arrive
 *  as `smart://progress` while it fetches or reads. */
export const smart = {
  state: () => invoke<T.SmartState>("smart_state"),
  /** On starts it fetching and reading while the app is open; off stops it. */
  turn: (on: boolean) => invoke<T.SmartState>("smart_switch", { on }),
  wifiOnly: (on: boolean) => invoke<T.SmartState>("smart_wifi_only", { on }),
  /** Reads everything left, carrying on with the screen off. */
  build: () => invoke<T.SmartState>("smart_build"),
  /** Stops after the photo in hand, until started again. */
  pause: () => invoke<T.SmartState>("smart_pause"),
  /** Removes the models and what was read; only while it is off. */
  remove: () => invoke<T.SmartState>("smart_remove"),
  /** Finding photos by what they show: on fetches the photo model and
   *  looks at every photo; off stops that. */
  looks: (on: boolean) => invoke<T.SmartState>("smart_looks", { on }),
  /** Removes the photo model and what it saw; only while that is off. */
  removeLooks: () => invoke<T.SmartState>("smart_remove_looks"),
};

/** What the add-connection form asks of the network. */
export const network = {
  /** Looks for file servers for a few seconds. Each one also arrives as
   *  `discover://found` as soon as it is seen. Null when a look is already
   *  running, whose events are still coming. */
  discover: () => invoke<T.FoundServer[] | null>("discover"),
  /** The shares an SMB server offers to this user. Nothing is saved. */
  shares: (host: string, port: number | null, username: string, secret: string) =>
    invoke<string[]>("connection_shares", { host, port, username, secret }),
};

/** A file manager's single steps. Each is journaled; none is a transfer. */
export const files = {
  /** Returns the new folder's location. */
  makeFolder: (inside: string, called: string) => invoke<string>("make_folder", { inside, called }),
  /** Returns the new location. Refuses a name already taken. */
  rename: (path: string, to: string) => invoke<string>("rename_entry", { path, to }),
  /** For good: there is no bin. Returns how many files and folders went. */
  remove: (paths: string[]) => invoke<number>("delete_entries", { paths }),
  /** Free up's old-files clear-out: files only, a paid tool, and it goes on
   *  past any that fail. */
  clear: (paths: string[]) => invoke<T.ClearedFiles>("clear_files", { paths }),
};

/** Free up space: send photos to a connection, check each, then clear. */
/** The free day and the purchase. A tool refused for want of either rejects
 *  with an error starting `locked:`. */
export const unlock = {
  status: () => invoke<T.UnlockView>("unlock_status"),
  startTrial: () => invoke<T.UnlockView>("start_trial"),
  /** Answers once the store's own sheet is bought from or closed. */
  buy: () => invoke<T.UnlockView>("buy_tungstate"),
  restore: () => invoke<T.UnlockView>("restore_purchases"),
};

/** The photo tools: a new file beside each photo. */
export const photoTools = {
  /** Starts a run; progress, questions and the end come as `tools://` events. */
  start: (tool: T.PhotoTool, paths: string[]) => invoke<void>("photo_tools_start", { tool, paths }),
  /** The answer to `tools://ask`: keep or replace that original, and whether
   *  to do the same for the rest. */
  answer: (choice: T.ToolsChoice) => invoke<void>("photo_tools_answer", { choice }),
  /** Finish the photo in hand, then stop. */
  stop: () => invoke<void>("photo_tools_stop"),
  /** For a window that was away: is a run going, asking, or over. */
  status: () => invoke<T.ToolsStatus>("photo_tools_status"),
  /** Shows the system's delete prompt for the originals the person chose to
   *  replace. Only the engine knows which those are. */
  replace: () => invoke<T.ToolsReplaced>("photo_tools_replace"),
};

export const freeUp = {
  /** What the filter finds, favourites included, newest first. */
  findings: (filter: T.PhotoFilter) => invoke<T.PhotoAsset[]>("free_up_findings", { filter }),
  /** Starts the run; progress and the end come as `freeup://` events. */
  start: (start: T.FreeUpStart) => invoke<void>("free_up_start", { start }),
  /** Pause and Stop alike: finish the photo in hand, then stop. */
  stop: () => invoke<void>("free_up_stop"),
  /** Shows the system's prompt to remove what the last run checked, and
   *  answers once the person has. Only the engine knows which those are. */
  clear: () => invoke<T.Removed>("free_up_clear"),
};
