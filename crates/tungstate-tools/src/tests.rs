use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use exif::experimental::Writer;
use exif::{Field, In, Rational, Tag, Value};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

use crate::jpeg::{self, EXIF_HEAD};
use crate::meta::Meta;
use crate::{Made, Outcome, Side, Skip, Task, make, settle};

/// A picture with enough detail that its quality setting matters.
fn busy(width: u32, height: u32) -> RgbImage {
    let mut seed = 0x2545_F491_u32;
    RgbImage::from_fn(width, height, |x, y| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = (seed & 0x3F) as u8;
        let ramp = |at: u32, of: u32| u8::try_from(at * 127 / of).unwrap();
        Rgb([ramp(x, width) + noise, ramp(y, height) + noise, 90 + noise])
    })
}

struct Fields {
    orientation: u16,
    location: bool,
}

fn exif_body(f: &Fields) -> Vec<u8> {
    let fields = {
        let mut v = vec![
            Field {
                tag: Tag::Orientation,
                ifd_num: In::PRIMARY,
                value: Value::Short(vec![f.orientation]),
            },
            Field {
                tag: Tag::Make,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"Pixelmaker".to_vec()]),
            },
            Field {
                tag: Tag::DateTimeOriginal,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"2026:06:01 10:30:00".to_vec()]),
            },
        ];
        if f.location {
            v.push(Field {
                tag: Tag::GPSLatitudeRef,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"N".to_vec()]),
            });
            v.push(Field {
                tag: Tag::GPSLatitude,
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![
                    Rational { num: 6, denom: 1 },
                    Rational { num: 27, denom: 1 },
                    Rational { num: 0, denom: 1 },
                ]),
            });
        }
        v
    };
    let mut writer = Writer::new();
    for field in &fields {
        writer.push_field(field);
    }
    let mut tiff = Cursor::new(Vec::new());
    writer.write(&mut tiff, false).unwrap();
    [EXIF_HEAD, tiff.get_ref()].concat()
}

fn jpeg_bytes(image: &RgbImage, quality: u8, exif: Option<&Fields>, xmp: Option<&str>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut out, quality);
    if let Some(f) = exif {
        encoder.add_app_segment(1, &exif_body(f)).unwrap();
    }
    if let Some(text) = xmp {
        encoder
            .add_app_segment(
                1,
                format!("http://ns.adobe.com/xap/1.0/\0{text}").as_bytes(),
            )
            .unwrap();
    }
    encoder
        .encode(
            image.as_raw(),
            u16::try_from(image.width()).unwrap(),
            u16::try_from(image.height()).unwrap(),
            jpeg_encoder::ColorType::Rgb,
        )
        .unwrap();
    out
}

/// A photo as a phone saves one: high quality, dated, located.
fn phone_photo(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(
        &path,
        jpeg_bytes(
            &busy(640, 480),
            97,
            Some(&Fields {
                orientation: 1,
                location: true,
            }),
            None,
        ),
    )
    .unwrap();
    path
}

fn no_outside(_: &Path) -> Result<RgbaImage, String> {
    Err("no platform decoder in tests".into())
}

fn made(outcome: Outcome) -> Made {
    match outcome {
        Outcome::Made(m) => m,
        Outcome::Skipped(why) => panic!("skipped: {why:?}"),
    }
}

fn meta_of(path: &Path) -> Meta {
    Meta::from_file(&fs::read(path).unwrap()).expect("it has EXIF")
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn shrinking_makes_a_smaller_copy_beside_the_photo_and_leaves_the_photo_alone() {
    let dir = tempfile::tempdir().unwrap();
    let photo = phone_photo(dir.path(), "IMG_1.jpg");
    let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_780_000_000);
    fs::File::options()
        .write(true)
        .open(&photo)
        .unwrap()
        .set_modified(when)
        .unwrap();
    let original = fs::read(&photo).unwrap();

    let m = made(make(&photo, Task::Shrink, &no_outside).unwrap());

    assert_eq!(m.path, dir.path().join("IMG_1 (smaller).jpg"));
    assert!(m.after * 10 <= m.before * 9, "{} → {}", m.before, m.after);
    assert_eq!(fs::read(&photo).unwrap(), original);
    assert_eq!(image::image_dimensions(&m.path).unwrap(), (640, 480));
    // Sorted next to the original, and still dated and placed like it.
    assert_eq!(fs::metadata(&m.path).unwrap().modified().unwrap(), when);
    let meta = meta_of(&m.path);
    assert!(
        meta.has_location(),
        "only Remove location takes the location out"
    );
    assert_eq!(names(dir.path()), ["IMG_1 (smaller).jpg", "IMG_1.jpg"]);
}

#[test]
fn a_photo_that_would_barely_shrink_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("small.jpg");
    fs::write(&photo, jpeg_bytes(&busy(320, 240), 60, None, None)).unwrap();

    assert_eq!(
        make(&photo, Task::Shrink, &no_outside).unwrap(),
        Outcome::Skipped(Skip::AlreadySmall)
    );
    assert_eq!(
        names(dir.path()),
        ["small.jpg"],
        "nothing half-written is left behind"
    );
}

#[test]
fn a_turned_photo_comes_out_upright_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("sideways.jpg");
    // Orientation 6: stored landscape, shown turned a quarter clockwise.
    fs::write(
        &photo,
        jpeg_bytes(
            &busy(256, 128),
            97,
            Some(&Fields {
                orientation: 6,
                location: false,
            }),
            None,
        ),
    )
    .unwrap();

    let m = made(make(&photo, Task::Shrink, &no_outside).unwrap());

    assert_eq!(image::image_dimensions(&m.path).unwrap(), (128, 256));
    let read = exif::Reader::new()
        .read_from_container(&mut Cursor::new(fs::read(&m.path).unwrap()))
        .unwrap();
    assert_eq!(
        read.get_field(Tag::Orientation, In::PRIMARY)
            .unwrap()
            .value
            .get_uint(0),
        Some(1)
    );
    assert_eq!(
        read.get_field(Tag::DateTimeOriginal, In::PRIMARY)
            .unwrap()
            .display_value()
            .to_string(),
        "2026-06-01 10:30:00"
    );
}

#[test]
fn resizing_cuts_the_long_side_and_leaves_smaller_photos_alone() {
    let dir = tempfile::tempdir().unwrap();
    let big = dir.path().join("big.jpg");
    fs::write(&big, jpeg_bytes(&busy(2000, 1500), 90, None, None)).unwrap();
    let small = dir.path().join("little.jpg");
    fs::write(&small, jpeg_bytes(&busy(1000, 750), 90, None, None)).unwrap();

    let m = made(make(&big, Task::Resize(Side::Small), &no_outside).unwrap());
    assert_eq!(m.path, dir.path().join("big (1280 px).jpg"));
    assert_eq!(image::image_dimensions(&m.path).unwrap(), (1280, 960));
    assert_eq!(
        make(&small, Task::Resize(Side::Small), &no_outside).unwrap(),
        Outcome::Skipped(Skip::AlreadyThatSize)
    );
}

#[test]
fn a_resized_png_stays_a_png_but_a_see_through_one_never_becomes_a_jpeg() {
    let dir = tempfile::tempdir().unwrap();
    let shot = dir.path().join("shot.png");
    DynamicImage::ImageRgb8(busy(1600, 800))
        .save_with_format(&shot, ImageFormat::Png)
        .unwrap();
    let logo = dir.path().join("logo.png");
    RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 0]))
        .save_with_format(&logo, ImageFormat::Png)
        .unwrap();

    let m = made(make(&shot, Task::Resize(Side::Small), &no_outside).unwrap());
    assert_eq!(m.path, dir.path().join("shot (1280 px).png"));
    assert_eq!(image::image_dimensions(&m.path).unwrap(), (1280, 640));
    assert_eq!(
        make(&logo, Task::Shrink, &no_outside).unwrap(),
        Outcome::Skipped(Skip::SeeThrough)
    );
}

#[test]
fn removing_location_copies_the_picture_byte_for_byte_and_keeps_the_date() {
    let dir = tempfile::tempdir().unwrap();
    let photo = phone_photo(dir.path(), "IMG_2.jpg");
    let original = fs::read(&photo).unwrap();

    let m = made(make(&photo, Task::NoLocation, &no_outside).unwrap());

    assert_eq!(m.path, dir.path().join("IMG_2 (no location).jpg"));
    let copy = fs::read(&m.path).unwrap();
    let meta = Meta::from_file(&copy).unwrap();
    assert!(!meta.has_location());
    assert!(
        meta_of(&photo).has_location(),
        "the original keeps its location"
    );
    let (_, before) = jpeg::split(&original).unwrap();
    let (_, after) = jpeg::split(&copy).unwrap();
    assert_eq!(before, after, "the compressed picture is untouched");
    let read = exif::Reader::new()
        .read_from_container(&mut Cursor::new(copy))
        .unwrap();
    assert!(read.get_field(Tag::DateTimeOriginal, In::PRIMARY).is_some());
}

#[test]
fn a_location_written_in_xmp_is_removed_too() {
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("xmp.jpg");
    let xmp = r#"<x:xmpmeta><rdf:Description exif:GPSLatitude="6,27N" exif:GPSLongitude="3,23E"/></x:xmpmeta>"#;
    fs::write(
        &photo,
        jpeg_bytes(
            &busy(64, 48),
            90,
            Some(&Fields {
                orientation: 1,
                location: false,
            }),
            Some(xmp),
        ),
    )
    .unwrap();

    let m = made(make(&photo, Task::NoLocation, &no_outside).unwrap());

    let copy = fs::read(&m.path).unwrap();
    assert!(!copy.windows(11).any(|w| w == b"GPSLatitude"));
}

#[test]
fn a_photo_with_no_location_is_skipped_and_only_a_jpeg_can_lose_one() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.jpg");
    fs::write(
        &plain,
        jpeg_bytes(
            &busy(64, 48),
            90,
            Some(&Fields {
                orientation: 1,
                location: false,
            }),
            None,
        ),
    )
    .unwrap();
    let png = dir.path().join("plain.png");
    DynamicImage::ImageRgb8(busy(64, 48))
        .save_with_format(&png, ImageFormat::Png)
        .unwrap();

    assert_eq!(
        make(&plain, Task::NoLocation, &no_outside).unwrap(),
        Outcome::Skipped(Skip::NoLocation)
    );
    assert_eq!(
        make(&png, Task::NoLocation, &no_outside).unwrap(),
        Outcome::Skipped(Skip::NoLocation)
    );
}

#[test]
fn a_heic_photo_is_decoded_by_the_platform_and_converted_beside_itself() {
    let dir = tempfile::tempdir().unwrap();
    let heic = dir.path().join("IMG_3.HEIC");
    fs::write(&heic, b"\0\0\0\x18ftypheic\0\0\0\0mif1heic").unwrap();
    fs::write(dir.path().join("IMG_3.jpg"), b"already taken").unwrap();
    let outside = |path: &Path| {
        assert!(path.ends_with("IMG_3.HEIC"));
        Ok(RgbaImage::from_pixel(30, 20, Rgba([200, 100, 50, 255])))
    };

    let m = made(make(&heic, Task::ToJpeg, &outside).unwrap());

    assert_eq!(m.path, dir.path().join("IMG_3 (2).jpg"));
    assert_eq!(image::image_dimensions(&m.path).unwrap(), (30, 20));
}

#[test]
fn a_jpeg_isnt_converted_and_other_files_arent_photos() {
    let dir = tempfile::tempdir().unwrap();
    let photo = phone_photo(dir.path(), "a.jpg");
    let notes = dir.path().join("notes.jpg");
    fs::write(&notes, "not a picture, whatever its name says").unwrap();

    assert_eq!(
        make(&photo, Task::ToJpeg, &no_outside).unwrap(),
        Outcome::Skipped(Skip::AlreadyJpeg)
    );
    assert_eq!(
        make(&notes, Task::Shrink, &no_outside).unwrap(),
        Outcome::Skipped(Skip::NotAPhoto)
    );
}

#[test]
fn a_second_copy_gets_a_number_rather_than_overwriting_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let photo = phone_photo(dir.path(), "IMG_4.jpg");

    let first = made(make(&photo, Task::Shrink, &no_outside).unwrap());
    let second = made(make(&photo, Task::Shrink, &no_outside).unwrap());

    assert_eq!(first.path, dir.path().join("IMG_4 (smaller).jpg"));
    assert_eq!(second.path, dir.path().join("IMG_4 (smaller, 2).jpg"));
}

#[test]
fn once_the_original_is_gone_the_copy_takes_its_name_unless_its_taken() {
    let dir = tempfile::tempdir().unwrap();
    let photo = phone_photo(dir.path(), "IMG_5.jpg");
    let m = made(make(&photo, Task::Shrink, &no_outside).unwrap());

    let still_there = settle(&m.path, &photo).unwrap();
    assert_eq!(still_there, m.path, "the original is still there");

    fs::remove_file(&photo).unwrap();
    assert_eq!(settle(&m.path, &photo).unwrap(), photo);
    assert_eq!(names(dir.path()), ["IMG_5.jpg"]);
}
