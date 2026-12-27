// Squarified treemap (Bruls, Huizing and van Wijk, 2000): blocks laid out in
// strips along the shorter side, adding each next block to the strip only
// while that makes the strip's worst aspect ratio better. The result is
// blocks close to square, which are the easiest to read and to tap.

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** How far from square a strip's least square block is, if the strip of
 *  these areas lies along a side of length `side`. */
function worst(strip: number[], side: number): number {
  const sum = strip.reduce((a, b) => a + b, 0);
  const max = Math.max(...strip);
  const min = Math.min(...strip);
  return Math.max((side * side * max) / (sum * sum), (sum * sum) / (side * side * min));
}

/** A box for each weight, in the same order, tiling `box` with areas in
 *  proportion. Expects weights biggest first, as the map sends them; a weight
 *  of zero gets an empty box. */
export function squarify(weights: number[], box: Box): Box[] {
  const out: Box[] = weights.map(() => ({ x: box.x, y: box.y, w: 0, h: 0 }));
  const total = weights.reduce((a, b) => a + Math.max(0, b), 0);
  if (total <= 0 || box.w <= 0 || box.h <= 0) return out;
  const scale = (box.w * box.h) / total;
  const live = weights.map((w, i) => ({ i, area: Math.max(0, w) * scale })).filter((x) => x.area > 0);
  let rest = { ...box };
  let at = 0;
  while (at < live.length) {
    const side = Math.min(rest.w, rest.h);
    let end = at + 1;
    while (end < live.length) {
      const now = live.slice(at, end).map((x) => x.area);
      if (worst([...now, live[end]!.area], side) > worst(now, side)) break;
      end += 1;
    }
    const strip = live.slice(at, end);
    const sum = strip.reduce((a, x) => a + x.area, 0);
    // The last strip takes what is left exactly, so rounding never leaves a
    // sliver of empty map at the edge.
    const last = end === live.length;
    if (rest.w >= rest.h) {
      const width = last ? rest.w : sum / rest.h;
      let y = rest.y;
      for (const x of strip) {
        const h = (x.area / sum) * rest.h;
        out[x.i] = { x: rest.x, y, w: width, h };
        y += h;
      }
      rest = { x: rest.x + width, y: rest.y, w: rest.w - width, h: rest.h };
    } else {
      const height = last ? rest.h : sum / rest.w;
      let x0 = rest.x;
      for (const x of strip) {
        const w = (x.area / sum) * rest.w;
        out[x.i] = { x: x0, y: rest.y, w, h: height };
        x0 += w;
      }
      rest = { x: rest.x, y: rest.y + height, w: rest.w, h: rest.h - height };
    }
    at = end;
  }
  return out;
}
