// What each file's line says under a phone Copy or Move, and how its mark and
// bar are chosen. Pure, so these run without a screen.
import { test } from "node:test";
import assert from "node:assert/strict";

const { isMoving, markOf, percentOf, rowWord } = await import("../src/phone/lib/progress.ts");
const row = (state, extra = {}) => ({ path: "a.jpg", size: 200, state, done: 0, checked: 0, ...extra });

test("each engine state reads as a plain word, and a Move says moved", () => {
  assert.equal(rowWord(row("waiting"), "copy"), "Waiting");
  assert.equal(rowWord(row("live"), "copy"), "Sending");
  assert.equal(rowWord(row("checking"), "copy"), "Checking it arrived");
  assert.equal(rowWord(row("transferred"), "copy"), "Copied and checked");
  assert.equal(rowWord(row("transferred"), "move"), "Moved and checked");
  assert.equal(rowWord(row("already-present"), "copy"), "Already there");
  assert.equal(rowWord(row("failed"), "copy"), "Failed");
});

test("a state the engine adds later still gets a known mark", () => {
  assert.equal(markOf("something-new"), "same");
  assert.equal(markOf("failed"), "failed");
  assert.equal(markOf("transferred"), "done");
});

test("only a file on its way gets a bar", () => {
  assert.equal(isMoving("live"), true);
  assert.equal(isMoving("checking"), true);
  assert.equal(isMoving("waiting"), false);
  assert.equal(isMoving("transferred"), false);
});

test("sending counts bytes sent, checking counts bytes read back", () => {
  assert.equal(percentOf(row("live", { done: 50 })), 25);
  assert.equal(percentOf(row("checking", { done: 200, checked: 150 })), 75);
  assert.equal(percentOf(row("live", { done: 500 })), 100, "never past the end");
  assert.equal(percentOf(row("live", { size: 0 })), 0, "an empty file is not a division by nothing");
});

// The Moving screen's "now" card and its list, which never scrolls by itself.
const { NAME_STAYS_MS, nextShown, onScreen, scrollToShow } = await import("../src/phone/lib/progress.ts");
const files = (...states) => states.map((state, i) => ({ path: `${i}.jpg`, size: 10, state, done: 0 }));

test("the card takes the first file on its way", () => {
  assert.equal(nextShown(null, files("waiting"), 0), null);
  assert.deepEqual(nextShown(null, files("transferred", "live", "live"), 5), { at: 1, since: 5 });
});

test("the card keeps a file until it is done, however long that takes", () => {
  const was = { at: 0, since: 0 };
  assert.equal(nextShown(was, files("live", "live"), 60_000), was);
  assert.equal(nextShown(was, files("checking", "live"), 60_000), was);
});

test("quick files are passed over, not flashed", () => {
  const was = { at: 0, since: 1000 };
  assert.equal(nextShown(was, files("transferred", "live"), 1000 + NAME_STAYS_MS - 1), was);
  assert.deepEqual(nextShown(was, files("transferred", "transferred", "live"), 1000 + NAME_STAYS_MS), { at: 2, since: 1000 + NAME_STAYS_MS });
});

test("between files the last one stays, and a new transfer starts afresh", () => {
  const was = { at: 0, since: 0 };
  assert.equal(nextShown(was, files("transferred", "waiting"), 9000), was);
  assert.equal(nextShown({ at: 7, since: 0 }, files("waiting"), 9000), null);
});

test("showing the current file puts it on the second line", () => {
  assert.equal(onScreen(3, 0, 240, 60), true);
  assert.equal(onScreen(4, 0, 240, 60), false);
  assert.equal(onScreen(0, 30, 240, 60), false);
  assert.equal(scrollToShow(0, 60), 0);
  assert.equal(onScreen(500, scrollToShow(500, 60), 240, 60), true);
});
