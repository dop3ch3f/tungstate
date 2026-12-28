//! The job: read every file not read yet, keeping each answer at once.

use std::sync::atomic::{AtomicBool, Ordering};

use image::RgbImage;

use crate::store::{Pass, Progress, SmartIndex};
use crate::{Item, Reader, Result};

/// Why a file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missed {
    /// It will never read (damaged, locked, not what its name says):
    /// recorded as unreadable, so it is not tried again until it changes.
    ForGood(String),
    /// Not now (gone since the list was made, the phone was busy, or reading
    /// it is not allowed yet): left for the next run.
    Later(String),
}

/// Where the pictures come from: a phone asks Android for a ready-shrunk
/// copy, a desktop opens the file.
pub trait Source {
    /// `picture`, no bigger than [`crate::READ_AT`] on its long side.
    ///
    /// # Errors
    /// [`Missed`], saying whether to try again.
    fn open(&self, picture: &Item) -> std::result::Result<RgbImage, Missed>;
}

/// Reads a picture's words: opened by `source`, then read by `reader`. A
/// picture that opens yet can't be read is unreadable for good.
pub fn picture_words<'a>(
    source: &'a impl Source,
    reader: &'a mut impl Reader,
) -> impl FnMut(&Item) -> std::result::Result<String, Missed> + 'a {
    move |item| {
        let image = source.open(item)?;
        reader.read(&image).map_err(Missed::ForGood)
    }
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Every file it was given was read, or found unreadable.
    Finished,
    /// `stop` was set. Everything read so far is kept.
    Stopped,
}

/// Sent after each file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tick<'a> {
    /// How far, counting files read on earlier runs.
    pub progress: Progress,
    /// The file just finished.
    pub path: &'a str,
}

/// Read each of `due` with `read`, keeping what it finds in `index` as it
/// goes. `start` is how far earlier runs (or files of another kind) got, so
/// ticks count the whole set; the answer says how far this run left it.
/// `stop` is checked before each file, so stopping waits for at most one.
///
/// # Errors
/// Only when the index itself fails; a file that cannot be read is recorded
/// or skipped and the run goes on.
pub fn run(
    index: &SmartIndex,
    due: &[Item],
    start: Progress,
    mut read: impl FnMut(&Item) -> std::result::Result<String, Missed>,
    stop: &AtomicBool,
    mut tick: impl FnMut(Tick<'_>),
) -> Result<(Ended, Progress)> {
    let mut progress = start;
    for item in due {
        if stop.load(Ordering::Acquire) {
            return Ok((Ended::Stopped, progress));
        }
        match read(item) {
            Ok(text) => index.record(item, Pass::Text, &text)?,
            Err(Missed::ForGood(why)) => {
                tracing::debug!(path = item.path, why, "could not be read");
                index.unreadable(item, Pass::Text)?;
            }
            // Not counted: it is still due, and the next run will try it.
            Err(Missed::Later(_)) => continue,
        }
        progress.done += 1;
        tick(Tick {
            progress,
            path: &item.path,
        });
    }
    Ok((Ended::Finished, progress))
}
