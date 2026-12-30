//! What has been read from each photo and document, kept between runs, and
//! searched.
//!
//! Unlike the name index this is slow to rebuild (an hour of reading on a
//! full phone), so it lives in the app's data folder, which Android does not
//! clear to make room, and its tables grow by migration rather than being
//! dropped when they change.
//!
//! A file is known by its path, size and time changed. If any of the three
//! differs, it is a different file and is read again.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};

use crate::groups::{self, Group, Sorter};
use crate::{Item, Result, SmartError};

/// The newest table layout. Older files are brought up to it, step by step.
const SCHEMA: i64 = 3;

/// Version 1: one row per picture.
const V1: &str = "
    CREATE TABLE pictures (
        path     TEXT    PRIMARY KEY,
        size     INTEGER NOT NULL,
        modified INTEGER,
        passes   INTEGER NOT NULL DEFAULT 0,
        -- Tried and could not be read, for every pass in `passes`; tried
        -- again only when the file changes.
        failed   INTEGER NOT NULL DEFAULT 0,
        text     TEXT
    );
";

/// Version 2: documents too, so `files`; and its text searchable.
///
/// The search table is "external content": the text lives once, in `files`,
/// and the triggers keep `files_fts` in step. It finds a row by `id`, which is
/// why `files` gains one: a table without an `INTEGER PRIMARY KEY` may have
/// its row numbers changed by `VACUUM`, which would point every match at the
/// wrong file.
const V2: &str = "
    CREATE TABLE files (
        id       INTEGER PRIMARY KEY,
        path     TEXT    NOT NULL UNIQUE,
        size     INTEGER NOT NULL,
        modified INTEGER,
        passes   INTEGER NOT NULL DEFAULT 0,
        failed   INTEGER NOT NULL DEFAULT 0,
        text     TEXT
    );
    INSERT INTO files (path, size, modified, passes, failed, text)
        SELECT path, size, modified, passes, failed, text FROM pictures;
    DROP TABLE pictures;
    CREATE VIRTUAL TABLE files_fts USING fts5(
        text, content = 'files', content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
    );
    INSERT INTO files_fts (files_fts) VALUES ('rebuild');
    CREATE TRIGGER files_ai AFTER INSERT ON files BEGIN
        INSERT INTO files_fts (rowid, text) VALUES (new.id, new.text);
    END;
    CREATE TRIGGER files_ad AFTER DELETE ON files BEGIN
        INSERT INTO files_fts (files_fts, rowid, text) VALUES ('delete', old.id, old.text);
    END;
    CREATE TRIGGER files_au AFTER UPDATE OF text ON files BEGIN
        INSERT INTO files_fts (files_fts, rowid, text) VALUES ('delete', old.id, old.text);
        INSERT INTO files_fts (rowid, text) VALUES (new.id, new.text);
    END;
";

/// Version 3: what each photo shows, as a vector ([`crate::looks`]).
///
/// A table of its own rather than a column: search reads every vector, and
/// here it reads only them, not past each file's text. A vector belongs to
/// one version of its file, so it goes when the file changes or goes.
///
/// The text search's update trigger now skips writes that leave the text as
/// it was, as recording a photo's vector does.
const V3: &str = "
    CREATE TABLE looks (
        id     INTEGER PRIMARY KEY,
        vector BLOB    NOT NULL
    );
    CREATE TRIGGER files_looks_ad AFTER DELETE ON files BEGIN
        DELETE FROM looks WHERE id = old.id;
    END;
    CREATE TRIGGER files_looks_au AFTER UPDATE OF size, modified ON files
    WHEN old.size IS NOT new.size OR old.modified IS NOT new.modified BEGIN
        DELETE FROM looks WHERE id = old.id;
    END;
    DROP TRIGGER files_au;
    CREATE TRIGGER files_au AFTER UPDATE OF text ON files
    WHEN old.text IS NOT new.text BEGIN
        INSERT INTO files_fts (files_fts, rowid, text) VALUES ('delete', old.id, old.text);
        INSERT INTO files_fts (rowid, text) VALUES (new.id, new.text);
    END;
";

/// Around each matched word in a [`TextHit`]'s snippet. Control characters,
/// so no text read from a file can be mistaken for them, and the window can
/// show the words in bold without treating any of them as markup.
pub const MARK: (char, char) = ('\u{2}', '\u{3}');

fn sql(context: &'static str) -> impl FnOnce(rusqlite::Error) -> SmartError {
    move |source| SmartError::Sqlite { context, source }
}

/// One kind of reading done to a file, as a bit in `files.passes`, so a new
/// kind is one more bit rather than a rebuild of what is already read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pass {
    /// The words in it.
    Text,
    /// What a photo shows.
    Looks,
}

impl Pass {
    fn bit(self) -> i64 {
        match self {
            Self::Text => 1,
            Self::Looks => 2,
        }
    }
}

/// A file with the passes it still needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// The file.
    pub item: Item,
    /// The passes asked for that have not read it yet, in the order asked.
    pub passes: Vec<Pass>,
}

/// A photo whose looks match a search.
#[derive(Debug, Clone, PartialEq)]
pub struct LookHit {
    /// The full path.
    pub path: String,
    /// How much more it looks like the search than like a photo of anything:
    /// [`LOOKS_FLOOR`] and up, rarely past 0.1.
    pub score: f32,
}

/// The least a photo must stand out for a search, against
/// [`crate::WordLooks::search`]'s vector, to be shown. On real photos, ones
/// that show the search scored 0.02 ("beach") to 0.1 ("dog on a beach"), and
/// every photo that didn't scored below 0.01 (docs/slices/f3d-tour.md).
pub const LOOKS_FLOOR: f32 = 0.015;

/// A vector's numbers are kept as bytes, each a step of 1/127: a quarter of
/// the space of floats, and the error it adds to a score (about 0.002) is
/// far below the gap between a match and a miss.
pub(crate) const STEPS: f32 = 127.0;

/// How far the index has got through the files it was shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    /// Read, or found unreadable.
    pub done: usize,
    /// Every file.
    pub total: usize,
}

impl std::ops::Add for Progress {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            done: self.done + other.done,
            total: self.total + other.total,
        }
    }
}

/// A file whose words match a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextHit {
    /// The full path.
    pub path: String,
    /// The words around the match, each matched word between [`MARK`]s.
    pub snippet: String,
}

/// The best matches, and how many there are in all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// Every match, past the ones listed.
    pub total: usize,
    /// The best first.
    pub hits: Vec<TextHit>,
}

/// A photo, and the group it was sorted into.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// The full path.
    pub path: String,
    /// What it shows.
    pub group: Group,
    /// How well: its best caption's score, for putting the clearest first.
    pub score: f32,
}

/// The index, open.
pub struct SmartIndex {
    conn: Mutex<Connection>,
    /// The last sorting into groups, and the connection's change count when
    /// it was made: any write since, triggers' included, makes it stale.
    sorted: Mutex<Option<(u64, Arc<Vec<Shown>>)>>,
}

impl SmartIndex {
    /// Open the index at `path`, creating it or bringing it up to date.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`] if the file cannot be opened or set up.
    pub fn open(path: &Path) -> Result<Self> {
        Self::ready(Connection::open(path).map_err(sql("opening"))?)
    }

    /// An index that lives only as long as this value, for tests.
    ///
    /// # Errors
    /// As [`SmartIndex::open`].
    pub fn open_in_memory() -> Result<Self> {
        Self::ready(Connection::open_in_memory().map_err(sql("opening"))?)
    }

    fn ready(mut conn: Connection) -> Result<Self> {
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        // One write per file read, a few a second: NORMAL keeps them cheap
        // and loses at most the last few to a power cut, which are read again.
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(sql("setting up"))?;
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(sql("reading its version"))?;
        // Each step and its version number land together, or neither does.
        let tx = conn.transaction().map_err(sql("bringing it up to date"))?;
        for (step, layout) in [(1, V1), (2, V2), (3, V3)] {
            if version < step {
                tx.execute_batch(layout)
                    .map_err(sql("bringing it up to date"))?;
            }
        }
        tx.pragma_update(None, "user_version", SCHEMA)
            .map_err(sql("recording its version"))?;
        tx.commit().map_err(sql("bringing it up to date"))?;
        Ok(Self {
            conn: Mutex::new(conn),
            sorted: Mutex::new(None),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // Every write is one statement, so a panic leaves nothing half done.
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Of `items`, the ones some of `passes` have not read yet, in the order
    /// given, each with the passes it needs; and how far they have got, a
    /// file counting as done once every pass has read it. Changes nothing.
    ///
    /// One read of the whole table into a map rather than a query per file:
    /// a phone has tens of thousands, and this runs on every start.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn due(&self, items: &[Item], passes: &[Pass]) -> Result<(Vec<Due>, Progress)> {
        let known = self.known()?;
        let due: Vec<Due> = items
            .iter()
            .filter_map(|item| {
                // A changed file is a new one: every pass reads it again.
                let done = known
                    .get(&item.path)
                    .filter(|&&(size, modified, _)| same(item, size, modified))
                    .map_or(0, |&(_, _, done)| done);
                let passes: Vec<Pass> = passes
                    .iter()
                    .copied()
                    .filter(|pass| done & pass.bit() == 0)
                    .collect();
                (!passes.is_empty()).then(|| Due {
                    item: item.clone(),
                    passes,
                })
            })
            .collect();
        let progress = Progress {
            done: items.len() - due.len(),
            total: items.len(),
        };
        Ok((due, progress))
    }

    /// Forget every file not in `items`: they were deleted, and their words
    /// should not be found. Answers how many went. Only for a complete list;
    /// a partial one would throw away what was read from the rest.
    ///
    /// A file that moved is gone from one path and new at another, with the
    /// same name, size and time. What was read from it follows it there
    /// instead, so organising a folder doesn't mean reading it all again.
    /// When two new files could each be the one that moved, neither is
    /// taken for it, and both are read.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`]; nothing is forgotten.
    pub fn forget_others(&self, items: &[Item]) -> Result<usize> {
        let known = self.known()?;
        let here: HashSet<&str> = items.iter().map(|p| p.path.as_str()).collect();
        let gone: Vec<(&String, &Seen)> = known
            .iter()
            .filter(|(p, _)| !here.contains(p.as_str()))
            .collect();
        if gone.is_empty() {
            return Ok(0);
        }
        // `None` marks a name, size and time that more than one new file has.
        let mut arrived: HashMap<(&str, i64, Option<i64>), Option<&str>> = HashMap::new();
        for item in items.iter().filter(|i| !known.contains_key(&i.path)) {
            let size = i64::try_from(item.size).unwrap_or(i64::MAX);
            arrived
                .entry((name_of(&item.path), size, item.modified))
                .and_modify(|to| *to = None)
                .or_insert(Some(&item.path));
        }
        let mut conn = self.lock();
        let tx = conn
            .transaction()
            .map_err(sql("forgetting deleted files"))?;
        let mut deleted = 0;
        {
            let mut forget = tx
                .prepare_cached("DELETE FROM files WHERE path = ?1")
                .map_err(sql("forgetting deleted files"))?;
            let mut follow = tx
                .prepare_cached("UPDATE files SET path = ?2 WHERE path = ?1")
                .map_err(sql("following moved files"))?;
            for (path, &(size, modified, _)) in gone {
                // `remove`, so two files gone alike can't both claim one.
                if let Some(Some(to)) = arrived.remove(&(name_of(path), size, modified)) {
                    follow
                        .execute([path.as_str(), to])
                        .map_err(sql("following moved files"))?;
                } else {
                    deleted += 1;
                    forget
                        .execute([path])
                        .map_err(sql("forgetting deleted files"))?;
                }
            }
        }
        tx.commit().map_err(sql("forgetting deleted files"))?;
        Ok(deleted)
    }

    /// Every file read so far, by path.
    fn known(&self) -> Result<HashMap<String, Seen>> {
        let conn = self.lock();
        let mut all = conn
            .prepare("SELECT path, size, modified, passes FROM files")
            .map_err(sql("reading what was read"))?;
        let rows = all
            .query_map([], |row| {
                Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)))
            })
            .map_err(sql("reading what was read"))?;
        rows.collect::<std::result::Result<_, _>>()
            .map_err(sql("reading what was read"))
    }

    /// The text pass has read `item` and found `text`.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn record(&self, item: &Item, text: &str) -> Result<()> {
        // The search's markers must stay unambiguous.
        let text = text.replace([MARK.0, MARK.1], " ");
        keep(&self.lock(), item, Pass::Text, Some(&text), false).map(drop)
    }

    /// The looks pass has read `item` and found `vector`, of unit length.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn record_looks(&self, item: &Item, vector: &[f32]) -> Result<()> {
        #[allow(clippy::cast_possible_truncation)]
        let bytes: Vec<u8> = vector
            .iter()
            .map(|x| ((x * STEPS).round().clamp(-STEPS, STEPS) as i8).cast_unsigned())
            .collect();
        let mut conn = self.lock();
        // Both or neither, so a photo is never marked as looked at without
        // its vector.
        let tx = conn.transaction().map_err(sql("saving what was read"))?;
        let id = keep(&tx, item, Pass::Looks, None, false)?;
        tx.execute(
            "INSERT OR REPLACE INTO looks (id, vector) VALUES (?1, ?2)",
            params![id, bytes],
        )
        .map_err(sql("saving what was read"))?;
        tx.commit().map_err(sql("saving what was read"))
    }

    /// `pass` could not read `item`, and will not try again until it
    /// changes. A file that fails today fails tomorrow; trying it on every
    /// run would make each one slower.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn unreadable(&self, item: &Item, pass: Pass) -> Result<()> {
        keep(&self.lock(), item, pass, None, true).map(drop)
    }

    /// The words read from `path`, if it has been read.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn text(&self, path: &str) -> Result<Option<String>> {
        self.lock()
            .query_row("SELECT text FROM files WHERE path = ?1", [path], |row| {
                row.get::<_, Option<String>>(0)
            })
            .optional()
            .map(Option::flatten)
            .map_err(sql("reading a file's words"))
    }

    /// Files with a word starting with each word of `query`, best first, at
    /// most `most` of them. Typed words are made safe the same way the name
    /// search makes them, so nothing typed is read as query syntax.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn find(&self, query: &str, most: usize) -> Result<Found> {
        let Some(expr) = tungstate_index::match_expr(query) else {
            return Ok(Found::default());
        };
        let conn = self.lock();
        let total: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM files_fts WHERE files_fts MATCH ?1",
                [&expr],
                |row| row.get(0),
            )
            .map_err(sql("counting matches"))?;
        // 12 words around the best-matching part; `rank` puts files where
        // the words are many and close together first.
        let mut best = conn
            .prepare_cached(
                "SELECT f.path, snippet(files_fts, 0, char(2), char(3), '…', 12)
                 FROM files_fts JOIN files f ON f.id = files_fts.rowid
                 WHERE files_fts MATCH ?1
                 ORDER BY rank
                 LIMIT ?2",
            )
            .map_err(sql("searching"))?;
        let hits = best
            .query_map(
                params![expr, i64::try_from(most).unwrap_or(i64::MAX)],
                |row| {
                    Ok(TextHit {
                        path: row.get(0)?,
                        snippet: row.get(1)?,
                    })
                },
            )
            .map_err(sql("searching"))?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(sql("reading matches"))?;
        Ok(Found {
            total: usize::try_from(total).unwrap_or(0),
            hits,
        })
    }

    /// The photos that look most like `search` (from
    /// [`crate::WordLooks::search`]), best first, at most `most`, leaving out
    /// any scoring under [`LOOKS_FLOOR`].
    ///
    /// Compares against every photo's vector: 10,000 photos is 5 MB read and
    /// 5 million multiplications, a few tens of milliseconds on a phone. Only
    /// a photo that clears the floor costs its path.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn looks_like(&self, search: &[f32], most: usize) -> Result<Vec<LookHit>> {
        // Scaled once here rather than each stored byte, each time.
        let search: Vec<f32> = search.iter().map(|x| x / STEPS).collect();
        let conn = self.lock();
        let mut every = conn
            .prepare_cached("SELECT l.vector, f.path FROM looks l JOIN files f ON f.id = l.id")
            .map_err(sql("searching photos"))?;
        let mut rows = every.query([]).map_err(sql("searching photos"))?;
        let mut hits = Vec::new();
        while let Some(row) = rows.next().map_err(sql("searching photos"))? {
            let vector = row
                .get_ref(0)
                .and_then(|v| v.as_blob().map_err(Into::into))
                .map_err(sql("searching photos"))?;
            let score: f32 = vector
                .iter()
                .zip(&search)
                .map(|(&b, x)| f32::from(b.cast_signed()) * x)
                .sum();
            if score >= LOOKS_FLOOR {
                let path = row.get(1).map_err(sql("searching photos"))?;
                hits.push(LookHit { path, score });
            }
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(most);
        Ok(hits)
    }

    /// Every photo looked at that falls into a group, screenshots aside, in
    /// no particular order.
    ///
    /// Each photo costs a few dozen dot products, so 10,000 take a moment;
    /// the answer is kept until the index next changes, so a screen that
    /// asks again finds it ready.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn sorted(&self, sorter: &Sorter) -> Result<Arc<Vec<Shown>>> {
        let conn = self.lock();
        let now = conn.total_changes();
        let mut kept = self.sorted.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, shown)) = kept.as_ref()
            && *at == now
        {
            return Ok(Arc::clone(shown));
        }
        let mut every = conn
            .prepare_cached("SELECT l.vector, f.path FROM looks l JOIN files f ON f.id = l.id")
            .map_err(sql("sorting photos"))?;
        let mut rows = every.query([]).map_err(sql("sorting photos"))?;
        let mut shown = Vec::new();
        while let Some(row) = rows.next().map_err(sql("sorting photos"))? {
            let path: String = row.get(1).map_err(sql("sorting photos"))?;
            if groups::is_screenshot(&path) {
                continue;
            }
            let vector = row
                .get_ref(0)
                .and_then(|v| v.as_blob().map_err(Into::into))
                .map_err(sql("sorting photos"))?;
            if let Some((group, score)) = sorter.sort(vector) {
                shown.push(Shown { path, group, score });
            }
        }
        let shown = Arc::new(shown);
        *kept = Some((now, Arc::clone(&shown)));
        Ok(shown)
    }

    /// Whether any photo has been looked at, so search has something to
    /// compare against.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn has_looks(&self) -> Result<bool> {
        self.lock()
            .query_row("SELECT EXISTS (SELECT 1 FROM looks)", [], |row| row.get(0))
            .map_err(sql("counting"))
    }

    /// Forget what every photo shows, keeping the words read, as when that
    /// part of smart search is switched off and its files removed.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn forget_looks(&self) -> Result<()> {
        self.lock()
            .execute_batch(
                "BEGIN;
                 DELETE FROM looks;
                 -- 2 is Pass::Looks.
                 UPDATE files SET passes = passes & ~2, failed = failed & ~2 WHERE passes & 2;
                 COMMIT;
                 VACUUM;
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .map_err(sql("forgetting what photos show"))
    }

    /// Forget everything read, as when smart search's files are removed,
    /// and give the space back: `VACUUM` alone leaves the freed pages in the
    /// write-ahead log until a checkpoint, so it is truncated too.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn clear(&self) -> Result<()> {
        self.lock()
            .execute_batch(
                "DELETE FROM looks;
                 DELETE FROM files;
                 INSERT INTO files_fts (files_fts) VALUES ('optimize');
                 VACUUM;
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .map_err(sql("emptying"))
    }

    /// Whether nothing has been read yet.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn is_empty(&self) -> Result<bool> {
        self.lock()
            .query_row("SELECT NOT EXISTS (SELECT 1 FROM files)", [], |row| {
                row.get(0)
            })
            .map_err(sql("counting"))
    }
}

/// Notes that `pass` has read `item`, or `failed` to, with the words found
/// when it is the text pass; answers the file's row id.
///
/// A row for an older version of the file starts over: what earlier passes
/// read belongs to the file that was there before (its vector goes by
/// trigger). Otherwise each pass changes only its own reading, so finding
/// what a photo shows never wipes the words read from it.
fn keep(
    conn: &Connection,
    item: &Item,
    pass: Pass,
    text: Option<&str>,
    failed: bool,
) -> Result<i64> {
    let size = i64::try_from(item.size).unwrap_or(i64::MAX);
    let failed = if failed { pass.bit() } else { 0 };
    conn.query_row(
        "INSERT INTO files (path, size, modified, passes, failed, text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (path) DO UPDATE SET
             passes = CASE WHEN size = excluded.size AND modified IS excluded.modified
                      THEN passes | excluded.passes ELSE excluded.passes END,
             failed = CASE WHEN size = excluded.size AND modified IS excluded.modified
                      THEN failed | excluded.failed ELSE excluded.failed END,
             text = CASE WHEN size = excluded.size AND modified IS excluded.modified AND NOT ?7
                    THEN text ELSE excluded.text END,
             size = excluded.size,
             modified = excluded.modified
         RETURNING id",
        params![
            item.path,
            size,
            item.modified,
            pass.bit(),
            failed,
            text,
            pass == Pass::Text
        ],
        |row| row.get(0),
    )
    .map_err(sql("saving what was read"))
}

/// A file as it was when read: size, time changed, passes done.
type Seen = (i64, Option<i64>, i64);

/// The last part of a path.
fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn same(item: &Item, size: i64, modified: Option<i64>) -> bool {
    i64::try_from(item.size).is_ok_and(|s| s == size) && item.modified == modified
}
