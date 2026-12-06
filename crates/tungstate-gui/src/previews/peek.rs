//! What kind of preview a file can have, and the pieces of it that preview
//! needs, read without the rest where the format allows.
//!
//! - **Pictures**: the phone's decoders (or `tungstate-likeness` on desktop).
//! - **Camera RAW**: the JPEG every RAW carries near its start.
//! - **SVG**: served as itself; the web view draws it, scripts off, in an `<img>`.
//! - **Video and songs on a connection**: a *sparse* local copy holding only
//!   the container's index and its first few megabytes, which is all a first
//!   frame or a cover needs. A 4 GB video costs about 8 MB.
//! - **PDF**: the first page, by Android's own renderer.
//! - **Text and code**: the first lines, drawn as a page.
//! - **EPUB, comic books, Office and iWork files**: the cover or thumbnail
//!   they keep inside their zip, read through the zip's own index.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use tungstate_backend::Backend;

/// Which way a file's preview is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Raw,
    Svg,
    Moving,
    Sound,
    Installer,
    Pdf,
    Text,
    /// A zip that keeps a cover or a thumbnail: EPUB, CBZ, Office, iWork.
    Zipped,
    None,
}

/// Kept in step with `look.ts`, which decides whether a row asks at all.
const PICTURE: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "bmp", "avif", "tif", "tiff",
];
const RAW: &[&str] = &[
    "dng", "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "pef", "srw",
    "3fr", "erf", "kdc", "mrw", "x3f",
];
// `ts` is a video here: on a phone it is far likelier a recording than code.
const MOVING: &[&str] = &[
    "mp4", "mov", "m4v", "mkv", "webm", "3gp", "3g2", "avi", "ts", "mts", "m2ts", "mpg", "mpeg",
    "wmv", "flv", "ogv",
];
const SOUND: &[&str] = &[
    "mp3", "m4a", "m4b", "flac", "ogg", "oga", "opus", "wav", "aac", "wma", "aif", "aiff", "amr",
];
const TEXT: &[&str] = &[
    "txt",
    "md",
    "markdown",
    "csv",
    "tsv",
    "log",
    "json",
    "xml",
    "yaml",
    "yml",
    "toml",
    "ini",
    "cfg",
    "conf",
    "srt",
    "vtt",
    "ass",
    "ssa",
    "lrc",
    "nfo",
    "html",
    "htm",
    "css",
    "js",
    "mjs",
    "py",
    "rs",
    "java",
    "kt",
    "c",
    "h",
    "cpp",
    "hpp",
    "swift",
    "go",
    "sh",
    "sql",
    "gradle",
    "properties",
];
const ZIPPED: &[&str] = &[
    "epub", "cbz", "docx", "xlsx", "pptx", "odt", "ods", "odp", "odg", "pages", "key", "numbers",
];
/// The containers whose index is a top-level `moov` box (ISO base media).
const BOXED: &[&str] = &["mp4", "mov", "m4v", "3gp", "3g2", "m4a", "m4b"];

pub fn ending(path: &str) -> String {
    Path::new(path)
        .extension()
        .map_or_else(Default::default, |e| e.to_string_lossy().to_lowercase())
}

pub fn kind_of(path: &str) -> Kind {
    let end = ending(path);
    let is = |list: &[&str]| list.contains(&end.as_str());
    if is(PICTURE) {
        Kind::Picture
    } else if is(RAW) {
        Kind::Raw
    } else if end == "svg" {
        Kind::Svg
    } else if is(MOVING) {
        Kind::Moving
    } else if is(SOUND) {
        Kind::Sound
    } else if end == "apk" {
        Kind::Installer
    } else if end == "pdf" {
        Kind::Pdf
    } else if is(TEXT) {
        Kind::Text
    } else if is(ZIPPED) {
        Kind::Zipped
    } else {
        Kind::None
    }
}

/// How much of a RAW is read for its embedded JPEG. The small one sits in
/// the first few kilobytes of most; a Fujifilm's larger one within 2 MB.
pub const RAW_HEAD: u64 = 2 * 1024 * 1024;
/// How much of a text file is drawn from. A page shows a few hundred bytes.
pub const TEXT_HEAD: u64 = 16 * 1024;
/// The largest SVG served. Bigger ones are maps and diagrams that would
/// take the web view longer to draw than the row is on screen.
pub const MOST_SVG: u64 = 2 * 1024 * 1024;
/// A video's first frame lies within its first few megabytes of data.
const MOVING_HEAD: u64 = 8 * 1024 * 1024;
/// A container index bigger than this is not fetched for a preview.
const MOST_INDEX: u64 = 64 * 1024 * 1024;
/// Under this, a sparse copy saves nothing worth the extra round trips.
const WHOLE_BELOW: u64 = 12 * 1024 * 1024;

// ── reading a connection file as if it were local ──────────────────────────

/// A file on a connection, readable and seekable, fetched in blocks on
/// demand. What lets the zip reader find a cover through the zip's index at
/// its end without the megabytes in front of it.
pub struct Ranged<'a> {
    backend: &'a dyn Backend,
    at: &'a Path,
    len: u64,
    pos: u64,
    /// The last few blocks read, newest last: a zip's index and the entry it
    /// points at are read back and forth.
    blocks: Vec<(u64, Vec<u8>)>,
}

const BLOCK: u64 = 256 * 1024;
const BLOCKS_KEPT: usize = 8;

impl<'a> Ranged<'a> {
    pub fn new(backend: &'a dyn Backend, at: &'a Path, len: u64) -> Self {
        Self {
            backend,
            at,
            len,
            pos: 0,
            blocks: Vec::new(),
        }
    }

    fn block(&mut self, start: u64) -> std::io::Result<&[u8]> {
        if let Some(i) = self.blocks.iter().position(|(s, _)| *s == start) {
            let hit = self.blocks.remove(i);
            self.blocks.push(hit);
        } else {
            let bytes = self
                .backend
                .read_range(self.at, start, BLOCK.min(self.len - start))
                .map_err(std::io::Error::other)?;
            if self.blocks.len() == BLOCKS_KEPT {
                self.blocks.remove(0);
            }
            self.blocks.push((start, bytes));
        }
        Ok(&self.blocks.last().expect("just pushed").1)
    }
}

impl Read for Ranged<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let start = self.pos - self.pos % BLOCK;
        let skip = usize::try_from(self.pos - start).map_err(std::io::Error::other)?;
        let block = self.block(start)?;
        let Some(rest) = block.get(skip..) else {
            return Ok(0);
        };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Ranged<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let next = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = next.ok_or_else(|| std::io::Error::other("seek before the start"))?;
        Ok(self.pos)
    }
}

// ── video and songs on a connection ────────────────────────────────────────

/// The byte ranges a first frame or a cover needs, as `(offset, length)`.
///
/// - ISO base media (mp4, mov, m4a): the `moov` box, wherever it is (phones
///   write it at the end), and the first megabytes of `mdat`.
/// - An mp3: its ID3 tag, where the cover lives, however long.
/// - Everything else (mkv, webm, avi, flac, ogg): the head, where their
///   headers and first frames are.
pub fn pieces_needed(backend: &dyn Backend, at: &Path, len: u64, kind: Kind) -> Vec<(u64, u64)> {
    let head = if kind == Kind::Moving {
        MOVING_HEAD
    } else {
        SOUND_HEAD
    };
    if len <= WHOLE_BELOW {
        return vec![(0, len)];
    }
    let name = at.to_string_lossy();
    let end = ending(&name);
    let mut pieces = vec![(0, 64 * 1024)];
    if BOXED.contains(&end.as_str()) {
        let mut found_index = false;
        for (offset, size, kind) in boxes(backend, at, len) {
            match &kind {
                b"moov" if size <= MOST_INDEX => {
                    pieces.push((offset, size));
                    found_index = true;
                }
                b"mdat" => pieces.push((offset, size.min(head))),
                _ => {}
            }
        }
        if !found_index {
            pieces.push((0, head));
        }
    } else if end == "mp3" {
        let tag = backend
            .read_range(at, 0, 10)
            .ok()
            .and_then(|h| id3_len(&h))
            .unwrap_or(0);
        pieces.push((0, head.max(tag.min(MOST_INDEX))));
    } else {
        pieces.push((0, head));
    }
    pieces
        .into_iter()
        .map(|(o, l)| (o, l.min(len.saturating_sub(o))))
        .filter(|(_, l)| *l > 0)
        .collect()
}

/// The top-level boxes of an ISO base media file, as `(offset, size, type)`,
/// read one 16-byte header at a time.
fn boxes(backend: &dyn Backend, at: &Path, len: u64) -> Vec<(u64, u64, [u8; 4])> {
    let mut found = Vec::new();
    let mut offset = 0u64;
    // A real file has a handful; a damaged one should not loop for ever.
    while offset + 8 <= len && found.len() < 64 {
        let Ok(head) = backend.read_range(at, offset, 16) else {
            break;
        };
        let Some((size, kind)) = box_header(&head, len - offset) else {
            break;
        };
        found.push((offset, size, kind));
        offset += size;
    }
    found
}

/// One box header: its whole size (header included) and its type.
fn box_header(head: &[u8], left: u64) -> Option<(u64, [u8; 4])> {
    let size = u64::from(u32::from_be_bytes(head.get(0..4)?.try_into().ok()?));
    let kind: [u8; 4] = head.get(4..8)?.try_into().ok()?;
    let size = match size {
        // To the end of the file.
        0 => left,
        // The real size follows, in 64 bits.
        1 => u64::from_be_bytes(head.get(8..16)?.try_into().ok()?),
        n => n,
    };
    (size >= 8 && size <= left).then_some((size, kind))
}

/// An `ID3v2` tag's length, header included. Its size is "synchsafe": seven
/// bits to the byte, so that no byte of it can look like an MPEG sync.
fn id3_len(head: &[u8]) -> Option<u64> {
    if head.get(0..3)? != b"ID3" {
        return None;
    }
    let size = head
        .get(6..10)?
        .iter()
        .fold(0u64, |n, b| (n << 7) | u64::from(b & 0x7f));
    Some(size + 10)
}

/// A local file as long as the original, holding only `pieces` of it. The
/// rest is a hole the filesystem does not store, so it costs no space.
pub fn sparse_copy(
    backend: &dyn Backend,
    at: &Path,
    len: u64,
    pieces: &[(u64, u64)],
    into: &Path,
) -> std::io::Result<()> {
    let mut out = std::fs::File::create(into)?;
    out.set_len(len)?;
    for &(offset, length) in pieces {
        let mut done = 0;
        while done < length {
            let step = (length - done).min(1024 * 1024);
            let bytes = backend
                .read_range(at, offset + done, step)
                .map_err(std::io::Error::other)?;
            if bytes.is_empty() {
                break;
            }
            out.seek(SeekFrom::Start(offset + done))?;
            out.write_all(&bytes)?;
            done += bytes.len() as u64;
        }
    }
    Ok(())
}

// ── pictures kept inside other files ───────────────────────────────────────

/// A JPEG inside `head` that decodes: the first at least `want` pixels on
/// its long side, or the biggest there is.
///
/// Every RAW format keeps one or more ready-made JPEGs, but each says where in
/// its own way (TIFF tags, Fujifilm's header, Canon's boxes). Their start
/// marker is the same everywhere, and a JPEG decoder stops at its own end, so
/// looking for the marker reads them all without knowing any of the formats.
pub fn jpeg_inside(head: &[u8], want: u32) -> Option<image::DynamicImage> {
    let mut best: Option<image::DynamicImage> = None;
    let mut from = 0;
    // A few tries: a marker-like run inside other data is rare but possible.
    for _ in 0..16 {
        let Some(at) = head.get(from..).and_then(jpeg_start).map(|i| from + i) else {
            break;
        };
        from = at + 3;
        let Some(picture) = decode(&head[at..]) else {
            continue;
        };
        let side = picture.width().max(picture.height());
        if side < 96 {
            continue;
        }
        if side >= want {
            return Some(picture);
        }
        if best
            .as_ref()
            .is_none_or(|b| b.width().max(b.height()) < side)
        {
            best = Some(picture);
        }
    }
    best
}

fn jpeg_start(hay: &[u8]) -> Option<usize> {
    hay.windows(3).position(|w| w == [0xFF, 0xD8, 0xFF])
}

/// Decodes a picture, with a ceiling on what a hostile file can make it
/// allocate.
pub fn decode(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    reader.decode().ok()
}

/// A JPEG of `picture` no bigger than `edge` on its long side.
pub fn shrink(picture: &image::DynamicImage, edge: u32) -> Vec<u8> {
    let small = if picture.width().max(picture.height()) > edge {
        picture.resize(edge, edge, image::imageops::FilterType::Triangle)
    } else {
        picture.clone()
    };
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    // Encoding into a Vec cannot run out of room; a decoded picture encodes.
    let _ = encoder.encode_image(&small.into_rgb8());
    out
}

/// The cover or thumbnail a zip-based document keeps, as image bytes.
pub fn picture_in_zip<R: Read + Seek>(file: R, path: &str) -> Option<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(file).ok()?;
    let name = match ending(path).as_str() {
        "epub" => epub_cover(&mut zip)?,
        "cbz" => first_page(&zip)?,
        _ => [
            // Word, Excel, PowerPoint, saved with a thumbnail.
            "docProps/thumbnail.jpeg",
            "docProps/thumbnail.png",
            // OpenDocument always keeps one.
            "Thumbnails/thumbnail.png",
            // Pages, Keynote, Numbers.
            "preview.jpg",
            "QuickLook/Thumbnail.jpg",
            "QuickLook/Preview.jpg",
        ]
        .into_iter()
        .find(|n| zip.index_for_name(n).is_some())?
        .to_owned(),
    };
    read_entry(&mut zip, &name)
}

/// The largest picture worth taking out of a zip for a preview.
const MOST_COVER: u64 = 24 * 1024 * 1024;

fn read_entry<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let entry = zip.by_name(name).ok()?;
    if entry.size() > MOST_COVER {
        return None;
    }
    let mut bytes = Vec::new();
    entry.take(MOST_COVER).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn is_image_name(name: &str) -> bool {
    matches!(
        ending(name).as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "webp"
    )
}

/// A comic's first page: its first picture in name order.
fn first_page<R: Read + Seek>(zip: &zip::ZipArchive<R>) -> Option<String> {
    zip.file_names()
        .filter(|n| is_image_name(n) && !n.starts_with("__MACOSX"))
        .min_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()))
        .map(str::to_owned)
}

/// An EPUB's cover: the package file named by `container.xml` says which
/// item it is, in one of two ways (EPUB 3's `cover-image` property, or EPUB
/// 2's `<meta name="cover">`). Failing both, a picture called "cover".
fn epub_cover<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Option<String> {
    let text = |zip: &mut zip::ZipArchive<R>, name: &str| {
        read_entry(zip, name).map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    let from_package = text(zip, "META-INF/container.xml")
        .and_then(|c| tags(&c, "rootfile").find_map(|t| attr(t, "full-path")))
        .and_then(|package| {
            let opf = text(zip, &package)?;
            let base = package
                .rsplit_once('/')
                .map_or("", |(dir, _)| dir)
                .to_owned();
            let href = cover_href(&opf)?;
            Some(if base.is_empty() {
                href
            } else {
                format!("{base}/{href}")
            })
        })
        .map(|p| p.replace("%20", " "))
        .filter(|p| zip.index_for_name(p).is_some());
    from_package.or_else(|| {
        zip.file_names()
            .filter(|n| is_image_name(n))
            .find(|n| n.to_lowercase().contains("cover"))
            .map(str::to_owned)
    })
}

/// The cover's `href` in an EPUB package file.
fn cover_href(opf: &str) -> Option<String> {
    let items: Vec<&str> = tags(opf, "item").collect();
    let by_property = items.iter().find(|t| {
        attr(t, "properties").is_some_and(|p| p.split_whitespace().any(|w| w == "cover-image"))
    });
    let by_meta = || {
        let id = tags(opf, "meta")
            .find(|t| attr(t, "name").as_deref() == Some("cover"))
            .and_then(|t| attr(t, "content"))?;
        items
            .iter()
            .find(|t| attr(t, "id").as_deref() == Some(id.as_str()))
    };
    by_property.or_else(by_meta).and_then(|t| attr(t, "href"))
}

/// The insides of every `<name …>` tag in `xml`, prefixed or not. Enough XML
/// for two well-known files; a full parser would be a dependency for this.
fn tags<'x>(xml: &'x str, name: &'x str) -> impl Iterator<Item = &'x str> + 'x {
    xml.split('<').skip(1).filter_map(move |piece| {
        let tag = piece.split('>').next()?;
        let head = tag.split_whitespace().next()?;
        let local = head.rsplit(':').next()?;
        (local == name).then_some(tag)
    })
}

/// One attribute's value from the inside of a tag, with either quote.
fn attr(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + name.len()..].trim_start();
        if before.is_none_or(char::is_whitespace)
            && let Some(value) = after.strip_prefix('=')
        {
            let value = value.trim_start();
            let quote = value.chars().next()?;
            if quote == '"' || quote == '\'' {
                let inner = &value[1..];
                return inner.find(quote).map(|end| inner[..end].to_owned());
            }
        }
        rest = &rest[at + name.len()..];
    }
    None
}

/// How much of a song is read for its cover: its tag, where the cover is,
/// is at the start, and rarely more than this.
pub const SOUND_HEAD: u64 = 1024 * 1024;
/// The most of a song read when its tag says the cover runs on.
pub const MOST_TAG: u64 = 16 * 1024 * 1024;

/// How much of a song's start holds its whole tag, from its first bytes.
pub fn tag_len(head: &[u8]) -> u64 {
    id3_len(head).map_or(SOUND_HEAD, |n| n.clamp(SOUND_HEAD, MOST_TAG))
}

/// A song's cover from the tag at its start: an mp3's `ID3v2` `APIC` frame or
/// a FLAC's `PICTURE` block. Read here as well as by the phone, whose decoder
/// refuses some files whose tags are fine.
pub fn cover_in_tag(head: &[u8]) -> Option<Vec<u8>> {
    if head.starts_with(b"ID3") {
        id3_cover(head)
    } else if head.starts_with(b"fLaC") {
        flac_cover(head)
    } else {
        None
    }
}

fn be32(bytes: &[u8], at: usize) -> Option<usize> {
    let word: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    usize::try_from(u32::from_be_bytes(word)).ok()
}

fn id3_cover(head: &[u8]) -> Option<Vec<u8>> {
    let version = *head.get(3)?;
    let end = usize::try_from(id3_len(head)?).ok()?.min(head.len());
    let mut at = 10;
    // An extended header, when the flags say there is one, is skipped.
    if head.get(5)? & 0x40 != 0 {
        at += be32(head, 10)? + if version == 3 { 4 } else { 0 };
    }
    while at + 10 <= end {
        let id = head.get(at..at + 4)?;
        if id[0] == 0 {
            break; // padding
        }
        let raw = head.get(at + 4..at + 8)?;
        // Version 4 sizes are synchsafe, version 3 plain.
        let size = if version >= 4 {
            raw.iter()
                .fold(0usize, |n, b| (n << 7) | usize::from(b & 0x7f))
        } else {
            be32(head, at + 4)?
        };
        let body = head.get(at + 10..(at + 10).checked_add(size)?)?;
        if id == b"APIC" {
            return apic_picture(body);
        }
        at += 10 + size;
    }
    None
}

/// The picture inside an `APIC` frame: after its text encoding, its type as
/// text, a picture-kind byte and a description.
fn apic_picture(body: &[u8]) -> Option<Vec<u8>> {
    let encoding = *body.first()?;
    let mime_end = 1 + body.get(1..)?.iter().position(|&b| b == 0)?;
    let mut at = mime_end + 2; // the zero, then the picture kind
    // The description ends in one zero byte, or two in the UTF-16 encodings.
    if encoding == 1 || encoding == 2 {
        while body.get(at..at + 2)? != [0, 0] {
            at += 2;
        }
        at += 2;
    } else {
        at += body.get(at..)?.iter().position(|&b| b == 0)? + 1;
    }
    Some(body.get(at..)?.to_vec()).filter(|p| !p.is_empty())
}

fn flac_cover(head: &[u8]) -> Option<Vec<u8>> {
    let mut at = 4;
    loop {
        let header = *head.get(at)?;
        let len = be32(head, at)? & 0x00ff_ffff;
        let block = head.get(at + 4..at + 4 + len)?;
        if header & 0x7f == 6 {
            // kind, type text, description, four sizes, then the picture.
            let mime = be32(block, 4)?;
            let desc = be32(block, 8 + mime)?;
            let data_at = 8 + mime + 4 + desc + 16;
            let data = be32(block, data_at)?;
            return Some(block.get(data_at + 4..data_at + 4 + data)?.to_vec());
        }
        if header & 0x80 != 0 {
            return None; // the last block, and no picture
        }
        at += 4 + len;
    }
}

/// Whether bytes are an SVG drawing rather than any other XML or text.
pub fn is_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_lowercase();
    head.contains("<svg")
}

/// What a picture's bytes are, for the response's `Content-Type`.
pub fn content_type(bytes: &[u8]) -> &'static str {
    match bytes {
        [0xFF, 0xD8, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        _ if is_svg(bytes) => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
#[path = "peek_tests.rs"]
mod tests;
