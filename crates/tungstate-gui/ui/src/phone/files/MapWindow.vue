<!-- The storage map: a folder as blocks, each block a folder inside it, sized
     by the space it takes and coloured by what mostly fills it. Tap a block
     to look inside it, Back to come out; hold one for its details, to open it
     in Files, or to look for duplicates there. At a volume's top, one grey
     block is the space Android lets no file manager see: apps, their data,
     and the system. Sizes come from the name index (search.rs). -->
<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowRef, watch } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { search as finder } from "../../engine/commands";
import type { FileKind, FolderMap, IndexState, MapBlock } from "../../engine/types";
import { bytes, plural } from "../../lib/format";
import { useBack } from "../lib/back";
import { crumbs, nameOf, parentOf, topOf } from "../lib/paths";
import { squarify, type Box } from "../lib/treemap";
import { usePhoneNav } from "../nav";
import { useStorage } from "../state/useStorage";
import { useWindows } from "../state/useWindows";
import PButton from "../ui/PButton.vue";
import PLoadBar from "../ui/PLoadBar.vue";
import PSheet from "../ui/PSheet.vue";
import PTrouble from "../ui/PTrouble.vue";

const w = useWindows();
const store = useStorage();
const nav = usePhoneNav();

const path = computed(() => (w.win.value.place.kind === "map" ? w.win.value.place.path : ""));
const map = shallowRef<FolderMap | null>(null);
const loading = ref(false);
const trouble = ref<string | null>(null);
const index = ref<IndexState | null>(null);

let asked = 0;
async function load() {
  const mine = ++asked;
  loading.value = true;
  trouble.value = null;
  try {
    const got = await finder.map(path.value);
    if (mine === asked) map.value = got;
  } catch (e) {
    if (mine === asked) trouble.value = String(e);
  } finally {
    if (mine === asked) loading.value = false;
  }
}
watch(path, () => void load(), { immediate: true });

let unlisten: UnlistenFn | undefined;
onMounted(async () => {
  if (!store.volumes.value.length) void store.load();
  void finder.refresh().then((s) => (index.value = s), () => {});
  unlisten = await listen<IndexState>("index://progress", (e) => {
    const was = index.value;
    index.value = e.payload;
    // The first names, and the last: enough to draw, and the finished map.
    if (!e.payload.building || !was?.files) void load();
  });
});
onUnmounted(() => unlisten?.());

const top = computed(() => topOf(path.value, store.tops.value));
const atTop = computed(() => !!top.value && path.value.replace(/\/+$/, "") === top.value.path.replace(/\/+$/, ""));
const title = computed(() => (atTop.value ? top.value!.label : nameOf(path.value)));
const chips = computed(() => crumbs(path.value, store.tops.value));
const volume = computed(() => store.volumes.value.find((v) => top.value && v.path === top.value.path) ?? null);
/** At a volume's top: what is used but in no file Android shows anyone. */
const unseen = computed(() => {
  const v = volume.value;
  if (!atTop.value || !v?.total || !map.value) return 0;
  return Math.max(0, v.total - v.free - map.value.total.bytes);
});

const back = () => (atTop.value || !parentOf(path.value) ? w.go({ kind: "home" }) : w.go({ kind: "map", path: parentOf(path.value)! }));
useBack(() => {
  if (sheet.value) return (sheet.value = null), true;
  back();
  return true;
});

// ── the blocks ───────────────────────────────────────────────────────────
type Act = "zoom" | "open" | "system";
interface Tile {
  key: string;
  label: string;
  bytes: number;
  kind: FileKind | "system";
  act: Act;
  block: MapBlock | null;
}

const tiles = computed<Tile[]>(() => {
  const m = map.value;
  if (!m) return [];
  const list: Tile[] = m.folders.map((f) => ({ key: f.path, label: f.name, bytes: f.bytes, kind: f.mostly, act: "zoom", block: f }));
  if (m.loose.bytes) list.push({ key: "loose", label: "Files here", bytes: m.loose.bytes, kind: m.loose.mostly, act: "open", block: m.loose });
  if (m.rest_count) list.push({ key: "rest", label: plural(m.rest_count, "more folder"), bytes: m.rest.bytes, kind: m.rest.mostly, act: "open", block: m.rest });
  if (unseen.value) list.push({ key: "system", label: "Apps and system", bytes: unseen.value, kind: "system", act: "system", block: null });
  return list.sort((a, b) => b.bytes - a.bytes);
});

const area = ref<HTMLElement | null>(null);
const size = ref({ w: 0, h: 0 });
let watcher: ResizeObserver | undefined;
onMounted(() => {
  watcher = new ResizeObserver(([e]) => {
    if (e) size.value = { w: e.contentRect.width, h: e.contentRect.height };
  });
  if (area.value) watcher.observe(area.value);
});
onUnmounted(() => watcher?.disconnect());

const GAP = 3;
const boxes = computed(() => squarify(tiles.value.map((t) => t.bytes), { x: 0, y: 0, ...size.value }));
/** Each block placed, less the gap between blocks; slivers are left out. */
const placed = computed(() =>
  tiles.value
    .map((t, i) => ({ t, b: boxes.value[i]! }))
    .filter(({ b }) => b.w > GAP + 2 && b.h > GAP + 2)
    .map(({ t, b }) => ({ t, style: place(b), named: b.w >= 58 && b.h >= 34, sized: b.w >= 58 && b.h >= 52, tiny: Math.min(b.w, b.h) < 26 })),
);
const place = (b: Box) => ({ left: `${b.x + GAP / 2}px`, top: `${b.y + GAP / 2}px`, width: `${b.w - GAP}px`, height: `${b.h - GAP}px` });

const COLOUR: Record<FileKind | "system", string> = {
  image: "var(--raw-kind-image)",
  video: "var(--raw-kind-video)",
  audio: "var(--raw-kind-audio)",
  document: "var(--raw-kind-doc)",
  archive: "var(--raw-kind-archive)",
  other: "var(--raw-kind-other)",
  // Striped: it sits beside the archive grey, and nobody can look inside it.
  system: "repeating-linear-gradient(135deg, var(--raw-kind-system) 0 5px, var(--raw-kind-other) 5px 10px)",
};
const KIND_LABEL: Record<FileKind | "system", string> = {
  image: "Pictures",
  video: "Videos",
  audio: "Music and sound",
  document: "Documents",
  archive: "Archives",
  other: "Other files",
  system: "Apps and system",
};
/** The colours drawn on this map, in block order (biggest first), for the key under it. */
const legend = computed(() => [...new Set(placed.value.map(({ t }) => t.kind))]);

// ── tap to go in, hold for more ──────────────────────────────────────────
const sheet = ref<"about" | "system" | null>(null);
const about = ref<Tile | null>(null);
let held: ReturnType<typeof setTimeout> | undefined;
let heldFired = false;
function press(t: Tile) {
  heldFired = false;
  clearTimeout(held);
  held = setTimeout(() => hold(t), 450);
}
const release = () => clearTimeout(held);
function hold(t: Tile) {
  heldFired = true;
  navigator.vibrate?.(10);
  if (t.act === "system") return void (sheet.value = "system");
  about.value = t;
  sheet.value = "about";
}
function tap(t: Tile) {
  if (heldFired) return void (heldFired = false);
  if (t.act === "system") return void (sheet.value = "system");
  if (t.act === "zoom") return w.go({ kind: "map", path: t.block!.path });
  openInFiles(t);
}
function openInFiles(t: Tile) {
  sheet.value = null;
  w.goFrom(t.block!.path);
}
function findDupes(t: Tile) {
  sheet.value = null;
  nav.lookIn.value = t.block!.path;
  nav.go("dupes");
}

const summary = computed(() => {
  const v = volume.value;
  if (atTop.value && v?.total) return `${bytes(v.total - v.free)} used of ${bytes(v.total)}`;
  return map.value ? `${bytes(map.value.total.bytes)} in ${plural(map.value.total.files, "file")}` : "";
});
const waiting = computed(() => !map.value?.total.files && (index.value?.building || loading.value));
</script>

<template>
  <section class="mapwin">
    <div class="head">
      <button class="back" aria-label="Back" @click="back">‹</button>
      <div class="grow">
        <h1>{{ title }}</h1>
        <span class="quiet">{{ summary }}</span>
      </div>
    </div>
    <div v-if="chips.length" class="crumbs">
      <template v-for="(c, i) in chips" :key="c.path">
        <span v-if="i" class="sep" aria-hidden="true">›</span>
        <button class="chip" @click="w.go({ kind: 'map', path: c.path })">{{ c.label }}</button>
      </template>
      <span class="sep" aria-hidden="true">›</span>
      <span class="chip" aria-current="page">{{ title }}</span>
    </div>
    <div v-else-if="store.volumes.value.length > 1" class="crumbs">
      <button v-for="v in store.volumes.value" :key="v.path" class="chip" :aria-current="v.path === path ? 'page' : undefined" @click="w.go({ kind: 'map', path: v.path })">{{ v.label }}</button>
    </div>

    <div class="body">
      <PTrouble v-if="trouble" :error="trouble" />
      <div v-else-if="waiting" class="wait">
        <PLoadBar label="Reading this phone's files" />
        <p class="line">{{ index?.read ? `Getting ready: ${index.read.toLocaleString()} files read so far.` : "Getting ready…" }}</p>
      </div>
      <p v-else-if="map && !tiles.length" class="line">Nothing in this folder takes up space.</p>
      <div ref="area" class="map" :class="{ hide: !tiles.length }">
        <button
          v-for="{ t, style, named, sized, tiny } in placed"
          :key="t.key"
          class="block"
          :class="{ dim: t.act !== 'zoom', small: tiny }"
          :style="{ ...style, background: COLOUR[t.kind] }"
          :aria-label="`${t.label}, ${bytes(t.bytes)}`"
          @click="tap(t)"
          @pointerdown="press(t)"
          @pointerup="release"
          @pointerleave="release"
          @contextmenu.prevent="hold(t)"
        >
          <b v-if="named">{{ t.label }}</b>
          <span v-if="sized">{{ bytes(t.bytes) }}</span>
        </button>
      </div>
      <div v-if="tiles.length" class="mapkey">
        <span v-for="k in legend" :key="k" class="kind"><i :style="{ background: COLOUR[k] }"></i>{{ KIND_LABEL[k] }}</span>
      </div>
      <p v-if="tiles.length" class="hint">Tap a block to look inside. Hold it for more.</p>
    </div>

    <PSheet v-if="sheet === 'about' && about?.block" :title="about.label" :says="`${bytes(about.bytes)} in ${plural(about.block.files, 'file')}`" @close="sheet = null">
      <div class="kinds">
        <div v-for="[k, n] in [...about.block.kinds].sort((a, b) => b[1] - a[1])" :key="k" class="krow">
          <span class="kind"><i :style="{ background: COLOUR[k] }"></i>{{ KIND_LABEL[k] }}</span>
          <span class="quiet">{{ bytes(n) }}</span>
        </div>
      </div>
      <PButton @press="openInFiles(about)">Open in Files</PButton>
      <PButton quiet @press="findDupes(about)">Find duplicates here</PButton>
    </PSheet>
    <PSheet
      v-if="sheet === 'system'"
      title="Apps and system"
      :says="`${bytes(unseen)}: the apps on this phone, what they keep for themselves, and Android. No file manager may look inside; to free some, clear an app's storage in Android's Settings.`"
      @close="sheet = null"
    >
      <PButton quiet @press="sheet = null">Close</PButton>
    </PSheet>
  </section>
</template>

<style scoped>
.mapwin { flex: 1; min-height: 0; display: flex; flex-direction: column; }
.head { flex: none; display: flex; align-items: center; gap: 10px; padding: 6px 20px 10px; }
.grow { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
h1 { margin: 0; font-size: 32px; line-height: 1.08; font-weight: 800; letter-spacing: -0.6px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.quiet { font-size: 14px; color: var(--text-quiet); }
.back { flex: none; align-self: flex-start; width: 44px; height: 44px; margin-left: -12px; font: inherit; font-size: 30px; font-weight: 800; color: var(--text); background: none; border: 0; }
.crumbs { flex: none; display: flex; align-items: center; gap: 6px; padding: 0 20px 10px; overflow-x: auto; white-space: nowrap; scrollbar-width: none; }
.chip { flex: none; height: 38px; padding: 0 12px; display: grid; place-items: center; font: inherit; font-size: 14px; font-weight: 700; color: var(--text); background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r-sm); }
.chip[aria-current="page"] { color: var(--p-on-ink); background: var(--p-on); }
.sep { font-weight: 900; }
.body { flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 10px; padding: 0 20px 14px; }
.map { position: relative; flex: 1; min-height: 240px; }
.map.hide { visibility: hidden; flex: 0; min-height: 0; }
.block {
  position: absolute; display: flex; flex-direction: column; justify-content: flex-start; align-items: flex-start; gap: 2px;
  padding: 7px 8px; overflow: hidden; font: inherit; text-align: left; color: var(--tint-ink-dark);
  border: var(--p-bw) solid var(--edge); border-radius: var(--p-r-sm); box-sizing: border-box;
}
.block:active { filter: brightness(0.92); }
/* A corner as round as a big block's turns a small one into a blob. */
.block.small { padding: 0; border-radius: 3px; }
/* Blocks that aren't one folder get a dashed edge; fading them sank the label on dark themes. */
.block.dim { border-style: dashed; }
.block b { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 13px; font-weight: 800; }
.block span { font-size: 12px; font-weight: 600; }
.mapkey { flex: none; display: flex; flex-wrap: wrap; gap: 6px 14px; }
.kind { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; font-weight: 700; color: var(--text); }
.kind i { width: 12px; height: 12px; border-radius: 3px; border: var(--p-bw) solid var(--edge); }
.hint { flex: none; margin: 0; font-size: 13px; color: var(--text-quiet); }
.line { margin: 4px 2px; font-size: 15px; line-height: 1.4; color: var(--text-quiet); }
.wait { display: flex; flex-direction: column; gap: 8px; }
.kinds { overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.krow { display: flex; align-items: center; justify-content: space-between; min-height: 44px; padding: 0 14px; border-top: var(--p-bw) solid var(--edge); }
.krow:first-child { border-top: 0; }
</style>
