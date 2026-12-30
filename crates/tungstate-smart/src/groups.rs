//! A few groups photos fall into by what they show, for browsing and for
//! Organise's "by what's in it" layout.
//!
//! Each group has a handful of captions ("a photo of a dog", "a photo of a
//! cat"), and each caption becomes a search vector, exactly as a typed search
//! does. A photo's score for a group is its best caption's. Averaging them
//! instead failed on people: a group shot and a close-up of one face look
//! nothing alike to the model, and their average matched neither.
//!
//! Alongside the groups are decoys, captions for common photos that belong to
//! none of them (a screenshot, a room, a painting). A photo whose best score
//! is a decoy's goes nowhere, which turned out to be a far better test than
//! any cut-off: a living room otherwise scores as high for "documents" as
//! some real documents do. Measured in docs/slices/f3e-tour.md.
//!
//! The vectors depend only on the captions and the pinned model, so they are
//! worked out once and built in ([`VECTORS`]): sorting thousands of photos
//! never loads the 65 MB text model.

use crate::Result;
use crate::looks::{SIZE, WordLooks};
use crate::store::STEPS;

/// What a photo can be sorted under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// One person or several.
    People,
    /// Dogs, cats and the like.
    Pets,
    /// A meal, a dish, a cake.
    Food,
    /// Landscapes, cities, the outdoors.
    Places,
    /// A till receipt.
    Receipts,
    /// A page, a letter, notes or a whiteboard, photographed.
    Documents,
}

impl Group {
    /// Every group, in the order a screen lists them.
    pub const ALL: [Self; 6] = [
        Self::People,
        Self::Pets,
        Self::Food,
        Self::Places,
        Self::Receipts,
        Self::Documents,
    ];

    /// The group's name in rules and between the app's halves: `pets`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::People => "people",
            Self::Pets => "pets",
            Self::Food => "food",
            Self::Places => "places",
            Self::Receipts => "receipts",
            Self::Documents => "documents",
        }
    }

    /// The group a [`Group::key`] names.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.key() == key)
    }

    /// What the group's photos are compared with.
    #[must_use]
    pub const fn captions(self) -> &'static [&'static str] {
        match self {
            Self::People => &[
                "a photo of a person",
                "a photo of people",
                "a group photo of friends",
                "a photo of a woman",
                "a photo of a man",
                "a photo of a child",
            ],
            Self::Pets => &["a photo of a dog", "a photo of a cat", "a photo of a pet"],
            Self::Food => &[
                "a photo of food",
                "a photo of a meal on a plate",
                "a photo of a cake",
            ],
            Self::Places => &[
                "a photo of a landscape",
                "a photo of a beach",
                "a photo of mountains",
                "a photo of a city",
                "a photo of a forest",
                "a photo of the night sky",
            ],
            Self::Receipts => &["a photo of a receipt", "a photo of a shopping receipt"],
            Self::Documents => &[
                "a photo of a document",
                "a photo of a printed page",
                "a photo of handwritten notes",
                "a photo of a whiteboard",
            ],
        }
    }
}

/// Photos that belong to no group, so that one that looks most like these
/// goes nowhere rather than to whichever group it is nearest.
const DECOYS: &[&str] = &[
    "a screenshot of a phone screen",
    "a screenshot",
    "a photo of a room",
    "a photo of an interior",
    "a drawing",
    "a painting",
    "a photo of a car",
];

/// The least a photo's best caption must score for its group to have it.
/// Low, because the decoys turn away most photos that fit no group; on the
/// photos measured, 0.010 to 0.015 made the same calls and 0.02 lost people.
pub const GROUP_FLOOR: f32 = 0.012;

/// Every caption in the order [`VECTORS`] holds them, each with its group,
/// or `None` for a decoy.
pub(crate) fn captions() -> impl Iterator<Item = (Option<Group>, &'static str)> {
    Group::ALL
        .into_iter()
        .flat_map(|g| g.captions().iter().map(move |&c| (Some(g), c)))
        .chain(DECOYS.iter().map(|&c| (None, c)))
}

/// A fingerprint of every caption, in order, so vectors made from other
/// captions are never used for these.
fn fingerprint() -> blake3::Hash {
    let mut hash = blake3::Hasher::new();
    for (_, caption) in captions() {
        hash.update(caption.as_bytes());
        hash.update(b"\n");
    }
    hash.finalize()
}

/// [`fingerprint`]'s 32 bytes, then every caption's vector in order, as
/// little-endian `f32`s. Written by
/// `cargo test -p tungstate-smart -- --ignored writes_the_group_vectors`;
/// run it again after changing a caption or the model.
const VECTORS: &[u8] = include_bytes!("groups.bin");

/// What [`VECTORS`] holds for the captions as they are now, worked out with
/// the text model.
///
/// # Errors
/// [`crate::SmartError::Model`] if the model fails.
pub fn vectors_file(words: &WordLooks) -> Result<Vec<u8>> {
    let mut out = fingerprint().as_bytes().to_vec();
    for (_, caption) in captions() {
        for x in words.search(caption)? {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }
    Ok(out)
}

/// Sorts photos into groups, from the vectors the index keeps.
pub struct Sorter {
    /// Each caption's group (`None` for a decoy) and vector, scaled to
    /// compare with stored bytes directly.
    captions: Vec<(Option<Group>, Vec<f32>)>,
}

impl Default for Sorter {
    /// The built-in vectors.
    ///
    /// # Panics
    /// If they were made from other captions than these: a test checks.
    fn default() -> Self {
        let (head, numbers) = VECTORS.split_at(32);
        assert!(
            head == fingerprint().as_bytes(),
            "groups.bin was made from other captions; write it again"
        );
        let numbers: Vec<f32> = numbers
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&b| f32::from_le_bytes(b))
            .collect();
        Self::with(numbers.as_chunks::<SIZE>().0.iter().map(|v| v.to_vec()))
    }
}

impl Sorter {
    /// A sorter with `vectors`, one for each caption in [`captions`]' order.
    pub(crate) fn with(vectors: impl IntoIterator<Item = Vec<f32>>) -> Self {
        Self {
            captions: captions()
                .zip(vectors)
                .map(|((group, _), v)| (group, v.into_iter().map(|x| x / STEPS).collect()))
                .collect(),
        }
    }

    /// The group a photo's stored vector belongs to, and its best caption's
    /// score; `None` if a decoy fits it better or nothing fits it well.
    #[must_use]
    pub fn sort(&self, stored: &[u8]) -> Option<(Group, f32)> {
        self.captions
            .iter()
            .map(|(group, v)| {
                let score: f32 = stored
                    .iter()
                    .zip(v)
                    .map(|(&b, x)| f32::from(b.cast_signed()) * x)
                    .sum();
                (*group, score)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .and_then(|(group, score)| group.filter(|_| score >= GROUP_FLOOR).map(|g| (g, score)))
    }
}

/// Whether `path` is a screenshot, which Android marks only by keeping it
/// in a Screenshots folder. Screenshots have a category of their own, and
/// show a screen more than anything in it, so no group takes them.
#[must_use]
pub fn is_screenshot(path: &str) -> bool {
    path.as_bytes()
        .windows(b"/screenshots/".len())
        .any(|w| w.eq_ignore_ascii_case(b"/screenshots/"))
}
