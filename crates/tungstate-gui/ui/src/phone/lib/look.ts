// How a file or folder looks in a phone list: its pixel mark and the colour
// of its kind, the desktop's kind colours. One place, so every window and the
// Connections tab draw a file the same way.

import type { Category, PhotoGroupKey } from "../../engine/types";
import type { Art } from "../../lib/pixels";
import { kind } from "../../lib/format";
import { connectionOf, topOf, type Top } from "./paths";

const TINT: Record<string, string> = {
  Folder: "var(--raw-kind-folder)",
  Video: "var(--raw-kind-video)",
  Image: "var(--raw-kind-image)",
  "Raw image": "var(--raw-kind-image)",
  Audio: "var(--raw-kind-audio)",
  Archive: "var(--raw-kind-archive)",
  Document: "var(--raw-kind-doc)",
  Sheet: "var(--raw-kind-doc)",
};

const ART: Record<string, Art> = {
  Folder: "folder",
  Video: "video",
  Image: "photo",
  "Raw image": "photo",
  Audio: "music",
  Document: "doc",
  Sheet: "doc",
};

type Named = { is_dir: boolean; name: string };

export const tintOf = (e: Named): string => TINT[kind(e)] ?? "var(--tint-plain)";
export const artOf = (e: Named): Art => ART[kind(e)] ?? "file";

type CategoryLook = { id: Category; label: string; art: Art; tint: string };

/** Every category a window can list, with its mark and colour. */
export const CATEGORIES: CategoryLook[] = [
  { id: "images", label: "Images", art: "photo", tint: "var(--raw-kind-image)" },
  { id: "videos", label: "Videos", art: "video", tint: "var(--raw-kind-video)" },
  { id: "audio", label: "Music", art: "music", tint: "var(--raw-kind-audio)" },
  { id: "documents", label: "Documents", art: "doc", tint: "var(--raw-kind-doc)" },
  { id: "downloads", label: "Downloads", art: "download", tint: "var(--raw-kind-folder)" },
  { id: "screenshots", label: "Screenshots", art: "screenshot", tint: "var(--raw-kind-shot)" },
  { id: "large", label: "Large files", art: "large", tint: "var(--raw-kind-large)" },
  // Installer files (.apk) too: they are archives, and "Apps" read as the
  // apps installed on the phone.
  { id: "archives", label: "Archives", art: "archive", tint: "var(--raw-kind-archive)" },
  { id: "whatsapp", label: "WhatsApp", art: "chat", tint: "var(--raw-kind-chat)" },
  { id: "business", label: "WhatsApp Business", art: "chat", tint: "var(--raw-kind-chat)" },
  { id: "telegram", label: "Telegram", art: "chat", tint: "var(--raw-kind-chat)" },
  { id: "signal", label: "Signal", art: "chat", tint: "var(--raw-kind-chat)" },
];

/** The chat apps, which share one tile on Files home. */
export const CHATS: Category[] = ["whatsapp", "business", "telegram", "signal"];

/** Files home's grid, three across: each category, except that one tile
 *  stands for every chat app and opens a list of them. */
export const TILES: (CategoryLook | { id: "chats"; label: string; art: Art; tint: string })[] = [
  ...["images", "videos", "audio", "documents", "downloads", "screenshots"].map((id) => CATEGORIES.find((c) => c.id === id)!),
  { id: "chats", label: "Chat apps", art: "chat", tint: "var(--raw-kind-chat)" },
  ...["large", "archives"].map((id) => CATEGORIES.find((c) => c.id === id)!),
];

/** A place's mark on its colour square: a tab, a storage row, a connection. */
export interface Look {
  art: Art;
  tint: string;
  /** White ink, on the darker colours. */
  light: boolean;
}

export const HOME_LOOK: Look = { art: "home", tint: "var(--tint-home)", light: false };
export const PHONE_LOOK: Look = { art: "phone", tint: "var(--tint-home)", light: false };
export const CARD_LOOK: Look = { art: "sd", tint: "var(--tint-plain)", light: false };

/** Each kind of connection in a desktop section colour of its own, so two
 *  tabs showing a "Photos" on different places are told apart at a glance. */
const SCHEME_TINT: Record<string, string> = {
  smb: "var(--tint-connections)",
  sftp: "var(--tint-drain)",
  webdav: "var(--tint-folder)",
  ftp: "var(--tint-sync)",
  ftps: "var(--tint-sync)",
  s3: "var(--tint-dupes)",
};
export const connectionLook = (scheme: string | undefined): Look =>
  ({ art: "nas", tint: (scheme && SCHEME_TINT[scheme]) || "var(--tint-connections)", light: true });

/** The mark of whatever a folder is on: its connection's kind, a card, or
 *  this phone. */
export function folderLook(path: string, volumes: (Top & { removable: boolean })[], schemeOf: (connection: string) => string | undefined): Look {
  const conn = connectionOf(path);
  if (conn !== null) return connectionLook(schemeOf(conn));
  const top = topOf(path, volumes);
  return top && "removable" in top && top.removable ? CARD_LOOK : PHONE_LOOK;
}

export const CATEGORY_LABEL = Object.fromEntries(CATEGORIES.map((c) => [c.id, c.label])) as Record<Category, string>;

/** What each group of photos is called on screen. */
export const GROUP_LABEL: Record<PhotoGroupKey, string> = {
  people: "People",
  pets: "Pets",
  food: "Food",
  places: "Places",
  receipts: "Receipts",
  documents: "Documents",
};

const PICTURE = /\.(jpe?g|png|gif|webp|heic|heif|bmp|avif|tiff?)$/i;

/** A photo the viewer can show. */
export const isPicture = (name: string): boolean => PICTURE.test(name);

/** Every ending a preview can be made for, here and on a connection. Kept in
 *  step with `previews/peek.rs`, which makes them; an ending missing here is
 *  never asked for, and one missing there is asked for and refused. */
const PREVIEWED = new Set(
  [
    // pictures and camera RAW
    "jpg jpeg png gif webp heic heif bmp avif tif tiff",
    "dng cr2 cr3 nef nrw arw srf sr2 orf rw2 raf pef srw 3fr erf kdc mrw x3f svg",
    // video and sound
    "mp4 mov m4v mkv webm 3gp 3g2 avi ts mts m2ts mpg mpeg wmv flv ogv",
    "mp3 m4a m4b flac ogg oga opus wav aac wma aif aiff amr",
    // installers, documents and text
    "apk pdf epub cbz docx xlsx pptx odt ods odp odg pages key numbers",
    "txt md markdown csv tsv log json xml yaml yml toml ini cfg conf srt vtt ass ssa lrc nfo",
    "html htm css js mjs py rs java kt c h cpp hpp swift go sh sql gradle properties",
  ].flatMap((line) => line.split(" ")),
);

/** A file's ending, lower case, or "" for none. */
export const endingOf = (name: string): string => {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
};

/** Whether asking for a preview can come back with one. */
export function hasPicture(e: { name: string; is_dir: boolean; path: string }): boolean {
  return !e.is_dir && PREVIEWED.has(endingOf(e.name));
}

/** The badge a file's tile carries while it has no picture: its ending, as
 *  people say it ("ZIP", "PDF"), cut to fit. Nothing for a file without one. */
export const badgeOf = (e: Named): string => (e.is_dir ? "" : endingOf(e.name).slice(0, 4).toUpperCase());

const WORD: Record<string, string> = {
  Video: "video",
  Image: "picture",
  "Raw image": "RAW photo",
  Audio: "audio",
  Archive: "archive",
  Document: "document",
  Sheet: "spreadsheet",
  Project: "project",
};

/** Endings the shared kind list does not name, or names too broadly. */
const END_WORD: Record<string, string> = {
  apk: "app installer",
  epub: "book",
  cbz: "comic",
  pptx: "slides",
  ppt: "slides",
  key: "slides",
  odp: "slides",
  svg: "drawing",
  txt: "text",
  srt: "subtitles",
  vtt: "subtitles",
  ass: "subtitles",
};

/** What a file is, in words: "MP4 video", "NEF RAW photo", "ZIP archive". */
export function typeOf(e: Named): string {
  if (e.is_dir) return "Folder";
  const end = endingOf(e.name);
  if (!end) return "File";
  return `${end.toUpperCase()} ${END_WORD[end] ?? WORD[kind(e)] ?? "file"}`;
}
