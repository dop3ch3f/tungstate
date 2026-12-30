//! What a photo shows, as a list of numbers, and the same for a search, so
//! the two can be compared: CLIP, an image model and a text model trained
//! together so a photo of a dog on a beach and the words "dog on a beach"
//! come out pointing the same way.
//!
//! Both sides come out as unit vectors of [`SIZE`] numbers; how alike a photo
//! and a search are is their dot product, from about 0.15 for unrelated to
//! 0.3 for a good match.
//!
//! That raw score flatters busy photos: a crowded street scores 0.23 for
//! "receipt", as high as a beach scores for "beach". So a search is scored
//! against how much each photo looks like a photo of anything, the caption
//! [`PLAIN`]; see [`WordLooks::search`].

use std::path::Path;

use image::RgbImage;
use image::imageops::{self, FilterType};
use rten::{Model, NodeId, Value};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use rten_text::Tokenizer;

use crate::models::{self, Model as File};
use crate::{Result, SmartError};

/// Numbers in a photo's or a search's vector.
pub const SIZE: usize = 512;

/// The side of the square the image model looks at.
const SIDE: u32 = 224;

/// CLIP's per-channel mean and spread of its training photos, which every
/// photo is shifted and scaled by before the model sees it.
const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
const SPREAD: [f32; 3] = [0.268_629_54, 0.261_302_6, 0.275_777_1];

/// The most pieces the text model takes, its start and end markers included.
const MOST_PIECES: usize = 77;

/// The caption every photo matches about as well as it matches anything.
pub const PLAIN: &str = "a photo";

/// Something that turns a photo into its vector. The job takes any, so its
/// tests can run without the model.
pub trait Looker {
    /// `picture`'s vector, [`SIZE`] long and of unit length.
    ///
    /// # Errors
    /// Why it could not be done; the job records the photo as unreadable for
    /// this pass.
    fn look(&mut self, picture: &RgbImage) -> std::result::Result<Vec<f32>, String>;
}

/// The image half of CLIP.
pub struct PhotoLooks {
    model: Model,
    pixels: NodeId,
    out: NodeId,
}

impl PhotoLooks {
    /// Load the image model from `dir`, where [`models::fetch`] put it.
    ///
    /// # Errors
    /// [`SmartError::Model`] if the file is missing or not the model expected.
    pub fn load(dir: &Path) -> Result<Self> {
        let model = load(dir, &models::PHOTO_LOOKS)?;
        let pixels = node(&model, "pixel_values")?;
        let out = node(&model, "image_embeds")?;
        Ok(Self { model, pixels, out })
    }
}

impl Looker for PhotoLooks {
    fn look(&mut self, picture: &RgbImage) -> std::result::Result<Vec<f32>, String> {
        let input = Value::from(pixels(picture));
        let [out] = self
            .model
            .run_n(vec![(self.pixels, input.into())], [self.out], None)
            .map_err(|e| e.to_string())?;
        first_row(out)
    }
}

/// The text half of CLIP, for turning a search into a vector.
pub struct WordLooks {
    model: Model,
    pieces: Tokenizer,
    start: u32,
    end: u32,
    ids: NodeId,
    /// Not every export of the model asks for one.
    mask: Option<NodeId>,
    out: NodeId,
    /// [`PLAIN`]'s vector, worked out once.
    plain: Vec<f32>,
}

impl WordLooks {
    /// Load the text model and its tokenizer from `dir`.
    ///
    /// # Errors
    /// [`SmartError::Model`] if a file is missing or not what is expected.
    pub fn load(dir: &Path) -> Result<Self> {
        let model = load(dir, &models::WORD_LOOKS)?;
        let pieces = Tokenizer::from_file(dir.join(models::WORD_PIECES.name))
            .map_err(|e| broken(&models::WORD_PIECES, &e))?;
        let marker = |name: &str| {
            pieces
                .get_token_id(name)
                .map_err(|e| broken(&models::WORD_PIECES, &e))
        };
        let (start, end) = (marker("<|startoftext|>")?, marker("<|endoftext|>")?);
        let ids = node(&model, "input_ids")?;
        let mask = model.node_id("attention_mask").ok();
        let out = node(&model, "text_embeds")?;
        let mut words = Self {
            model,
            pieces,
            start,
            end,
            ids,
            mask,
            out,
            plain: Vec::new(),
        };
        words.plain = words.look(PLAIN)?;
        Ok(words)
    }

    /// What to compare photos with to find `words`: its vector less
    /// [`PLAIN`]'s. A photo's dot product with it is how much more the photo
    /// looks like `words` than like a photo of anything: above zero when it
    /// shows them, below for most photos that don't, busy ones included.
    ///
    /// # Errors
    /// [`SmartError::Model`] if the model fails.
    pub fn search(&self, words: &str) -> Result<Vec<f32>> {
        let mut v = self.look(words)?;
        for (x, plain) in v.iter_mut().zip(&self.plain) {
            *x -= plain;
        }
        Ok(v)
    }

    /// `words`' vector, [`SIZE`] long and of unit length. Words past what the
    /// model takes (about 70) are left out.
    ///
    /// # Errors
    /// [`SmartError::Model`] if the model fails.
    pub fn look(&self, words: &str) -> Result<Vec<f32>> {
        let fail = |e: String| SmartError::Model(format!("Couldn't read the search: {e}"));
        let mut ids = self
            .pieces
            .encode(words, None)
            .map_err(|e| fail(e.to_string()))?
            .into_token_ids();
        ids.truncate(MOST_PIECES - 2);
        ids.insert(0, self.start);
        ids.push(self.end);
        // The model's integers are i32; CLIP's 49,408 pieces fit with room to spare.
        let row: Vec<i32> = ids.iter().map(|&id| id.cast_signed()).collect();
        let n = row.len();
        let mut inputs = vec![(
            self.ids,
            Value::from(NdTensor::from_data([1, n], row)).into(),
        )];
        if let Some(mask) = self.mask {
            inputs.push((mask, Value::from(NdTensor::full([1, n], 1i32)).into()));
        }
        let [out] = self
            .model
            .run_n(inputs, [self.out], None)
            .map_err(|e| fail(e.to_string()))?;
        first_row(out).map_err(fail)
    }
}

/// `picture` as the image model takes it: shortest side shrunk to 224, the
/// middle square cut out, and each channel shifted and scaled as CLIP was
/// trained, laid out channel by channel.
fn pixels(picture: &RgbImage) -> NdTensor<f32, 4> {
    let (w, h) = picture.dimensions();
    let short = w.min(h).max(1);
    // Rounded up, so neither side can fall below the square.
    let scale = |n: u32| (u64::from(n) * u64::from(SIDE)).div_ceil(u64::from(short));
    let side = |n: u32| u32::try_from(scale(n)).unwrap_or(u32::MAX).max(SIDE);
    let sized = imageops::resize(picture, side(w), side(h), FilterType::CatmullRom);
    let (sw, sh) = sized.dimensions();
    let square = imageops::crop_imm(&sized, (sw - SIDE) / 2, (sh - SIDE) / 2, SIDE, SIDE);
    let square = square.to_image();
    let side = SIDE as usize;
    NdTensor::from_fn([1, 3, side, side], |[_, c, y, x]| {
        #[allow(clippy::cast_possible_truncation)]
        let pixel = square.get_pixel(x as u32, y as u32);
        (f32::from(pixel[c]) / 255.0 - MEAN[c]) / SPREAD[c]
    })
}

/// The one vector a model gave, made unit length.
fn first_row(out: Value) -> std::result::Result<Vec<f32>, String> {
    let out: NdTensor<f32, 2> = out.try_into().map_err(|e| format!("{e:?}"))?;
    let row: Vec<f32> = out.slice(0).iter().copied().collect();
    if row.len() != SIZE {
        return Err(format!("the model gave {} numbers, not {SIZE}", row.len()));
    }
    Ok(unit(row))
}

/// `v` scaled to length 1, so a dot product is the cosine of the angle
/// between two vectors. All zeros stays all zeros.
fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if length > 0.0 {
        for x in &mut v {
            *x /= length;
        }
    }
    v
}

/// How alike two unit vectors are: 1 the same, 0 unrelated.
#[must_use]
pub fn alike(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn load(dir: &Path, file: &File) -> Result<Model> {
    Model::load_file(dir.join(file.name)).map_err(|e| broken(file, &e))
}

fn node(model: &Model, name: &str) -> Result<NodeId> {
    model
        .node_id(name)
        .map_err(|_| SmartError::Model(format!("the photo model has no {name}")))
}

fn broken(file: &File, error: &dyn std::fmt::Display) -> SmartError {
    SmartError::Model(format!(
        "the photo model's {} would not load: {error}",
        file.name
    ))
}
