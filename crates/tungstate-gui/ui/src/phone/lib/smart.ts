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
  if (s.doing === "fetching" && s.fetchingLooks) {
    return { title: "Downloading the photo model", says: `${bytes(s.looksGot)} of ${bytes(s.looksNeed)}`, part: share(s.looksGot, s.looksNeed), actions: ["pause"] };
  }
  if (s.doing === "fetching") {
    return { title: "Downloading the text reader", says: `${bytes(s.got)} of ${bytes(s.need)}`, part: share(s.got, s.need), actions: ["pause"] };
  }
  if (s.doing === "reading") {
    return {
      title: `Reading ${count(s.done)} of ${count(s.total)}`,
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
  if (s.total === 0) return { title: "Nothing to read yet", says: "Photos and documents show up here once Tungstate can see them.", part: null, actions: [] };
  if (s.done >= s.total) return { title: `All ${count(s.total)} photos and documents read`, says: "New ones are read while Tungstate is open.", part: null, actions: [] };
  if (s.paused) return { title: `Paused at ${count(s.done)} of ${count(s.total)}`, says: REST, part: share(s.done, s.total), actions: ["build"] };
  return { title: `${count(s.done)} of ${count(s.total)} read`, says: REST, part: share(s.done, s.total), actions: ["build"] };
}

/** What the Wi-Fi switch's line says the downloads are. */
export function downloadsLine(s: SmartState): string {
  return s.looks
    ? `The text reader (${bytes(s.need)}) and photo model (${bytes(s.looksNeed)}) each download once`
    : `The text reader is a one-time ${bytes(s.need)} download`;
}

/** One run of a snippet's words, matched or not. */
export interface SnippetPart {
  text: string;
  hit: boolean;
}

/** The words around a search match, split so the matched ones can be shown
 *  in bold without reading any of the file's text as markup. The engine puts
 *  each matched word between \u0002 and \u0003; lines are run together,
 *  as a row has room for one. */
export function snippetParts(snippet: string): SnippetPart[] {
  const parts: SnippetPart[] = [];
  let text = "";
  let hit = false;
  for (const ch of snippet.replace(/\s+/g, " ").trim()) {
    if (ch === "\u0002" || ch === "\u0003") {
      if (text) parts.push({ text, hit });
      text = "";
      hit = ch === "\u0002";
    } else text += ch;
  }
  if (text) parts.push({ text, hit });
  // A row shows one line: keep the match near its start, with a word or two
  // before it for sense, so it isn't cut off at the edge.
  const lead = parts[0];
  if (lead && !lead.hit && parts.length > 1) {
    const words = lead.text.trimEnd().split(" ");
    if (words.length > LEAD) lead.text = `…${words.slice(-LEAD).join(" ")} `;
  }
  return parts;
}

/** Words kept before a snippet's first match. */
const LEAD = 2;
