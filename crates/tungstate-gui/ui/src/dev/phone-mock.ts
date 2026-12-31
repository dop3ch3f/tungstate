/// <reference types="vite/client" />
// A fake engine for phone.html: one NAS with a few folders, so the phone
// screens can be photographed without a phone. `?none` starts with no NAS,
// `?tab=connections` opens a tab, `?press=Media|2026` taps buttons by their text in
// turn, to photograph where they lead. `?run=done|kept|lost|none` says how a Free
// up run ends; without it the run stays going until Pause or Stop.
// `?clear=no|old` has the person refuse removing them, or an Android too old
// to ask; `?clear=wait` leaves the question open. `?android` for its words.
// Files: `?files=ask` before All files access; `?find=WORDS` searches; `?open=PATH` opens a window
// there, `?second=PATH` a second window; `?hold=Name` long-presses a row; `?move=run|done|paused` says where a
// pasted transfer is; `?identical` has it ask about an identical copy.
// `?slow=MS` holds every folder listing that long, to photograph the loader.
// `?busy` opens on a Move of 400 files played at the engine's pace (photos
// finishing several a second, a video every so often), to watch the list.
// `?unlock=fresh|trial|over|owned` sells the app (a build without a store key
// sells nothing, the default); `?store=down|nothing` fails it, or finds no
// purchase to restore.
// `?look=retro|paper` wears another look than Clean, `?dark` its dark side.
// `?tools=run|ask|done|stopped` says how a photo tools run goes: stays going,
// asks keep-or-replace (the default), or ends at once.
// `?shop` dresses it for the store's screenshots: sample photos from shop/, a
// NAS with a plain name, and Android's font. `?tall=N` makes the screen N high.

import { createApp } from "vue";
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import type * as T from "../engine/types";
import "../styles/tokens.css";
import "../styles/base.css";
import PhoneApp from "../phone/PhoneApp.vue";
import { usePhoneNav, type Tab } from "../phone/nav";
import { useWindows } from "../phone/state/useWindows";
import { useClipboard } from "../phone/state/useClipboard";
import { useTheme } from "../state/useTheme";
import type { LookId } from "../lib/theme";

const params = new URLSearchParams(location.search);
useTheme().set({ look: (params.get("look") as LookId | null) ?? "clean", tone: params.has("dark") ? "dark" : "light" });

const shop = params.has("shop");
if (shop) dress();
else if (params.has("groups")) showGroups();
/** Real photos for the group shots, from `./groups/<key>-<n>.jpg`. Kept on
 *  the machine taking the shots, not in the repository: they're other
 *  people's photos. Without them every tile shows its kind's mark. */
function showGroups() {
  const local = import.meta.glob<string>("./groups/*.jpg", { eager: true, query: "?url", import: "default" });
  const byName = new Map(Object.entries(local).map(([file, url]) => [file.split("/").pop()!, url]));
  const real = window.fetch.bind(window);
  window.fetch = (input, init) => {
    const path = /\/f\?p=([^&]+)/.exec(String(input))?.[1];
    const name = path ? decodeURIComponent(path).split("/").pop()! : "";
    const [key, n] = name.replace(/\.jpg$/, "").split("-");
    // Each group has a few photos; the list repeats them.
    const count = [...byName.keys()].filter((f) => f.startsWith(`${key}-`)).length;
    const url = count ? byName.get(`${key}-${Number(n) % count}.jpg`) : undefined;
    return url ? real(url, init) : real(input, init);
  };
}
/** Real pictures for the engine's `thumb` scheme, and the phone's own font. */
function dress() {
  const photos = Object.values(import.meta.glob<string>("./shop/*.jpg", { eager: true, query: "?url", import: "default" }));
  const real = window.fetch.bind(window);
  // Same name, same photo: a duplicate has to look like its original.
  const pick = (name: string) => photos[[...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7) % photos.length]!;
  window.fetch = (input, init) => {
    const path = /\/f\?p=([^&]+)/.exec(String(input))?.[1];
    if (!chosen.size) inTurn();
    return path ? real(chosen.get(nameOf(path)) ?? pick(nameOf(path)), init) : real(input, init);
  };
  const nameOf = (path: string) => decodeURIComponent(path).split("/").pop()!;
  const chosen = new Map<string, string>();
  // In turn for the lists shot, so no two neighbours are the same photo.
  const inTurn = () =>
    [...SHOP_CAMERA.map((f) => f.name), ...FINDINGS.map((f) => f.name)].forEach((name, i) => chosen.set(name, photos[(i * 5) % photos.length]!));
  const font = document.createElement("style");
  font.textContent = `@font-face { font-family: Roboto; src: url("${new URL("./shop/Roboto.ttf", import.meta.url).href}"); font-weight: 100 900; } html { --font: Roboto, sans-serif !important; }`;
  document.head.append(font);
}

const area51: T.Connection = {
  name: "Area51", scheme: "smb", host: "area51.local", port: null, username: "me",
  root: "PlexMediaServer", options: {}, encrypted: false, networked: true, rootless: null, clear: null,
  place: "area51.local › PlexMediaServer", last_check: { at: Date.now() - 3_600_000, ok: true, note: "" },
};
// `?ftp`: also an FTP connection saved before folders were chosen.
const oldFtp: T.Connection = {
  ...area51, name: "Area51-FTP", scheme: "ftp", root: "", place: "area51.local",
  last_check: { at: Date.now() - 60_000, ok: false, note: "/ lists but refuses files" },
};
let saved: T.Connection[] = params.has("none") ? [] : params.has("ftp") ? [area51, oldFtp] : [area51];
/** An FTP server's folders, as `settings_folders` lists them. */
const FTP_TREE: Record<string, string[]> = {
  "/": ["bin", "etc", "home", "srv", "usr", "var"],
  "/home": ["kennedy", "media"],
  "/home/kennedy": ["Backups", "Phone", "Photos"],
};
let checked = 0;
let photoAccess: T.PhotoAccess = (params.get("photos") as T.PhotoAccess | null) ?? "full";

const selling = params.get("unlock");
let standing: T.Standing =
  selling === "trial" ? { state: "trial", endsMs: Date.now() + 17.4 * 3_600_000 }
  : selling === "fresh" || selling === "over" ? { state: selling } : { state: "owned" };
const unlockView = (): T.UnlockView => ({ ...standing, price: selling ? "$19.99" : null, sold: selling !== null, cancelled: false, trialMs: 86_400_000 });
/** The engine's refusal, for the commands that start a tool. */
function gate() {
  if (standing.state === "fresh") throw "locked: start the free day or buy tungstate to use this";
  if (standing.state === "over") throw "locked: the free day is over; buy tungstate to keep using this";
}

const GB = 1024 ** 3;
const MB = 1024 ** 2;
/** Smart search, by `?smart=`: off, fetch, wifi, reading, kept, paused, done
 *  or removable (off, with files left). Unset: on, part read, idle. */
const smartScene = params.get("smart");
const TEXT_READER = 12_212_656;
/** Finding photos by what they show, by `?looks=`: on, fetch (downloading
 *  the photo model) or kept (off, the model still here). Unset: off. */
const looksScene = params.get("looks");
const PHOTO_MODEL = 155_107_508;
let smartNow: T.SmartState = {
  on: !["off", "removable"].includes(smartScene ?? ""),
  wifiOnly: true,
  paused: smartScene === "paused",
  doing: smartScene === "fetch" ? "fetching" : smartScene === "reading" || smartScene === "kept" ? "reading" : "idle",
  kept: smartScene === "kept",
  got: smartScene === "fetch" ? 4_400_000 : smartScene === "wifi" || smartScene === "off" ? 0 : TEXT_READER,
  need: TEXT_READER,
  done: smartScene === "done" ? 4120 : 1236,
  total: 4120,
  problem: smartScene === "wifi" ? "Waiting for Wi-Fi to download the text reader" : null,
  bytes: smartScene === "removable" ? TEXT_READER + 2_900_000 + (looksScene === "kept" ? PHOTO_MODEL : 0) : 0,
  looks: looksScene === "on" || looksScene === "fetch",
  looksGot: looksScene === "fetch" ? 61_000_000 : looksScene === "on" || looksScene === "kept" ? PHOTO_MODEL : 0,
  looksNeed: PHOTO_MODEL,
  fetchingLooks: looksScene === "fetch",
};
if (looksScene === "fetch") smartNow.doing = "fetching";
/** What the photo model sees in a few photos on the fake phone, as the words
 *  that would find them. */
const LOOKS: Record<string, string[]> = {
  [`/storage/emulated/0/DCIM/Camera/IMG_20261102_0910.jpg`]: ["dog", "beach", "sea", "sand"],
  [`/storage/emulated/0/DCIM/Camera/IMG_20261031_1201.jpg`]: ["dog", "beach", "sunset"],
  [`/storage/emulated/0/DCIM/Camera/IMG_20261102_0912.jpg`]: ["dog", "park", "grass"],
};
function findLooks(query: string): T.Entry[] {
  const words = query.toLowerCase().split(/[^\p{L}]+/u).filter((w) => w.length > 2 && !["the", "and", "with"].includes(w));
  if (!smartNow.on || !smartNow.looks || query.trim().length < 3 || !words.length) return [];
  const all = Object.values(TREE).flat();
  return Object.entries(LOOKS)
    .map(([path, sees]) => ({ path, score: words.filter((w) => sees.includes(w)).length }))
    .filter((m) => m.score > 0)
    .sort((a, b) => b.score - a.score)
    .flatMap((m) => all.filter((e) => e.path === m.path));
}
/** The groups photos fall into, with `looks=on`: as many as a phone with a
 *  few thousand photos might have. */
const GROUP_COUNTS: [T.PhotoGroupKey, number][] = [["people", 412], ["pets", 86], ["food", 143], ["places", 297], ["receipts", 23], ["documents", 58]];
const CAMERA = "/storage/emulated/0/DCIM/Camera";
function groupPhotos(key: T.PhotoGroupKey): T.Entry[] {
  const n = GROUP_COUNTS.find(([k]) => k === key)?.[1] ?? 0;
  return Array.from({ length: Math.min(n, 40) }, (_, i) => ({
    name: `${key}-${i}.jpg`, path: `${CAMERA}/${key}-${i}.jpg`, is_dir: false, size: 2_400_000 + ((i * 7) % 11) * 310_000, modified: Date.now() - i * 86_400_000 * 3,
  }));
}
const PHONE = "/storage/emulated/0";
const WA = `${PHONE}/Android/media/com.whatsapp/WhatsApp/Media`;
const ago = (days: number) => Date.now() - days * 86_400_000;
const chat = (path: string, size: number, days: number): T.StoredFile => ({ path, name: path.split("/").pop()!, size, modifiedMs: ago(days) });
/** Free up's old chat files: statuses, sent and received, some too new to list. */
const CHAT_FILES = {
  whatsapp: [
    chat(`${WA}/.Statuses/4f2a91c0d.mp4`, 14 * MB, 240), chat(`${WA}/.Statuses/9be1c55a0.jpg`, 0.4 * MB, 260),
    chat(`${WA}/WhatsApp Video/Sent/VID-20250611-WA0007.mp4`, 48 * MB, 560), chat(`${WA}/WhatsApp Images/Sent/IMG-20250302-WA0012.jpg`, 1.8 * MB, 660),
    chat(`${WA}/WhatsApp Video/VID-20250418-WA0003.mp4`, 92 * MB, 610), chat(`${WA}/WhatsApp Documents/Lease agreement.pdf`, 2.1 * MB, 410),
    chat(`${WA}/WhatsApp Images/IMG-20250901-WA0044.jpg`, 2.6 * MB, 480), chat(`${WA}/WhatsApp Voice Notes/202536/PTT-20250902-WA0001.opus`, 0.3 * MB, 470),
    chat(`${WA}/WhatsApp Images/IMG-20261220-WA0002.jpg`, 3 * MB, 7),
  ],
  business: [] as T.StoredFile[],
  telegram: [chat(`${PHONE}/Telegram/Telegram Video/4_5872.mp4`, 130 * MB, 330), chat(`${PHONE}/Download/Telegram/slides.pdf`, 6 * MB, 300)],
  signal: [] as T.StoredFile[],
  downloads: [chat(`${PHONE}/Download/Telegram/slides.pdf`, 6 * MB, 300), chat(`${PHONE}/Download/android-studio.dmg`, 1.2 * GB, 400), chat(`${PHONE}/Download/boarding-pass.pdf`, 0.2 * MB, 200)],
};
const dir = (path: string, name: string): T.Entry => ({ name, path: `${path}/${name}`.replace(":/", ":"), is_dir: true, size: 0, modified: null });
const file = (path: string, name: string, size: number): T.Entry => ({ name, path: `${path}/${name}`.replace(":/", ":"), is_dir: false, size, modified: null });
const TREE: Record<string, T.Entry[]> = {
  "Area51:": [dir("Area51:", "Media"), dir("Area51:", "Phone"), dir("Area51:", "Backups")],
  "Area51:Media": [dir("Area51:Media", "2026"), dir("Area51:Media", "2025"), file("Area51:Media", "wedding-final.mov", 18 * GB), file("Area51:Media", "backup-old.zip", 9 * GB), file("Area51:Media", "IMG_4411.HEIC", 3_400_000)],
  "Area51:Phone": [],
};
// The phone's own storage, a little of it.
const SD = "/storage/emulated/0";
const day = (n: number) => Date.UTC(2026, 10, 3, 9, 12) - n * 86_400_000;
const at = (path: string, name: string, size: number, ago: number, isDir = false): T.Entry => ({ name, path: `${path}/${name}`, is_dir: isDir, size, modified: day(ago) });
Object.assign(TREE, {
  [SD]: [at(SD, "DCIM", 0, 1, true), at(SD, "Download", 0, 2, true), at(SD, "Pictures", 0, 9, true), at(SD, "Music", 0, 40, true), at(SD, "Documents", 0, 20, true)],
  [`${SD}/DCIM`]: [at(`${SD}/DCIM`, "Camera", 0, 1, true), at(`${SD}/DCIM`, "Screenshots", 0, 1, true)],
  [`${SD}/DCIM/Camera`]: [
    at(`${SD}/DCIM/Camera`, "IMG_20261102_0912.jpg", 4_400_000, 1), at(`${SD}/DCIM/Camera`, "IMG_20261102_0910.jpg", 4_100_000, 1),
    at(`${SD}/DCIM/Camera`, "VID_20261101_1840.mp4", 222_000_000, 2), at(`${SD}/DCIM/Camera`, "IMG_20261031_1204.jpg", 3_700_000, 3),
    at(`${SD}/DCIM/Camera`, "IMG_20261031_1201.jpg", 4_200_000, 3), at(`${SD}/DCIM/Camera`, "VID_20261030_2112.mp4", 100_000_000, 4),
    at(`${SD}/DCIM/Camera`, "Trip", 0, 5, true),
  ],
});
const SHOP_CAMERA: T.Entry[] = Array.from({ length: 17 }, (_, i) => {
  const video = i % 6 === 4;
  const taken = day(Math.floor(i / 3)) + ((i * 97) % 480) * 60_000;
  const stamp = new Date(taken).toISOString();
  const name = `${video ? "VID" : "IMG"}_${stamp.slice(0, 10).replaceAll("-", "")}_${stamp.slice(11, 16).replace(":", "")}.${video ? "mp4" : "jpg"}`;
  return { ...at(`${SD}/DCIM/Camera`, name, video ? 84_000_000 + i * 9_000_000 : 3_100_000 + ((i * 7) % 11) * 210_000, 0), modified: taken };
});
if (shop) TREE[`${SD}/DCIM/Camera`] = SHOP_CAMERA;
TREE["Area51:Photos"] = [dir("Area51:Photos", "2026"), dir("Area51:Photos", "2025"), dir("Area51:Photos", "Phone")];
TREE["Area51:"]!.push(dir("Area51:", "Photos"));
const VOLUMES: T.Volume[] = [
  { label: "Internal storage", path: SD, total: 128 * GB, free: 61 * GB, removable: false },
  { label: "SD card", path: "/storage/1A2B-3C4D", total: 64 * GB, free: 22 * GB, removable: true },
];
TREE["/storage/1A2B-3C4D"] = [at("/storage/1A2B-3C4D", "Movies", 0, 30, true)];
TREE[`${SD}/Download`] = [
  at(`${SD}/Download`, "Invoice-March-2026.pdf", 182_000, 34), at(`${SD}/Download`, "invoice_april_2026.pdf", 176_000, 4),
  at(`${SD}/Download`, "boarding-pass.pdf", 96_000, 12), at(`${SD}/Download`, "Lease agreement.docx", 412_000, 60),
  at(`${SD}/Download`, "Dog walking rota.pdf", 64_000, 6),
];
TREE[`${SD}/Documents`] = [
  at(`${SD}/Documents`, "Invoices", 0, 4, true), at(`${SD}/Documents`, "MyInvoiceTemplate.xlsx", 58_000, 120), at(`${SD}/Documents`, "Tax 2025.pdf", 1_200_000, 70),
];
TREE[`${SD}/Documents/Invoices`] = [at(`${SD}/Documents/Invoices`, "invoice-0042.pdf", 140_000, 9), at(`${SD}/Documents/Invoices`, "invoice-0041.pdf", 138_000, 40)];
/** What search finds in the fake phone: every typed word starting a word in
 *  the name, as the real index matches. */
function findNames(query: string): T.Matches {
  const terms = query.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const wordsOf = (name: string) => name.replace(/([a-z])([A-Z])/g, "$1 $2").replace(/(\d)(\D)|(\D)(\d)/g, "$1$3 $2$4").toLowerCase().split(/[^\p{L}\p{N}]+/u);
  const all = Object.entries(TREE).filter(([k]) => k.startsWith("/storage")).flatMap(([, list]) => list);
  const entries = terms.length ? all.filter((e) => terms.every((t) => wordsOf(e.name).some((w) => w.startsWith(t)) || e.name.toLowerCase().startsWith(t))) : [];
  if (!smartNow.on || !terms.length) return { total: entries.length, entries };
  // Smart search on: files whose read words match too, with the words
  // around the match, each matched word marked as the engine marks it.
  const named = new Set(entries.map((e) => e.path));
  const starts = (w: string) => terms.some((t) => w.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "").startsWith(t));
  for (const [path, text] of Object.entries(READ_WORDS)) {
    const words = text.split(/\s+/);
    if (named.has(path) || !terms.every((t) => words.some((w) => w.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "").startsWith(t)))) continue;
    const first = Math.max(0, words.findIndex(starts) - 4);
    const shown = words.slice(first, first + 12).map((w) => (starts(w) ? `\u0002${w}\u0003` : w)).join(" ");
    const entry = all.find((e) => e.path === path);
    if (entry) entries.push({ ...entry, snippet: `${first ? "…" : ""}${shown}${first + 12 < words.length ? "…" : ""}` });
  }
  return { total: entries.length, entries };
}
/** What smart search has read from a few files on the fake phone. */
const READ_WORDS: Record<string, string> = {
  [`${SD}/DCIM/Camera/IMG_20261102_0912.jpg`]: "THE CORNER CAFE 14 Allen Avenue Ikeja Flat white 2,400 Croissant 1,800 Total 4,200 Thank you",
  [`${SD}/DCIM/Camera/IMG_20261031_1204.jpg`]: "Gate closes 20 minutes before departure Boarding 11:40 Seat 14C",
  [`${SD}/Download/Lease agreement.docx`]: "This lease is made between the landlord and the tenant for the flat at 3 Bourdillon Road, Ikoyi. Rent is due on the first of each month.",
  [`${SD}/Documents/Tax 2025.pdf`]: "Annual tax return 2025 Total income Allowances Rent relief claimed Tax due",
};
const indexReading = params.get("index") === "reading";
/** The storage map's fake phone: a few big folders at the top, DCIM inside,
 *  and made-up years anywhere else. */
const MAP_KIDS: Record<string, [string, number, T.FileKind][]> = {
  [SD]: [
    ["DCIM", 31, "image"], ["Android", 9.4, "video"], ["Movies", 6.2, "video"], ["Download", 4.1, "archive"],
    ["Pictures", 2.4, "image"], ["Music", 2.2, "audio"], ["WhatsApp", 1.1, "image"], ["Documents", 0.9, "document"],
    ["Telegram", 0.6, "video"], ["Podcasts", 0.4, "audio"], ["Recordings", 0.2, "audio"], ["Notifications", 0.05, "audio"],
  ],
  [`${SD}/DCIM`]: [["Camera", 29.2, "image"], ["Screenshots", 1.3, "image"], [".thumbnails", 0.5, "image"]],
};
function mapOf(path: string): T.FolderMap {
  const block = (name: string, where: string, gb: number, kind: T.FileKind): T.MapBlock => {
    const bytes = Math.round(gb * GB);
    return { name, path: where, bytes, files: Math.max(1, Math.round(gb * 310)), mostly: kind, kinds: [[kind, Math.round(bytes * 0.86)], ["other", bytes - Math.round(bytes * 0.86)]] };
  };
  const kids = MAP_KIDS[path] ?? [["2026", 3.1, "image"], ["2025", 2.2, "image"], ["2024", 1.4, "video"], ["Edits", 0.3, "image"]];
  const folders = kids.map(([n, gb, k]) => block(n, `${path}/${n}`, gb, k));
  const loose = block("", path, 0.03, "document");
  const rest = block("", path, path === SD ? 0.12 : 0, "other");
  const all = [...folders, loose, rest];
  const total = { ...block("", path, 0, "image"), bytes: all.reduce((n, b) => n + b.bytes, 0), files: all.reduce((n, b) => n + b.files, 0) };
  total.kinds = [["image", Math.round(total.bytes * 0.55)], ["video", Math.round(total.bytes * 0.3)], ["audio", Math.round(total.bytes * 0.06)], ["archive", Math.round(total.bytes * 0.05)], ["document", Math.round(total.bytes * 0.02)], ["other", Math.round(total.bytes * 0.02)]];
  return { total, folders, loose, rest, rest_count: path === SD ? 14 : 0 };
}
const tally = (gb: number, count: number): T.Tally => ({ count, bytes: Math.round(gb * GB) });
let filesAccess: T.PhotoAccess = params.get("files") === "ask" ? "ask" : "full";

/** Findings: a spread over three years, a favourite among them. */
const FINDINGS: T.PhotoAsset[] = [2026, 2025, 2024].flatMap((year, y) =>
  Array.from({ length: [9, 7, 4][y]! }, (_, i) => ({
    id: `content://media/${year}/${i}`, name: `${i % 3 ? "IMG" : "VID"}_${year}07${String(12 - i).padStart(2, "0")}_09${String(i).padStart(2, "0")}.${i % 3 ? "jpg" : "mp4"}`,
    size: i % 3 ? 4_300_000 : 1_800_000_000, takenMs: Date.UTC(year, 6, 12 - i, shop ? 9 + ((i * 5) % 9) : 0, shop ? (i * 23) % 60 : 0), year, kind: (i % 3 ? "photo" : "video") as T.PhotoAsset["kind"], favourite: year === 2026 && i === 2,
  })));

/** A pasted transfer, played out as the engine's events. */
function playTransfer(req: T.TransferRequest) {
  const names = req.legs.flatMap((l) => l.names);
  const files = names.map((n) => ({ path: n, size: n.endsWith(".mp4") ? 200_000_000 : 4_000_000 }));
  const how = params.get("move") ?? "run";
  const job = { id: 7, name: null, source: req.legs[0]!.source, destination: req.legs[0]!.destination, exchange: false, removes_originals: req.source_policy === "delete", files: files.length, bytes: 0 };
  setTimeout(async () => {
    await emit("transfer://job", job);
    await emit("transfer://planned", files);
    const finish = how === "run" ? Math.ceil(files.length / 2) : how === "paused" ? 1 : files.length;
    // `?fail`: the second file fails. As in the engine, its reason comes in
    // the run's summary, not on the file's own event.
    for (const [i, f] of files.slice(0, finish).entries()) {
      await emit("transfer://started", { path: f.path, size: f.size });
      const failed = params.has("fail") && i === 1;
      await emit("transfer://finished", { path: f.path, outcome: failed ? "failed" : "transferred", detail: null });
    }
    if (how === "run" && files[finish]) {
      await emit("transfer://started", { path: files[finish].path, size: files[finish].size });
      await emit("transfer://advanced", { path: files[finish].path, done: files[finish].size / 3, total: files[finish].size });
      if (params.has("identical")) await emit("transfer://identical", { path: files[finish].path, size: files[finish].size });
      // `?wait`: the Wi-Fi dropped, and the copy waits for the NAS to answer.
      if (params.has("wait")) await emit("transfer://waiting", { job: 7, since: Date.now() - 40_000 });
    }
    if (how !== "run") {
      await emit("transfer://done", { job: 7, transferred: finish, already_present: 0, skipped: 0, quarantined: 0, failed: 0, bytes: 0, recovered: 0, pruned: 0, cancelled: how === "paused", destination_lost: false, failures: params.has("fail") && files[1] ? [{ path: files[1].path, reason: "the server closed the connection part-way" }] : [] });
    }
  }, 30);
}

/** `?busy`: a long Move at a real phone's pace, every event the engine sends. */
function playBusy() {
  const files = Array.from({ length: 400 }, (_, i) => {
    const video = i % 23 === 7;
    return { path: `Camera/${video ? "VID" : "IMG"}_20261102_${String(1000 + i)}.${video ? "mp4" : "jpg"}`, size: video ? 90_000_000 + (i % 5) * 20_000_000 : 2_500_000 + (i % 7) * 600_000 };
  });
  const job = { id: 7, name: null, source: `${SD}/DCIM`, destination: "Area51:Photos", exchange: false, removes_originals: true, files: files.length, bytes: 0 };
  // About 30 MB/s, events every 50 ms, as the engine paces them.
  const PACE = 30_000_000 / 20;
  const tick = () => new Promise((r) => setTimeout(r, 50));
  setTimeout(async () => {
    await emit("transfer://job", job);
    await emit("transfer://planned", files);
    for (const f of files) {
      await emit("transfer://started", { path: f.path, size: f.size });
      for (let done = 0; done < f.size; done += PACE) {
        await emit("transfer://advanced", { path: f.path, done: Math.min(done, f.size), total: f.size });
        await tick();
      }
      for (let read = 0; read < f.size; read += PACE * 3) {
        await emit("transfer://checking", { path: f.path, done: f.size, total: read });
        await tick();
      }
      await emit("transfer://finished", { path: f.path, outcome: "transferred", detail: null });
    }
  }, 30);
}

const parentOf = (p: string) => (p.endsWith(":") ? null : p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : p.slice(0, p.indexOf(":") + 1));

/** For the store, the NAS is called NAS on the way out, and back on the way in. */
const swap = <V,>(value: V, pairs: [string, string][]): V =>
  value === undefined ? value : JSON.parse(pairs.reduce((text, [from, to]) => text.replaceAll(from, to), JSON.stringify(value)));
const SHOWN: [string, string][] = [["Area51", "NAS"], ["area51.local", "nas.local"], ["PlexMediaServer", "Home"]];

mockIPC(async (cmd, args) => {
  if (!shop) return answer(cmd, args as Record<string, unknown>);
  return swap(await answer(cmd, swap(args as Record<string, unknown>, [["NAS:", "Area51:"], ['"NAS"', '"Area51"']])), SHOWN);
}, { shouldMockEvents: true });

function answer(cmd: string, a: Record<string, unknown>): unknown {
  switch (cmd) {
    case "list_connections": return saved;
    case "browse": {
      const path = String(a.path);
      const listing = { path, parent: parentOf(path), entries: TREE[path] ?? [] } satisfies T.Listing;
      const slow = Number(params.get("slow") ?? 0);
      return slow ? new Promise((done) => setTimeout(() => done(listing), slow)) : listing;
    }
    case "volumes": return VOLUMES;
    case "index_state": case "index_refresh": return { files: indexReading ? 0 : 248_113, building: indexReading, read: indexReading ? 42_000 : 0, words: smartNow.on, looks: smartNow.on && smartNow.looks } satisfies T.IndexState;
    case "map_folder": return mapOf(String(a.path));
    case "find_names": return findNames(indexReading ? "" : String(a.query));
    case "find_looks": return findLooks(String(a.query));
    case "photo_groups": return smartNow.on && smartNow.looks ? GROUP_COUNTS.map(([key, count]) => ({ key, count, cover: `${CAMERA}/${key}-0.jpg` })) satisfies T.PhotoGroup[] : [];
    case "photo_group": return groupPhotos(a.key as T.PhotoGroupKey);
    case "plugin:photos|files_access": return filesAccess;
    case "plugin:photos|ask_files": filesAccess = "full"; return filesAccess;
    case "plugin:photos|categories":
      return { images: tally(12.4, 4120), videos: tally(31, 212), audio: tally(2.2, 480), documents: tally(0.84, 96), downloads: tally(4.1, 318), screenshots: tally(1.3, 840), large: tally(21, 38), archives: tally(9.6, 14),
        whatsapp: tally(6.8, 2210), business: tally(0, 0), telegram: tally(1.9, 312), signal: tally(0.2, 41) } satisfies T.Categories;
    case "plugin:photos|category_files": {
      if (String(a.category) in CHAT_FILES) return CHAT_FILES[String(a.category) as keyof typeof CHAT_FILES];
      const all = (TREE[`${SD}/DCIM/Camera`] ?? []).filter((e) => !e.is_dir).map((e) => ({ path: e.path, name: e.name, size: e.size, modifiedMs: e.modified ?? 0 })) satisfies T.StoredFile[];
      return typeof a.first === "number" ? all.slice(0, a.first) : all;
    }
    case "plugin:photos|open": case "plugin:photos|share": case "plugin:photos|visit": case "plugin:photos|bars": return null;
    case "plugin:app|version": return "1.0.0";
    case "free_up_findings": return FINDINGS;
    case "make_folder": return `${String(a.inside)}/${String(a.called)}`;
    case "rename_entry": return String(a.path);
    case "delete_entries": return (a.paths as string[]).length;
    case "clear_files": {
      gate();
      const doomed = new Set(a.paths as string[]);
      let bytes = 0;
      for (const list of Object.values(CHAT_FILES)) {
        for (const f of list) if (doomed.has(f.path)) bytes += f.size;
        list.splice(0, list.length, ...list.filter((f) => !doomed.has(f.path)));
      }
      return { removed: doomed.size, bytes, failed: 0, problem: null } satisfies T.ClearedFiles;
    }
    case "smart_state": return smartNow;
    case "smart_switch":
      smartNow = { ...smartNow, on: Boolean(a.on), paused: false, doing: a.on ? "reading" : "idle", kept: false, problem: null, bytes: a.on ? 0 : TEXT_READER + 2_900_000 };
      return smartNow;
    case "smart_wifi_only": smartNow = { ...smartNow, wifiOnly: Boolean(a.on) }; return smartNow;
    case "smart_build": smartNow = { ...smartNow, paused: false, doing: "reading", kept: true, problem: null }; return smartNow;
    case "smart_pause": smartNow = { ...smartNow, paused: true, doing: "idle", kept: false }; return smartNow;
    case "smart_remove": smartNow = { ...smartNow, got: 0, done: 0, bytes: 0, looksGot: 0 }; return smartNow;
    case "smart_looks":
      smartNow = { ...smartNow, looks: Boolean(a.on), doing: a.on && smartNow.looksGot < PHOTO_MODEL ? "fetching" : smartNow.doing, fetchingLooks: Boolean(a.on) && smartNow.looksGot < PHOTO_MODEL };
      return smartNow;
    case "smart_remove_looks": smartNow = { ...smartNow, looksGot: 0 }; return smartNow;
    case "transfer_queue": return { running: null, waiting: [] } satisfies T.QueueView;
    // `?stranded`: a copy the phone closed Tungstate on, part-way.
    case "interrupted":
      return params.has("stranded")
        ? [{ link: "browser-1-0", source: "/storage/emulated/0/DCIM/Camera", destination: "Area51 › Photos", files: 166, bytes: 3_400_000_000, names: ["IMG_2041.jpg"], removes_originals: false }] satisfies T.InterruptedRun[]
        : [];
    case "transfer_ledger": return { job: null, rows: [], waiting: null, ended: null } satisfies T.LedgerView;
    case "cancel_run": return null;
    case "resolve_identical": return null;
    case "unlock_status": return unlockView();
    case "start_trial": standing = { state: "trial", endsMs: Date.now() + 86_400_000 }; return unlockView();
    case "buy_tungstate": case "restore_purchases":
      if (params.get("store") === "down") throw "[NetworkError] - Error performing request.";
      if (cmd === "buy_tungstate" || params.get("store") !== "nothing") standing = { state: "owned" };
      return unlockView();
    case "start_transfer": gate(); playTransfer(a.request as T.TransferRequest); return { started: true, waiting: 0, job: 7 } satisfies T.Accepted;
    case "settings_problems": return [];
    case "settings_folders": return FTP_TREE[String(a.path)] ?? [];
    case "test_settings": return { entries: 3, root: "PlexMediaServer", names: ["Media", "Phone", "Backups"], accepts_files: true, server: null } satisfies T.Probe;
    case "add_connection": {
      const f = a.form as T.ConnectionForm;
      saved = [...saved, { ...area51, ...f, place: `${f.host} › ${f.root}`, last_check: null } as T.Connection];
      return null;
    }
    // The photo library: `?photos=ask|denied|limited`, full by default.
    case "plugin:photos|access": return photoAccess;
    case "plugin:photos|ask": photoAccess = "full"; return photoAccess;
    case "plugin:photos|summary": {
      const f = a.filter as T.PhotoFilter;
      // Fewer and smaller the narrower the filter, so the screens visibly respond.
      const scale = (f.kind === "videos" ? 0.6 : f.kind === "screenshots" ? 0.03 : 1) * (f.olderThanDays === 0 ? 1.3 : f.olderThanDays >= 365 ? 0.55 : 1);
      const year = (y: number, count: number, gb: number) => ({ year: y, count: Math.round(count * scale), bytes: Math.round(gb * scale * GB) });
      return { years: [year(2026, 1204, 14.2), year(2025, 1688, 19.6), year(2024, 322, 7.4)], favourites: { count: 96, bytes: Math.round(2.1 * GB) } } satisfies T.PhotoSummary;
    }
    // A Free up run, part-way through 41 GB. Late enough that the screen has
    // a pace to work out the time left from.
    case "free_up_start": {
      gate();
      const ending = params.get("run");
      setTimeout(() => void emit("freeup://progress", { done: 1448, checked: 1448, count: 3214, bytes: Math.round(18.4 * GB), total: 41 * GB, current: "IMG_4471.HEIC" } satisfies T.FreeUpTick), ending ? 50 : 5200);
      const ran = (checked: number, gb: number, extra: Partial<T.FreeUpRan> = {}): T.FreeUpRan => ({ checked, checked_bytes: Math.round(gb * GB), kept: 3214 - checked, stopped: false, problem: null, reason: checked < 3214 ? "IMG_0412.HEIC: the photo library would not open it" : null, ...extra });
      const end = { done: ran(3214, 41), kept: ran(3190, 40.6), lost: ran(0, 0, { problem: "Could not reach Area51: the connection went away part-way, so the run stopped", reason: null }), none: ran(0, 0) }[ending ?? ""];
      if (end) {
        checked = end.checked;
        setTimeout(() => void emit("freeup://done", end), 100);
      }
      return null;
    }
    // A photo tools run on twelve camera photos.
    case "photo_tools_start": {
      gate();
      const how = params.get("tools") ?? "ask";
      setTimeout(() => void emit("tools://progress", { done: 1, count: 12, current: "IMG_20261102_0910.jpg", saved: 2_900_000 } satisfies T.ToolsTick), 30);
      if (how === "ask") setTimeout(() => void emit("tools://ask", { original: "IMG_20261102_0912.jpg", made: "IMG_20261102_0912 (smaller).jpg", before: 4_400_000, after: 1_700_000, left: 11 } satisfies T.ToolsAsk), 80);
      if (how === "done" || how === "stopped") setTimeout(() => void emit("tools://done", toolsRan(how === "stopped" ? { made: 4, stopped: true, toReplace: 0 } : { toReplace: 0 })), 80);
      return null;
    }
    case "photo_tools_answer": {
      const choice = a.choice as T.ToolsChoice;
      setTimeout(() => void emit("tools://done", toolsRan({ toReplace: choice.replace ? (choice.all ? 10 : 1) : 0 })), 60);
      return null;
    }
    case "photo_tools_stop":
      setTimeout(() => void emit("tools://done", toolsRan({ made: 4, stopped: true, toReplace: 0 })), 40);
      return null;
    case "photo_tools_status":
      return { running: false, asking: null, tick: { done: 0, count: 0, current: "", saved: 0 }, ended: null } satisfies T.ToolsStatus;
    case "photo_tools_replace":
      return { count: 10, kept: 0, supported: true } satisfies T.ToolsReplaced;
    case "free_up_stop":
      checked = 1448;
      setTimeout(() => void emit("freeup://done", { checked, checked_bytes: Math.round(18.4 * GB), kept: 1766, stopped: true, problem: null, reason: null } satisfies T.FreeUpRan), 50);
      return null;
    case "free_up_clear": {
      const answer = params.get("clear");
      if (answer === "wait") return new Promise(() => {});
      return { removed: answer === "no" || answer === "old" ? 0 : checked, supported: answer !== "old" } satisfies T.Removed;
    }
    // Discovery: Area51 announces itself; another box only answers a knock.
    case "discover": {
      const found: T.FoundServer[] = [
        { address: "192.168.31.71", name: "Area51", host: "Area51.local", offers: [{ kind: "ftp", port: 21 }, { kind: "smb", port: 445 }] },
        { address: "192.168.31.40", name: shop ? "Office" : null, host: null, offers: [{ kind: "smb", port: 445 }] },
        ...(shop ? [
          { address: "192.168.31.52", name: "Studio", host: "studio.local", offers: [{ kind: "sftp" as const, port: 22 }] },
          { address: "192.168.31.64", name: "Media box", host: "media.local", offers: [{ kind: "webdav" as const, port: 80 }] },
        ] : []),
      ];
      setTimeout(() => found.forEach((f) => void emit("discover://found", shop ? swap(f, SHOWN) : f)), 20);
      return found;
    }
    case "connection_shares": return ["Backup", "homes", "Media", "Photos"];
    case "fetch_copy": return "/data/cache/opened/x/file";
    // The store's pictures have no status bar to keep clear of (all zeros reads as "not known").
    case "plugin:photos|insets": if (shop) return { top: 4, bottom: 1 }; throw new Error("not a phone");
    // Duplicates: two groups in the camera folder.
    case "past_cleanups": case "past_tidies": case "recent_scans": return [];
    case "duplicate_action": return null;
    case "clear_duplicates": gate(); return { plan: 3, files: 3, bytes: 104_000_000, reversible: true };
    case "tidy_folder": gate(); return { moved: 1204, skipped: 0, failed: 0, already_tidy: false } satisfies T.TidyDone;
    case "find_duplicates": {
      const cam = `${SD}/DCIM/Camera`;
      const copy = (path: string, keep: boolean, size = 4_400_000) => ({ path: path.replace(`${String(a.target)}/`, ""), name: path.split("/").pop()!, size, mtime: null, keep, alike: null, thumb: null });
      return {
        root: String(a.target), files: 412, extra_files: 3, reclaimable: 9_000_000, unsure: 0, networked: false, can_trash: false, looked_alike: true, online_only: 0, linked: [], unchecked: [],
        rows: [
          { id: "a", kind: "pictures", claim: "identical", folder: false, reclaimable: 8_800_000, sure: true, files: 0, copies: [copy(`${cam}/IMG_20261102_0912.jpg`, true), copy(`${SD}/Download/IMG_20261102_0912.jpg`, false), copy(`${SD}/Pictures/IMG_20261102_0912.jpg`, false)] },
          { id: "b", kind: "video", claim: "identical", folder: false, reclaimable: 100_000_000, sure: true, files: 0, copies: [copy(`${cam}/VID_20261030_2112.mp4`, true, 100_000_000), copy(`${SD}/Movies/VID_20261030_2112.mp4`, false, 100_000_000)] },
        ],
      };
    }
    // Organise: Download has no rules yet; three layouts tried on paper.
    case "folder_has_rules": return false;
    case "compare_folder": return [
      { name: "downloads", summary: "By year, then by the app it came from, then by kind", loads: true, settles: true, files: 1204, of: 1310, bytes: 4 * GB, created: 23, removed: 0, example: { from: "Download/IMG-20260411-WA0003.jpg", to: "2026/WhatsApp/Images/jpg/IMG-20260411-WA0003.jpg" } },
      { name: "by-type", summary: "By kind, then by file type", loads: true, settles: true, files: 1204, of: 1310, bytes: 4 * GB, created: 9, removed: 0, example: { from: "Download/report.pdf", to: "Documents/pdf/report.pdf" } },
      ...(smartNow.on && smartNow.looks
        ? [{ name: "by-content", summary: "Sort photos by what they show", loads: true, settles: true, files: 846, of: 1310, bytes: 2 * GB, created: 6, removed: 0, example: { from: "Download/IMG_20260411_1203.jpg", to: "Pets/IMG_20260411_1203.jpg" } }]
        : []),
    ];
    case "govern_folder": case "give_rules": return null;
    case "folder_preview": return {
      folder: "Download", before: [], after: [], left_alone: [], files: 1204, of: 1310, bytes: 4 * GB, large: false, settles: true, waiting: 0, longest_wait: 0, tidy: true, undoable: null, copies: null, online_only: 0,
      moves: [
        ...Array.from({ length: 312 }, (_, i) => ({ from: `x${i}.jpg`, to: `2026/WhatsApp/Images/jpg/x${i}.jpg`, why: "" })),
        ...Array.from({ length: 188 }, (_, i) => ({ from: `r${i}.pdf`, to: `2026/Documents/pdf/r${i}.pdf`, why: "" })),
        ...Array.from({ length: 96 }, (_, i) => ({ from: `v${i}.mp4`, to: `2025/Videos/mp4/v${i}.mp4`, why: "" })),
        // The store's picture of it fills the screen.
        ...(shop ? [["2026/Telegram/Videos/mp4", 164], ["2026/Screenshots/png", 131], ["2025/WhatsApp/Images/jpg", 118], ["2025/Documents/docx", 74], ["2025/Archives/zip", 52], ["2024/Music/mp3", 69]] as const : []).flatMap(([to, n]) =>
          Array.from({ length: n }, (_, i) => ({ from: `${to}-${i}`, to: `${to}/${i}`, why: "" }))),
      ],
    };
    default: throw new Error(`phone mock has no answer for ${cmd}`);
  }
}

// Headless Chrome will not make a window narrower than 500px, so the app is
// held to a phone's 390 points here and the shot is cropped to it.
const app = document.getElementById("app")!;
app.style.width = "390px";
app.style.height = `${params.get("tall") ?? 844}px`;
// Makes #app the box that `position: fixed` sheets are placed in, as the
// phone's screen is; otherwise they span the 500px window and are cropped.
app.style.transform = "translateZ(0)";

if (params.has("busy")) {
  useClipboard().follow({ job: 7, op: "move", what: "400 items", to: "Photos", destination: "Area51:Photos", paths: [`${SD}/DCIM/Camera`] });
  playBusy();
}

const tab = params.get("tab") as Tab | null;
if (tab) usePhoneNav().go(tab);
const opening = params.get("open");
if (opening)
  useWindows().go(
    opening.startsWith("category:") ? { kind: "category", category: opening.slice(9) as T.Category }
    : opening.startsWith("group:") ? { kind: "group", group: opening.slice(6) as T.PhotoGroupKey }
    : opening.startsWith("map:") ? { kind: "map", path: opening.slice(4) }
    : { kind: "folder", path: opening },
  );
// `?view=list|detailed|tiles`.
const view = params.get("view");
if (view === "list" || view === "detailed" || view === "tiles") useWindows().setView(view);
// `?second=PATH`: a second window open there, with the first still in front.
const second = params.get("second");
if (second) {
  useWindows().second({ kind: "folder", path: second });
  useWindows().switchTo(0);
}
// `?find=WORDS`: a search for them, `?find=` an empty one; `?index=reading`
// while the name index is still being read.
const searched = params.get("find");
if (searched !== null) useWindows().go({ kind: "search", query: searched });
// `?tabs=PATH|PATH…`: more tabs, each opened as a storage or connection is.
for (const path of (params.get("tabs") ?? "").split("|").filter(Boolean)) useWindows().openTab({ kind: "folder", path });
createApp(PhoneApp).mount("#app");

const settle = () => new Promise((r) => setTimeout(r, 120));
// Waits for the button rather than a fixed time: the NAS list arrives after
// mount, and a tap sent before it exists photographs the wrong screen.
async function find(label: string): Promise<HTMLButtonElement | undefined> {
  for (let i = 0; i < 40; i++) {
    // By its words, or by its name for one that is only an icon (⋯).
    // On screen and ready: a tab left behind keeps its buttons in the page.
    const hit = Array.from(document.querySelectorAll("button")).filter((b) => !b.disabled && b.getClientRects().length > 0).find((b) => b.getAttribute("aria-label") === label || b.textContent?.includes(label));
    if (hit) return hit;
    await settle();
  }
}
// `?hold=Name|Name` long-presses rows, as a finger would to start ticking.
for (const label of (params.get("hold") ?? "").split("|").filter(Boolean)) {
  const hit = await find(label);
  if (!hit) { document.title = `no row "${label}"`; break; }
  // A finger always presses before it lifts; the press is what tells a tap
  // after a long-press apart from the long-press's own lift.
  hit.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
  hit.dispatchEvent(new PointerEvent("pointerup", { bubbles: true }));
  if (document.querySelector(".check")) hit.click();
  else hit.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
  await settle();
}
for (const label of (params.get("press") ?? "").split("|").filter(Boolean)) {
  const hit = await find(label);
  if (!hit) { document.title = `no button "${label}"`; break; }
  hit.click();
  await settle();
}
await settle();
document.documentElement.dataset.ready = "1";

/** How the mock's photo tools run ends: ten of twelve made, two already small. */
function toolsRan(extra: Partial<T.ToolsRan>): T.ToolsRan {
  return { made: 10, saved: 27_400_000, skipped: { "already-small": 2 }, failed: 0, problem: null, toReplace: 0, stopped: false, first: null, ...extra };
}
