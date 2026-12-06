// Thumbnails kept in memory for lists that draw only what is on screen: one
// fetch per picture, the newest ask first, and asks nobody wants never sent.
import { test } from "node:test";
import assert from "node:assert/strict";

const sent = [];
const held = [];
globalThis.navigator ??= { userAgent: "node" };
globalThis.fetch = (url) =>
  new Promise((resolve) => {
    sent.push(url);
    held.push(() => resolve(new Response(new Blob(["jpeg"]), { status: url.includes("none") ? 404 : 200 })));
  });
const { keptPicture, wantPicture } = await import("../src/engine/pictures.ts");
const settle = async () => {
  while (held.length) held.shift()();
  await new Promise((r) => setTimeout(r, 0));
};

test("a picture is fetched once however many rows ask, then kept", async () => {
  const a = wantPicture("thumb://x/a");
  const b = wantPicture("thumb://x/a");
  await settle();
  const [got, again] = await Promise.all([a.done, b.done]);
  assert.equal(got, again);
  assert.match(got, /^blob:/);
  assert.equal(sent.filter((u) => u === "thumb://x/a").length, 1);
  assert.equal(keptPicture("thumb://x/a"), got);
});

test("the newest ask goes first, and one dropped before its turn is never sent", async () => {
  sent.length = 0;
  // Six run at once; the rest wait.
  const first = Array.from({ length: 6 }, (_, i) => wantPicture(`thumb://x/busy${i}`));
  const flungPast = wantPicture("thumb://x/flung");
  const landedOn = wantPicture("thumb://x/landed");
  flungPast.drop();
  await settle();
  await settle();
  assert.ok(sent.includes("thumb://x/landed"));
  assert.ok(!sent.includes("thumb://x/flung"));
  assert.equal(sent.indexOf("thumb://x/landed"), 6);
  await Promise.all(first.map((f) => f.done));
});

test("no picture is not asked for again straight away, however often its row comes back", async () => {
  sent.length = 0;
  const none = wantPicture("thumb://x/none");
  await settle();
  assert.equal(await none.done, null);
  assert.equal(keptPicture("thumb://x/none"), undefined);
  for (let i = 0; i < 20; i++) assert.equal(await wantPicture("thumb://x/none").done, null);
  await settle();
  assert.deepEqual(sent, ["thumb://x/none"], "asked once");
});
