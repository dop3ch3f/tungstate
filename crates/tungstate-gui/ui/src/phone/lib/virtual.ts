// Drawing only the rows on screen. A phone's web view slows down badly with
// thousands of rows; a camera folder has thousands. Every row in one view is
// the same height, so which rows are visible is arithmetic, not measurement.

import { computed, onMounted, onUnmounted, ref, type Ref } from "vue";

/** The fewest rows drawn above and below the screen. */
const SPARE = 6;

/** The rows to draw, as `[first, end)`, for a list scrolled to `top`.
 *
 *  A phone scrolls on its own thread and paints ahead of the page's script,
 *  so a flick shows whatever is already drawn there. By default a whole
 *  screenful is kept drawn either side, so a flick lands on rows, not on
 *  blank space that fills in a moment later. */
export function rowsInView(top: number, height: number, rowHeight: number, rows: number, spare?: number): [number, number] {
  if (rows <= 0 || rowHeight <= 0) return [0, 0];
  const extra = spare ?? Math.max(SPARE, Math.ceil(height / rowHeight));
  const first = Math.max(0, Math.floor(top / rowHeight) - extra);
  const end = Math.min(rows, Math.ceil((top + height) / rowHeight) + extra);
  return [first, Math.max(first, end)];
}

/** Follows the scroll position and size of `box`, the list's scroller.
 *
 *  Read at most once a frame: a scroll event can fire several times between
 *  paints, and each read would otherwise redraw the list. */
export function useScroll(box: Ref<HTMLElement | null>) {
  const top = ref(0);
  const height = ref(800);
  const width = ref(360);
  const measure = () => {
    const el = box.value;
    if (!el) return;
    top.value = el.scrollTop;
    height.value = el.clientHeight;
    width.value = el.clientWidth;
  };
  let frame = 0;
  const onScroll = () => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      measure();
    });
  };
  let watcher: ResizeObserver | undefined;
  onMounted(() => {
    measure();
    box.value?.addEventListener("scroll", onScroll, { passive: true });
    if (typeof ResizeObserver !== "undefined" && box.value) {
      watcher = new ResizeObserver(measure);
      watcher.observe(box.value);
    }
  });
  onUnmounted(() => {
    box.value?.removeEventListener("scroll", onScroll);
    if (frame) cancelAnimationFrame(frame);
    watcher?.disconnect();
  });
  return { top, height, width, measure };
}

/** The rows to draw for `scroll`. It changes only when the rows on screen
 *  get near the edge of what is drawn, and then by a whole screenful.
 *
 *  Two reasons. A fresh `[first, end]` every pixel would redraw every row on
 *  every scroll event. And a row right at the edge would come and go with
 *  each pixel the scroll wobbles (a phone settling a flick does), and every
 *  time it came back it would ask for its picture again. */
export function useSpan(scroll: ReturnType<typeof useScroll>, rowHeight: () => number, rows: () => number) {
  // Vue 3.4+ hands a computed its previous value; returning it unchanged
  // tells Vue nothing changed, so nothing that reads the span redraws.
  return computed<[number, number]>((was) => keptSpan(was, scroll.top.value, scroll.height.value, rowHeight(), rows()));
}

/** The span to draw: `was`, while the rows on screen are still well inside
 *  it, else a fresh one. Pure, for the tests. */
export function keptSpan(was: [number, number] | undefined, top: number, height: number, rowHeight: number, rows: number): [number, number] {
  const next = rowsInView(top, height, rowHeight, rows);
  if (!was) return next;
  const [seenFirst, seenEnd] = rowsInView(top, height, rowHeight, rows, 0);
  // Keep a margin of a few rows, so a flick lands on rows already drawn.
  const margin = Math.min(SPARE, Math.ceil(SPARE / 2));
  const inside = was[0] <= Math.max(0, seenFirst - margin) && was[1] >= Math.min(rows, seenEnd + margin);
  // The list itself changed length: what was drawn may be past its end.
  return inside && was[1] <= rows ? was : next;
}
