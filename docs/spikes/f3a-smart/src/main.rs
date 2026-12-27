//! F3a gate spike: can ocrs (OCR) and a CLIP image/text model run on a phone
//! through rten, at a usable speed? Prints timings for each step.
//!
//!   smart-spike ocr DET REC IMAGE...
//!   smart-spike clip VISION TEXT TOKENIZER --images IMG... --captions TEXT...

use std::error::Error;
use std::time::Instant;

use ocrs::{DimOrder, ImageSource, OcrEngine, OcrEngineParams};
use rten::{FloatOperators, Model};
use rten_imageio::read_image;
use rten_imageproc::normalize_image;
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use rten_text::Tokenizer;

type Res<T> = Result<T, Box<dyn Error>>;

fn ms(t: Instant) -> u128 {
    t.elapsed().as_millis()
}

fn peak() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM")).map(str::to_string))
        .unwrap_or_default()
}

fn ocr(args: &[String]) -> Res<()> {
    let t = Instant::now();
    let engine = OcrEngine::new(OcrEngineParams {
        detection_model: Some(Model::load_file(&args[0])?),
        recognition_model: Some(Model::load_file(&args[1])?),
        ..Default::default()
    })?;
    println!("ocr: models loaded in {} ms", ms(t));
    for path in &args[2..] {
        let t = Instant::now();
        let image = read_image(path)?;
        let input = engine.prepare_input(ImageSource::from_tensor(image.view(), DimOrder::Chw)?)?;
        let text = engine.get_text(&input)?;
        println!("ocr: {path}: {} ms\n---\n{}\n---", ms(t), text.trim());
    }
    println!("{}", peak());
    Ok(())
}

/// Shortest side to 224, centre crop, CLIP's normalisation.
fn clip_pixels(path: &str) -> Res<NdTensor<f32, 3>> {
    let image = read_image(path)?;
    let [_, h, w] = image.shape();
    let (rw, rh) = if w < h { (224, h * 224 / w) } else { (w * 224 / h, 224) };
    let image: NdTensor<f32, 3> = image.with_new_axis(0).resize_image([rh, rw])?.with_axis_removed(0).try_into()?;
    let (top, left) = ((rh - 224) / 2, (rw - 224) / 2);
    let mut crop = image.slice((.., top..top + 224, left..left + 224)).to_tensor();
    normalize_image(crop.view_mut(), [0.481_454_66, 0.457_827_5, 0.408_210_73], [0.268_629_54, 0.261_302_6, 0.275_777_1]);
    Ok(crop)
}

fn unit(v: &[f32]) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter().map(|x| x / n).collect()
}

fn clip(args: &[String]) -> Res<()> {
    let at = |flag: &str| args.iter().position(|a| a == flag).unwrap();
    let (i, c) = (at("--images"), at("--captions"));
    let images = &args[i + 1..c];
    let captions = &args[c + 1..];

    let t = Instant::now();
    let vision = Model::load_file(&args[0])?;
    println!("clip: vision model loaded in {} ms; inputs {:?}", ms(t), vision.input_ids().iter().map(|id| vision.node_info(*id).and_then(|n| n.name().map(str::to_string))).collect::<Vec<_>>());
    let t = Instant::now();
    let text = Model::load_file(&args[1])?;
    println!("clip: text model loaded in {} ms; inputs {:?}", ms(t), text.input_ids().iter().map(|id| text.node_info(*id).and_then(|n| n.name().map(str::to_string))).collect::<Vec<_>>());
    let tokenizer = Tokenizer::from_file(&args[2])?;

    let mut image_vecs = Vec::new();
    for path in images {
        let t = Instant::now();
        let pixels = clip_pixels(path)?.with_new_axis(0).to_tensor();
        let [embeds] = vision.run_n([(vision.node_id("pixel_values")?, pixels.into())].into(), [vision.node_id("image_embeds")?], None)?;
        let embeds: NdTensor<f32, 2> = embeds.try_into()?;
        image_vecs.push(unit(embeds.slice(0).to_vec().as_slice()));
        println!("clip: image {path}: {} ms", ms(t));
    }

    let start = tokenizer.get_token_id("<|startoftext|>")?;
    let end = tokenizer.get_token_id("<|endoftext|>")?;
    let mut text_vecs = Vec::new();
    for caption in captions {
        let t = Instant::now();
        let mut ids = tokenizer.encode(caption.as_str(), None)?.into_token_ids();
        ids.insert(0, start);
        ids.push(end);
        let n = ids.len();
        let input_ids = NdTensor::from_fn([1, n], |[_, p]| ids[p] as i32);
        let mut inputs = vec![(text.node_id("input_ids")?, input_ids.into())];
        if let Ok(mask) = text.node_id("attention_mask") {
            inputs.push((mask, NdTensor::from_fn([1, n], |_| 1i32).into()));
        }
        let [embeds] = text.run_n(inputs.into(), [text.node_id("text_embeds")?], None)?;
        let embeds: NdTensor<f32, 2> = embeds.try_into()?;
        text_vecs.push(unit(embeds.slice(0).to_vec().as_slice()));
        println!("clip: caption \"{caption}\": {} ms", ms(t));
    }

    for (path, iv) in images.iter().zip(&image_vecs) {
        let scores: Vec<String> = captions
            .iter()
            .zip(&text_vecs)
            .map(|(c, tv)| format!("{c}={:.3}", iv.iter().zip(tv).map(|(a, b)| a * b).sum::<f32>()))
            .collect();
        println!("match {path}: {}", scores.join("  "));
    }
    println!("{}", peak());
    Ok(())
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("ocr") => ocr(&args[1..]),
        Some("clip") => clip(&args[1..]),
        _ => Err("usage: smart-spike ocr|clip ...".into()),
    }
}
