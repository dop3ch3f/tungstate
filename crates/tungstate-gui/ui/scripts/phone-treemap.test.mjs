// The storage map's layout: every block in proportion, nothing overlapping,
// the whole map covered, and blocks kept near square.
import { test } from "node:test";
import assert from "node:assert/strict";

const { squarify } = await import("../src/phone/lib/treemap.ts");
const area = (b) => b.w * b.h;
const near = (a, b) => Math.abs(a - b) < 1e-6;

test("each block's area is in proportion to its weight, and they cover the map", () => {
  const weights = [60, 30, 20, 10, 5, 3, 1];
  const box = { x: 0, y: 0, w: 350, h: 500 };
  const boxes = squarify(weights, box);
  const total = weights.reduce((a, b) => a + b, 0);
  boxes.forEach((b, i) => assert.ok(near(area(b), (weights[i] / total) * 350 * 500), `block ${i}`));
  assert.ok(near(boxes.reduce((a, b) => a + area(b), 0), 350 * 500));
  for (const b of boxes) assert.ok(b.x >= -1e-6 && b.y >= -1e-6 && b.x + b.w <= 350 + 1e-6 && b.y + b.h <= 500 + 1e-6);
});

test("no two blocks overlap", () => {
  const boxes = squarify([9, 8, 7, 6, 5, 4, 3, 2, 1, 1, 1], { x: 10, y: 20, w: 300, h: 420 });
  for (let i = 0; i < boxes.length; i++)
    for (let j = i + 1; j < boxes.length; j++) {
      const a = boxes[i], b = boxes[j];
      const w = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
      const h = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
      assert.ok(w <= 1e-6 || h <= 1e-6, `${i} and ${j} overlap`);
    }
});

test("equal weights come out close to square", () => {
  const boxes = squarify([1, 1, 1, 1], { x: 0, y: 0, w: 200, h: 200 });
  for (const b of boxes) assert.ok(near(b.w, 100) && near(b.h, 100));
});

test("nothing to show, or zero weights, give empty blocks", () => {
  assert.deepEqual(squarify([], { x: 0, y: 0, w: 10, h: 10 }), []);
  const boxes = squarify([0, 5, 0], { x: 0, y: 0, w: 10, h: 10 });
  assert.equal(area(boxes[0]), 0);
  assert.ok(near(area(boxes[1]), 100));
  assert.equal(area(boxes[2]), 0);
});
