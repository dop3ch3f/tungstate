//! Shrink, resize, convert to JPG, remove location: each makes a new file
//! next to the photo and leaves the photo alone.

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, RgbaImage};

use crate::Trouble;
use crate::jpeg::{self, APP1, Segment};
use crate::meta::{Changes, Meta};

/// What to make from a photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// The same picture as a smaller file.
    Shrink,
    /// Fewer pixels: the long side cut down to this.
    Resize(Side),
    /// A JPEG from a HEIC (or PNG, or WebP) photo.
    ToJpeg,
    /// The same file without where it was taken.
    NoLocation,
}

/// The sizes Resize offers, by the length of the long side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Large,
    Medium,
    Small,
}

impl Side {
    #[must_use]
    pub const fn pixels(self) -> u32 {
        match self {
            Self::Large => 3840,
            Self::Medium => 1920,
            Self::Small => 1280,
        }
    }
}

/// What came of one photo.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Made(Made),
    Skipped(Skip),
}

/// A new file, written and checked.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub path: PathBuf,
    /// Size of the original and of the new file, in bytes.
    pub before: u64,
    pub after: u64,
}

/// Why no file was made. None of these is a fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// Shrinking would save less than a tenth.
    AlreadySmall,
    /// Its long side is already no longer than the size asked for.
    AlreadyThatSize,
    /// There was no location in it.
    NoLocation,
    /// It's a JPEG already.
    AlreadyJpeg,
    /// Parts of it are see-through, and a JPEG can't be.
    SeeThrough,
    /// Location can only be taken out of a JPEG for now.
    LocationNotHere,
    /// It isn't a JPEG, PNG, WebP or HEIC photo.
    NotAPhoto,
}

/// Pixels for a format nothing here decodes (HEIC on a phone), from the
/// platform: already upright, in sRGB.
pub type Outside<'a> = &'a dyn Fn(&Path) -> Result<RgbaImage, String>;

/// Shrinking must save at least this share of the original (1 in 10).
const SHRINK_SAVES: u64 = 10;
const SHRINK_QUALITY: u8 = 80;
const RESIZE_QUALITY: u8 = 85;
/// A conversion is meant to look the same as the original.
const CONVERT_QUALITY: u8 = 90;
/// Past this, a "photo" is something else, and decoding it would ask for
/// more memory than a phone should hand over.
const MOST_FILE: u64 = 256 * 1024 * 1024;
const MOST_DECODE: u64 = 512 * 1024 * 1024;
/// Copies of one photo, before looking for a free name stops.
const MOST_COPIES: u32 = 999;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Jpeg,
    Png,
    WebP,
    Heif,
}

impl Kind {
    /// By the first bytes, not the name: phones save HEIC as `.jpg` and back.
    fn of(bytes: &[u8]) -> Option<Self> {
        const HEIF_BRANDS: [&[u8; 4]; 10] = [
            b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1", b"avif",
            b"avis",
        ];
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Self::Jpeg)
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some(Self::WebP)
        } else if bytes.len() >= 12
            && &bytes[4..8] == b"ftyp"
            && HEIF_BRANDS.iter().any(|b| &bytes[8..12] == *b)
        {
            Some(Self::Heif)
        } else {
            None
        }
    }
}

/// Makes the new file for `task` next to `source`, checks it reads back,
/// and gives it the original's modified time so galleries sort them
/// together. The original is never changed.
///
/// # Errors
/// When the photo can't be read, or the new file can't be written or
/// doesn't check out. A half-written file is removed.
pub fn make(source: &Path, task: Task, outside: Outside<'_>) -> Result<Outcome, Trouble> {
    let about = fs::metadata(source).map_err(|e| Trouble::Unreadable(e.to_string()))?;
    if about.len() > MOST_FILE {
        return Ok(Outcome::Skipped(Skip::NotAPhoto));
    }
    let bytes = fs::read(source).map_err(|e| Trouble::Unreadable(e.to_string()))?;
    let modified = about.modified().ok();
    let Some(kind) = Kind::of(&bytes) else {
        return Ok(Outcome::Skipped(Skip::NotAPhoto));
    };
    match (task, kind) {
        (Task::NoLocation, Kind::Jpeg) => without_location(source, &bytes, modified),
        (Task::NoLocation, _) => Ok(Outcome::Skipped(
            if Meta::from_file(&bytes).is_some_and(|m| m.has_location()) {
                Skip::LocationNotHere
            } else {
                Skip::NoLocation
            },
        )),
        (Task::ToJpeg, Kind::Jpeg) => Ok(Outcome::Skipped(Skip::AlreadyJpeg)),
        _ => remake(source, &bytes, kind, task, outside, modified),
    }
}

/// After the original has gone, gives the new file the original's name (with
/// the new file's extension), unless something else took it meanwhile.
/// Returns where the new file is now.
///
/// # Errors
/// When the rename fails; the new file is then where it was.
pub fn settle(made: &Path, original: &Path) -> std::io::Result<PathBuf> {
    let mut target = original.to_path_buf();
    if let Some(ext) = made.extension() {
        target.set_extension(ext);
    }
    if target == made || target.exists() {
        return Ok(made.to_path_buf());
    }
    fs::rename(made, &target)?;
    Ok(target)
}

fn remake(
    source: &Path,
    bytes: &[u8],
    kind: Kind,
    task: Task,
    outside: Outside<'_>,
    modified: Option<SystemTime>,
) -> Result<Outcome, Trouble> {
    let (mut image, icc) = decode(source, bytes, kind, outside)?;
    if let Task::Resize(side) = task {
        let edge = side.pixels();
        if image.width().max(image.height()) <= edge {
            return Ok(Outcome::Skipped(Skip::AlreadyThatSize));
        }
        image = image.resize(edge, edge, FilterType::Lanczos3);
    }
    // A PNG stays a PNG when resized (it's usually a screenshot or a
    // drawing); everything else comes out a JPEG.
    let png = kind == Kind::Png && matches!(task, Task::Resize(_));
    if !png && see_through(&image) {
        return Ok(Outcome::Skipped(Skip::SeeThrough));
    }
    let (width, height) = (image.width(), image.height());
    let out = if png {
        let mut out = Cursor::new(Vec::new());
        image
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|e| Trouble::Unwritable(e.to_string()))?;
        out.into_inner()
    } else {
        let quality = match task {
            Task::Shrink => SHRINK_QUALITY,
            Task::ToJpeg => CONVERT_QUALITY,
            _ => RESIZE_QUALITY,
        };
        let meta = if kind == Kind::Jpeg {
            jpeg::split(bytes).and_then(|(segments, _)| {
                segments
                    .iter()
                    .find(|s| s.is_exif())
                    .and_then(|s| Meta::from_segment(s.body))
            })
        } else {
            Meta::from_file(bytes)
        };
        let exif = meta.and_then(|m| {
            m.segment(Changes {
                drop_location: false,
                remade: Some((width, height)),
            })
        });
        encode_jpeg(&image, quality, exif.as_deref(), icc.as_deref())?
    };
    drop(image);
    let before = bytes.len() as u64;
    let after = out.len() as u64;
    if task == Task::Shrink && after * SHRINK_SAVES > before * (SHRINK_SAVES - 1) {
        return Ok(Outcome::Skipped(Skip::AlreadySmall));
    }
    let suffix = match task {
        Task::Shrink => Some("smaller".to_owned()),
        Task::Resize(side) => Some(format!("{} px", side.pixels())),
        Task::ToJpeg => None,
        Task::NoLocation => Some("no location".to_owned()),
    };
    let path = free_name(source, suffix.as_deref(), if png { "png" } else { "jpg" })?;
    save(&path, &out, modified, |written| {
        let (w, h) = full_size(written)?;
        if (w, h) == (width, height) {
            Ok(())
        } else {
            Err(format!("it reads back as {w}×{h}, not {width}×{height}"))
        }
    })?;
    Ok(Outcome::Made(Made {
        path,
        before,
        after,
    }))
}

/// Copies the JPEG segment by segment, leaving out the location. The
/// compressed picture is copied byte for byte, so nothing about how it looks
/// can change.
fn without_location(
    source: &Path,
    bytes: &[u8],
    modified: Option<SystemTime>,
) -> Result<Outcome, Trouble> {
    let (segments, tail) =
        jpeg::split(bytes).ok_or_else(|| Trouble::Unreadable("it isn't a whole JPEG".into()))?;
    let meta = segments
        .iter()
        .find(|s| s.is_exif())
        .and_then(|s| Meta::from_segment(s.body));
    let in_exif = meta.as_ref().is_some_and(Meta::has_location);
    let in_xmp = segments
        .iter()
        .any(|s| s.is_xmp() && mentions_location(s.body));
    if !in_exif && !in_xmp {
        return Ok(Outcome::Skipped(Skip::NoLocation));
    }
    // If the block can't be written again, all of it goes: dates are worth
    // less than the location the person asked to remove.
    let exif = meta.and_then(|m| {
        m.segment(Changes {
            drop_location: true,
            remade: None,
        })
    });
    let mut kept = Vec::with_capacity(segments.len());
    for s in segments {
        if s.is_exif() {
            if let Some(body) = &exif {
                kept.push(Segment { marker: APP1, body });
            }
        } else if !(s.is_xmp() && mentions_location(s.body)) {
            kept.push(s);
        }
    }
    let out = jpeg::join(&kept, tail);
    let before_size = header_size(bytes)?;
    let path = free_name(source, Some("no location"), "jpg")?;
    save(&path, &out, modified, |written| {
        let read = fs::read(written).map_err(|e| e.to_string())?;
        if Meta::from_file(&read).is_some_and(|m| m.has_location()) {
            return Err("the location is still in it".into());
        }
        let size = full_size(written)?;
        if size == before_size {
            Ok(())
        } else {
            Err("it reads back at a different size".into())
        }
    })?;
    Ok(Outcome::Made(Made {
        path,
        before: bytes.len() as u64,
        after: out.len() as u64,
    }))
}

/// XMP is text; a location in it is spelled out.
fn mentions_location(body: &[u8]) -> bool {
    const WORDS: [&[u8]; 2] = [b"GPSLatitude", b"GPSLongitude"];
    WORDS
        .iter()
        .any(|w| body.windows(w.len()).any(|at| at == *w))
}

/// The picture, upright, and its colour profile if it has one.
fn decode(
    source: &Path,
    bytes: &[u8],
    kind: Kind,
    outside: Outside<'_>,
) -> Result<(DynamicImage, Option<Vec<u8>>), Trouble> {
    let format = match kind {
        Kind::Jpeg => ImageFormat::Jpeg,
        Kind::Png => ImageFormat::Png,
        Kind::WebP => ImageFormat::WebP,
        Kind::Heif => {
            return outside(source)
                .map(|rgba| (DynamicImage::ImageRgba8(rgba), None))
                .map_err(Trouble::Unreadable);
        }
    };
    let unreadable = |e: image::ImageError| Trouble::Unreadable(e.to_string());
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MOST_DECODE);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    let orientation = image::ImageDecoder::orientation(&mut decoder).map_err(unreadable)?;
    let icc = image::ImageDecoder::icc_profile(&mut decoder)
        .ok()
        .flatten();
    let mut image = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    image.apply_orientation(orientation);
    Ok((image, icc))
}

fn see_through(image: &DynamicImage) -> bool {
    match image {
        DynamicImage::ImageRgba8(rgba) => rgba.pixels().any(|p| p[3] < u8::MAX),
        other if other.color().has_alpha() => other.to_rgba8().pixels().any(|p| p[3] < u8::MAX),
        _ => false,
    }
}

fn encode_jpeg(
    image: &DynamicImage,
    quality: u8,
    exif: Option<&[u8]>,
    icc: Option<&[u8]>,
) -> Result<Vec<u8>, Trouble> {
    let too_big = || Trouble::Unwritable("a JPEG can't be that big".into());
    let width = u16::try_from(image.width()).map_err(|_| too_big())?;
    let height = u16::try_from(image.height()).map_err(|_| too_big())?;
    let rgb = image.to_rgb8();
    let mut out = Vec::with_capacity(rgb.len() / 8);
    let mut encoder = jpeg_encoder::Encoder::new(&mut out, quality);
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    encoder.set_optimized_huffman_tables(true);
    let unwritable = |e: jpeg_encoder::EncodingError| Trouble::Unwritable(e.to_string());
    if let Some(exif) = exif {
        encoder.add_app_segment(1, exif).map_err(unwritable)?;
    }
    if let Some(icc) = icc {
        encoder.add_icc_profile(icc).map_err(unwritable)?;
    }
    encoder
        .encode(rgb.as_raw(), width, height, jpeg_encoder::ColorType::Rgb)
        .map_err(unwritable)?;
    Ok(out)
}

/// `IMG_1234 (smaller).jpg`, then `IMG_1234 (smaller, 2).jpg`… With no
/// suffix: `IMG_1234.jpg`, then `IMG_1234 (2).jpg`.
fn free_name(source: &Path, suffix: Option<&str>, ext: &str) -> Result<PathBuf, Trouble> {
    let stem = source
        .file_stem()
        .map_or_else(|| "photo".into(), |s| s.to_string_lossy());
    let dir = source.parent().unwrap_or(Path::new(""));
    (1..=MOST_COPIES)
        .map(|n| {
            let name = match (suffix, n) {
                (Some(s), 1) => format!("{stem} ({s}).{ext}"),
                (Some(s), n) => format!("{stem} ({s}, {n}).{ext}"),
                (None, 1) => format!("{stem}.{ext}"),
                (None, n) => format!("{stem} ({n}).{ext}"),
            };
            dir.join(name)
        })
        .find(|p| p != source && !p.exists())
        .ok_or_else(|| Trouble::Unwritable(format!("there are already {MOST_COPIES} copies")))
}

/// Writes beside the target under a hidden name, checks what landed on
/// disk, then gives it its name. Nothing half-written is ever visible.
fn save(
    path: &Path,
    bytes: &[u8],
    modified: Option<SystemTime>,
    check: impl Fn(&Path) -> Result<(), String>,
) -> Result<(), Trouble> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let part = path.with_file_name(format!(".{name}.part"));
    let written = (|| {
        let mut file = File::create(&part)?;
        file.write_all(bytes)?;
        if let Some(when) = modified {
            file.set_modified(when)?;
        }
        file.sync_all()
    })();
    let outcome = written
        .map_err(|e| Trouble::Unwritable(e.to_string()))
        .and_then(|()| check(&part).map_err(Trouble::Check))
        .and_then(|()| fs::rename(&part, path).map_err(|e| Trouble::Unwritable(e.to_string())));
    if outcome.is_err() {
        let _ = fs::remove_file(&part);
    }
    outcome
}

/// Decodes all of a written file: the check that it's a whole picture.
fn full_size(path: &Path) -> Result<(u32, u32), String> {
    let image = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    Ok((image.width(), image.height()))
}

fn header_size(bytes: &[u8]) -> Result<(u32, u32), Trouble> {
    ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg)
        .into_dimensions()
        .map_err(|e| Trouble::Unreadable(e.to_string()))
}
