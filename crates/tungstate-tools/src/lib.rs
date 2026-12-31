//! Tools that make a new file from one you have: a smaller photo, a JPEG
//! from a HEIC, a copy without location.
//!
//! Nothing here deletes or changes the file it starts from. Replacing an
//! original is the app's job, after the new file has been checked, so it
//! can ask the platform (Android's delete prompt) rather than doing it
//! behind the person's back.

mod jpeg;
mod meta;
pub mod photo;

#[cfg(test)]
mod tests;

pub use photo::{Made, Outcome, Outside, Side, Skip, Task, make, settle};

/// Why a file couldn't be made.
#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error("couldn't read it: {0}")]
    Unreadable(String),
    #[error("couldn't save the new file: {0}")]
    Unwritable(String),
    #[error("the new file didn't check out: {0}")]
    Check(String),
}
