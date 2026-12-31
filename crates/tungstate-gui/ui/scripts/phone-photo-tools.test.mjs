// Which photo tools are offered, and what a run says when it asks and ends.
import { test } from "node:test";
import assert from "node:assert/strict";
import { actionLine, askLines, doneLines, toolsFor } from "../src/phone/lib/photoTools.ts";

const file = (path) => ({ path, name: path.split("/").pop(), is_dir: false, size: 1, modified: null });
const kinds = (list) => toolsFor(list).map((t) => t.kind);

test("only photos on this phone get the tools, and each tool only where it can work", () => {
  assert.deepEqual(kinds([file("/sdcard/DCIM/Camera/a.jpg")]), ["shrink", "resize", "location"]);
  assert.deepEqual(kinds([file("/sdcard/DCIM/Camera/a.HEIC")]), ["shrink", "resize", "jpeg"]);
  assert.deepEqual(kinds([file("/sdcard/a.jpg"), file("/sdcard/b.png")]), ["shrink", "resize", "jpeg", "location"]);
  assert.deepEqual(kinds([file("/sdcard/a.jpg"), file("/sdcard/notes.pdf")]), [], "one non-photo hides them");
  assert.deepEqual(kinds([file("Area51:Photos/a.jpg")]), [], "a connection's photos stay where they are");
  assert.deepEqual(kinds([{ ...file("/sdcard/DCIM"), is_dir: true }]), []);
});

test("the start button says what will happen to how many", () => {
  assert.equal(actionLine("shrink", 1), "Shrink 1 photo");
  assert.equal(actionLine("location", 12), "Remove location from 12 photos");
});

test("the question names both sizes, or what location is left where", () => {
  const ask = { original: "IMG_1.jpg", made: "IMG_1 (smaller).jpg", before: 5_300_000, after: 2_100_000, left: 3 };
  assert.match(askLines("shrink", ask).says, /^IMG_1\.jpg is 5\.\d MB\. The smaller copy is 2\.\d MB\.$/);
  assert.equal(askLines("location", ask).says, "The copy without location is ready. The original still has it.");
});

test("the end says what was made, what was replaced and why the rest were left", () => {
  const ran = { made: 3, saved: 9_000_000, skipped: { "already-small": 1 }, failed: 0, problem: null, toReplace: 3, stopped: false, first: null };
  assert.deepEqual(doneLines("shrink", ran, 3), {
    title: "Shrank 3 photos",
    lines: ["Saved 8.6 MB.", "The originals were replaced.", "1 photo was already small."],
  });
  assert.deepEqual(doneLines("shrink", ran, 1).lines[1], "1 original replaced. The others are kept next to their new files.");
  assert.deepEqual(doneLines("shrink", ran, 2).lines[1], "2 originals replaced. The other is kept next to its new file.");
  const none = { ...ran, made: 0, saved: 0, skipped: { "no-location": 2 }, toReplace: 0 };
  assert.deepEqual(doneLines("location", none, 0), { title: "No location to remove", lines: ["2 photos had no location."] });
});
