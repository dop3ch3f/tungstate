//! The words in documents, read straight from the file: PDFs, Office files
//! (`.docx`, `.xlsx`, `.pptx`) and their `.odt` cousins, e-books and plain
//! text.
//!
//! No model is needed, so documents are read before anything is downloaded.
//! Old binary Office files (`.doc`, `.xls`, `.ppt`) and RTF are not read: they
//! are rare on phones and each would need a parser of its own.

use std::borrow::Cow;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::Path;

use quick_xml::events::Event;

use crate::Missed;

/// Documents bigger than this are skipped: a PDF is read whole into memory.
const LARGEST: u64 = 64 * 1024 * 1024;

/// Text kept from one document, about 25 pages. Enough for receipts,
/// tickets, letters and the first chapters of a book; more would let a phone
/// full of e-books grow the index by hundreds of megabytes.
pub const MOST_TEXT: usize = 64 * 1024;

/// The most read out of one part of an Office file. A zip can unpack to far
/// more than its own size; this stops a crafted one from filling memory.
const MOST_PART: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pdf,
    /// `.docx`, `.xlsx`, `.pptx`: text sits only inside `<t>` elements.
    Office(Office),
    /// `.odt` and the like, and e-books: every bit of text counts.
    Marked(Marked),
    Plain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Office {
    Word,
    Sheet,
    Slides,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marked {
    OpenDocument,
    Book,
}

fn kind(name: &str) -> Option<Kind> {
    let (_, ending) = name.rsplit_once('.')?;
    Some(match ending.to_ascii_lowercase().as_str() {
        "pdf" => Kind::Pdf,
        "docx" => Kind::Office(Office::Word),
        "xlsx" => Kind::Office(Office::Sheet),
        "pptx" => Kind::Office(Office::Slides),
        "odt" | "ods" | "odp" => Kind::Marked(Marked::OpenDocument),
        "epub" => Kind::Marked(Marked::Book),
        "txt" | "md" | "csv" => Kind::Plain,
        _ => return None,
    })
}

/// Whether [`read`] knows how to read a file with this name.
#[must_use]
pub fn readable(name: &str) -> bool {
    kind(name).is_some()
}

/// The words in the document at `path`, `size` bytes long, cut to
/// [`MOST_TEXT`]. A scanned PDF with no text in it gives an empty string.
///
/// # Errors
/// [`Missed::Later`] when the file can't be opened now (gone, or this app
/// may not read it yet); [`Missed::ForGood`] when it is too big, damaged,
/// locked with a password or not a kind this reads.
pub fn read(path: &Path, size: u64) -> Result<String, Missed> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let Some(kind) = kind(name) else {
        return Err(Missed::ForGood("not a kind of document this reads".into()));
    };
    if size > LARGEST {
        return Err(Missed::ForGood("too big to read".into()));
    }
    let mut text = match kind {
        Kind::Pdf => pdf(&std::fs::read(path).map_err(|e| opening(&e))?)?,
        Kind::Office(office) => zipped(path, |part| office.holds(part), true)?,
        Kind::Marked(marked) => zipped(path, |part| marked.holds(part), false)?,
        Kind::Plain => {
            let mut bytes = Vec::new();
            File::open(path)
                .map_err(|e| opening(&e))?
                .take(MOST_TEXT as u64)
                .read_to_end(&mut bytes)
                .map_err(|e| opening(&e))?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
    };
    clip(&mut text);
    Ok(text)
}

/// Gone, or not allowed yet (all-files access not granted): worth another
/// try. Anything else on open is treated the same: the disk said no, not
/// the document.
fn opening(error: &std::io::Error) -> Missed {
    Missed::Later(match error.kind() {
        ErrorKind::NotFound => "gone".into(),
        ErrorKind::PermissionDenied => "not allowed to read it yet".into(),
        _ => error.to_string(),
    })
}

fn clip(text: &mut String) {
    if text.len() > MOST_TEXT {
        text.truncate(text.floor_char_boundary(MOST_TEXT));
    }
}

/// A PDF's text, page by page, stopping once there is enough.
fn pdf(bytes: &[u8]) -> Result<String, Missed> {
    use pdf_extract::{Document, PlainTextOutput, output_doc_page};

    // pdf-extract unwraps freely inside; on a damaged file a panic there
    // means "can't read this one", not "stop the app". Nothing it touches
    // outlives the call, so nothing is left half-changed.
    std::panic::catch_unwind(|| {
        let mut doc = Document::load_mem(bytes)
            .map_err(|e| Missed::ForGood(format!("not a PDF this can open: {e}")))?;
        // Many PDFs (bank statements, tickets) are "encrypted" with an empty
        // password just to stop editing; those open. A real password does not.
        if doc.is_encrypted() && doc.decrypt("").is_err() {
            return Err(Missed::ForGood("locked with a password".into()));
        }
        let mut text = String::new();
        for page in doc.get_pages().into_keys() {
            let before = text.len();
            if let Err(e) = output_doc_page(&doc, &mut PlainTextOutput::new(&mut text), page) {
                // One bad page keeps the pages before it.
                tracing::debug!(page, error = %e, "a PDF page could not be read");
                text.truncate(before);
                break;
            }
            text.push('\n');
            if text.len() >= MOST_TEXT {
                break;
            }
        }
        Ok(text)
    })
    .unwrap_or_else(|_| Err(Missed::ForGood("the PDF is damaged".into())))
}

impl Office {
    fn holds(self, part: &str) -> bool {
        match self {
            Self::Word => part == "word/document.xml",
            Self::Sheet => part == "xl/sharedStrings.xml",
            // slide1.xml, slide2.xml…; not their `_rels` beside them.
            Self::Slides => part
                .strip_prefix("ppt/slides/slide")
                .and_then(|rest| rest.strip_suffix(".xml"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        }
    }
}

impl Marked {
    fn holds(self, part: &str) -> bool {
        match self {
            Self::OpenDocument => part == "content.xml",
            Self::Book => Path::new(part).extension().is_some_and(|ending| {
                ["xhtml", "html", "htm"]
                    .iter()
                    .any(|page| ending.eq_ignore_ascii_case(page))
            }),
        }
    }
}

/// The text of the parts of a zipped document that `wanted` picks, in order.
/// `only_t`: take text only from `<t>` elements, as Office keeps it there and
/// puts field codes and numbers elsewhere.
fn zipped(path: &Path, wanted: impl Fn(&str) -> bool, only_t: bool) -> Result<String, Missed> {
    let file = File::open(path).map_err(|e| opening(&e))?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| Missed::ForGood(format!("not a document this can open: {e}")))?;
    let mut parts: Vec<String> = archive
        .file_names()
        .filter(|name| wanted(name))
        .map(String::from)
        .collect();
    // Shorter first, so slide2.xml comes before slide10.xml.
    parts.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    let mut text = String::new();
    for name in parts {
        let part = archive
            .by_name(&name)
            .map_err(|e| Missed::ForGood(format!("a damaged document: {e}")))?;
        xml_text(BufReader::new(part.take(MOST_PART)), only_t, &mut text)
            .map_err(|e| Missed::ForGood(format!("a damaged document: {e}")))?;
        if text.len() >= MOST_TEXT {
            break;
        }
    }
    Ok(text)
}

/// Appends the words in one XML part to `text`, a line per paragraph.
fn xml_text(source: impl BufRead, only_t: bool, text: &mut String) -> quick_xml::Result<()> {
    let mut reader = quick_xml::Reader::from_reader(source);
    let mut buf = Vec::new();
    // How deep inside `<t>`, and inside `<script>` or `<style>`, whose
    // contents are not words anyone reads.
    let mut in_t = 0usize;
    let mut hidden = 0usize;
    loop {
        let taking = (!only_t || in_t > 0) && hidden == 0;
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => match e.local_name().as_ref() {
                "t" => in_t += 1,
                "script" | "style" => hidden += 1,
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                "t" => in_t = in_t.saturating_sub(1),
                "script" | "style" => hidden = hidden.saturating_sub(1),
                name if ends_a_line(name) => text.push('\n'),
                _ => {}
            },
            // Office marks a tab or a line break, and OpenDocument a run of
            // spaces, with an empty element rather than the character.
            Event::Empty(e) => match e.local_name().as_ref() {
                "tab" | "s" => text.push(' '),
                "br" | "cr" => text.push('\n'),
                _ => {}
            },
            Event::Text(t) if taking => text.push_str(&t.xml10_content()),
            Event::CData(t) if taking => text.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if taking => {
                // XML's five and numbered ones. An e-book's `&nbsp;` and the
                // like become a space: its letters are UTF-8, not entities.
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => Cow::Owned(c.to_string()),
                    _ => Cow::Borrowed(
                        quick_xml::escape::resolve_predefined_entity(&r).unwrap_or(" "),
                    ),
                };
                text.push_str(&resolved);
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
        buf.clear();
        if text.len() >= MOST_TEXT {
            return Ok(());
        }
    }
}

/// Elements that end a paragraph, a cell or a line, in Office files, their
/// `.odt` cousins and HTML: their text should not run into the next.
fn ends_a_line(local_name: &str) -> bool {
    matches!(
        local_name,
        "p" | "h"
            | "si"
            | "tr"
            | "li"
            | "div"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "title"
            | "table-row"
    )
}
