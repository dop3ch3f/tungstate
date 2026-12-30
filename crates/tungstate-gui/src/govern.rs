//! The window's half of the second half: folders, rules, and tidying.
//!
//! Everything here is a thin layer over `tungstate-core`, `tungstate-attrs`
//! and `tungstate-execute`. The one thing it adds is vocabulary: on screen a
//! policy is **rules**, a plan is a **preview**, applying is **tidying up**
//! and undoing is **putting it back**. The engine keeps the precise words; the
//! window speaks to whoever is looking at it.

use std::io::{Read, Write};
use std::path::Path;

use serde::Serialize;
use tungstate_backend::Backend;
use tungstate_core::plan::{Op, Plan, Reason};
use tungstate_core::{Policy, Snapshot};
use tungstate_journal::{Endpoint, Journal};

/// What each photo shows, by full path (`pets`, `food`…), from smart search,
/// for rules that sort by it. Empty where nothing is known, as on a desktop.
pub type Shows = std::collections::HashMap<String, &'static str>;

/// Fills in what each file in `snapshot` shows, where `shows` knows. Only a
/// folder on this device can be in smart search's index.
fn label(spot: &Spot, snapshot: &mut Snapshot, shows: &Shows) {
    if shows.is_empty() || spot.end.connection.is_some() {
        return;
    }
    let root = spot.end.path.to_string_lossy();
    let root = root.trim_end_matches('/');
    for entry in snapshot.entries.iter_mut().filter(|e| !e.is_dir) {
        let path = format!("{root}/{}", entry.relative_path());
        entry.shows = shows.get(&path).map(|&key| key.to_string());
    }
}

/// Where a policy lives, relative to the folder it governs.
pub const POLICY_RELATIVE: &str = ".tungstate/policy.toml";

/// A folder, opened: on this machine or on a connection.
///
/// Every command here starts from a *target* as the window names it, a path
/// or `connection:folder`, so a folder on the NAS is the same screens and the
/// same code as one on this Mac. The rules file is read and written through
/// the backend too, which is what keeps it in the folder wherever that is.
pub struct Spot {
    /// As the window names it, for messages and for the list.
    pub target: String,
    /// What the journal records against.
    pub end: Endpoint,
    /// The folder itself.
    pub backend: Box<dyn Backend>,
}

/// Open the folder `target` names.
///
/// # Errors
/// A sentence: an unknown connection, or a folder that cannot be reached.
pub fn open(target: &str, journal: &Journal) -> Result<Spot, String> {
    let end = tungstate_journal::ends::parse_end(target, None, journal)
        .map_err(|error| error.to_string())?;
    let backend = tungstate_backend_opendal::open(&end, journal, &crate::secrets())
        .map_err(|error| error.to_string())?;
    Ok(Spot {
        target: target.to_string(),
        end,
        backend,
    })
}

/// The target the window uses for a governed folder: its path, or
/// `connection:path` for one on a connection.
#[must_use]
pub fn target_of(folder: &tungstate_journal::folders::Folder, journal: &Journal) -> String {
    match folder.connection {
        None => folder.root.clone(),
        Some(id) => {
            let name = journal
                .connection_by_id(id)
                .map_or_else(|_| format!("connection {}", id.0), |c| c.name);
            format!("{name}:{}", folder.root)
        }
    }
}

/// A folder as the list shows it.
#[derive(Debug, Clone, Serialize)]
pub struct FolderView {
    /// What to call it.
    pub name: String,
    /// Where it is.
    pub root: String,
    /// Whether it has rules yet. Without them nothing happens to it at all,
    /// which is not guessable from anywhere else on the screen. `None` for a
    /// folder on a connection, which is asked when it is opened: listing
    /// every folder must not mean dialling every NAS, one of which is off.
    pub has_rules: Option<bool>,
    /// Why its rules will not load, if they will not.
    pub broken: Option<String>,
}

/// A starting layout, for the picker.
#[derive(Debug, Clone, Serialize)]
pub struct LayoutView {
    /// The token that chooses it.
    pub name: String,
    /// One line.
    pub summary: String,
    /// One more line.
    pub detail: String,
}

/// One entry in the before or after tree.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TreeEntry {
    /// Root-relative path, forward slashes.
    pub path: String,
    /// True for a directory.
    pub is_dir: bool,
    /// Size in bytes. Zero for a directory.
    pub size: u64,
    /// Whether this file is one the preview moves. Marked in both trees, so
    /// the eye can follow one file from the left to the right.
    pub moves: bool,
}

/// One move, for the detail view behind the trees.
#[derive(Debug, Clone, Serialize)]
pub struct MoveView {
    /// Where it is.
    pub from: String,
    /// Where it would be.
    pub to: String,
    /// The rule that decided, in words.
    pub why: String,
}

/// A file the preview leaves alone, and the reason in plain words.
#[derive(Debug, Clone, Serialize)]
pub struct LeftAloneView {
    /// The file.
    pub path: String,
    /// Why.
    pub why: String,
}

/// Everything the Folders tab needs to draw one folder.
#[derive(Debug, Clone, Serialize)]
pub struct PreviewView {
    /// The folder's name from its rules.
    pub folder: String,
    /// The folder as it is.
    pub before: Vec<TreeEntry>,
    /// The folder as it would be.
    pub after: Vec<TreeEntry>,
    /// The moves, for the detail view.
    pub moves: Vec<MoveView>,
    /// What stays put, and why.
    pub left_alone: Vec<LeftAloneView>,
    /// How many files would move.
    pub files: usize,
    /// How many files there are.
    pub of: usize,
    /// How many bytes would move.
    pub bytes: u64,
    /// Whether this is a big change, worth a warning before the button.
    pub large: bool,
    /// Whether the rules settle. False is a refusal, not a warning.
    pub settles: bool,
    /// Files still too recent to touch.
    pub waiting: usize,
    /// How long the longest of those has to wait.
    pub longest_wait: u64,
    /// Whether there is anything at all to do.
    pub tidy: bool,
    /// The reorganisation that can be put back, if there is one.
    pub undoable: Option<i64>,
    /// What a tidy here copies, where the storage cannot rename and every
    /// move is a copy and a delete. `None` where moves are renames.
    pub copies: Option<CopyCost>,
    /// Cloud placeholders whose kind or EXIF was not read, because reading
    /// downloads them. Counted only when the rules need those, since a rule
    /// on names and dates files a placeholder like any other file.
    pub online_only: usize,
}

/// What moving by copy will cost, said before the button.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct CopyCost {
    /// Bytes copied, which is what the moving files weigh.
    pub bytes: u64,
    /// The server makes the copies (S3), rather than every byte coming down
    /// to this machine and going back up (FTP).
    pub on_server: bool,
}

/// Load a folder's rules, or say why not.
///
/// # Errors
/// The diagnostic as a string, already drawn against the line it is about.
pub fn rules_at(spot: &Spot) -> Result<Policy, String> {
    let text = rules_text(spot)?;
    Policy::parse(&text)
        .map(|loaded| loaded.policy)
        .map_err(|error| describe_policy_error(&text, &error))
}

/// A policy error with the line it is on, since the window has no `miette`.
fn describe_policy_error(text: &str, error: &tungstate_core::PolicyError) -> String {
    error.span().map_or_else(
        || error.to_string(),
        |span| {
            let (line, column) = tungstate_core::line_of(text, span.start);
            format!("line {line}, column {column}: {error}")
        },
    )
}

/// Survey a folder and work out what its rules would do.
///
/// # Errors
/// A sentence, ready to put on screen.
pub fn preview(spot: &Spot, journal: &Journal, shows: &Shows) -> Result<PreviewView, String> {
    let policy = rules_at(spot)?;
    let mut before =
        tungstate_attrs::survey(spot.backend.as_ref(), &policy).map_err(|e| e.to_string())?;
    label(spot, &mut before, shows);
    let plan = policy.plan(&before);

    // The "after" tree is the snapshot the planner already computed on paper
    // to check that the rules settle, so this costs nothing new.
    let after = plan
        .apply_to(&before)
        .map_err(|e| format!("these rules cannot be carried out: {e}"))?;

    let moving_from: std::collections::BTreeSet<&str> =
        plan.ops.iter().filter_map(Op::source).collect();
    let moving_to: std::collections::BTreeSet<&str> =
        plan.ops.iter().filter_map(Op::target).collect();

    let undoable = journal
        .recent_plans_at(&spot.end, 32)
        .ok()
        .and_then(|plans| {
            plans
                .into_iter()
                .find(tungstate_journal::AppliedPlan::is_undoable)
        })
        .map(|p| p.id.0);

    Ok(PreviewView {
        folder: policy.folder.name.clone(),
        before: tree(&before, &moving_from),
        after: tree(&after, &moving_to),
        moves: plan.ops.iter().filter_map(describe_move).collect(),
        left_alone: plan
            .untouched
            .iter()
            .map(|u| LeftAloneView {
                path: u.file.clone(),
                why: plainly(&u.reason),
            })
            .collect(),
        files: plan.blast.files,
        of: plan.blast.of,
        bytes: plan.blast.bytes,
        large: plan.blast.over_limit,
        settles: plan.settles,
        waiting: plan.waiting(),
        longest_wait: plan.longest_wait(),
        tidy: plan.ops.is_empty(),
        undoable,
        online_only: if policy.required_tier() > tungstate_attrs::Tier::Stat {
            before.online_only()
        } else {
            0
        },
        copies: (!spot.backend.capabilities().atomic_rename && plan.blast.bytes > 0).then(|| {
            CopyCost {
                bytes: plan.blast.bytes,
                on_server: spot.backend.copies_on_server(),
            }
        }),
    })
}

/// A snapshot as a sorted list of entries, with the movers marked.
fn tree(snapshot: &Snapshot, marked: &std::collections::BTreeSet<&str>) -> Vec<TreeEntry> {
    let mut entries: Vec<TreeEntry> = snapshot
        .entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|entry| {
            let path = entry.relative_path();
            TreeEntry {
                moves: marked.contains(path.as_str()),
                path,
                is_dir: false,
                size: entry.size,
            }
        })
        .chain(snapshot.directories.iter().map(|path| TreeEntry {
            path: path.clone(),
            is_dir: true,
            size: 0,
            moves: false,
        }))
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

fn describe_move(op: &Op) -> Option<MoveView> {
    match op {
        Op::Move { from, to, because } => Some(MoveView {
            from: from.clone(),
            to: to.clone(),
            why: match because {
                tungstate_core::plan::Because::Rule { name } => format!("rule “{name}”"),
                tungstate_core::plan::Because::Inbox => {
                    "no rule matched, so it goes to the inbox".to_string()
                }
                tungstate_core::plan::Because::Numbered { wanted } => {
                    format!("numbered — something else wanted {wanted}")
                }
                tungstate_core::plan::Because::MakeWay => {
                    "moved aside so two files can trade places".to_string()
                }
            },
        }),
        Op::Quarantine { from, to, because } => Some(MoveView {
            from: from.clone(),
            to: to.clone(),
            why: match because {
                tungstate_core::plan::Parked::Conflict { holder } => {
                    format!("set aside — “{holder}” already has that name")
                }
                tungstate_core::plan::Parked::Replaced { by } => {
                    format!("set aside, not deleted, so “{by}” can have the name")
                }
                tungstate_core::plan::Parked::Duplicate { of } => {
                    format!("set aside — the same file as “{of}”, which stays")
                }
            },
        }),
        // A trash comes only from the duplicate pass, which has its own
        // screen; a directory op is not a move.
        Op::MkDir { .. } | Op::RmDir { .. } | Op::Trash { .. } => None,
    }
}

/// A reason in the words somebody looking at a screen would use.
fn plainly(reason: &Reason) -> String {
    match reason {
        Reason::AlreadyThere => "already in the right place".to_string(),
        Reason::Ignored { because } => format!("ignored ({because})"),
        Reason::Opaque { pattern } => {
            format!("left whole — “{pattern}” is treated as one thing")
        }
        Reason::Unresolvable { rule, var, reason } => {
            format!("rule “{rule}” needs {{{var}}}, and {reason}")
        }
        Reason::Unmatched => "no rule covers it, and there is no inbox".to_string(),
        Reason::Cooling { seconds_left } => {
            format!("written too recently — {seconds_left}s to wait")
        }
        Reason::Conflicted { holder } => format!("“{holder}” already has the name it wants"),
        Reason::Blocked { by, detail } => format!("{detail} (“{by}”)"),
    }
}

/// The rules as written, for the read-only view.
///
/// # Errors
/// A sentence saying why the file cannot be read.
pub fn rules_text(spot: &Spot) -> Result<String, String> {
    let cannot =
        |e: &dyn std::fmt::Display| format!("cannot read the rules in {}: {e}", spot.target);
    let mut text = String::new();
    spot.backend
        .open_read(Path::new(POLICY_RELATIVE))
        .map_err(|e| cannot(&e))?
        .read_to_string(&mut text)
        .map_err(|e| cannot(&e))?;
    Ok(text)
}

/// Whether this folder has rules yet.
#[must_use]
pub fn has_rules(spot: &Spot) -> bool {
    spot.backend
        .stat(Path::new(POLICY_RELATIVE))
        .is_ok_and(|meta| !meta.is_dir)
}

/// Write a starting layout into a folder.
///
/// # Errors
/// A sentence. Never overwrites rules that already exist.
pub fn write_layout(spot: &Spot, layout: &str) -> Result<(), String> {
    let Some(chosen) = tungstate_core::templates::template(layout) else {
        return Err(format!("there is no starting layout called “{layout}”"));
    };
    if has_rules(spot) {
        return Err("this folder already has rules".to_string());
    }
    let cannot =
        |e: &dyn std::fmt::Display| format!("cannot write the rules into {}: {e}", spot.target);
    let policy = Path::new(POLICY_RELATIVE);
    if let Some(parent) = policy.parent() {
        spot.backend
            .create_dir_all(parent)
            .map_err(|e| cannot(&e))?;
    }
    let mut sink = spot.backend.create_write(policy).map_err(|e| cannot(&e))?;
    sink.write_all(chosen.body.as_bytes())
        .map_err(|e| cannot(&e))?;
    sink.finish().map_err(|e| cannot(&e))
}

/// Every starting layout, for the picker.
#[must_use]
pub fn layouts() -> Vec<LayoutView> {
    tungstate_core::TEMPLATES
        .iter()
        .map(|t| LayoutView {
            name: t.name.to_string(),
            summary: t.summary.to_string(),
            detail: t.detail.to_string(),
        })
        .collect()
}

/// What a tidy did, as numbers the window words for itself.
///
/// Numbers rather than a sentence on purpose. The window used to receive
/// `"moved 5 file(s)"` and could only print it — no way to show the 5 large,
/// or to put an undo beside it, or to say it differently, without changing
/// Rust. A screen that cannot restyle its own results is a screen that cannot
/// be redesigned.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct TidyDone {
    /// Files that moved.
    pub moved: usize,
    /// Files left where they were because they changed while we looked.
    pub skipped: usize,
    /// Files that could not be moved.
    pub failed: usize,
    /// True when there was nothing to do, which is not the same as moving none.
    pub already_tidy: bool,
}

/// What putting a folder back did.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PutBackDone {
    /// Files returned to where they were.
    pub files: usize,
}

/// A folder's shape as the window shows it.
#[derive(Debug, Clone, Serialize)]
pub struct LearnedView {
    /// One word per level, outermost first: year, name, kind, extension, size.
    pub levels: Vec<String>,
    /// Files the shape accounts for.
    pub explains: usize,
    /// Files looked at.
    pub of: usize,
    /// Files sitting loose at the top.
    pub loose: usize,
    /// Rules that keep the shape it already has.
    pub as_is: String,
    /// The same rules with every suggestion applied, when there are any.
    pub improved: Option<String>,
    /// What would be better, and by how much.
    pub suggestions: Vec<SuggestionView>,
}

/// One suggestion, and the counts that justify it.
#[derive(Debug, Clone, Serialize)]
pub struct SuggestionView {
    /// What to do, in plain words.
    pub headline: String,
    /// The counts behind it. Never an opinion on its own.
    pub why: String,
}

impl LearnedView {
    fn of(learned: &tungstate_core::learn::Learned) -> Self {
        Self {
            levels: learned
                .levels
                .iter()
                .map(|l| l.word().to_string())
                .collect(),
            explains: learned.explains,
            of: learned.of,
            loose: learned.loose,
            as_is: learned.as_is.clone(),
            improved: learned.improved.clone(),
            suggestions: learned
                .suggestions
                .iter()
                .map(|s| SuggestionView {
                    headline: s.headline.clone(),
                    why: s.why.clone(),
                })
                .collect(),
        }
    }
}

/// Read the shape a folder already has.
///
/// # Errors
/// A sentence, if the folder cannot be walked.
pub fn learn(spot: &Spot) -> Result<LearnedView, String> {
    let snapshot = probe_survey(spot)?;
    let name = label_for(&spot.target);
    Ok(LearnedView::of(&tungstate_core::learn::learn(
        &snapshot, &name,
    )))
}

/// What every starting layout would do to this folder. With `smart`, the layouts that sort by what photos show are tried too,
/// as they are only worth offering where smart search knows that.
///
/// # Errors
/// A sentence, if the folder cannot be walked.
pub fn compare(
    spot: &Spot,
    shows: &Shows,
    smart: bool,
) -> Result<Vec<tungstate_core::compare::Outcome>, String> {
    let mut snapshot = probe_survey(spot)?;
    label(spot, &mut snapshot, shows);
    // The folder's own rules first, so every other row reads as a change from
    // where it actually is rather than from nothing.
    let mut also = Vec::new();
    if let Ok(text) = rules_text(spot) {
        also.push(("(the rules you have)".to_string(), text));
    }
    let mut outcomes = tungstate_core::compare::against(&snapshot, &also);
    if smart {
        outcomes.extend(
            tungstate_core::SMART_TEMPLATES
                .iter()
                .map(|t| tungstate_core::compare::outcome(t, &snapshot)),
        );
    }
    Ok(outcomes)
}

/// Walk a folder that may have no rules of its own yet.
fn probe_survey(spot: &Spot) -> Result<Snapshot, String> {
    let probe = tungstate_core::policy::Policy::parse(tungstate_core::learn::PROBE)
        .expect("the probe policy parses")
        .policy;
    tungstate_attrs::survey(spot.backend.as_ref(), &probe).map_err(|e| e.to_string())
}

/// How many files a finished tidy actually moved.
///
/// Deliberately not `Applied::done`: that counts *operations*, and a plan's
/// operations include the directories it creates and the ones its own moves
/// empty. Reporting it as files told somebody who had just read "5 of 6 files
/// would move" that 9 files had moved. `blast.files` is the number the preview
/// showed, so it is the number the result has to agree with.
#[must_use]
pub fn files_moved(plan: &Plan, skipped: usize, failed: usize) -> usize {
    plan.blast
        .files
        .saturating_sub(skipped)
        .saturating_sub(failed)
}

/// A folder's name for the list: its last part, or for a connection's own
/// root, the connection's name.
#[must_use]
pub fn label_for(target: &str) -> String {
    let last = target
        .rsplit(['/', '\\'])
        .find(|part| !part.trim().is_empty())
        .unwrap_or(target);
    // `nas:` alone, or `nas:media` with no slash: the part after the colon,
    // or the connection itself. One letter before a colon is a drive.
    match last.split_once(':') {
        Some((name, rest)) if name.len() > 1 => {
            if rest.trim().is_empty() { name } else { rest }.to_string()
        }
        _ => last.to_string(),
    }
}

/// The plan for a folder, for the commands that act on one.
///
/// # Errors
/// A sentence.
pub fn plan_for(spot: &Spot, shows: &Shows) -> Result<(Policy, Snapshot, Plan), String> {
    let policy = rules_at(spot)?;
    let mut snapshot =
        tungstate_attrs::survey(spot.backend.as_ref(), &policy).map_err(|e| e.to_string())?;
    label(spot, &mut snapshot, shows);
    let plan = policy.plan(&snapshot);
    Ok((policy, snapshot, plan))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with rules and something to tidy.
    fn messy() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        std::fs::create_dir_all(root.join(".tungstate")).unwrap();
        std::fs::write(
            root.join(".tungstate/policy.toml"),
            "[folder]\nname = \"demo\"\nignore = [\".DS_Store\"]\n\
             [defaults]\ncooldown = \"0s\"\n\n\
             [[rule]]\nname = \"text\"\npath = \"Text\"\nmatch = { ext = \"txt\" }\n",
        )
        .unwrap();
        std::fs::write(root.join("a.txt"), b"one").unwrap();
        std::fs::write(root.join("keep.bin"), b"two").unwrap();
        std::fs::write(root.join(".DS_Store"), b"junk").unwrap();
        dir
    }

    fn journal() -> Journal {
        Journal::open_in_memory().expect("journal")
    }

    /// A folder on this machine, opened the way every command opens one.
    fn spot(dir: &Path) -> Spot {
        open(dir.to_str().expect("utf-8"), &journal()).expect("opened")
    }

    #[test]
    fn a_preview_carries_both_trees_and_marks_what_moves_in_each() {
        // The whole point of the screen: the eye follows one file from the
        // left to the right, so it has to be marked on both sides.
        let dir = messy();
        let view = preview(&spot(dir.path()), &journal(), &Shows::new()).expect("preview");

        let before_moving: Vec<&str> = view
            .before
            .iter()
            .filter(|e| e.moves)
            .map(|e| e.path.as_str())
            .collect();
        let after_moving: Vec<&str> = view
            .after
            .iter()
            .filter(|e| e.moves)
            .map(|e| e.path.as_str())
            .collect();
        assert_eq!(before_moving, ["a.txt"]);
        assert_eq!(after_moving, ["Text/a.txt"]);
    }

    #[test]
    fn the_after_tree_is_what_actually_happens() {
        // It is the planner's own paper model rather than a second guess, so
        // the screen cannot promise something the executor will not do.
        let dir = messy();
        let view = preview(&spot(dir.path()), &journal(), &Shows::new()).expect("preview");
        let after: Vec<&str> = view.after.iter().map(|e| e.path.as_str()).collect();
        assert!(after.contains(&"Text/a.txt"), "{after:?}");
        assert!(after.contains(&"keep.bin"));
        assert!(!after.contains(&"a.txt"), "it moved: {after:?}");
    }

    #[test]
    fn a_preview_counts_what_would_move_and_what_there_is() {
        let dir = messy();
        let view = preview(&spot(dir.path()), &journal(), &Shows::new()).expect("preview");
        assert_eq!(view.files, 1);
        assert_eq!(view.of, 3);
        assert!(!view.tidy);
        assert!(view.settles);
        assert_eq!(view.undoable, None, "nothing has been done yet");
    }

    #[test]
    fn a_tidy_folder_says_so_rather_than_showing_an_empty_list() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join(".tungstate")).unwrap();
        std::fs::write(
            dir.path().join(".tungstate/policy.toml"),
            "[folder]\nname = \"empty\"\n[defaults]\ncooldown = \"0s\"\n\n\
             [[rule]]\nname = \"text\"\npath = \"\"\nmatch = { ext = \"txt\" }\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let view = preview(&spot(dir.path()), &journal(), &Shows::new()).expect("preview");
        assert!(view.tidy);
        assert_eq!(view.waiting, 0);
    }

    #[test]
    fn a_folder_still_settling_is_not_the_same_as_a_tidy_one() {
        // Both are an empty list of moves and very different sentences.
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join(".tungstate")).unwrap();
        std::fs::write(
            dir.path().join(".tungstate/policy.toml"),
            "[folder]\nname = \"waiting\"\n[defaults]\ncooldown = \"1h\"\n\n\
             [[rule]]\nname = \"text\"\npath = \"Text\"\nmatch = { ext = \"txt\" }\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let view = preview(&spot(dir.path()), &journal(), &Shows::new()).expect("preview");
        assert!(view.tidy, "nothing would move");
        assert_eq!(view.waiting, 1, "but only because it is too recent");
        assert!(view.longest_wait > 0);
    }

    #[test]
    fn a_reason_is_given_in_words_somebody_would_use() {
        let dir = messy();
        let view = preview(&spot(dir.path()), &journal(), &Shows::new()).expect("preview");
        let junk = view
            .left_alone
            .iter()
            .find(|l| l.path == ".DS_Store")
            .expect("the ignored file is named rather than dropped");
        assert!(junk.why.starts_with("ignored"), "{}", junk.why);
        assert!(
            !junk.why.contains("Outcome"),
            "no engine words: {}",
            junk.why
        );
    }

    #[test]
    fn broken_rules_say_which_line() {
        // The window has no `miette`, so the line number is put into the
        // sentence rather than drawn under the source.
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join(".tungstate")).unwrap();
        std::fs::write(
            dir.path().join(".tungstate/policy.toml"),
            "[folder]\nname = \"x\"\nmode = \"aggressive\"\n",
        )
        .unwrap();
        let error = rules_at(&spot(dir.path())).expect_err("it should not load");
        assert!(error.contains("line 3"), "{error}");
    }

    #[test]
    fn every_starting_layout_reaches_the_picker_with_its_description() {
        let offered = layouts();
        assert!(offered.len() >= 4);
        for layout in &offered {
            assert!(!layout.summary.is_empty(), "{}", layout.name);
            assert!(!layout.detail.is_empty(), "{}", layout.name);
        }
    }

    #[test]
    fn a_layout_is_written_once_and_never_over() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_layout(&spot(dir.path()), "downloads").expect("written");
        assert!(has_rules(&spot(dir.path())));
        let before = std::fs::read_to_string(dir.path().join(POLICY_RELATIVE)).unwrap();

        assert!(
            write_layout(&spot(dir.path()), "photos").is_err(),
            "never over"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join(POLICY_RELATIVE)).unwrap(),
            before
        );
    }

    #[test]
    fn an_unknown_layout_is_refused_in_words() {
        let dir = tempfile::tempdir().expect("temp dir");
        let error = write_layout(&spot(dir.path()), "nonsense").expect_err("refused");
        assert!(error.contains("nonsense"), "{error}");
    }

    #[test]
    fn a_folder_with_no_rules_has_none_rather_than_erroring() {
        // The list has to be able to say "none yet", which is a state rather
        // than a failure -- it is the one this whole screen exists to fix.
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(!has_rules(&spot(dir.path())));
        assert!(rules_at(&spot(dir.path())).is_err());
    }

    #[test]
    fn the_count_a_tidy_reports_is_files_and_not_operations() {
        // The window promised "N of M files would move" and then reported the
        // operation count, which also counts every directory the plan makes
        // and every one its moves empty. The two numbers must not be swapped.
        let dir = messy();
        let (_, _, plan) = plan_for(&spot(dir.path()), &Shows::new()).expect("plan");

        assert_eq!(plan.blast.files, 1, "only a.txt moves");
        assert!(
            plan.ops.len() > plan.blast.files,
            "this plan also has to create Text/, which is what made the two \
             numbers differ: {} ops vs {} files",
            plan.ops.len(),
            plan.blast.files
        );
        assert_eq!(files_moved(&plan, 0, 0), plan.blast.files);
        assert_ne!(
            files_moved(&plan, 0, 0),
            plan.ops.len(),
            "reporting operations as files is the bug"
        );
    }

    #[test]
    fn a_file_left_behind_is_not_counted_as_moved() {
        let dir = messy();
        let (_, _, plan) = plan_for(&spot(dir.path()), &Shows::new()).expect("plan");
        assert_eq!(files_moved(&plan, 1, 0), 0, "the one mover was skipped");
        assert_eq!(files_moved(&plan, 0, 1), 0, "or it failed");
        assert_eq!(files_moved(&plan, 9, 9), 0, "and it never goes negative");
    }

    /// The window has to be able to ask both of these, or a redesign needs
    /// Rust work halfway through. Split out from the `#[tauri::command]`
    /// wrappers for exactly the reason the rest of this file is: a command
    /// needs an `AppHandle` and cannot be called from a test.
    #[test]
    fn the_window_can_read_a_folders_shape_without_it_having_rules_yet() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("a.txt"), b"one").unwrap();
        std::fs::create_dir_all(dir.path().join("Work/Clients/Acme")).unwrap();
        std::fs::write(dir.path().join("Work/Clients/Acme/b.txt"), b"two").unwrap();

        // No `.tungstate/policy.toml` anywhere: learning happens before there
        // are rules, which is the whole chicken-and-egg `PROBE` exists for.
        let view = learn(&spot(dir.path())).expect("a folder with no rules can still be read");
        assert_eq!(view.of, 2);
        assert_eq!(view.loose, 1, "a.txt sits at the top");
        assert!(!view.as_is.is_empty(), "rules come back as text to show");
    }

    #[test]
    fn the_window_can_ask_what_every_layout_would_do() {
        let dir = messy();
        let outcomes =
            compare(&spot(dir.path()), &Shows::new(), false).expect("a folder can be compared");

        // The folder's own rules first, then every built-in layout.
        assert_eq!(outcomes[0].name, "(the rules you have)");
        assert_eq!(outcomes.len(), 1 + tungstate_core::templates::names().len());
        assert!(outcomes.iter().all(|o| o.loads));
        // Counts, not sentences: the window decides how to say it.
        assert!(outcomes.iter().any(|o| o.files > 0));
    }

    #[test]
    fn photos_are_organised_by_what_smart_search_saw_in_them() {
        let dir = tempfile::tempdir().expect("temp dir");
        let an_hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        for name in ["dog.jpg", "lunch.jpg", "unknown.jpg"] {
            let path = dir.path().join(name);
            std::fs::write(&path, b"jpeg").unwrap();
            // Past the layout's cooldown, which leaves fresh files alone.
            std::fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|f| f.set_modified(an_hour_ago))
                .unwrap();
        }
        let root = dir.path().to_str().expect("utf-8").trim_end_matches('/');
        let shows: Shows = [
            (format!("{root}/dog.jpg"), "pets"),
            (format!("{root}/lunch.jpg"), "food"),
        ]
        .into_iter()
        .collect();
        let spot = spot(dir.path());

        // Offered only where smart search knows what photos show.
        let named = |smart| {
            compare(&spot, &shows, smart)
                .expect("compared")
                .into_iter()
                .find(|o| o.name == "by-content")
        };
        assert!(named(false).is_none());
        assert_eq!(named(true).expect("offered").files, 2);

        write_layout(&spot, "by-content").expect("rules written");
        let view = preview(&spot, &journal(), &shows).expect("preview");
        let mut moves: Vec<(&str, &str)> = view
            .moves
            .iter()
            .map(|m| (m.from.as_str(), m.to.as_str()))
            .collect();
        moves.sort_unstable();
        assert_eq!(
            moves,
            [("dog.jpg", "Pets/dog.jpg"), ("lunch.jpg", "Food/lunch.jpg")]
        );
        // Without smart search nothing is known, so nothing moves.
        assert_eq!(
            preview(&spot, &journal(), &Shows::new())
                .expect("preview")
                .files,
            0
        );
    }

    /// The result of a tidy arrives as numbers. A window that receives
    /// `"moved 5 file(s)"` can only print it -- it cannot show the 5 large,
    /// put an undo beside it, or word it differently, without changing Rust.
    #[test]
    fn a_tidys_result_is_counted_rather_than_worded() {
        let done = TidyDone {
            moved: 5,
            skipped: 1,
            failed: 0,
            already_tidy: false,
        };
        let json = serde_json::to_value(done).expect("serialises for the window");
        assert_eq!(json["moved"], 5);
        assert_eq!(json["skipped"], 1);
        assert_eq!(json["already_tidy"], false);
        // Nothing to do is its own answer, not "moved 0".
        let nothing = TidyDone {
            moved: 0,
            skipped: 0,
            failed: 0,
            already_tidy: true,
        };
        assert_eq!(
            serde_json::to_value(nothing).expect("serialises")["already_tidy"],
            true
        );
    }

    #[test]
    fn a_folder_takes_its_name_from_its_directory() {
        assert_eq!(label_for("/Users/me/Downloads"), "Downloads");
        assert_eq!(label_for(r"C:\Users\me\Pictures"), "Pictures");
    }

    #[test]
    fn a_folder_on_a_connection_is_named_by_its_last_part_or_the_connection() {
        assert_eq!(label_for("nas:media"), "media");
        assert_eq!(label_for("nas:media/2024"), "2024");
        assert_eq!(label_for("nas:"), "nas");
    }
}
