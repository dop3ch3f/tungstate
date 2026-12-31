//! A photo's EXIF block: read from the original, written again without what
//! no longer holds (or what the person asked to leave out).

use std::io::Cursor;

use exif::experimental::Writer;
use exif::{Context, Field, In, Tag, Value};

use crate::jpeg::{EXIF_HEAD, MOST_SEGMENT};

pub(crate) struct Meta {
    fields: Vec<Field>,
    little_endian: bool,
}

/// What changed about the picture since its EXIF was written.
#[derive(Clone, Copy)]
pub(crate) struct Changes {
    pub drop_location: bool,
    /// The pixels were made again, turned upright, at this width and height.
    pub remade: Option<(u32, u32)>,
}

impl Meta {
    /// From the body of a JPEG's Exif APP1 segment.
    pub fn from_segment(body: &[u8]) -> Option<Self> {
        let tiff = body.strip_prefix(EXIF_HEAD)?.to_vec();
        exif::Reader::new()
            .read_raw(tiff)
            .ok()
            .as_ref()
            .map(Self::from)
    }

    /// From any file kamadak-exif can look inside: JPEG, HEIF, PNG, WebP.
    pub fn from_file(bytes: &[u8]) -> Option<Self> {
        exif::Reader::new()
            .read_from_container(&mut Cursor::new(bytes))
            .ok()
            .as_ref()
            .map(Self::from)
    }

    fn from(read: &exif::Exif) -> Self {
        Self {
            little_endian: read.little_endian(),
            fields: read.fields().cloned().collect(),
        }
    }

    pub fn has_location(&self) -> bool {
        self.fields.iter().any(|f| f.tag.context() == Context::Gps)
    }

    /// The body of a new Exif APP1 segment, or `None` when nothing worth
    /// keeping fits in one.
    pub fn segment(&self, changes: Changes) -> Option<Vec<u8>> {
        let mut kept: Vec<Field> = self
            .fields
            .iter()
            .filter(|f| keep(f, changes))
            .cloned()
            .collect();
        if let Some((width, height)) = changes.remade {
            set(&mut kept, Tag::Orientation, Value::Short(vec![1]));
            set(&mut kept, Tag::PixelXDimension, Value::Long(vec![width]));
            set(&mut kept, Tag::PixelYDimension, Value::Long(vec![height]));
        }
        // Some phones write long private blobs; past the segment limit, give
        // those up before giving up the dates and camera.
        self.write(&kept).or_else(|| {
            kept.retain(
                |f| !matches!(&f.value, Value::Undefined(b, _) | Value::Byte(b) if b.len() > 256),
            );
            self.write(&kept)
        })
    }

    fn write(&self, fields: &[Field]) -> Option<Vec<u8>> {
        let mut writer = Writer::new();
        for f in fields {
            writer.push_field(f);
        }
        // The writer seeks back to fill in offsets, so it needs its own buffer
        // starting at zero.
        let mut tiff = Cursor::new(Vec::new());
        writer.write(&mut tiff, self.little_endian).ok()?;
        let mut body = EXIF_HEAD.to_vec();
        body.extend_from_slice(tiff.get_ref());
        (body.len() <= MOST_SEGMENT).then_some(body)
    }
}

fn keep(f: &Field, changes: Changes) -> bool {
    // The old thumbnail (IFD1) would show the old picture, and a maker note
    // holds offsets into the old block that break once it's rewritten.
    if f.ifd_num != In::PRIMARY || f.tag == Tag::MakerNote || matches!(f.value, Value::Unknown(..))
    {
        return false;
    }
    if changes.drop_location && f.tag.context() == Context::Gps {
        return false;
    }
    // Sizes of the old pixels; `segment` writes the new ones.
    !(changes.remade.is_some() && matches!(f.tag, Tag::ImageWidth | Tag::ImageLength))
}

fn set(fields: &mut Vec<Field>, tag: Tag, value: Value) {
    fields.retain(|f| f.tag != tag);
    fields.push(Field {
        tag,
        ifd_num: In::PRIMARY,
        value,
    });
}
