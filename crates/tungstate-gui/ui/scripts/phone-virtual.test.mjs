// Drawing only the rows on screen, and remembering a view chosen before.
import { test } from "node:test";
import assert from "node:assert/strict";
import { keptSpan, rowsInView } from "../src/phone/lib/virtual.ts";

test("only the rows on screen, and a few either side, are drawn", () => {
  assert.deepEqual(rowsInView(0, 800, 88, 5000, 6), [0, 16]);
  assert.deepEqual(rowsInView(88 * 1000, 800, 88, 5000, 6), [994, 1016]);
  assert.deepEqual(rowsInView(88 * 4999, 800, 88, 5000, 6), [4993, 5000]);
  assert.deepEqual(rowsInView(0, 800, 88, 0), [0, 0]);
});

test("by default a whole screenful is kept drawn either side, so a flick lands on rows", () => {
  // 800 px of 88 px rows is 10 rows: ten more above and below.
  assert.deepEqual(rowsInView(88 * 1000, 800, 88, 5000), [990, 1020]);
  // Tall rows on a short screen still keep the minimum.
  assert.deepEqual(rowsInView(400 * 100, 400, 400, 5000), [94, 107]);
});

test("a scroll that wobbles a pixel either way keeps the same rows drawn", () => {
  // 88 px rows on an 800 px screen, scrolled to row 1000 and settling.
  const at = keptSpan(undefined, 88 * 1000, 800, 88, 5000);
  for (const wobble of [1, -1, 2, -2, 40, -40]) {
    assert.equal(keptSpan(at, 88 * 1000 + wobble, 800, 88, 5000), at, `moved ${wobble}px`);
  }
});

test("rows are drawn afresh, a screenful at a time, once the screen nears the edge", () => {
  const at = keptSpan(undefined, 88 * 1000, 800, 88, 5000);
  const later = keptSpan(at, 88 * 1012, 800, 88, 5000);
  assert.notEqual(later, at);
  assert.deepEqual(later, rowsInView(88 * 1012, 800, 88, 5000));
  // A list that got shorter never keeps rows past its end.
  assert.deepEqual(keptSpan([990, 1020], 0, 800, 88, 10), rowsInView(0, 800, 88, 10));
});

import { storedView } from "../src/phone/lib/views.ts";

test("a view chosen in the two-view build is kept, and new installs show previews", () => {
  assert.equal(storedView("grid"), "tiles");
  assert.equal(storedView("list"), "list");
  assert.equal(storedView(null), "detailed");
  assert.equal(storedView("nonsense"), "detailed");
});
