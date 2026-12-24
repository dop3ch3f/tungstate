// The free day and the purchase, and the one way a tool starts.
//
// The engine decides: a tool is asked to run, and one it refuses as locked
// opens the unlock sheet, then runs once the person has started their day or
// bought. "Not now" answers null, which is a choice and not a failure.

import { computed, ref, shallowRef } from "vue";
import { unlock } from "../../engine/commands";
import type { UnlockView } from "../../engine/types";
import type { Plain } from "../lib/errors";
import { isLocked, mayRun, standingNow, storeError, type Tool } from "../lib/unlock";
import { isAndroid } from "../platform";

/** How long a refused tool waits for the store before the sheet opens: long
 *  enough that someone who has paid on another phone never sees it. */
const SETTLE_MS = 1000;

const view = shallowRef<UnlockView | null>(null);
const asking = shallowRef<{ tool: Tool; state: "fresh" | "over"; answer: (go: boolean) => void } | null>(null);
const busy = ref<"trial" | "buy" | "restore" | null>(null);
const trouble = shallowRef<Plain | null>(null);
/** Something to know that is no failure: nothing to restore. */
const note = ref<string | null>(null);

const now = ref(Date.now());
const store = (): string => (isAndroid() ? "Google Play" : "the App Store");

function take(next: UnlockView) {
  now.value = Date.now();
  view.value = next;
}

async function refresh() {
  try {
    take(await unlock.status());
  } catch {
    // Kept as it was: a tool that is refused says so when it is used.
  }
}

/** True once the person may go on. */
async function ask(tool: Tool, why: unknown): Promise<boolean> {
  const refreshed = refresh();
  await Promise.race([refreshed, new Promise((done) => setTimeout(done, SETTLE_MS))]);
  if (view.value && mayRun(view.value, Date.now())) return true;
  if (asking.value) return false;
  trouble.value = note.value = null;
  // Before the store has ever answered, the refusal itself says which.
  const known = view.value && standingNow(view.value, Date.now());
  const state = known === "over" || (!known && /is over/.test(String(why))) ? "over" : "fresh";
  return new Promise((done) => {
    const answer = (go: boolean) => {
      asking.value = null;
      done(go);
    };
    asking.value = { tool, state, answer };
    // A late answer that says they own it lets them straight through.
    void refreshed.then(() => settle());
  });
}

function settle() {
  if (view.value && mayRun(view.value, Date.now())) asking.value?.answer(true);
}

/** Runs a tool, asking first if it is locked. Null when they said not now. */
async function run<R>(tool: Tool, job: () => Promise<R>): Promise<R | null> {
  try {
    return await job();
  } catch (e) {
    if (!isLocked(e)) throw e;
    return (await ask(tool, e)) ? job() : null;
  }
}

async function act(what: "trial" | "buy" | "restore", job: () => Promise<UnlockView>) {
  if (busy.value) return;
  busy.value = what;
  trouble.value = note.value = null;
  try {
    const next = await job();
    take(next);
    if (what === "restore" && next.state !== "owned") {
      note.value = isAndroid() ? "No purchase was found on this Google account." : "No purchase was found on this Apple account.";
    } else if (what === "buy" && next.state !== "owned" && !next.cancelled) {
      trouble.value = { says: "The payment went through, but Tungstate hasn't unlocked yet. Tap Restore a purchase.", detail: null };
    }
    settle();
  } catch (e) {
    trouble.value = storeError(e, store());
  } finally {
    busy.value = null;
  }
}

/** A menu opens with nothing left over from the last time. */
function clear() {
  trouble.value = note.value = null;
}

export function useUnlock() {
  return {
    view, asking, busy, trouble, note, now, store, refresh, run, clear,
    /** Whether there is anything to sell here, once the engine has said. */
    sold: computed(() => view.value?.sold === true),
    state: computed(() => (view.value ? standingNow(view.value, now.value) : null)),
    startTrial: () => act("trial", unlock.startTrial),
    buy: () => act("buy", unlock.buy),
    restore: () => act("restore", unlock.restore),
  };
}
