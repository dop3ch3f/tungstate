<!-- Files home: the phone's storage first, then its files by kind, your
     connections, and where you were lately. The phone's own storage and its
     kinds of file open in this tab; a connection or a card opens in a tab of
     its own, so the home tab is never taken over.
     Matches docs/mobile/approved-files/home.png. Until All files access is
     on, it asks for that instead: without it there is nothing to show. -->
<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { bytes, plural } from "../../lib/format";
import { useConnections } from "../../state/useConnections";
import { search as finder, transfers } from "../../engine/commands";
import { usePhoneNav } from "../nav";
import { CARD_LOOK, CATEGORIES, CHATS, GROUP_LABEL, HOME_LOOK, PHONE_LOOK, TILES, connectionLook } from "../lib/look";
import { connectionOf, nameOf, parentOf, topOf } from "../lib/paths";
import { useStorage } from "../state/useStorage";
import { useDiscovery } from "../state/useDiscovery";
import { offersLine } from "../lib/discovery";
import { standingLine } from "../lib/unlock";
import { useUnlock } from "../state/useUnlock";
import PIcon from "../ui/PIcon.vue";
import PSheet from "../ui/PSheet.vue";
import type { Category, FoundServer, PhotoGroup, PhotoToolKind, Tally } from "../../engine/types";
import { PHOTO_TOOLS } from "../lib/photoTools";
import PThumb from "../ui/PThumb.vue";
import { useWindows } from "../state/useWindows";
import PButton from "../ui/PButton.vue";
import PTile from "../ui/PTile.vue";
import ClipBar from "./ClipBar.vue";
import ResumeCard from "./ResumeCard.vue";
import { useTransfer } from "../../state/useTransfer";
import PTrouble from "../ui/PTrouble.vue";

const store = useStorage();
const conns = useConnections();
const w = useWindows();
const nav = usePhoneNav();
const net = useDiscovery();
const t = useTransfer();
/** The groups photos fall into by what they show; none while smart search
 *  isn't looking at photos. */
const groups = ref<PhotoGroup[]>([]);
const loadGroups = () => finder.groups().then((got) => (groups.value = got), () => {});
onMounted(() => {
  // Brings the name index up to date while you look around, so a search
  // opened in a moment has every file in it.
  void store.load().then(() => {
    if (store.access.value !== "full") return;
    void finder.refresh().catch(() => {});
    void loadGroups();
  });
  void conns.load();
  if (!net.looked.value) void net.look();
});

const unlock = useUnlock();
const menu = ref(false);
const openMenu = () => (menu.value = true);
// "17 h left" counts down while the screen stays open.
let clock: ReturnType<typeof setInterval> | undefined;
onMounted(() => {
  unlock.now.value = Date.now();
  clock = setInterval(() => (unlock.now.value = Date.now()), 30_000);
});
onUnmounted(() => clearInterval(clock));
function refresh() {
  menu.value = false;
  void store.load();
  void loadGroups();
  void conns.load();
  void net.look();
}

function add(found: FoundServer) {
  net.adding.value = found;
  nav.go("connections");
}

/** Off the phone's own storage: a connection, or a removable card. */
function elsewhere(path: string): boolean {
  if (connectionOf(path) !== null) return true;
  const top = topOf(path, store.volumes.value);
  return !!top && "removable" in top && top.removable;
}
const open = (path: string) => (elsewhere(path) ? w.openTab : w.go)({ kind: "folder", path });

/** What a tile counts: one category, or every chat app together. */
function tallyOf(id: Category | "chats"): Tally | null {
  const all = store.categories.value;
  if (!all) return null;
  if (id !== "chats") return all[id];
  return CHATS.reduce((sum, c) => ({ count: sum.count + all[c].count, bytes: sum.bytes + all[c].bytes }), { count: 0, bytes: 0 });
}
/** The chat apps with anything on this phone, for the Chat apps sheet. */
const chatApps = computed(() => CATEGORIES.filter((c) => CHATS.includes(c.id) && (tallyOf(c.id)?.count ?? 0) > 0));
const chats = ref(false);

/** A tool's tile opens the camera folder ready to choose photos, or the
 *  phone's storage when it has none. */
async function startTool(kind: PhotoToolKind) {
  const internal = store.volumes.value.find((v) => !v.removable) ?? store.volumes.value[0];
  if (!internal) return;
  const camera = `${internal.path.replace(/\/+$/, "")}/DCIM/Camera`;
  const there = await transfers.browse(camera).then(() => true, () => false);
  w.aimAt(kind, there ? camera : internal.path);
}
function openTile(id: Category | "chats") {
  if (id === "chats") return void (chats.value = true);
  w.go({ kind: "category", category: id });
}
function openChat(id: Category) {
  chats.value = false;
  w.go({ kind: "category", category: id });
}

const reachable = computed(() => conns.all.value.filter((c) => c.scheme !== "fs"));
const used = (v: { total: number; free: number }) => (v.total ? Math.round(((v.total - v.free) / v.total) * 100) : 0);
/** A recent folder's name: a volume's top is called by the volume's name. */
function titleOf(path: string): string {
  const top = topOf(path, store.tops.value);
  return top && top.path.replace(/\/+$/, "") === path.replace(/\/+$/, "") ? top.label : nameOf(path) || path;
}

/** "Internal › DCIM": where a recent folder sits, under its top's name. */
function within(path: string): string {
  if (titleOf(path) !== nameOf(path)) return "";
  const up = parentOf(path);
  if (!up) return "";
  const top = topOf(up, store.tops.value);
  if (connectionOf(up) !== null) return up.replace(/:$/, "").replace(":", " › ").replaceAll("/", " › ");
  const rest = top ? up.slice(top.path.length).split("/").filter(Boolean) : [nameOf(up)];
  return [top?.label ?? "", ...rest].filter(Boolean).join(" › ");
}
</script>

<template>
  <section class="home">
    <div class="head">
      <PTile v-bind="HOME_LOOK" :size="38" />
      <h1>Files</h1>
      <button class="iconbtn" aria-label="More" @click="openMenu"><PIcon of="more" :size="22" /></button>
    </div>
    <div class="body">
      <button v-if="store.access.value === 'full'" class="find" @click="w.go({ kind: 'search', query: '' })">
        <PIcon of="search" :size="20" /><span>Search this phone</span>
      </button>
      <PTrouble v-if="store.problem.value" :error="store.problem.value" />
      <!-- Not while a transfer runs: its own unfinished work would be listed. -->
      <ResumeCard v-if="!t.running.value" />

      <div v-if="store.access.value && store.access.value !== 'full'" class="card">
        <PTile art="folder" tint="var(--tint-home)" :size="48" />
        <b>Let Tungstate use your files</b>
        <p>
          To browse this phone, and copy and move files to your connections. Android calls this All files access;
          Tungstate never reads a file you have not opened or chosen.
        </p>
        <PButton tint="var(--tint-drain)" @press="store.ask()">Allow access</PButton>
      </div>

      <div v-if="store.volumes.value.length" class="list">
        <button v-for="v in store.volumes.value" :key="v.path" class="row" @click="open(v.path)">
          <PTile v-bind="v.removable ? CARD_LOOK : PHONE_LOOK" :size="40" />
          <span class="text">
            <b>{{ v.label }}</b>
            <span v-if="v.total" class="meter" aria-hidden="true"><i :style="{ width: `${used(v)}%` }"></i></span>
            <span class="quiet">{{ v.total ? `${bytes(v.free)} free of ${bytes(v.total)}` : "Size not known" }}</span>
          </span>
          <span class="chev" aria-hidden="true">›</span>
        </button>
        <button v-if="store.access.value === 'full'" class="row tight" @click="w.go({ kind: 'map', path: store.volumes.value[0]!.path })">
          <PTile art="map" tint="var(--tint-home)" :size="40" />
          <span class="text"><b>Storage map</b><span class="quiet">See which folders take the most space</span></span>
          <span class="chev" aria-hidden="true">›</span>
        </button>
      </div>

      <p v-if="unlock.sold.value && unlock.state.value === 'trial'" class="day"><PIcon of="history" :size="16" />{{ standingLine(unlock.view.value!, unlock.now.value) }}</p>

      <template v-if="store.access.value === 'full'">
        <h2>On this phone</h2>
        <div class="cats">
          <button v-for="c in TILES" :key="c.id" class="cat" @click="openTile(c.id)">
            <PTile :art="c.art" :tint="c.tint" :size="40" />
            <b>{{ c.label }}</b>
            <span class="quiet">{{ tallyOf(c.id) ? bytes(tallyOf(c.id)!.bytes) : "…" }}</span>
          </button>
        </div>
        <template v-if="groups.length">
          <h2>In your photos</h2>
          <div class="groups">
            <button v-for="g in groups" :key="g.key" class="group" @click="w.go({ kind: 'group', group: g.key })">
              <span class="cover"><PThumb :name="nameOf(g.cover)" :path="g.cover" fill /></span>
              <b>{{ GROUP_LABEL[g.key] }}</b>
              <span class="quiet">{{ plural(g.count, "photo") }}</span>
            </button>
          </div>
        </template>
        <h2>Photo tools</h2>
        <div class="cats tools">
          <button v-for="t in PHOTO_TOOLS" :key="t.kind" class="cat" @click="startTool(t.kind)">
            <PTile :art="t.art" :tint="t.tint" :size="40" />
            <b>{{ t.label }}</b>
          </button>
        </div>
      </template>

      <h2>Connections</h2>
      <div class="conns">
        <button v-for="c in reachable" :key="c.name" class="conn" @click="open(`${c.name}:`)">
          <PTile v-bind="connectionLook(c.scheme)" :size="32" />{{ c.name }}
        </button>
        <button class="conn add" @click="nav.go('connections')">+ Add</button>
      </div>

      <template v-if="net.fresh.value.length">
        <div class="gh">
          <h2>On your network</h2>
          <span class="quiet">{{ net.looking.value ? "Looking…" : `${net.fresh.value.length} found` }}</span>
        </div>
        <div class="list found">
          <button v-for="f in net.fresh.value" :key="f.address" class="row tight" @click="add(f)">
            <PTile art="nas" :tint="f.name ? 'var(--tint-connections)' : 'var(--tint-plain)'" light :size="34" />
            <span class="text"><b>{{ f.name ?? f.address }}</b><span class="quiet">{{ offersLine(f) }} · {{ f.name ? f.address : "gave no name" }}</span></span>
            <span class="addpill">Add</span>
          </button>
        </div>
      </template>

      <template v-if="store.recent.value.length">
        <h2>Recent</h2>
        <div class="list">
          <button v-for="p in store.recent.value" :key="p" class="row tight" @click="open(p)">
            <PThumb :name="titleOf(p)" :path="p" is-dir :size="34" />
            <span class="text"><b>{{ titleOf(p) }}</b><span class="quiet">{{ within(p) }}</span></span>
            <span class="chev" aria-hidden="true">›</span>
          </button>
        </div>
      </template>
    </div>
    <ClipBar :folder="null" />
    <PSheet v-if="chats" title="Chat apps" @close="chats = false">
      <div v-if="chatApps.length" class="options">
        <button v-for="c in chatApps" :key="c.id" class="option" @click="openChat(c.id)">
          <span class="app"><PTile :art="c.art" :tint="c.tint" :size="34" /><b>{{ c.label }}</b></span>
          <span class="quiet">{{ plural(tallyOf(c.id)!.count, "file") }} · {{ bytes(tallyOf(c.id)!.bytes) }}</span>
        </button>
      </div>
      <p v-else class="none">No files from WhatsApp, Telegram or Signal on this phone.</p>
    </PSheet>
    <PSheet v-if="menu" title="Files" @close="menu = false">
      <div class="options">
        <button class="option" @click="refresh">Refresh</button>
      </div>
    </PSheet>
  </section>
</template>

<style scoped>
.home { flex: 1; min-height: 0; display: flex; flex-direction: column; }
.head { flex: none; display: flex; align-items: center; gap: 12px; padding: 10px 20px 12px; }
h1 { flex: 1; margin: 0; font-size: 32px; line-height: 1.08; font-weight: 800; letter-spacing: -0.6px; }
h2 { margin: 16px 0 8px; font-size: 15px; font-weight: 800; }
.body { flex: 1; min-height: 0; overflow-y: auto; padding: 0 20px 20px; }
.iconbtn { flex: none; display: grid; place-items: center; width: 44px; height: 44px; color: var(--text); background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); box-shadow: var(--p-lift); }
.find { display: flex; align-items: center; gap: 10px; width: 100%; height: 48px; margin-bottom: 4px; padding: 0 14px; font: inherit; font-size: 16px; text-align: left; color: var(--text-quiet); background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.find:active { background: var(--surface-hover); }
.iconbtn:active { transform: var(--p-press); box-shadow: none; }
.day { display: flex; align-items: center; gap: 10px; margin: 12px 4px 0; font-size: 15px; font-weight: 700; color: var(--text-quiet); }
.options { display: flex; flex-direction: column; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.option { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 52px; padding: 0 16px; font: inherit; font-size: 16px; font-weight: 700; text-align: left; color: var(--text); background: none; border: 0; border-top: var(--p-bw) solid var(--edge); }
.option:first-child { border-top: 0; }
button.option:active { background: var(--surface-hover); }
.quiet { font-size: 14px; color: var(--text-quiet); }
.card { display: flex; flex-direction: column; gap: 12px; margin-bottom: 14px; padding: 18px; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.card b { font-size: 19px; }
.card p { margin: 0; font-size: 15px; line-height: 1.4; color: var(--text-quiet); }
.list { overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.row { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 70px; padding: 9px 14px; font: inherit; text-align: left; color: var(--text); background: var(--panel); border: 0; border-top: var(--p-bw) solid var(--edge); }
.row:first-child { border-top: 0; }
.row:active, .cat:active { background: var(--surface-hover); }
.row.tight { min-height: 64px; }
.text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
.text b { font-size: 16px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.chev { flex: none; font-size: 22px; font-weight: 800; }
.meter { display: block; height: 12px; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: 4px; }
.meter i { display: block; height: 100%; background: var(--tint-drain); border-right: var(--p-bw) solid var(--edge); }
.cats { display: grid; grid-template-columns: repeat(3, 1fr); overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.cat { display: flex; flex-direction: column; align-items: center; gap: 5px; padding: 9px 4px 8px; font: inherit; color: var(--text); background: var(--panel); border: 0; border-right: var(--p-bw) solid var(--edge); border-bottom: var(--p-bw) solid var(--edge); }
.cat:nth-child(3n) { border-right: 0; }
.cat:nth-last-child(-n + 3) { border-bottom: 0; }
.cat b { font-size: 14px; text-align: center; }
/* One row of four: the grid's 3-column borders don't apply. */
.tools { grid-template-columns: repeat(4, 1fr); }
.tools .cat { padding-bottom: 10px; border-bottom: 0; border-right: var(--p-bw) solid var(--edge); }
.tools .cat:last-child { border-right: 0; }
.groups { display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px 10px; }
.group { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; min-width: 0; padding: 0; font: inherit; text-align: left; color: var(--text); background: none; border: 0; }
.cover { display: block; width: 100%; margin-bottom: 6px; }
.group:active .cover { transform: var(--p-press); }
.group b { font-size: 15px; }
.group .quiet { font-size: 13px; }
.app { display: flex; align-items: center; gap: 12px; }
.none { margin: 0; font-size: 15px; line-height: 1.4; color: var(--text-quiet); }
.cat .quiet { margin-top: -3px; font-size: 13px; }
.conns { display: flex; gap: 8px; }
.gh { display: flex; align-items: baseline; justify-content: space-between; }
.found .row { border-top-style: dashed; }
.found .row:first-child { border-top: 0; }
.addpill { flex: none; display: grid; place-items: center; height: 40px; padding: 0 14px; font-size: 15px; font-weight: 800; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); box-shadow: var(--p-lift); }
.conn { flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px; height: 52px; padding: 0 12px 0 8px; overflow: hidden; font: inherit; font-size: 15px; font-weight: 800; white-space: nowrap; color: var(--text); background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); box-shadow: var(--p-lift); }
.conn.add { flex: none; justify-content: center; padding: 0 14px; }
.conn:active { transform: var(--p-press); box-shadow: none; }
</style>
