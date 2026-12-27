// What Settings says about smart search, from what the engine reports. Pure,
// so the wording for every state is tested without a phone.

import type { SmartState } from "../../engine/types";
import { bytes } from "../../lib/format";

/** A button under the status: what pressing it does. `keep` is Build index
 *  now for a run already going while the app is open. */
export type SmartAction = "build" | "keep" | "pause" | "retry";

export const ACTION_LABEL: Record<SmartAction, string> = {
  build: "Build index now",
  keep: "Keep going with the screen off",
  pause: "Pause",
  retry: "Try again",
};

export interface SmartLine {
  title: string;
  says: string | null;
  /** How far, 0 to 1, for the bar; null for no bar. */
  part: number | null;
  /** The buttons, the main one first. */
  actions: SmartAction[];
}

const count = (n: number) => n.toLocaleString("en-US");
const share = (done: number, total: number) => (total > 0 ? Math.min(1, done / total) : 0);
const REST = "Build index now reads the rest, and keeps going with the screen off.";

/** The status block under the switch, while smart search is on. */
export function smartLine(s: SmartState): SmartLine {
  if (s.doing === "fetching") {
    return { title: "Downloading the text reader", says: `${bytes(s.got)} of ${bytes(s.need)}`, part: share(s.got, s.need), actions: ["pause"] };
  }
  if (s.doing === "reading") {
    return {
      title: `Reading photos: ${count(s.done)} of ${count(s.total)}`,
      says: s.kept ? "Keeps going with the screen off. Pause it here or from the notification." : "Reads while Tungstate is open.",
      part: share(s.done, s.total),
      actions: s.kept ? ["pause"] : ["keep", "pause"],
    };
  }
  if (s.problem) return { title: s.problem, says: null, part: null, actions: ["retry"] };
  if (s.got < s.need) {
    return {
      title: s.got > 0 ? `Text reader: ${bytes(s.got)} of ${bytes(s.need)} downloaded` : "The text reader isn't downloaded yet",
      says: "It downloads once, then reads your photos.",
      part: s.got > 0 ? share(s.got, s.need) : null,
      actions: ["build"],
    };
  }
  if (s.total === 0) return { title: "No photos to read yet", says: "Photos show up here once Tungstate can see them.", part: null, actions: [] };
  if (s.done >= s.total) return { title: `All ${count(s.total)} photos read`, says: "New photos are read while Tungstate is open.", part: null, actions: [] };
  if (s.paused) return { title: `Paused at ${count(s.done)} of ${count(s.total)} photos`, says: REST, part: share(s.done, s.total), actions: ["build"] };
  return { title: `${count(s.done)} of ${count(s.total)} photos read`, says: REST, part: share(s.done, s.total), actions: ["build"] };
}
