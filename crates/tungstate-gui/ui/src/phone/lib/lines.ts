// The line icons the phone wears outside retro, one for each pixel mark it
// uses. Lucide's (ISC licence): drawn on one grid with one stroke, so thirty
// of them sit together the way hand-drawn ones would not.

import type { Component } from "vue";
import {
  Archive, Clipboard, Clock, Cloud, Copy, Download, Ellipsis, File, FileText, Folder, FolderInput, FolderPlus,
  FolderTree, Grid2x2, HardDriveUpload, House, Image, Info, Layers, LayoutDashboard, LayoutGrid, LayoutList, List,
  MemoryStick, MessageCircle, Music, PencilLine, Plug, Search, Server, Share2, SlidersHorizontal, Smartphone,
  Scan, Trash2, Video, Weight, Wifi, Minimize2, Scaling, ArrowRightLeft, MapPinOff,
} from "lucide-vue-next";
import type { Art } from "../../lib/pixels";

/** A mark with no line icon here keeps its pixels in every look. */
export const LINES: Partial<Record<Art, Component>> = {
  home: House,
  folder: Folder,
  drain: HardDriveUpload,
  dupes: Layers,
  organise: FolderTree,
  history: Clock,
  connections: Plug,
  settings: SlidersHorizontal,
  photo: Image,
  file: File,
  video: Video,
  music: Music,
  doc: FileText,
  download: Download,
  apps: LayoutGrid,
  screenshot: Scan,
  chat: MessageCircle,
  large: Weight,
  archive: Archive,
  map: LayoutDashboard,
  shrink: Minimize2,
  resize: Scaling,
  convert: ArrowRightLeft,
  location: MapPinOff,
  sd: MemoryStick,
  phone: Smartphone,
  nas: Server,
  cloud: Cloud,
  wifi: Wifi,
  search: Search,
  more: Ellipsis,
  copy: Copy,
  move: FolderInput,
  trash: Trash2,
  rename: PencilLine,
  share: Share2,
  "new-folder": FolderPlus,
  clipboard: Clipboard,
  list: List,
  detail: LayoutList,
  grid: Grid2x2,
  info: Info,
};
