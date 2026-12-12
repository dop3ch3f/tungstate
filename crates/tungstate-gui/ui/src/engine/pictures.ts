// Where the window gets the small pictures a scan made.
//
// They arrive over a scheme of their own rather than inside a command's
// answer: fifty photographs as base64 is most of a megabyte of JSON on every
// redraw, and this is a file on disk being asked for by name.

/** The address of one small picture. */
export function picture(name: string): string {
  return `${base()}/${encodeURIComponent(name)}`;
}

/** A picture of any file, made when first asked for: `edge` is its longest
 *  side in pixels, 256 for a list and up to 1600 for the viewer. */
export function filePicture(path: string, edge = 256): string {
  return `${base()}/f?p=${encodeURIComponent(path)}&s=${edge}`;
}

// Windows and Android serve custom schemes over http on a made-up host;
// macOS, Linux and iOS use the scheme directly. Tauri's arrangement, not ours.
const base = () => (/Windows|Android/.test(navigator.userAgent) ? "http://thumb.localhost" : "thumb://localhost");

// ── pictures kept in memory, for lists that draw only what is on screen ──
//
// A row scrolled out of view is taken down and drawn afresh when it comes
// back. Android's web view does not cache what the app's own scheme answers,
// so without this every return trip asks Rust again and the row blinks from
// its mark to its picture. Kept here instead: a few hundred small JPEGs, a
// few megabytes.

/** How many pictures are kept; the least recently shown go first. */
const KEPT = 500;
/** How many are asked for at once. The newest ask goes first, so a flick
 *  past a hundred rows does not make the ones it stops on wait behind them. */
const AT_ONCE = 6;
/** An ask still unanswered after this is given up and tried again later, so
 *  a video the phone's decoder hangs on cannot hold a slot for good. */
const TOO_LONG_MS = 20_000;
const AFTER_TOO_LONG_MS = 10_000;
/** "Not now" this many times running: treated as no picture for a while. */
const MOST_TRIES = 5;
/** "Still making it" this many times: about three minutes of a row on
 *  screen, beyond any clip a NAS should take. */
const MOST_POLLS = 60;

/** Picture address → object URL. A `Map` keeps insertion order, so
 *  re-inserting on every use makes it a recency list. */
const kept = new Map<string, string>();
type Ask = { url: string; wanted: number; tries: number; polls: number; done: Promise<string | null>; settle: (got: string | null) => void };
const asks = new Map<string, Ask>();
/** Addresses that came back with no picture, and when. Not asked again for
 *  a while: a video the phone cannot decode costs it a decode every time. */
const none = new Map<string, number>();
const NONE_FOR_MS = 5 * 60 * 1000;
const MOST_NONE = 2000;
const queue: Ask[] = [];
let running = 0;

/** The object URL already kept for `url`, if any. */
export function keptPicture(url: string): string | undefined {
  const got = kept.get(url);
  if (got !== undefined) {
    kept.delete(url);
    kept.set(url, got);
  }
  return got;
}

function keep(url: string, got: string) {
  kept.set(url, got);
  while (kept.size > KEPT) {
    const [oldest, gone] = kept.entries().next().value!;
    kept.delete(oldest);
    // A row still showing it keeps its decoded copy; only new loads need the URL.
    URL.revokeObjectURL(gone);
  }
}

/** The picture at `url`, fetched once and kept. Call `drop` when the row
 *  goes before it arrives; an ask nobody wants any more is never sent.
 *  `done` waits through "not now" answers: it settles with a picture, or
 *  null once there is none. */
export function wantPicture(url: string): { done: Promise<string | null>; drop: () => void } {
  const failed = none.get(url);
  if (failed !== undefined && Date.now() - failed < NONE_FOR_MS) return { done: Promise.resolve(null), drop: () => {} };
  let ask = asks.get(url);
  if (!ask) {
    let settle!: (got: string | null) => void;
    const done = new Promise<string | null>((resolve) => (settle = resolve));
    ask = { url, wanted: 0, tries: 0, polls: 0, done, settle };
    asks.set(url, ask);
    queue.push(ask);
  }
  ask.wanted++;
  const mine = ask;
  let dropped = false;
  pump();
  return {
    done: mine.done,
    drop: () => {
      if (!dropped) mine.wanted--;
      dropped = true;
    },
  };
}

/** A picture (an object URL, or the address itself where script cannot
 *  fetch it), none, or "ask again in `after` ms": because it could not be
 *  made just now, or (`making`) because it is still being made. */
type Answer = { got: string | null } | { after: number; making?: boolean };

async function ask(url: string): Promise<Answer> {
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), TOO_LONG_MS);
  try {
    const r = await fetch(url, { signal: stop.signal });
    // The engine could not make it just now: a decoder was busy, or a
    // connection did not answer. It says when to ask again.
    if (r.status === 503) return { after: retryAfter(r.headers.get("Retry-After")) };
    // Being made, which can outlast one request (a 4K clip on a NAS).
    if (r.status === 202) return { after: retryAfter(r.headers.get("Retry-After")), making: true };
    return { got: r.ok ? URL.createObjectURL(await r.blob()) : null };
  } catch {
    if (stop.signal.aborted) return { after: AFTER_TOO_LONG_MS };
    // Not fetchable from script on this platform: the address itself still
    // works in an <img>, just without being kept.
    return { got: url };
  } finally {
    clearTimeout(timer);
  }
}

/** `Retry-After` in seconds, as ms, held to between a moment and ten minutes. */
export function retryAfter(header: string | null): number {
  const secs = Number(header);
  if (header === null || !Number.isFinite(secs)) return AFTER_TOO_LONG_MS;
  return Math.min(600_000, Math.max(250, secs * 1000));
}

function finish(ask: Ask, got: string | null) {
  if (got && got !== ask.url) keep(ask.url, got);
  // "None" is not kept for good: a NAS that was slow a moment ago may
  // answer on a later look. It is remembered for a few minutes.
  if (got === null) {
    none.set(ask.url, Date.now());
    if (none.size > MOST_NONE) none.delete(none.keys().next().value!);
  }
  asks.delete(ask.url);
  ask.settle(got);
}

/** Asks again after `ms`, if a row still shows the file by then. Waiting
 *  on a picture still being made is not held against it as a miss. */
function later(ask: Ask, ms: number, making = false) {
  if (making) {
    ask.tries--;
    if (++ask.polls > MOST_POLLS) return finish(ask, null);
  } else if (ask.tries >= MOST_TRIES) {
    return finish(ask, null);
  }
  setTimeout(() => {
    if (ask.wanted > 0) {
      queue.push(ask);
      pump();
      return;
    }
    // Scrolled away meanwhile: forgotten, and asked afresh if it comes back.
    asks.delete(ask.url);
    ask.settle(null);
  }, ms);
}

function pump() {
  while (running < AT_ONCE && queue.length) {
    const next = queue.pop()!;
    if (next.wanted <= 0) {
      asks.delete(next.url);
      continue;
    }
    running++;
    next.tries++;
    void ask(next.url).then((answer) => {
      running--;
      if ("after" in answer) later(next, answer.after, answer.making);
      else finish(next, answer.got);
      pump();
    });
  }
}
