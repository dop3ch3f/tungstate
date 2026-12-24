// The free day and the purchase: what the sheet says, and that a tool refused
// as locked goes ahead once it can, or is dropped without a failure.
import { engine } from "./fake-engine.mjs";
import { test } from "node:test";
import assert from "node:assert/strict";

const kept = new Map();
globalThis.localStorage ??= { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, String(v)), removeItem: (k) => kept.delete(k) };
globalThis.location ??= { search: "?android" };

const { endsLine, isLocked, leftLine, mayRun, standingLine, storeError } = await import("../src/phone/lib/unlock.ts");
const { useUnlock } = await import("../src/phone/state/useUnlock.ts");
const { useClipboard } = await import("../src/phone/state/useClipboard.ts");
const { useFreeUp } = await import("../src/phone/state/useFreeUp.ts");

const HOUR = 3_600_000;
const base = { price: "$19.99", sold: true, cancelled: false, trialMs: 24 * HOUR };
const LOCKED = "locked: start the free day or buy tungstate to use this";

/** An engine with a lock on it; `store` may be changed by the test. */
function shop(standing, extra = {}) {
  const s = { standing, runs: 0, ...extra };
  engine.answer = async (cmd) => {
    if (cmd === "unlock_status") return { ...base, ...s.standing };
    if (cmd === "start_trial") return (s.standing = { state: "trial", endsMs: Date.now() + 24 * HOUR }), { ...base, ...s.standing };
    if (cmd === "buy_tungstate" || cmd === "restore_purchases") {
      if (s.fails) throw s.fails;
      if (s.sells) s.standing = { state: "owned" };
      return { ...base, ...s.standing, cancelled: !!s.closes };
    }
    if (cmd === "start_transfer" || cmd === "free_up_start") {
      if (s.standing.state === "fresh" || s.standing.state === "over") throw LOCKED;
      s.runs++;
      return { started: true, waiting: 0, job: 9 };
    }
  };
  return s;
}
const u = useUnlock();
/** Waits for the sheet to open. */
async function sheet() {
  for (let i = 0; i < 200 && !u.asking.value; i++) await new Promise((r) => setTimeout(r, 1));
  assert.ok(u.asking.value, "the sheet opened");
  return u.asking.value;
}
const held = { op: "move", what: "1 photo", bytes: 1, from: "Camera", paths: ["/s/a.jpg"] };

test("time left never promises more than there is", () => {
  assert.equal(leftLine(18 * HOUR - 1, 0), "18 h left");
  assert.equal(leftLine(17.9 * HOUR, 0), "17 h left");
  assert.equal(leftLine(59 * 60_000, 0), "59 min left");
  assert.equal(leftLine(10, 0), "1 min left");
});

test("a day that ran out while the app was open is over", () => {
  const view = { ...base, state: "trial", endsMs: 100 };
  assert.equal(mayRun(view, 99), true);
  assert.equal(mayRun(view, 100), false);
  assert.equal(standingLine(view, 100), "Your free day has ended");
});

test("the end is named by its day", () => {
  const noon = new Date(2026, 11, 24, 12).getTime();
  assert.match(endsLine(noon, 24 * HOUR), /^Ends tomorrow at /);
  assert.match(endsLine(noon, HOUR), /^Ends today at /);
});

test("only the engine's own refusal counts as locked", () => {
  assert.equal(isLocked(LOCKED), true);
  assert.equal(isLocked("the file is locked: try later"), false);
  assert.equal(isLocked(null), false);
});

test("store failures are said plainly, with the store's words kept", () => {
  const p = storeError("[NetworkError] - Error performing request.", "Google Play");
  assert.match(p.says, /^Couldn't reach Google Play/);
  assert.match(p.detail, /NetworkError/);
  assert.match(storeError("[PaymentPendingError] - x", "Google Play").says, /waiting for your payment/);
});

test("starting the free day carries on with the move that was tapped", async () => {
  const s = shop({ state: "fresh" });
  const c = useClipboard();
  c.hold(held);
  const pasting = c.paste("Area51:Photos", "Photos");
  assert.deepEqual([(await sheet()).tool, u.asking.value.state], ["move", "fresh"]);
  await u.startTrial();
  await pasting;
  assert.equal(s.runs, 1);
  assert.equal(c.started.value.job, 9);
  assert.equal(c.held.value, false);
  assert.equal(u.asking.value, null);
});

test("not now keeps the clipboard and is no failure", async () => {
  const s = shop({ state: "over" });
  const c = useClipboard();
  c.done();
  c.hold(held);
  const pasting = c.paste("Area51:Photos", "Photos");
  assert.equal((await sheet()).state, "over");
  u.asking.value.answer(false);
  await pasting;
  assert.equal(s.runs, 0);
  assert.equal(c.held.value, true);
  assert.equal(c.started.value, null);
  c.drop();
});

test("someone who bought elsewhere goes straight through, with no sheet", async () => {
  const s = shop({ state: "owned" });
  let first = true;
  const got = await u.run("copy", async () => {
    if (first) return (first = false), Promise.reject(LOCKED);
    return "ran";
  });
  assert.equal(got, "ran");
  assert.equal(u.asking.value, null);
  assert.equal(s.runs, 0);
});

test("closing the store's sheet leaves ours open and says nothing", async () => {
  const s = shop({ state: "over" }, { closes: true });
  const going = u.run("move", async () => { if (s.standing.state === "over") throw LOCKED; return true; });
  await sheet();
  await u.buy();
  assert.ok(u.asking.value);
  assert.equal(u.trouble.value, null);
  s.sells = true;
  s.closes = false;
  await u.buy();
  assert.equal(await going, true);
});

test("a failed purchase and an empty restore are each told on the sheet", async () => {
  const s = shop({ state: "over" }, { fails: "[NetworkError] - x" });
  const going = u.run("move", async () => { throw LOCKED; });
  await sheet();
  await u.buy();
  assert.match(u.trouble.value.says, /Couldn't reach/);
  s.fails = null;
  await u.restore();
  assert.equal(u.trouble.value, null);
  assert.match(u.note.value, /No purchase was found/);
  u.asking.value.answer(false);
  assert.equal(await going, null);
});

test("Free up refused as locked goes back to where it was", async () => {
  shop({ state: "over" });
  const f = useFreeUp();
  const starting = f.start({ verify: "readback" });
  await sheet();
  assert.equal(f.phase.value, "idle", "the running screen is not left up behind the sheet");
  u.asking.value.answer(false);
  assert.equal(await starting, false);
  assert.equal(f.problem.value, null);
});
