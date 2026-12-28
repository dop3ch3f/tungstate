//! Every file's name, ready to search.
//!
//! A picture of what is on the disk, not a record of anything tungstate did,
//! so it lives apart from the journal: in the cache folder, in a database of
//! its own. The system may delete it, a schema change throws it away, and
//! nothing is lost either way, because it is rebuilt from the disk. Kept out
//! of the journal for the same reason, and one more: a first build writes a
//! quarter of a million rows, and the journal's one writer would make a
//! transfer wait behind them.
//!
//! The caller feeds it. On Android that is the system's own media index,
//! which already knows every file; a desktop can feed it from a walk.
//! Each file arrives with a `key` that names it to whatever fed it, so a
//! renamed file replaces its old row instead of joining it.
//!
//! It answers two questions: which names match a word ([`NameIndex::find`]),
//! and what a folder's space is made of ([`NameIndex::sizes`], in `sizes.rs`).

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};

/// Bumped when the tables change. A file at any other version is emptied and
/// rebuilt rather than migrated: it is a cache.
const SCHEMA: i64 = 2;

/// The first answer to a search, and the most a window can usefully show.
pub const MOST: usize = 1000;

/// Anything that can go wrong with the index.
#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    /// SQLite refused.
    #[error("the search index failed while {context}")]
    Sqlite {
        /// What was being attempted.
        context: &'static str,
        /// The underlying failure.
        #[source]
        source: rusqlite::Error,
    },
}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, IndexError>;

fn sql(context: &'static str) -> impl FnOnce(rusqlite::Error) -> IndexError {
    move |source| IndexError::Sqlite { context, source }
}

/// One file or folder, as whatever feeds the index knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// What the feeder calls it: a media index's row id, or the path itself.
    pub key: String,
    /// The full path.
    pub path: String,
    /// The name shown, usually the path's last part.
    pub name: String,
    /// A folder rather than a file.
    pub folder: bool,
    /// Bytes; zero where the feeder did not say.
    pub size: u64,
    /// Milliseconds since the Unix epoch, where known.
    pub modified: Option<i64>,
}

/// One match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The full path.
    pub path: String,
    /// The name.
    pub name: String,
    /// A folder rather than a file.
    pub folder: bool,
    /// Bytes.
    pub size: u64,
    /// Milliseconds since the Unix epoch, where known.
    pub modified: Option<i64>,
}

/// Which matches come first, as the file windows sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    /// Most recently changed first.
    #[default]
    Newest,
    /// Least recently changed first.
    Oldest,
    /// By name, ignoring case.
    Name,
    /// Biggest first.
    Largest,
}

impl Order {
    /// The window's name for it; anything else is [`Order::Newest`].
    #[must_use]
    pub fn parse(name: &str) -> Self {
        match name {
            "oldest" => Self::Oldest,
            "name" => Self::Name,
            "largest" => Self::Largest,
            _ => Self::Newest,
        }
    }

    fn sql(self) -> &'static str {
        match self {
            Self::Newest => "n.modified IS NULL, n.modified DESC",
            Self::Oldest => "n.modified IS NULL, n.modified ASC",
            Self::Name => "n.name COLLATE NOCASE",
            Self::Largest => "n.size DESC",
        }
    }

    /// The order [`NameIndex::find`] lists in, for matches gathered from
    /// elsewhere: folders first, then this order, then by name.
    #[must_use]
    pub fn compare(self, a: &Hit, b: &Hit) -> std::cmp::Ordering {
        // Unknown times last either way, as `IS NULL` sorts them in SQL.
        let by_time = |a: Option<i64>, b: Option<i64>, newest: bool| match (a, b) {
            (Some(a), Some(b)) if newest => b.cmp(&a),
            (Some(a), Some(b)) => a.cmp(&b),
            (a, b) => a.is_none().cmp(&b.is_none()),
        };
        let nocase = |a: &str, b: &str| {
            a.chars()
                .map(|c| c.to_ascii_lowercase())
                .cmp(b.chars().map(|c| c.to_ascii_lowercase()))
        };
        b.folder
            .cmp(&a.folder)
            .then_with(|| match self {
                Self::Newest => by_time(a.modified, b.modified, true),
                Self::Oldest => by_time(a.modified, b.modified, false),
                Self::Name => std::cmp::Ordering::Equal,
                Self::Largest => b.size.cmp(&a.size),
            })
            .then_with(|| nocase(&a.name, &b.name))
    }
}

/// What to search for, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask<'a> {
    /// What was typed.
    pub query: &'a str,
    /// Include names starting with a dot, and everything inside such folders.
    pub hidden: bool,
    /// Which matches come first when there are more than `most`.
    pub order: Order,
    /// At most this many rows; [`Found::total`] still counts them all.
    pub most: usize,
}

/// The answer to a search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    /// Every match, even those past `most`.
    pub total: usize,
    /// The first `most` of them, folders first.
    pub hits: Vec<Hit>,
}

/// The index, open.
pub struct NameIndex {
    conn: Mutex<Connection>,
}

impl NameIndex {
    /// Open the index at `path`, creating it, or starting it over if it was
    /// written by another version.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`] if the file cannot be opened or set up.
    pub fn open(path: &Path) -> Result<Self> {
        Self::ready(Connection::open(path).map_err(sql("opening"))?)
    }

    /// An index that lives only as long as this value, for tests.
    ///
    /// # Errors
    /// As [`NameIndex::open`].
    pub fn open_in_memory() -> Result<Self> {
        Self::ready(Connection::open_in_memory().map_err(sql("opening"))?)
    }

    fn ready(conn: Connection) -> Result<Self> {
        // A lost write costs a rebuild, never data, so no fsync per batch.
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        conn.pragma_update(None, "synchronous", "OFF")
            .map_err(sql("setting up"))?;
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(sql("reading its version"))?;
        if version != SCHEMA {
            conn.execute_batch(TABLES)
                .map_err(sql("creating its tables"))?;
            conn.pragma_update(None, "user_version", SCHEMA)
                .map_err(sql("recording its version"))?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic mid-batch leaves a rolled-back transaction, not a broken
        // index, so a poisoned lock is still safe to use.
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Add these, or bring them up to date, in one transaction.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`]; nothing in the batch is kept.
    pub fn put(&self, batch: &[Named]) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction().map_err(sql("starting a batch"))?;
        {
            let mut insert = tx
                .prepare_cached(
                    "INSERT INTO names (key, path, name, words, folder, hidden, size, modified)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT (key) DO UPDATE SET
                         path = excluded.path, name = excluded.name, words = excluded.words,
                         folder = excluded.folder, hidden = excluded.hidden,
                         size = excluded.size, modified = excluded.modified",
                )
                .map_err(sql("preparing a batch"))?;
            for one in batch {
                insert
                    .execute(params![
                        one.key,
                        one.path,
                        one.name,
                        words(&one.name),
                        one.folder,
                        hidden(&one.path),
                        i64::try_from(one.size).unwrap_or(i64::MAX),
                        one.modified,
                    ])
                    .map_err(sql("adding a name"))?;
            }
        }
        tx.commit().map_err(sql("saving a batch"))
    }

    /// Drop every row whose key is not in `alive`: what the feeder no longer
    /// has. Answers how many went.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn keep_only(&self, alive: &HashSet<String>) -> Result<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction().map_err(sql("starting a sweep"))?;
        // A temporary table rather than `NOT IN (?, ?, …)`: a phone has more
        // files than SQLite takes parameters, and the join is one pass.
        tx.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS alive (key TEXT PRIMARY KEY); DELETE FROM alive;",
        )
        .map_err(sql("starting a sweep"))?;
        {
            let mut add = tx
                .prepare_cached("INSERT OR IGNORE INTO alive (key) VALUES (?1)")
                .map_err(sql("starting a sweep"))?;
            for key in alive {
                add.execute([key]).map_err(sql("listing what is left"))?;
            }
        }
        let gone = tx
            .execute(
                "DELETE FROM names WHERE key NOT IN (SELECT key FROM alive)",
                [],
            )
            .map_err(sql("dropping what is gone"))?;
        tx.execute("DELETE FROM alive", [])
            .map_err(sql("finishing a sweep"))?;
        tx.commit().map_err(sql("finishing a sweep"))?;
        Ok(gone)
    }

    /// Empty it, as when the feeder's own index was rebuilt.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn clear(&self) -> Result<()> {
        self.lock()
            .execute_batch("DELETE FROM names; DELETE FROM meta;")
            .map_err(sql("emptying"))
    }

    /// How many names it holds.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn len(&self) -> Result<usize> {
        let n: i64 = self
            .lock()
            .query_row("SELECT COUNT(*) FROM names", [], |row| row.get(0))
            .map_err(sql("counting"))?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// Whether it holds nothing yet.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.len()? == 0)
    }

    /// Something the feeder wants to remember between runs, such as how far
    /// it had read.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn marked(&self, key: &str) -> Result<Option<String>> {
        self.lock()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()
            .map_err(sql("reading a mark"))
    }

    /// Remember `value` under `key`.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn mark(&self, key: &str, value: &str) -> Result<()> {
        self.lock()
            .execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [key, value],
            )
            .map(drop)
            .map_err(sql("saving a mark"))
    }

    /// Names with every typed word in them, each as the start of a word:
    /// `inv mar` finds `Invoice-March.pdf`.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn find(&self, ask: &Ask<'_>) -> Result<Found> {
        let Some(expr) = match_expr(ask.query) else {
            return Ok(Found::default());
        };
        let conn = self.lock();
        let total: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM names_fts JOIN names n ON n.id = names_fts.rowid
                 WHERE names_fts MATCH ?1 AND (?2 OR n.hidden = 0)",
                params![expr, ask.hidden],
                |row| row.get(0),
            )
            .map_err(sql("counting matches"))?;
        let mut statement = conn
            .prepare(&format!(
                "SELECT n.path, n.name, n.folder, n.size, n.modified
                 FROM names_fts JOIN names n ON n.id = names_fts.rowid
                 WHERE names_fts MATCH ?1 AND (?2 OR n.hidden = 0)
                 ORDER BY n.folder DESC, {}, n.name COLLATE NOCASE
                 LIMIT ?3",
                ask.order.sql()
            ))
            .map_err(sql("searching"))?;
        let hits = statement
            .query_map(
                params![
                    expr,
                    ask.hidden,
                    i64::try_from(ask.most).unwrap_or(i64::MAX)
                ],
                |row| {
                    Ok(Hit {
                        path: row.get(0)?,
                        name: row.get(1)?,
                        folder: row.get(2)?,
                        size: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                        modified: row.get(4)?,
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

    /// Every file of `kind` outside hidden folders, newest first: what smart
    /// search reads. Picked by ending, as the storage map colours them, so
    /// one pass over the names in Rust rather than a dozen `LIKE` patterns.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn files_of(&self, kind: Kind) -> Result<Vec<Hit>> {
        let conn = self.lock();
        let mut statement = conn
            .prepare(
                "SELECT path, name, size, modified FROM names
                 WHERE folder = 0 AND hidden = 0
                 ORDER BY modified IS NULL, modified DESC",
            )
            .map_err(sql("listing files"))?;
        let rows = statement
            .query_map([], |row| {
                Ok(Hit {
                    path: row.get(0)?,
                    name: row.get(1)?,
                    folder: false,
                    size: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                    modified: row.get(3)?,
                })
            })
            .map_err(sql("listing files"))?;
        let mut files = Vec::new();
        for hit in rows {
            let hit = hit.map_err(sql("reading files"))?;
            if Kind::of(&hit.name) == kind {
                files.push(hit);
            }
        }
        Ok(files)
    }

    /// The files at `paths` as the index knows them now, in the order given.
    /// A path it no longer lists (deleted since) is left out, and so is a
    /// hidden one unless `hidden`: what was read from a file must not bring
    /// back one the window would not show.
    ///
    /// # Errors
    /// [`IndexError::Sqlite`].
    pub fn at_paths(&self, paths: &[&str], hidden: bool) -> Result<Vec<Hit>> {
        let conn = self.lock();
        let mut one = conn
            .prepare_cached(
                "SELECT path, name, size, modified FROM names
                 WHERE path = ?1 AND folder = 0 AND (?2 OR hidden = 0)
                 LIMIT 1",
            )
            .map_err(sql("looking up files"))?;
        let mut hits = Vec::with_capacity(paths.len());
        for path in paths {
            let hit = one
                .query_row(params![path, hidden], |row| {
                    Ok(Hit {
                        path: row.get(0)?,
                        name: row.get(1)?,
                        folder: false,
                        size: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                        modified: row.get(3)?,
                    })
                })
                .optional()
                .map_err(sql("looking up files"))?;
            hits.extend(hit);
        }
        Ok(hits)
    }
}

/// `words` is what is searched: the name, plus the parts hiding inside its
/// words. The full-text index already splits at spaces, dots and dashes; it
/// cannot see that `MyInvoice2024` is three words.
///
/// External content: the text lives once, in `names`, and the triggers keep
/// the search table in step with it.
const TABLES: &str = "
    DROP TABLE IF EXISTS names_fts;
    DROP TABLE IF EXISTS names;
    DROP TABLE IF EXISTS meta;
    CREATE TABLE names (
        id       INTEGER PRIMARY KEY,
        key      TEXT    NOT NULL UNIQUE,
        path     TEXT    NOT NULL,
        name     TEXT    NOT NULL,
        words    TEXT    NOT NULL,
        folder   INTEGER NOT NULL,
        hidden   INTEGER NOT NULL,
        size     INTEGER NOT NULL,
        modified INTEGER
    );
    -- A folder's contents are one range of paths, for the storage map.
    CREATE INDEX names_path ON names (path);
    CREATE VIRTUAL TABLE names_fts USING fts5(
        words, content = 'names', content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
    );
    CREATE TRIGGER names_ai AFTER INSERT ON names BEGIN
        INSERT INTO names_fts (rowid, words) VALUES (new.id, new.words);
    END;
    CREATE TRIGGER names_ad AFTER DELETE ON names BEGIN
        INSERT INTO names_fts (names_fts, rowid, words) VALUES ('delete', old.id, old.words);
    END;
    CREATE TRIGGER names_au AFTER UPDATE OF words ON names BEGIN
        INSERT INTO names_fts (names_fts, rowid, words) VALUES ('delete', old.id, old.words);
        INSERT INTO names_fts (rowid, words) VALUES (new.id, new.words);
    END;
    CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// The name, then any words found inside its words: `Scan2024Receipt.pdf`
/// gains `Scan 2024 Receipt`. Splits where lower case meets upper, where
/// letters meet digits, and before the last capital of a run (`PDFFile` is
/// `PDF File`).
#[must_use]
pub fn words(name: &str) -> String {
    let mut out = name.to_string();
    for run in name.split(|c: char| !c.is_alphanumeric()) {
        let parts = parts(run);
        if parts.len() > 1 {
            for part in parts {
                out.push(' ');
                out.push_str(part);
            }
        }
    }
    out
}

fn parts(run: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = run.char_indices().collect();
    let mut cuts = vec![0];
    for i in 1..chars.len() {
        let (at, c) = chars[i];
        let prev = chars[i - 1].1;
        let next = chars.get(i + 1).map(|&(_, n)| n);
        let case_up = prev.is_lowercase() && c.is_uppercase();
        let digit_edge = prev.is_numeric() != c.is_numeric();
        // `PDFFile`: the F of File starts a word even though D was capital.
        let acronym_end =
            prev.is_uppercase() && c.is_uppercase() && next.is_some_and(char::is_lowercase);
        if case_up || digit_edge || acronym_end {
            cuts.push(at);
        }
    }
    cuts.push(run.len());
    cuts.windows(2)
        .map(|w| &run[w[0]..w[1]])
        .filter(|p| !p.is_empty())
        .collect()
}

/// Inside a folder whose name starts with a dot, or named so itself.
fn hidden(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|part| part.len() > 1 && part.starts_with('.'))
}

/// What was typed as a full-text query: every word, each a prefix. `None`
/// when nothing searchable was typed.
///
/// Built from letters and digits only, so nothing typed can be read as the
/// query language's own syntax (`AND`, `NEAR`, quotes, a column filter).
#[must_use]
pub fn match_expr(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

mod sizes;
pub use sizes::{KINDS, Kind, Share, Sizes};

#[cfg(test)]
mod tests;
