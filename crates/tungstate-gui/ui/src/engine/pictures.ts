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

/** Picture address → object URL. A `Map` keeps insertion order, so
 *  re-inserting on every use makes it a recency list. */
const kept = new Map<string, string>();
type Ask = { url: string; wanted: number; done: Promise<string | null>; settle: (got: string | null) => void };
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
 *  goes before it arrives; an ask nobody wants any more is never sent. */
export function wantPicture(url: string): { done: Promise<string | null>; drop: () => void } {
  const failed = none.get(url);
  if (failed !== undefined && Date.now() - failed < NONE_FOR_MS) return { done: Promise.resolve(null), drop: () => {} };
  let ask = asks.get(url);
  if (!ask) {
    let settle!: (got: string | null) => void;
    const done = new Promise<string | null>((resolve) => (settle = resolve));
    ask = { url, wanted: 0, done, settle };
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

function pump() {
  while (running < AT_ONCE && queue.length) {
    const ask = queue.pop()!;
    if (ask.wanted <= 0) {
      asks.delete(ask.url);
      continue;
    }
    running++;
    void fetch(ask.url)
      .then(async (r) => (r.ok ? URL.createObjectURL(await r.blob()) : null))
      // Not fetchable from script on this platform: the address itself still
      // works in an <img>, just without being kept.
      .catch(() => ask.url)
      .then((got) => {
        // "None" is not kept for good: a NAS that was slow a moment ago may
        // answer on a later look. It is remembered for a few minutes.
        if (got && got !== ask.url) keep(ask.url, got);
        if (got === null) {
          none.set(ask.url, Date.now());
          if (none.size > MOST_NONE) none.delete(none.keys().next().value!);
        }
        asks.delete(ask.url);
        ask.settle(got);
        running--;
        pump();
      });
  }
}
