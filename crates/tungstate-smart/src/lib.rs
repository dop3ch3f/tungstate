//! Smart search: what is in each photo and document, worked out on the
//! device.
//!
//! Seven parts, each usable alone:
//! - [`models`]: fetching the model files, checked against pinned hashes;
//! - [`TextReader`]: reading the words in a picture (OCR);
//! - [`looks`]: what a photo shows, and what a search describes, as vectors
//!   that can be compared (CLIP);
//! - [`groups`]: sorting photos into a few groups (people, pets, food…) by
//!   those vectors;
//! - [`documents`]: reading the words in a PDF, Office file or e-book;
//! - [`SmartIndex`]: what has been read so far, kept between runs, and
//!   searching it;
//! - [`run`]: the job that reads every file not yet read.
//!
//! Nothing here decides when to run. The app starts the job when asked and
//! stops it by setting a flag; the job keeps every answer as it goes, so a
//! stop, a pause or a killed process loses at most the file in hand, and
//! the next run starts where this one left off.

use image::RgbImage;

pub mod documents;
pub mod groups;
mod job;
pub mod looks;
pub mod models;
mod reader;
mod store;

pub use groups::{GROUP_FLOOR, Group, Sorter};
pub use job::{Ended, Missed, Reading, Source, Tick, picture_readings, run};
pub use looks::{Looker, PhotoLooks, WordLooks};
pub use reader::{Reader, TextReader};
pub use store::{
    Due, Found, LOOKS_FLOOR, LookHit, MARK, Pass, Progress, Shown, SmartIndex, TextHit,
};

/// Anything that can go wrong outside a single picture.
#[derive(Debug, thiserror::Error)]
pub enum SmartError {
    /// SQLite refused.
    #[error("the smart search index failed while {context}")]
    Sqlite {
        /// What was being attempted.
        context: &'static str,
        /// The underlying failure.
        #[source]
        source: rusqlite::Error,
    },
    /// A model file could not be fetched, kept or loaded.
    #[error("{0}")]
    Model(String),
    /// Asked to stop before it finished.
    #[error("stopped")]
    Stopped,
}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, SmartError>;

/// One file to read, a photo or a document, as the name index lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The full path.
    pub path: String,
    /// Bytes.
    pub size: u64,
    /// Milliseconds since the Unix epoch, where known.
    pub modified: Option<i64>,
}

/// How big a picture is made before reading it, on its long side. A phone
/// screenshot comes out 576 × 1280, where its text is still a dozen pixels
/// tall; Android's 512 px thumbnails left it too small to read.
pub const READ_AT: u32 = 1280;

/// Shrinks `image` to fit [`READ_AT`], for a source that has only the
/// original (a desktop, the tests). A phone asks Android for it this size.
#[must_use]
pub fn fit(image: RgbImage) -> RgbImage {
    let (w, h) = image.dimensions();
    if w.max(h) <= READ_AT {
        return image;
    }
    let scale = f64::from(READ_AT) / f64::from(w.max(h));
    // Rounded, never zero: a 1 × 5000 strip stays one pixel wide.
    let side = |n: u32| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let scaled = (f64::from(n) * scale).round() as u32;
        scaled.max(1)
    };
    image::imageops::resize(
        &image,
        side(w),
        side(h),
        image::imageops::FilterType::Triangle,
    )
}

#[cfg(test)]
mod tests;
