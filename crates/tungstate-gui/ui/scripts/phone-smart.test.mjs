// Smart search's status in Settings: one line, one bar, one button, for
// every state the engine can be in.
import { test } from "node:test";
import assert from "node:assert/strict";

const { downloadsLine, smartLine, snippetParts } = await import("../src/phone/lib/smart.ts");

const MB = 1024 * 1024;
const base = { on: true, wifiOnly: true, paused: false, doing: "idle", kept: false, got: 12 * MB, need: 12 * MB, done: 0, total: 0, problem: null, bytes: 0, looks: false, looksGot: 0, looksNeed: 148 * MB, fetchingLooks: false };
const state = (over) => ({ ...base, ...over });

test("reading says how far and offers pause, naming the screen-off run", () => {
  const open = smartLine(state({ doing: "reading", done: 1234, total: 5000 }));
  assert.equal(open.title, "Reading 1,234 of 5,000");
  assert.deepEqual(open.actions, ["keep", "pause"]);
  assert.ok(Math.abs(open.part - 0.2468) < 1e-9);
  assert.match(open.says, /while Tungstate is open/);
  const kept = smartLine(state({ doing: "reading", kept: true, done: 1, total: 2 }));
  assert.match(kept.says, /screen off/);
  assert.deepEqual(kept.actions, ["pause"]);
});

test("fetching shows the download as a share of the whole", () => {
  const line = smartLine(state({ doing: "fetching", got: 3 * MB, need: 12 * MB }));
  assert.equal(line.says, "3.0 MB of 12 MB");
  assert.equal(line.part, 0.25);
  assert.deepEqual(line.actions, ["pause"]);
});

test("the photo model's download is named and counted on its own", () => {
  const line = smartLine(state({ doing: "fetching", looks: true, fetchingLooks: true, looksGot: 37 * MB }));
  assert.equal(line.title, "Downloading the photo model");
  assert.equal(line.says, "37 MB of 148 MB");
  assert.equal(line.part, 0.25);
  assert.deepEqual(line.actions, ["pause"]);
});

test("the Wi-Fi line names each download it covers", () => {
  assert.equal(downloadsLine(state({})), "The text reader is a one-time 12 MB download");
  assert.equal(downloadsLine(state({ looks: true })), "The text reader (12 MB) and photo model (148 MB) each download once");
});

test("a problem is said as it is and can be tried again", () => {
  const line = smartLine(state({ problem: "Waiting for Wi-Fi to download the text reader", got: 0 }));
  assert.equal(line.title, "Waiting for Wi-Fi to download the text reader");
  assert.deepEqual(line.actions, ["retry"]);
});

test("an unfinished download asks to be finished before anything is read", () => {
  assert.equal(smartLine(state({ got: 0, total: 40 })).title, "The text reader isn't downloaded yet");
  assert.equal(smartLine(state({ got: 6 * MB, total: 40 })).part, 0.5);
});

test("idle states: paused, part read, all read, nothing to read", () => {
  assert.equal(smartLine(state({ paused: true, done: 10, total: 40 })).title, "Paused at 10 of 40");
  assert.equal(smartLine(state({ done: 10, total: 40 })).title, "10 of 40 read");
  assert.deepEqual(smartLine(state({ done: 10, total: 40 })).actions, ["build"]);
  const all = smartLine(state({ done: 40, total: 40 }));
  assert.equal(all.title, "All 40 photos and documents read");
  assert.deepEqual(all.actions, []);
  assert.equal(smartLine(state({})).title, "Nothing to read yet");
});

test("a snippet splits into matched words and the rest, on one line", () => {
  assert.deepEqual(snippetParts("Storage\n61 GB \u0002free\u0003 of 128 GB"), [
    { text: "…61 GB ", hit: false },
    { text: "free", hit: true },
    { text: " of 128 GB", hit: false },
  ]);
  assert.deepEqual(snippetParts("\u0002Gate\u0003 \u0002closes\u0003"), [
    { text: "Gate", hit: true },
    { text: " ", hit: false },
    { text: "closes", hit: true },
  ]);
});

test("a snippet keeps only a couple of words before its first match", () => {
  const parts = snippetParts("…2025 Total income Allowances \u0002Rent\u0003 relief claimed");
  assert.deepEqual(parts[0], { text: "…income Allowances ", hit: false });
  assert.deepEqual(parts[1], { text: "Rent", hit: true });
});

test("a snippet's text is only ever text, markup and stray marks included", () => {
  const parts = snippetParts("<b>x</b> \u0003odd\u0002");
  assert.deepEqual(parts, [{ text: "<b>x</b> ", hit: false }, { text: "odd", hit: false }]);
  assert.deepEqual(snippetParts(""), []);
});
