//! A JPEG as a list of segments, so metadata can be swapped without touching
//! the compressed picture.

/// One marker segment before the picture data: `FF <marker> <len> <body>`.
pub(crate) struct Segment<'a> {
    pub marker: u8,
    pub body: &'a [u8],
}

pub(crate) const APP1: u8 = 0xE1;
const SOS: u8 = 0xDA;
pub(crate) const EXIF_HEAD: &[u8] = b"Exif\0\0";
const XMP_HEADS: [&[u8]; 2] = [
    b"http://ns.adobe.com/xap/1.0/\0",
    b"http://ns.adobe.com/xmp/extension/\0",
];

impl Segment<'_> {
    pub fn is_exif(&self) -> bool {
        self.marker == APP1 && self.body.starts_with(EXIF_HEAD)
    }

    pub fn is_xmp(&self) -> bool {
        self.marker == APP1 && XMP_HEADS.iter().any(|h| self.body.starts_with(h))
    }
}

/// The segments up to the picture data, and everything from the start of the
/// picture data to the end of the file, untouched. That tail includes
/// anything after the image, such as the video of a motion photo.
pub(crate) fn split(bytes: &[u8]) -> Option<(Vec<Segment<'_>>, &[u8])> {
    let mut at = 2;
    if bytes.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut segments = Vec::new();
    loop {
        // Any number of 0xFF fill bytes may come before a marker.
        while bytes.get(at) == Some(&0xFF) && bytes.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        if bytes.get(at) != Some(&0xFF) {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        if marker == SOS {
            return Some((segments, &bytes[at..]));
        }
        let len = usize::from(u16::from_be_bytes([
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]));
        let body = bytes.get(at + 4..at + 2 + len)?;
        segments.push(Segment { marker, body });
        at += 2 + len;
    }
}

/// Puts a JPEG back together from its parts.
pub(crate) fn join(segments: &[Segment<'_>], tail: &[u8]) -> Vec<u8> {
    let size = 2 + segments.iter().map(|s| 4 + s.body.len()).sum::<usize>() + tail.len();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&[0xFF, 0xD8]);
    for s in segments {
        // `split` read every length from two bytes, and new bodies are capped
        // by `MOST_SEGMENT`, so this cannot truncate.
        let len = u16::try_from(s.body.len() + 2).unwrap_or(u16::MAX);
        out.extend_from_slice(&[0xFF, s.marker]);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(s.body);
    }
    out.extend_from_slice(tail);
    out
}

/// The most a segment body can hold: its length field counts itself.
pub(crate) const MOST_SEGMENT: usize = 65533;
