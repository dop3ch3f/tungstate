// Test data is built from small counters; truncating them is the point.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::io::Cursor;
use std::path::{Path, PathBuf};

use tungstate_backend::local::LocalBackend;

use super::*;

fn a_picture(w: u32, h: u32) -> image::DynamicImage {
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 90])
    }))
}

fn jpeg_of(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    a_picture(w, h)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .unwrap();
    out
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, bytes) in entries {
            zip.start_file(*name, stored).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }
    out.into_inner()
}

/// A folder holding `name` with `bytes`, read through a real backend.
fn on_a_backend(name: &str, bytes: &[u8]) -> (tempfile::TempDir, LocalBackend, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(name), bytes).unwrap();
    let backend = LocalBackend::new(dir.path().to_path_buf());
    (dir, backend, PathBuf::from(name))
}

#[test]
fn each_kind_of_file_has_its_way_of_being_previewed() {
    assert_eq!(kind_of("/a/IMG_1.HEIC"), Kind::Picture);
    assert_eq!(kind_of("/a/DSC_1.NEF"), Kind::Raw);
    assert_eq!(kind_of("/a/logo.svg"), Kind::Svg);
    assert_eq!(kind_of("Area51:clips/a.MKV"), Kind::Moving);
    assert_eq!(kind_of("/a/b.ts"), Kind::Moving);
    assert_eq!(kind_of("/a/song.flac"), Kind::Sound);
    assert_eq!(kind_of("/a/app.apk"), Kind::Installer);
    assert_eq!(kind_of("/a/report.pdf"), Kind::Pdf);
    assert_eq!(kind_of("/a/notes.md"), Kind::Text);
    assert_eq!(kind_of("/a/book.epub"), Kind::Zipped);
    assert_eq!(kind_of("/a/deck.pptx"), Kind::Zipped);
    assert_eq!(kind_of("/a/backup.zip"), Kind::None);
    assert_eq!(kind_of("/a/no-ending"), Kind::None);
}

#[test]
fn a_ranged_file_reads_and_seeks_like_a_local_one() {
    // Longer than a block, so reads cross block edges.
    let bytes: Vec<u8> = (0..(BLOCK as usize * 2 + 1234))
        .map(|i| (i % 251) as u8)
        .collect();
    let (_dir, backend, at) = on_a_backend("big.bin", &bytes);
    let mut file = Ranged::new(&backend, &at, bytes.len() as u64);
    let mut all = Vec::new();
    file.read_to_end(&mut all).unwrap();
    assert_eq!(all, bytes);
    file.seek(SeekFrom::End(-10)).unwrap();
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, bytes[bytes.len() - 10..]);
    file.seek(SeekFrom::Start(BLOCK - 2)).unwrap();
    let mut four = [0u8; 4];
    file.read_exact(&mut four).unwrap();
    assert_eq!(four, bytes[BLOCK as usize - 2..BLOCK as usize + 2]);
}

#[test]
fn an_epub_cover_is_found_through_its_package_file() {
    let cover = jpeg_of(40, 60);
    let epub = zip_of(&[
        ("mimetype", b"application/epub+zip"),
        (
            "META-INF/container.xml",
            br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        (
            "OEBPS/content.opf",
            br#"<package><metadata><meta name="cover" content="c1"/></metadata><manifest><item id="ch1" href="ch1.xhtml"/><item id="c1" href="images/front.jpg" media-type="image/jpeg"/></manifest></package>"#,
        ),
        ("OEBPS/images/front.jpg", &cover),
        ("OEBPS/images/other.jpg", b"not this one"),
    ]);
    assert_eq!(
        picture_in_zip(Cursor::new(epub), "/a/book.epub"),
        Some(cover)
    );
}

#[test]
fn an_epub3_cover_is_found_by_its_property() {
    let opf = r"<opf:package><opf:manifest><opf:item href='art/c.png' id='x' properties='svg cover-image'/></opf:manifest></opf:package>";
    assert_eq!(cover_href(opf).as_deref(), Some("art/c.png"));
}

#[test]
fn a_comic_shows_its_first_page_and_office_files_their_thumbnail() {
    let page = jpeg_of(20, 30);
    let cbz = zip_of(&[
        ("p002.jpg", b"second"),
        ("P001.jpg", &page),
        ("notes.txt", b"x"),
    ]);
    assert_eq!(
        picture_in_zip(Cursor::new(cbz), "/a/c.cbz"),
        Some(page.clone())
    );
    let pptx = zip_of(&[
        ("ppt/slides/slide1.xml", b"<p/>"),
        ("docProps/thumbnail.jpeg", &page),
    ]);
    assert_eq!(
        picture_in_zip(Cursor::new(pptx), "/a/deck.pptx"),
        Some(page.clone())
    );
    let docx = zip_of(&[("word/document.xml", b"<w/>")]);
    assert_eq!(picture_in_zip(Cursor::new(docx), "/a/letter.docx"), None);
}

#[test]
fn a_cover_is_read_through_a_connection_without_the_whole_zip() {
    let page = jpeg_of(20, 30);
    // Megabytes of other pages in front of the index, which is at the end.
    let filler = vec![7u8; 3 * 1024 * 1024];
    let cbz = zip_of(&[("a-cover.jpg", &page), ("z-filler.bin", &filler)]);
    let (_dir, backend, at) = on_a_backend("c.cbz", &cbz);
    let file = Ranged::new(&backend, &at, cbz.len() as u64);
    assert_eq!(picture_in_zip(file, "c.cbz"), Some(page));
}

#[test]
fn a_raw_shows_the_jpeg_it_carries() {
    // A made-up RAW: some header bytes, a stray marker-like run, then the JPEG.
    let mut raw = b"II*\0 not really tiff ".to_vec();
    raw.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0x00, 0x01]);
    raw.extend_from_slice(&jpeg_of(160, 120));
    raw.extend_from_slice(&[0u8; 5000]);
    let found = jpeg_inside(&raw, 256).expect("found the preview");
    assert_eq!((found.width(), found.height()), (160, 120));
    assert!(jpeg_inside(b"no pictures in here at all", 256).is_none());
}

#[test]
fn a_picture_is_shrunk_to_the_edge_asked_for_and_never_grown() {
    let big = decode(&shrink(&a_picture(1000, 500), 256)).unwrap();
    assert_eq!((big.width(), big.height()), (256, 128));
    let small = decode(&shrink(&a_picture(100, 50), 256)).unwrap();
    assert_eq!((small.width(), small.height()), (100, 50));
}

#[test]
fn an_id3_tag_length_is_read_seven_bits_to_the_byte() {
    // 0x02 0x01 synchsafe is 2 * 128 + 1 = 257, plus the 10-byte header.
    assert_eq!(id3_len(b"ID3\x04\x00\x00\x00\x00\x02\x01"), Some(267));
    assert_eq!(id3_len(b"fLaC\x00\x00\x00\x00\x00\x00"), None);
}

fn mp4_box(kind: [u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len() + 8)
        .unwrap()
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(&kind);
    out.extend_from_slice(body);
    out
}

#[test]
fn a_phone_video_on_a_connection_needs_its_index_and_first_frames_only() {
    // As phones write them: the frames first, the index at the very end.
    let frames: Vec<u8> = (0..20 * 1024 * 1024).map(|i| (i % 253) as u8).collect();
    let index = vec![9u8; 5000];
    let mut video = mp4_box(*b"ftyp", b"isom0000");
    let mdat_at = video.len() as u64;
    video.extend(mp4_box(*b"mdat", &frames));
    let moov_at = video.len() as u64;
    video.extend(mp4_box(*b"moov", &index));
    let len = video.len() as u64;
    let (dir, backend, at) = on_a_backend("clip.mp4", &video);

    let pieces = pieces_needed(&backend, &at, len, Kind::Moving);
    assert!(pieces.contains(&(moov_at, 5008)), "the index: {pieces:?}");
    assert!(
        pieces.contains(&(mdat_at, MOVING_HEAD)),
        "the first frames: {pieces:?}"
    );
    let fetched: u64 = pieces.iter().map(|(_, l)| l).sum();
    assert!(fetched < len / 2, "fetched {fetched} of {len}");

    let copy = dir.path().join("copy.mp4");
    sparse_copy(&backend, &at, len, &pieces, &copy).unwrap();
    let local = std::fs::read(&copy).unwrap();
    assert_eq!(local.len() as u64, len);
    let moov = usize::try_from(moov_at).unwrap();
    assert_eq!(local[moov..], video[moov..]);
    let first = usize::try_from(mdat_at).unwrap();
    assert_eq!(local[first..first + 1024], video[first..first + 1024]);
}

fn ffmpeg(args: &[&str]) -> bool {
    std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .status()
        .is_ok_and(|s| s.success())
}

/// A clip as phones make them: index last, sound interleaved, and noise so
/// the key frames are as big as a real scene's.
fn phone_clip(into: &Path, size: &str, secs: &str, video: &[&str]) {
    let picture = format!("testsrc2=size={size}:rate=30,noise=alls=30:allf=t");
    let mut args = vec![
        "-f",
        "lavfi",
        "-i",
        &picture,
        "-f",
        "lavfi",
        "-i",
        "sine=f=440",
    ];
    args.extend(["-t", secs]);
    args.extend(video);
    args.extend(["-c:a", "aac", into.to_str().unwrap()]);
    assert!(ffmpeg(&args), "could not make {}", into.display());
}

/// Real videos must give a first frame from their sparse copy. Needs
/// `ffmpeg`, and encodes ~100 MB of video: run with `--ignored`.
#[test]
#[ignore = "needs ffmpeg; encodes ~100 MB of video"]
fn real_phone_videos_show_their_first_frame_from_a_sparse_copy() {
    assert!(ffmpeg(&["-version"]), "ffmpeg is not on PATH");
    let dir = tempfile::tempdir().unwrap();
    let h264 = ["-c:v", "libx264", "-preset", "ultrafast", "-b:v", "30M"];
    let hevc = [
        "-c:v",
        "libx265",
        "-preset",
        "ultrafast",
        "-x265-params",
        "log-level=error",
        "-b:v",
        "60M",
        "-tag:v",
        "hvc1",
    ];
    phone_clip(&dir.path().join("h264-1080p.mp4"), "1920x1080", "6", &h264);
    phone_clip(&dir.path().join("hevc-4k.mp4"), "3840x2160", "3", &hevc);
    phone_clip(&dir.path().join("h264-1080p.mkv"), "1920x1080", "6", &h264);

    let backend = LocalBackend::new(dir.path().to_path_buf());
    for name in ["h264-1080p.mp4", "hevc-4k.mp4", "h264-1080p.mkv"] {
        let at = PathBuf::from(name);
        let len = std::fs::metadata(dir.path().join(name)).unwrap().len();
        assert!(
            len > WHOLE_BELOW,
            "{name} is only {len} bytes, too small to be read in part"
        );
        let pieces = pieces_needed(&backend, &at, len, Kind::Moving);
        let fetched: u64 = pieces.iter().map(|(_, l)| l).sum();
        let copy = dir.path().join(format!("part-{name}"));
        sparse_copy(&backend, &at, len, &pieces, &copy).unwrap();

        // Key frames only, one thread, as Android's frame grabber stops after
        // the key frame. ffmpeg still reads on into the holes and complains,
        // so the frame written is what counts, not how it exits.
        let frame = dir.path().join(format!("{name}.png"));
        ffmpeg(&[
            "-skip_frame",
            "nokey",
            "-threads",
            "1",
            "-i",
            copy.to_str().unwrap(),
            "-frames:v",
            "1",
            frame.to_str().unwrap(),
        ]);
        assert!(
            std::fs::metadata(&frame).is_ok_and(|m| m.len() > 0),
            "no first frame from the part of {name} read ({fetched} of {len} bytes)"
        );
        assert!(fetched < len / 2, "{name}: fetched {fetched} of {len}");
    }
}

#[test]
fn a_small_file_is_simply_fetched_whole() {
    let (_dir, backend, at) = on_a_backend("s.mkv", &[1u8; 1000]);
    assert_eq!(
        pieces_needed(&backend, &at, 1000, Kind::Moving),
        vec![(0, 1000)]
    );
}

#[test]
fn a_damaged_box_ends_the_walk_rather_than_looping() {
    assert_eq!(box_header(&[0, 0, 0, 4, b'f', b'r', b'e', b'e'], 100), None);
    assert_eq!(
        box_header(&[0, 0, 0, 200, b'f', b'r', b'e', b'e'], 100),
        None
    );
    assert_eq!(
        box_header(&[0, 0, 0, 0, b'm', b'd', b'a', b't'], 100),
        Some((100, *b"mdat"))
    );
}

#[test]
fn an_svg_is_told_from_other_xml_and_pictures_by_their_bytes() {
    assert_eq!(
        content_type(b"<?xml version='1.0'?>\n<svg xmlns='http://www.w3.org/2000/svg'/>"),
        "image/svg+xml"
    );
    assert_eq!(content_type(&jpeg_of(8, 8)), "image/jpeg");
    assert!(!is_svg(b"<html><body>hi</body></html>"));
}

#[test]
fn an_mp3_cover_is_read_from_its_id3_tag() {
    let cover = jpeg_of(30, 30);
    for version in [3u8, 4] {
        let mut frame = vec![0u8]; // Latin-1
        frame.extend_from_slice(b"image/jpeg\0");
        frame.push(3); // front cover
        frame.extend_from_slice(b"front\0");
        frame.extend_from_slice(&cover);
        let mut tag = b"TIT2".to_vec();
        tag.extend_from_slice(&[0, 0, 0, 3, 0, 0, 0, b'h', b'i']);
        tag.extend_from_slice(b"APIC");
        let size = u32::try_from(frame.len()).unwrap();
        if version == 4 {
            tag.extend((0..4).rev().map(|i| ((size >> (7 * i)) & 0x7f) as u8));
        } else {
            tag.extend_from_slice(&size.to_be_bytes());
        }
        tag.extend_from_slice(&[0, 0]);
        tag.extend_from_slice(&frame);
        let len = u32::try_from(tag.len()).unwrap();
        let mut mp3 = vec![b'I', b'D', b'3', version, 0, 0];
        mp3.extend((0..4).rev().map(|i| ((len >> (7 * i)) & 0x7f) as u8));
        mp3.extend_from_slice(&tag);
        mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        assert_eq!(cover_in_tag(&mp3), Some(cover.clone()), "ID3v2.{version}");
    }
}

#[test]
fn a_flac_cover_is_read_from_its_picture_block() {
    let cover = jpeg_of(30, 30);
    let mut picture = 3u32.to_be_bytes().to_vec();
    picture.extend_from_slice(&10u32.to_be_bytes());
    picture.extend_from_slice(b"image/jpeg");
    picture.extend_from_slice(&0u32.to_be_bytes());
    picture.extend_from_slice(&[0u8; 16]);
    picture.extend_from_slice(&u32::try_from(cover.len()).unwrap().to_be_bytes());
    picture.extend_from_slice(&cover);
    let mut flac = b"fLaC".to_vec();
    flac.extend_from_slice(&[0, 0, 0, 34]); // STREAMINFO, not last
    flac.extend_from_slice(&[0u8; 34]);
    let len = u32::try_from(picture.len()).unwrap();
    flac.push(0x80 | 6);
    flac.extend_from_slice(&len.to_be_bytes()[1..]);
    flac.extend_from_slice(&picture);
    assert_eq!(cover_in_tag(&flac), Some(cover));
    assert_eq!(cover_in_tag(b"OggS not tagged"), None);
}
