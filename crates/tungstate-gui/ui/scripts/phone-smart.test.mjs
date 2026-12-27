// Smart search's status in Settings: one line, one bar, one button, for
// every state the engine can be in.
import { test } from "node:test";
import assert from "node:assert/strict";

const { smartLine } = await import("../src/phone/lib/smart.ts");

const MB = 1024 * 1024;
const base = { on: true, wifiOnly: true, paused: false, doing: "idle", kept: false, got: 12 * MB, need: 12 * MB, done: 0, total: 0, problem: null, bytes: 0 };
const state = (over) => ({ ...base, ...over });

test("reading says how far and offers pause, naming the screen-off run", () => {
  const open = smartLine(state({ doing: "reading", done: 1234, total: 5000 }));
  assert.equal(open.title, "Reading photos: 1,234 of 5,000");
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
  assert.equal(smartLine(state({ paused: true, done: 10, total: 40 })).title, "Paused at 10 of 40 photos");
  assert.deepEqual(smartLine(state({ done: 10, total: 40 })).actions, ["build"]);
  const all = smartLine(state({ done: 40, total: 40 }));
  assert.equal(all.title, "All 40 photos read");
  assert.deepEqual(all.actions, []);
  assert.equal(smartLine(state({})).title, "No photos to read yet");
});
