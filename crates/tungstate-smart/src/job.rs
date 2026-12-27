//! The job: read every picture not read yet, keeping each answer at once.

use std::sync::atomic::{AtomicBool, Ordering};

use image::RgbImage;

use crate::store::{Pass, Progress, SmartIndex};
use crate::{Picture, Reader, Result};

/// Why a picture could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missed {
    /// It will never open (not really a picture, or damaged): recorded as
    /// unreadable, so it is not tried again until it changes.
    ForGood(String),
    /// Not now (gone since the list was made, or the phone was busy): left
    /// for the next run.
    Later(String),
}

/// Where the pictures come from: a phone asks Android for a ready-shrunk
/// copy, a desktop opens the file.
pub trait Source {
    /// `picture`, no bigger than [`crate::READ_AT`] on its long side.
    ///
    /// # Errors
    /// [`Missed`], saying whether to try again.
    fn open(&self, picture: &Picture) -> std::result::Result<RgbImage, Missed>;
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Every picture it was given was read, or found unreadable.
    Finished,
    /// `stop` was set. Everything read so far is kept.
    Stopped,
}

/// Sent after each picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tick<'a> {
    /// How far, counting pictures read on earlier runs.
    pub progress: Progress,
    /// The picture just finished.
    pub path: &'a str,
}

/// Read each of `due` with `reader`, keeping what it finds in `index` as it
/// goes. `start` is how far earlier runs got, so ticks count the whole set.
/// `stop` is checked before each picture, so stopping waits for at most one.
///
/// # Errors
/// Only when the index itself fails; a picture that cannot be read is
/// recorded or skipped and the run goes on.
pub fn run(
    index: &SmartIndex,
    due: &[Picture],
    start: Progress,
    source: &impl Source,
    reader: &mut impl Reader,
    stop: &AtomicBool,
    mut tick: impl FnMut(Tick<'_>),
) -> Result<Ended> {
    let mut progress = start;
    for picture in due {
        if stop.load(Ordering::Acquire) {
            return Ok(Ended::Stopped);
        }
        match source.open(picture) {
            Ok(image) => match reader.read(&image) {
                Ok(text) => index.record(picture, Pass::Text, &text)?,
                Err(why) => {
                    tracing::debug!(path = picture.path, why, "could not read a picture");
                    index.unreadable(picture, Pass::Text)?;
                }
            },
            Err(Missed::ForGood(why)) => {
                tracing::debug!(path = picture.path, why, "not a picture that opens");
                index.unreadable(picture, Pass::Text)?;
            }
            // Not counted: it is still due, and the next run will try it.
            Err(Missed::Later(_)) => continue,
        }
        progress.done += 1;
        tick(Tick {
            progress,
            path: &picture.path,
        });
    }
    Ok(Ended::Finished)
}
