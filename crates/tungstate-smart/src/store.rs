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
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Item, Result, SmartError};

/// The newest table layout. Older files are brought up to it, step by step.
const SCHEMA: i64 = 2;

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

/// Around each matched word in a [`TextHit`]'s snippet. Control characters,
/// so no text read from a file can be mistaken for them, and the window can
/// show the words in bold without treating any of them as markup.
pub const MARK: (char, char) = ('\u{2}', '\u{3}');

fn sql(context: &'static str) -> impl FnOnce(rusqlite::Error) -> SmartError {
    move |source| SmartError::Sqlite { context, source }
}

/// One kind of reading done to a file, as a bit in `files.passes`, so a
/// later kind (what a photo shows, F3d) is one more bit rather than a
/// rebuild of what is already read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// The words in it.
    Text,
}

impl Pass {
    fn bit(self) -> i64 {
        match self {
            Self::Text => 1,
        }
    }
}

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

/// The index, open.
pub struct SmartIndex {
    conn: Mutex<Connection>,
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
        for (step, layout) in [(1, V1), (2, V2)] {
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
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // Every write is one statement, so a panic leaves nothing half done.
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Of `items`, the ones `pass` has not read yet, in the order given; and
    /// how far it has got with them. Changes nothing.
    ///
    /// One read of the whole table into a map rather than a query per file:
    /// a phone has tens of thousands, and this runs on every start.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn due(&self, items: &[Item], pass: Pass) -> Result<(Vec<Item>, Progress)> {
        let known = self.known()?;
        let due: Vec<Item> = items
            .iter()
            .filter(|p| {
                known.get(&p.path).is_none_or(|&(size, modified, passes)| {
                    !same(p, size, modified) || passes & pass.bit() == 0
                })
            })
            .cloned()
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
    /// # Errors
    /// [`SmartError::Sqlite`]; nothing is forgotten.
    pub fn forget_others(&self, items: &[Item]) -> Result<usize> {
        let here: HashSet<&str> = items.iter().map(|p| p.path.as_str()).collect();
        let gone: Vec<String> = self
            .known()?
            .into_keys()
            .filter(|p| !here.contains(p.as_str()))
            .collect();
        if gone.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock();
        let tx = conn
            .transaction()
            .map_err(sql("forgetting deleted files"))?;
        {
            let mut forget = tx
                .prepare_cached("DELETE FROM files WHERE path = ?1")
                .map_err(sql("forgetting deleted files"))?;
            for path in &gone {
                forget
                    .execute([path])
                    .map_err(sql("forgetting deleted files"))?;
            }
        }
        tx.commit().map_err(sql("forgetting deleted files"))?;
        Ok(gone.len())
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

    /// `pass` has read `item` and found `text`.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn record(&self, item: &Item, pass: Pass, text: &str) -> Result<()> {
        self.keep(item, pass, Some(text))
    }

    /// `pass` could not read `item`, and will not try again until it
    /// changes. A file that fails today fails tomorrow; trying it on every
    /// run would make each one slower.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn unreadable(&self, item: &Item, pass: Pass) -> Result<()> {
        self.keep(item, pass, None)
    }

    fn keep(&self, item: &Item, pass: Pass, text: Option<&str>) -> Result<()> {
        let size = i64::try_from(item.size).unwrap_or(i64::MAX);
        let failed = if text.is_some() { 0 } else { pass.bit() };
        // The search's markers must stay unambiguous.
        let text = text.map(|t| t.replace([MARK.0, MARK.1], " "));
        // A row for an older version of the file starts over: what earlier
        // passes read belongs to the file that was there before.
        self.lock()
            .execute(
                "INSERT INTO files (path, size, modified, passes, failed, text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (path) DO UPDATE SET
                     passes = CASE WHEN size = excluded.size AND modified IS excluded.modified
                              THEN passes | excluded.passes ELSE excluded.passes END,
                     failed = CASE WHEN size = excluded.size AND modified IS excluded.modified
                              THEN failed | excluded.failed ELSE excluded.failed END,
                     text = excluded.text,
                     size = excluded.size,
                     modified = excluded.modified",
                params![item.path, size, item.modified, pass.bit(), failed, text],
            )
            .map(drop)
            .map_err(sql("saving what was read"))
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

    /// Forget everything read, as when smart search's files are removed,
    /// and give the space back: `VACUUM` alone leaves the freed pages in the
    /// write-ahead log until a checkpoint, so it is truncated too.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn clear(&self) -> Result<()> {
        self.lock()
            .execute_batch(
                "DELETE FROM files;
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

/// A file as it was when read: size, time changed, passes done.
type Seen = (i64, Option<i64>, i64);

fn same(item: &Item, size: i64, modified: Option<i64>) -> bool {
    i64::try_from(item.size).is_ok_and(|s| s == size) && item.modified == modified
}
