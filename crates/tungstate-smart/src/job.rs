//! The job: read every file not read yet, keeping each answer at once.

use std::sync::atomic::{AtomicBool, Ordering};

use image::RgbImage;

use crate::looks::Looker;
use crate::store::{Due, Pass, Progress, SmartIndex};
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

/// What one pass found in a file.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// Its words.
    Text(String),
    /// What it shows, as a unit vector.
    Looks(Vec<f32>),
    /// This pass can't read it, though the file opened (a photo whose text
    /// the reader chokes on): recorded, and not tried again until it changes.
    Failed(Pass, String),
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

/// Reads a picture for each pass it needs: opened once by `source`, then
/// its words read by `reader` and what it shows by `looker`. Without a
/// `looker` the looks pass is left undone, for a run that has one.
pub fn picture_readings<'a>(
    source: &'a impl Source,
    reader: &'a mut dyn Reader,
    mut looker: Option<&'a mut dyn Looker>,
) -> impl FnMut(&Due) -> std::result::Result<Vec<Reading>, Missed> + 'a {
    move |due| {
        let image = source.open(&due.item)?;
        let mut found = Vec::with_capacity(due.passes.len());
        for &pass in &due.passes {
            match pass {
                Pass::Text => found.push(
                    reader
                        .read(&image)
                        .map_or_else(|why| Reading::Failed(pass, why), Reading::Text),
                ),
                Pass::Looks => {
                    if let Some(looker) = looker.as_deref_mut() {
                        found.push(
                            looker
                                .look(&image)
                                .map_or_else(|why| Reading::Failed(pass, why), Reading::Looks),
                        );
                    }
                }
            }
        }
        Ok(found)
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

/// Read each of `due` with `read`, keeping what each pass finds in `index`
/// as it goes. `start` is how far earlier runs (or files of another kind)
/// got, so ticks count the whole set; the answer says how far this run left
/// it. `stop` is checked before each file, so stopping waits for at most one.
///
/// # Errors
/// Only when the index itself fails; a file that cannot be read is recorded
/// or skipped and the run goes on.
pub fn run(
    index: &SmartIndex,
    due: &[Due],
    start: Progress,
    mut read: impl FnMut(&Due) -> std::result::Result<Vec<Reading>, Missed>,
    stop: &AtomicBool,
    mut tick: impl FnMut(Tick<'_>),
) -> Result<(Ended, Progress)> {
    let mut progress = start;
    for due in due {
        if stop.load(Ordering::Acquire) {
            return Ok((Ended::Stopped, progress));
        }
        let item = &due.item;
        match read(due) {
            Ok(readings) => {
                for reading in readings {
                    match reading {
                        Reading::Text(text) => index.record(item, &text)?,
                        Reading::Looks(vector) => index.record_looks(item, &vector)?,
                        Reading::Failed(pass, why) => {
                            tracing::debug!(path = item.path, ?pass, why, "could not be read");
                            index.unreadable(item, pass)?;
                        }
                    }
                }
            }
            Err(Missed::ForGood(why)) => {
                tracing::debug!(path = item.path, why, "could not be read");
                for &pass in &due.passes {
                    index.unreadable(item, pass)?;
                }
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
