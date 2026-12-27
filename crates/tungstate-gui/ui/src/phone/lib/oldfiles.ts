// Free up's old chat files: which files are old enough, where each came
// from, and which start ticked. Pure, so the rules can be tested.

import type { StoredFile } from "../../engine/types";

/** The places it looks: each chat app's own list, and Downloads. */
export type Source = "whatsapp" | "business" | "telegram" | "signal" | "downloads";

export const SOURCES: { id: Source; label: string }[] = [
  { id: "whatsapp", label: "WhatsApp" },
  { id: "business", label: "WhatsApp Business" },
  { id: "telegram", label: "Telegram" },
  { id: "signal", label: "Signal" },
  { id: "downloads", label: "Downloads" },
];

/** How old a file must be, in months. */
export const MONTHS = [1, 3, 6, 12] as const;
export type Months = (typeof MONTHS)[number];
export const monthsLabel = (m: number) => (m === 12 ? "1 year" : m === 1 ? "1 month" : `${m} months`);

/** Where a file came from, which decides whether it starts ticked. */
export type Origin = "status" | "sent" | "received" | "download";

export const ORIGINS: { id: Origin; label: string }[] = [
  { id: "status", label: "Statuses you viewed" },
  { id: "sent", label: "Sent by you" },
  { id: "received", label: "Received" },
  { id: "download", label: "Downloads" },
];

export interface OldFile extends StoredFile {
  source: Source;
  origin: Origin;
}

/** WhatsApp keeps statuses in `.Statuses` and what you sent in `Sent`;
 *  Telegram and Signal mark neither, so theirs count as received. */
export function originOf(path: string, source: Source): Origin {
  if (source === "downloads") return "download";
  if (/\/\.Statuses\//i.test(path)) return "status";
  if (/\/Sent\//i.test(path)) return "sent";
  return "received";
}

/** Sent files are still on the other phone, and statuses were seen and gone;
 *  what was received may be the only copy, so it waits to be ticked. */
export const startsTicked = (f: OldFile) => f.origin === "status" || f.origin === "sent";

/** The moment `months` calendar months before `now`. */
export function cutoffOf(months: number, now: number): number {
  const d = new Date(now);
  d.setMonth(d.getMonth() - months);
  return d.getTime();
}

/**
 * Every file older than `cutoff` across the lists, biggest first. A file in
 * two lists (Telegram's folder inside Download) is kept once, under the first;
 * so the chat apps go before Downloads. Files with no date are left out, as
 * is `.nomedia`, which only hides a folder from the gallery.
 */
export function oldFiles(lists: [Source, StoredFile[]][], cutoff: number): OldFile[] {
  const seen = new Set<string>();
  const out: OldFile[] = [];
  for (const [source, files] of lists) {
    for (const f of files) {
      if (seen.has(f.path)) continue;
      seen.add(f.path);
      if (!f.modifiedMs || f.modifiedMs >= cutoff || f.name === ".nomedia") continue;
      out.push({ ...f, source, origin: originOf(f.path, source) });
    }
  }
  return out.sort((a, b) => b.size - a.size);
}

export interface Group {
  origin: Origin;
  label: string;
  items: OldFile[];
  ticked: number;
  tickedBytes: number;
}

/** The files by origin, in the order ORIGINS lists them; empty ones left out. */
export function groupsOf(files: OldFile[], ticked: ReadonlySet<string>): Group[] {
  const by = new Map<Origin, Group>(ORIGINS.map((o) => [o.id, { origin: o.id, label: o.label, items: [], ticked: 0, tickedBytes: 0 }]));
  for (const f of files) {
    const g = by.get(f.origin)!;
    g.items.push(f);
    if (ticked.has(f.path)) {
      g.ticked += 1;
      g.tickedBytes += f.size;
    }
  }
  return [...by.values()].filter((g) => g.items.length);
}
