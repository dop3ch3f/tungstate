//! Reading the words in a picture.

use std::path::Path;

use image::RgbImage;
use ocrs::{ImageSource, OcrEngine, OcrEngineParams};
use rten::Model;

use crate::models::{self, Model as File};
use crate::{Result, SmartError};

/// Something that reads one picture into words. The job takes any, so its
/// tests can count what it was asked to read without a model.
pub trait Reader {
    /// The words in `picture`, one line of text per line; empty if none.
    ///
    /// # Errors
    /// Why this picture could not be read. The job records it as unreadable
    /// and goes on to the next.
    fn read(&mut self, picture: &RgbImage) -> std::result::Result<String, String>;
}

/// OCR with `ocrs`: a model that finds where the words are, and one that
/// reads each line. Latin script only.
pub struct TextReader {
    engine: OcrEngine,
}

impl TextReader {
    /// Load both models from `dir`, where [`models::fetch`] put them.
    ///
    /// # Errors
    /// [`SmartError::Model`] if a file is missing or not a model.
    pub fn load(dir: &Path) -> Result<Self> {
        let load = |file: &File| {
            Model::load_file(dir.join(file.name)).map_err(|e| {
                SmartError::Model(format!(
                    "the text reader's {} would not load: {e}",
                    file.name
                ))
            })
        };
        let engine = OcrEngine::new(OcrEngineParams {
            detection_model: Some(load(&models::TEXT_FINDER)?),
            recognition_model: Some(load(&models::TEXT_READER)?),
            ..Default::default()
        })
        .map_err(|e| SmartError::Model(format!("the text reader would not start: {e}")))?;
        Ok(Self { engine })
    }
}

impl Reader for TextReader {
    fn read(&mut self, picture: &RgbImage) -> std::result::Result<String, String> {
        let source = ImageSource::from_bytes(picture.as_raw(), picture.dimensions())
            .map_err(|e| e.to_string())?;
        let input = self
            .engine
            .prepare_input(source)
            .map_err(|e| e.to_string())?;
        let text = self.engine.get_text(&input).map_err(|e| e.to_string())?;
        Ok(text.trim().to_string())
    }
}
