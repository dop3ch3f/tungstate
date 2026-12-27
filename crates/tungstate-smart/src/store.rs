//! What has been read from each picture, kept between runs.
//!
//! Unlike the name index this is slow to rebuild (an hour of reading on a
//! full phone), so it lives in the app's data folder, which Android does not
//! clear to make room, and its tables grow by migration rather than being
//! dropped when they change.
//!
//! A picture is known by its path, size and time changed. If any of the three
//! differs, it is a different picture and is read again.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Picture, Result, SmartError};

/// The newest table layout. Older files are brought up to it, step by step.
const SCHEMA: i64 = 1;

fn sql(context: &'static str) -> impl FnOnce(rusqlite::Error) -> SmartError {
    move |source| SmartError::Sqlite { context, source }
}

/// One kind of reading done to a picture, as a bit in `pictures.passes`, so
/// a later kind (what a photo shows, F3d) is one more bit rather than a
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

/// How far the index has got through the pictures it was shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    /// Read, or found unreadable.
    pub done: usize,
    /// Every picture.
    pub total: usize,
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

    fn ready(conn: Connection) -> Result<Self> {
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        // One write per picture read, a few a second: NORMAL keeps them cheap
        // and loses at most the last few to a power cut, which are read again.
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(sql("setting up"))?;
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(sql("reading its version"))?;
        if version < 1 {
            conn.execute_batch(
                "CREATE TABLE pictures (
                     path     TEXT    PRIMARY KEY,
                     size     INTEGER NOT NULL,
                     modified INTEGER,
                     passes   INTEGER NOT NULL DEFAULT 0,
                     -- Tried and could not be read, for every pass in
                     -- `passes`; tried again only when the file changes.
                     failed   INTEGER NOT NULL DEFAULT 0,
                     text     TEXT
                 );",
            )
            .map_err(sql("creating its tables"))?;
        }
        conn.pragma_update(None, "user_version", SCHEMA)
            .map_err(sql("recording its version"))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // Every write is one statement, so a panic leaves nothing half done.
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Of `pictures`, the ones `pass` has not read yet, in the order given;
    /// and how far it has got with them. Changes nothing.
    ///
    /// One read of the whole table into a map rather than a query per
    /// picture: a phone has tens of thousands, and this runs on every start.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn due(&self, pictures: &[Picture], pass: Pass) -> Result<(Vec<Picture>, Progress)> {
        let known = self.known()?;
        let due: Vec<Picture> = pictures
            .iter()
            .filter(|p| {
                known.get(&p.path).is_none_or(|&(size, modified, passes)| {
                    !same(p, size, modified) || passes & pass.bit() == 0
                })
            })
            .cloned()
            .collect();
        let progress = Progress {
            done: pictures.len() - due.len(),
            total: pictures.len(),
        };
        Ok((due, progress))
    }

    /// Forget every picture not in `pictures`: they were deleted, and their
    /// words should not be found. Answers how many went. Only for a complete
    /// list; a partial one would throw away what was read from the rest.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`]; nothing is forgotten.
    pub fn forget_others(&self, pictures: &[Picture]) -> Result<usize> {
        let here: HashSet<&str> = pictures.iter().map(|p| p.path.as_str()).collect();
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
            .map_err(sql("forgetting deleted pictures"))?;
        {
            let mut forget = tx
                .prepare_cached("DELETE FROM pictures WHERE path = ?1")
                .map_err(sql("forgetting deleted pictures"))?;
            for path in &gone {
                forget
                    .execute([path])
                    .map_err(sql("forgetting deleted pictures"))?;
            }
        }
        tx.commit().map_err(sql("forgetting deleted pictures"))?;
        Ok(gone.len())
    }

    /// Every picture read so far, by path.
    fn known(&self) -> Result<HashMap<String, Seen>> {
        let conn = self.lock();
        let mut all = conn
            .prepare("SELECT path, size, modified, passes FROM pictures")
            .map_err(sql("reading what was read"))?;
        let rows = all
            .query_map([], |row| {
                Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)))
            })
            .map_err(sql("reading what was read"))?;
        rows.collect::<std::result::Result<_, _>>()
            .map_err(sql("reading what was read"))
    }

    /// `pass` has read `picture` and found `text`.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn record(&self, picture: &Picture, pass: Pass, text: &str) -> Result<()> {
        self.keep(picture, pass, Some(text))
    }

    /// `pass` could not read `picture`, and will not try again until it
    /// changes. A picture that fails today fails tomorrow; trying it on
    /// every run would make each one slower.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn unreadable(&self, picture: &Picture, pass: Pass) -> Result<()> {
        self.keep(picture, pass, None)
    }

    fn keep(&self, picture: &Picture, pass: Pass, text: Option<&str>) -> Result<()> {
        let size = i64::try_from(picture.size).unwrap_or(i64::MAX);
        let failed = if text.is_some() { 0 } else { pass.bit() };
        // A row for an older version of the file starts over: what earlier
        // passes read belongs to the picture that was there before.
        self.lock()
            .execute(
                "INSERT INTO pictures (path, size, modified, passes, failed, text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (path) DO UPDATE SET
                     passes = CASE WHEN size = excluded.size AND modified IS excluded.modified
                              THEN passes | excluded.passes ELSE excluded.passes END,
                     failed = CASE WHEN size = excluded.size AND modified IS excluded.modified
                              THEN failed | excluded.failed ELSE excluded.failed END,
                     text = excluded.text,
                     size = excluded.size,
                     modified = excluded.modified",
                params![
                    picture.path,
                    size,
                    picture.modified,
                    pass.bit(),
                    failed,
                    text
                ],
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
            .query_row("SELECT text FROM pictures WHERE path = ?1", [path], |row| {
                row.get::<_, Option<String>>(0)
            })
            .optional()
            .map(Option::flatten)
            .map_err(sql("reading a picture's words"))
    }

    /// Forget everything read, as when smart search's files are removed,
    /// and give the space back: `VACUUM` alone leaves the freed pages in the
    /// write-ahead log until a checkpoint, so it is truncated too.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn clear(&self) -> Result<()> {
        self.lock()
            .execute_batch("DELETE FROM pictures; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(sql("emptying"))
    }

    /// Whether nothing has been read yet.
    ///
    /// # Errors
    /// [`SmartError::Sqlite`].
    pub fn is_empty(&self) -> Result<bool> {
        self.lock()
            .query_row("SELECT NOT EXISTS (SELECT 1 FROM pictures)", [], |row| {
                row.get(0)
            })
            .map_err(sql("counting"))
    }
}

/// A picture as it was when read: size, time changed, passes done.
type Seen = (i64, Option<i64>, i64);

fn same(picture: &Picture, size: i64, modified: Option<i64>) -> bool {
    i64::try_from(picture.size).is_ok_and(|s| s == size) && picture.modified == modified
}
