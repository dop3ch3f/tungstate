// Thumbnails kept in memory for lists that draw only what is on screen: one
// fetch per picture, the newest ask first, and asks nobody wants never sent.
// "Not now" is asked again; an ask that hangs gives its slot back.
import { test, mock } from "node:test";
import assert from "node:assert/strict";

const sent = [];
const held = [];
globalThis.navigator ??= { userAgent: "node" };
/** How many times each `later` address has been answered "not now". */
const busy = new Map();
globalThis.fetch = (url, { signal } = {}) =>
  new Promise((resolve, reject) => {
    sent.push(url);
    // Hangs until the window gives up on it, as a stuck decoder would.
    if (url.includes("stuck")) return signal?.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError")));
    const notNow = /later|making/.test(url) && (busy.get(url) ?? 0) < Number(url.slice(-1));
    if (notNow) busy.set(url, (busy.get(url) ?? 0) + 1);
    held.push(() =>
      resolve(notNow
        ? new Response(null, { status: url.includes("making") ? 202 : 503, headers: { "Retry-After": "0" } })
        : new Response(new Blob(["jpeg"]), { status: url.includes("none") ? 404 : 200 })));
  });
const { keptPicture, retryAfter, wantPicture } = await import("../src/engine/pictures.ts");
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

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

test("not now is asked again after the engine's wait, and the picture still arrives", async () => {
  sent.length = 0;
  const clip = wantPicture("thumb://x/later2");
  for (let i = 0; i < 3; i++) {
    await settle();
    await wait(300);
  }
  await settle();
  assert.match(await clip.done, /^blob:/);
  assert.equal(sent.filter((u) => u === "thumb://x/later2").length, 3, "two not-nows, then the picture");
});

test("a row scrolled away before the wait is over is not asked for again", async () => {
  sent.length = 0;
  const clip = wantPicture("thumb://x/later9");
  await settle();
  clip.drop();
  await wait(300);
  await settle();
  assert.equal(await clip.done, null);
  assert.deepEqual(sent, ["thumb://x/later9"]);
});

test("not now too many times running counts as no picture", async () => {
  sent.length = 0;
  const clip = wantPicture("thumb://x/later8");
  for (let i = 0; i < 6; i++) {
    await settle();
    await wait(300);
  }
  assert.equal(await clip.done, null);
  assert.equal(sent.length, 5);
});

test("an ask that hangs gives its slot back to the rows behind it", async () => {
  sent.length = 0;
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const stuck = Array.from({ length: 6 }, (_, i) => wantPicture(`thumb://x/stuck${i}`));
    wantPicture("thumb://x/behind");
    assert.ok(!sent.includes("thumb://x/behind"), "all six slots taken");
    mock.timers.tick(20_000);
    for (let i = 0; i < 5; i++) await Promise.resolve();
    assert.ok(sent.includes("thumb://x/behind"), "a slot came free");
    for (const s of stuck) s.drop();
    mock.timers.tick(10_000);
    for (let i = 0; i < 5; i++) await Promise.resolve();
    assert.equal(sent.filter((u) => u.includes("stuck")).length, 6, "dropped while waiting: not asked again");
  } finally {
    mock.timers.reset();
  }
  await settle();
});

test("the engine's Retry-After is read in seconds, within reason", () => {
  assert.equal(retryAfter("15"), 15_000);
  assert.equal(retryAfter("0"), 250);
  assert.equal(retryAfter("99999"), 600_000);
  assert.equal(retryAfter(null), 10_000);
  assert.equal(retryAfter("soon"), 10_000);
});

test("a picture still being made is waited for, however many asks that takes", async () => {
  sent.length = 0;
  // Seven "still making" answers: more than five misses would be allowed.
  const clip = wantPicture("thumb://x/making7");
  for (let i = 0; i < 9; i++) {
    await settle();
    await wait(300);
  }
  await settle();
  assert.match(await clip.done, /^blob:/);
  assert.equal(sent.length, 8);
});

// The browser mock has no CSP, so only the shipped policy can show this: with
// fetch refused, every ask fell back to a bare <img>, which shows nothing for
// "still making" and never asks again (alpha.20 on Android).
test("the app's policy lets the window fetch pictures and show what it kept", async () => {
  const { readFile } = await import("node:fs/promises");
  const conf = JSON.parse(await readFile(new URL("../../tauri.conf.json", import.meta.url), "utf8"));
  const rules = new Map(conf.app.security.csp.split(";").map((rule) => {
    const [name, ...sources] = rule.trim().split(/\s+/);
    return [name, sources];
  }));
  for (const host of ["thumb:", "http://thumb.localhost"]) assert.ok(rules.get("connect-src")?.includes(host), `connect-src lacks ${host}`);
  assert.ok(rules.get("img-src")?.includes("blob:"), "img-src lacks blob:");
});
