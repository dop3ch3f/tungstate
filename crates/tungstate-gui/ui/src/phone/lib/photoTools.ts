// What the photo tools are called and what they say. Pure, so the wording
// can be tested.

import type { Entry, PhotoToolKind, ResizeSide, ToolsAsk, ToolsRan, ToolsSkip } from "../../engine/types";
import { bytes, plural } from "../../lib/format";
import type { Art } from "../../lib/pixels";
import { connectionOf } from "./paths";
import { isPicture } from "./look";

export interface ToolLook {
  kind: PhotoToolKind;
  label: string;
  art: Art;
  tint: string;
}

/** In the order Files home and the More sheet list them. */
export const PHOTO_TOOLS: ToolLook[] = [
  { kind: "shrink", label: "Shrink", art: "shrink", tint: "var(--raw-kind-image)" },
  { kind: "resize", label: "Resize", art: "resize", tint: "var(--raw-kind-image)" },
  { kind: "jpeg", label: "Convert to JPG", art: "convert", tint: "var(--raw-kind-image)" },
  { kind: "location", label: "Remove location", art: "location", tint: "var(--raw-kind-image)" },
];

export const SIDES: { side: ResizeSide; label: string; detail: string }[] = [
  { side: "large", label: "Large", detail: "3840 px on the long side. Sharp on a big screen." },
  { side: "medium", label: "Medium", detail: "1920 px. Fine on any phone or laptop." },
  { side: "small", label: "Small", detail: "1280 px. For messages and email." },
];

/** "Shrink 3 photos": the button that starts a run. */
export function actionLine(kind: PhotoToolKind, n: number): string {
  const photos = plural(n, "photo");
  switch (kind) {
    case "shrink":
      return `Shrink ${photos}`;
    case "resize":
      return `Resize ${photos}`;
    case "jpeg":
      return `Convert ${photos}`;
    case "location":
      return `Remove location from ${photos}`;
  }
}

/** While it runs: "Shrinking photos". */
export function runningTitle(kind: PhotoToolKind): string {
  return { shrink: "Shrinking photos", resize: "Resizing photos", jpeg: "Converting to JPG", location: "Removing location" }[kind];
}

/** A file the tools can start from: a photo on this phone. */
export const usable = (e: Entry): boolean => !e.is_dir && isPicture(e.name) && connectionOf(e.path) === null;

const isJpeg = (name: string) => /\.jpe?g$/i.test(name);

/** The tools worth offering for these files, or none when any of them
 *  isn't a photo on this phone. Converting needs one that isn't a JPG
 *  already; removing location, one that is. */
export function toolsFor(list: Entry[]): ToolLook[] {
  if (!list.length || !list.every(usable)) return [];
  const someJpeg = list.some((e) => isJpeg(e.name));
  const someOther = list.some((e) => !isJpeg(e.name));
  return PHOTO_TOOLS.filter((t) => (t.kind === "jpeg" ? someOther : t.kind === "location" ? someJpeg : true));
}

/** The keep-or-replace question about one original. */
export function askLines(kind: PhotoToolKind, ask: ToolsAsk): { title: string; says: string } {
  const was = `${ask.original} is ${bytes(ask.before)}.`;
  const says =
    kind === "location"
      ? `The copy without location is ready. The original still has it.`
      : `${was} The ${kind === "shrink" ? "smaller" : "resized"} copy is ${bytes(ask.after)}.`;
  return { title: "Keep the original?", says };
}

const DONE_VERB: Record<PhotoToolKind, string> = {
  shrink: "Shrank",
  resize: "Resized",
  jpeg: "Converted",
  location: "Removed location from",
};

const NOTHING: Record<PhotoToolKind, string> = {
  shrink: "Nothing to shrink",
  resize: "Nothing to resize",
  jpeg: "Nothing to convert",
  location: "No location to remove",
};

/** Why photos were left alone, a sentence per reason. */
const SKIPPED: Record<ToolsSkip, (n: number) => string> = {
  "already-small": (n) => `${were(n)} already small.`,
  "already-that-size": (n) => `${were(n)} already that size or smaller.`,
  "no-location": (n) => `${had(n)} no location.`,
  "already-jpeg": (n) => `${were(n)} already JPG.`,
  "see-through": (n) => `${had(n)} see-through parts, which a JPG can't keep.`,
  "location-not-here": (n) => `${plural(n, "photo")} ${n === 1 ? "isn't a JPG" : "aren't JPGs"}. Location can only be removed from a JPG for now.`,
  "not-a-photo": (n) => `${plural(n, "file")} ${n === 1 ? "isn't a photo" : "aren't photos"} this can open.`,
};
const were = (n: number) => `${plural(n, "photo")} ${n === 1 ? "was" : "were"}`;
const had = (n: number) => `${plural(n, "photo")} had`;

/** How a run went: a title and the lines under it. */
export function doneLines(kind: PhotoToolKind, ran: ToolsRan, replaced: number): { title: string; lines: string[] } {
  const title = ran.made ? `${DONE_VERB[kind]} ${plural(ran.made, "photo")}` : NOTHING[kind];
  const lines: string[] = [];
  if (ran.made && (kind === "shrink" || kind === "resize") && ran.saved > 0) lines.push(`Saved ${bytes(ran.saved)}.`);
  if (ran.made) {
    if (replaced === ran.made) lines.push(replaced === 1 ? "The original was replaced." : "The originals were replaced.");
    else if (replaced) {
      const kept = ran.made - replaced === 1 ? "The other is kept next to its new file." : "The others are kept next to their new files.";
      lines.push(`${plural(replaced, "original")} replaced. ${kept}`);
    }
    else lines.push(ran.made === 1 ? "The new file is next to its original." : "Each new file is next to its original.");
  }
  for (const [why, n] of Object.entries(ran.skipped) as [ToolsSkip, number][]) if (n) lines.push(SKIPPED[why](n));
  if (ran.failed) lines.push(`${plural(ran.failed, "photo")} couldn't be done. ${ran.problem ?? ""}`.trim());
  if (ran.stopped) lines.push("Stopped before the end.");
  return { title, lines };
}
