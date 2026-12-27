//! What a folder's space is made of: each folder inside it, with how much it
//! holds and of what, for the storage map.

use std::collections::HashMap;

use crate::{NameIndex, Result, sql};

/// What a file is, by its ending, for the map's colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Photos and pictures.
    Image,
    /// Films and clips.
    Video,
    /// Songs, recordings, voice notes.
    Audio,
    /// PDFs, office files, text.
    Document,
    /// Zips and the like, and installer files.
    Archive,
    /// Anything else.
    Other,
}

/// Every kind, in the order [`Share::kinds`] counts them.
pub const KINDS: [Kind; 6] = [
    Kind::Image,
    Kind::Video,
    Kind::Audio,
    Kind::Document,
    Kind::Archive,
    Kind::Other,
];

impl Kind {
    /// The kind a file's name says it is.
    #[must_use]
    pub fn of(name: &str) -> Self {
        let Some((_, ending)) = name.rsplit_once('.') else {
            return Self::Other;
        };
        match ending.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tif" | "tiff"
            | "dng" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "orf" | "rw2" => Self::Image,
            "mp4" | "mov" | "mkv" | "avi" | "webm" | "3gp" | "m4v" | "ts" | "wmv" | "flv" => {
                Self::Video
            }
            "mp3" | "m4a" | "aac" | "wav" | "flac" | "ogg" | "opus" | "amr" | "wma" | "mid" => {
                Self::Audio
            }
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
            | "txt" | "csv" | "rtf" | "epub" | "md" => Self::Document,
            "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "apk" | "apks"
            | "xapk" | "aab" => Self::Archive,
            _ => Self::Other,
        }
    }

    /// The window's name for it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Document => "document",
            Self::Archive => "archive",
            Self::Other => "other",
        }
    }

    fn slot(self) -> usize {
        self as usize
    }
}

/// Part of a folder: one folder inside it, the files lying in it directly,
/// or the smaller folders taken together.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Share {
    /// The folder's own name; empty for the loose files and the rest.
    pub name: String,
    /// The folder's full path; the parent's for the loose files.
    pub path: String,
    /// Bytes, of every file anywhere below.
    pub bytes: u64,
    /// Files anywhere below.
    pub files: u64,
    /// Bytes by [`KINDS`], in that order.
    pub kinds: [u64; 6],
}

impl Share {
    fn add(&mut self, bytes: u64, kind: Kind) {
        self.bytes += bytes;
        self.files += 1;
        self.kinds[kind.slot()] += bytes;
    }

    fn absorb(&mut self, other: &Self) {
        self.bytes += other.bytes;
        self.files += other.files;
        for (mine, theirs) in self.kinds.iter_mut().zip(other.kinds) {
            *mine += theirs;
        }
    }

    /// The kind with the most bytes; [`Kind::Other`] when empty.
    #[must_use]
    pub fn mostly(&self) -> Kind {
        KINDS
            .into_iter()
            .max_by_key(|k| self.kinds[k.slot()])
            .filter(|k| self.kinds[k.slot()] > 0)
            .unwrap_or(Kind::Other)
    }
}

/// A folder's space, split by what is inside it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sizes {
    /// The whole folder.
    pub total: Share,
    /// The biggest folders inside it, biggest first.
    pub folders: Vec<Share>,
    /// Files directly inside it.
    pub loose: Share,
    /// Every folder past the first `most`, taken together, and how many.
    pub rest: Share,
    /// How many folders `rest` holds.
    pub rest_count: usize,
}

impl NameIndex {
    /// What `folder` holds, split by the folders directly inside it: the
    /// `most` biggest one by one, the rest together.
    ///
    /// One pass over the files below it. The range `folder/` to `folder0`
    /// is exactly the paths under it, because `0` is the character after
    /// `/`, so the path index answers it without reading anything else.
    ///
    /// # Errors
    /// [`crate::IndexError::Sqlite`].
    pub fn sizes(&self, folder: &str, most: usize) -> Result<Sizes> {
        let folder = folder.trim_end_matches('/');
        let (from, to) = (format!("{folder}/"), format!("{folder}0"));
        let conn = self.lock();
        let mut statement = conn
            .prepare_cached(
                "SELECT path, name, size FROM names
                 WHERE folder = 0 AND path > ?1 AND path < ?2",
            )
            .map_err(sql("totalling a folder"))?;
        let mut rows = statement
            .query([&from, &to])
            .map_err(sql("totalling a folder"))?;

        let mut sizes = Sizes {
            loose: Share {
                path: folder.to_string(),
                ..Share::default()
            },
            ..Sizes::default()
        };
        let mut inside: HashMap<String, Share> = HashMap::new();
        while let Some(row) = rows.next().map_err(sql("totalling a folder"))? {
            let path: String = row.get(0).map_err(sql("totalling a folder"))?;
            let name: String = row.get(1).map_err(sql("totalling a folder"))?;
            let bytes = u64::try_from(row.get::<_, i64>(2).map_err(sql("totalling a folder"))?)
                .unwrap_or(0);
            let kind = Kind::of(&name);
            sizes.total.add(bytes, kind);
            match path[from.len()..].split_once('/') {
                Some((child, _)) => inside
                    .entry(child.to_string())
                    .or_insert_with(|| Share {
                        name: child.to_string(),
                        path: format!("{from}{child}"),
                        ..Share::default()
                    })
                    .add(bytes, kind),
                None => sizes.loose.add(bytes, kind),
            }
        }

        let mut folders: Vec<Share> = inside.into_values().collect();
        folders.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        if folders.len() > most {
            for small in folders.drain(most..) {
                sizes.rest.absorb(&small);
                sizes.rest_count += 1;
            }
        }
        sizes.rest.path = folder.to_string();
        sizes.total.path = folder.to_string();
        sizes.folders = folders;
        Ok(sizes)
    }
}
