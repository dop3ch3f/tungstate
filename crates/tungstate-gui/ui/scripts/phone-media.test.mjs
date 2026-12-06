// What a file is, in Info's words, and which rows ask for a preview.
import { test } from "node:test";
import assert from "node:assert/strict";

const { clock, codecName, mediaRows } = await import("../src/phone/lib/media.ts");
const { badgeOf, hasPicture, typeOf } = await import("../src/phone/lib/look.ts");
const file = (name) => ({ name, is_dir: false, path: `/storage/emulated/0/${name}` });

test("a phone video's details read as a person would say them", () => {
  const rows = mediaRows({ mime: "video/mp4", width: 3840, height: 2160, rotation: 90, durationMs: 83_000, frameRate: 59.94, videoCodec: "video/hevc", audioCodec: "audio/mp4a-latm", sampleRate: 48000, channels: 2, bitrate: 48_200_000 });
  assert.deepEqual(rows, [
    ["Format", "video/mp4"],
    ["Length", "1:23"],
    ["Picture", "2160 × 3840"],
    ["Frame rate", "59.94 fps"],
    ["Video", "HEVC (H.265)"],
    ["Sound", "AAC, 48.0 kHz, stereo"],
    ["Bitrate", "48 Mbit/s"],
  ]);
  assert.deepEqual(mediaRows({}), [], "nothing said, nothing shown");
});

test("unknown codecs keep their own name, and long videos show hours", () => {
  assert.equal(codecName("video/x-vnd.on2.vp9"), "VP9");
  assert.equal(codecName("video/x-unknown-thing"), "UNKNOWN-THING");
  assert.equal(clock(3_723_000), "1:02:03");
});

test("each file says what it is, with its ending", () => {
  assert.equal(typeOf(file("clip.MP4")), "MP4 video");
  assert.equal(typeOf(file("DSC_1.nef")), "NEF RAW photo");
  assert.equal(typeOf(file("book.epub")), "EPUB book");
  assert.equal(typeOf(file("backup.zip")), "ZIP archive");
  assert.equal(typeOf(file("thing.xyz")), "XYZ file");
  assert.equal(typeOf(file("README")), "File");
  assert.equal(badgeOf(file("disk.image.iso")), "ISO");
  assert.equal(badgeOf(file("model.blend1")), "BLEN");
});

test("documents, RAW, text and connection videos now ask for previews; archives do not", () => {
  for (const name of ["a.pdf", "b.NEF", "c.md", "d.epub", "e.pptx", "f.svg", "g.mkv", "h.flac"]) assert.ok(hasPicture(file(name)), name);
  assert.ok(hasPicture({ name: "clip.mp4", is_dir: false, path: "Area51:clips/clip.mp4" }));
  assert.ok(!hasPicture(file("backup.zip")));
  assert.ok(!hasPicture({ name: "a.pdf", is_dir: true, path: "/x/a.pdf" }));
});
