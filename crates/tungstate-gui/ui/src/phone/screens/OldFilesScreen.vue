<!-- Free up's old chat files: what the chat apps and Downloads have kept for
     longer than the age chosen, grouped by where it came from. Statuses and
     what you sent start ticked; what you received waits for you. Deleting
     is for good, and a paid tool. -->
<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { bytes, plural } from "../../lib/format";
import { MONTHS, SOURCES, monthsLabel, type OldFile } from "../lib/oldfiles";
import { useOldFiles } from "../state/useOldFiles";
import { useStorage } from "../state/useStorage";
import FreeUpModes from "./FreeUpModes.vue";
import PButton from "../ui/PButton.vue";
import PScreen from "../ui/PScreen.vue";
import PSheet from "../ui/PSheet.vue";
import PThumb from "../ui/PThumb.vue";
import PTile from "../ui/PTile.vue";
import PTrouble from "../ui/PTrouble.vue";

const old = useOldFiles();
const store = useStorage();
onMounted(async () => {
  if (!store.access.value) await store.load();
  if (store.access.value === "full") void old.load();
});
async function allow() {
  await store.ask();
  if (store.access.value === "full") void old.load();
}

const sheet = ref<"filter" | "delete" | null>(null);
const LABEL = Object.fromEntries(SOURCES.map((s) => [s.id, s.label]));
const placesLabel = computed(() => {
  const on = SOURCES.filter((s) => old.sources.value.has(s.id));
  if (on.length === SOURCES.length) return "All places";
  return on.length === 1 ? on[0]!.label : on.length ? plural(on.length, "place") : "Nowhere";
});
/** All, none or some of a group ticked, for its box: ✓, empty, or –. */
const stateOf = (g: { items: unknown[]; ticked: number }) => (g.ticked === g.items.length ? "all" : g.ticked ? "some" : "none");
/** The day with its year: these are old by definition, so the year matters. */
const day = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
const sub = (f: OldFile) => [bytes(f.size), day(f.modifiedMs), LABEL[f.source]].join(" · ");
const total = computed(() => old.found.value.reduce((n, f) => n + f.size, 0));

/** As in the photo list: a few rows a group until asked for the rest. */
const FIRST = 60;
const opened = ref<Set<string>>(new Set());
const rowsOf = (origin: string, items: OldFile[]) => (opened.value.has(origin) ? items : items.slice(0, FIRST));

const doneLine = computed(() => {
  const c = old.cleared.value;
  if (!c) return null;
  const went = `Deleted ${plural(c.removed, "file")}, ${bytes(c.bytes)} freed.`;
  return c.failed ? `${went} ${plural(c.failed, "file")} could not be deleted: ${c.problem}` : went;
});

async function remove() {
  await old.clear();
  sheet.value = null;
  void store.count();
}
</script>

<template>
  <PScreen title="Free up space" :tile="{ art: 'drain', tint: 'var(--tint-drain)', light: true }">
    <FreeUpModes />

    <div v-if="store.access.value && store.access.value !== 'full'" class="card">
      <PTile art="chat" tint="var(--tint-drain)" light :size="48" />
      <b>Let Tungstate see all files</b>
      <p>Chat apps keep their files outside the photo library. Nothing is deleted until you say so.</p>
    </div>

    <template v-else-if="store.access.value === 'full'">
      <p v-if="doneLine" class="line good" role="status">{{ doneLine }}</p>
      <p class="line">
        <template v-if="old.loading.value">Looking…</template>
        <template v-else-if="old.found.value.length">{{ plural(old.found.value.length, "file") }}, {{ bytes(total) }}. Statuses and what you sent are ticked. Tick anything received you no longer need.</template>
        <template v-else>Nothing that old in these places.</template>
      </p>
      <div class="chips">
        <button class="chip on" @click="sheet = 'filter'">Older than {{ monthsLabel(old.months.value) }} ▾</button>
        <button class="chip" @click="sheet = 'filter'">{{ placesLabel }} ▾</button>
      </div>

      <div v-for="g in old.groups.value" :key="g.origin" class="group">
        <button class="head" @click="old.toggleGroup(g.items)">
          <span class="check" :class="stateOf(g)" aria-hidden="true">{{ stateOf(g) === "some" ? "–" : "✓" }}</span>
          <b class="grow">{{ g.label }} · {{ g.ticked === g.items.length ? g.items.length.toLocaleString() : `${g.ticked.toLocaleString()} of ${g.items.length.toLocaleString()}` }}</b>
          <span class="num">{{ bytes(g.tickedBytes) }}</span>
        </button>
        <button v-for="f in rowsOf(g.origin, g.items)" :key="f.path" class="item" @click="old.toggle(f.path)">
          <span class="check" :class="{ all: old.ticked.value.has(f.path) }" aria-hidden="true">✓</span>
          <PThumb :name="f.name" :path="f.path" :size="36" />
          <span class="text"><b>{{ f.name }}</b><span class="quiet">{{ sub(f) }}</span></span>
        </button>
        <button v-if="g.items.length > FIRST && !opened.has(g.origin)" class="more" @click="opened = new Set([...opened, g.origin])">
          Show all {{ g.items.length.toLocaleString() }}
        </button>
      </div>
    </template>

    <PTrouble v-if="store.problem.value" :error="store.problem.value" />
    <PTrouble v-if="old.problem.value" :error="old.problem.value" />

    <PSheet v-if="sheet === 'filter'" title="What to look for" @close="sheet = null">
      <b class="label">Older than</b>
      <div class="seg">
        <button v-for="m in MONTHS" :key="m" :class="{ on: old.months.value === m }" :aria-pressed="old.months.value === m" @click="old.setMonths(m)">{{ monthsLabel(m) }}</button>
      </div>
      <b class="label">Look in</b>
      <div class="places">
        <button v-for="s in SOURCES" :key="s.id" class="place" role="switch" :aria-checked="old.sources.value.has(s.id)" @click="old.toggleSource(s.id)">
          <span class="check" :class="{ all: old.sources.value.has(s.id) }" aria-hidden="true">✓</span>
          <span class="grow">{{ s.label }}</span>
        </button>
      </div>
      <PButton @press="sheet = null">{{ old.loading.value ? "Looking…" : `Show ${plural(old.found.value.length, "file")}` }}</PButton>
    </PSheet>

    <PSheet
      v-if="sheet === 'delete'"
      :title="`Delete ${plural(old.chosen.value.count, 'file')}?`"
      :says="`${bytes(old.chosen.value.bytes)}. They go for good; the chats stay, and show these as no longer on the phone.`"
      @close="sheet = null"
    >
      <PButton tint="var(--bad)" :busy="old.busy.value" @press="remove">Delete {{ plural(old.chosen.value.count, "file") }}</PButton>
      <PButton quiet @press="sheet = null">{{ old.chosen.value.count === 1 ? "Keep it" : "Keep them" }}</PButton>
    </PSheet>

    <template #act>
      <PButton v-if="store.access.value && store.access.value !== 'full'" @press="allow">Allow access</PButton>
      <PButton v-else-if="store.access.value === 'full'" :disabled="!old.chosen.value.count || old.loading.value" @press="sheet = 'delete'">
        {{ old.chosen.value.count ? `Delete ${plural(old.chosen.value.count, "file")}, ${bytes(old.chosen.value.bytes)}` : "Tick what to delete" }}
      </PButton>
    </template>
  </PScreen>
</template>

<style scoped>
.card { display: flex; flex-direction: column; gap: 12px; padding: 18px; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.card b { font-size: 19px; }
.card p { margin: 0; font-size: 16px; line-height: 1.4; color: var(--text-quiet); }
.line { margin: 0 2px 12px; font-size: 15px; line-height: 1.4; color: var(--text-quiet); }
.line.good { color: var(--text); font-weight: 700; }
.chips { display: flex; gap: 8px; margin-bottom: 14px; overflow-x: auto; scrollbar-width: none; }
.chip { flex: none; height: 44px; padding: 0 14px; font: inherit; font-size: 15px; font-weight: 700; white-space: nowrap; color: var(--text); background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: 99px; }
.chip.on { color: var(--p-on-ink); background: var(--p-on); }
.group { margin-bottom: 12px; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.head { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 52px; padding: 10px 14px; font: inherit; font-size: 15px; text-align: left; color: var(--text); background: var(--rail); border: 0; }
.grow { flex: 1; min-width: 0; }
.num { font-weight: 800; }
.item { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 64px; padding: 9px 14px; font: inherit; text-align: left; color: var(--text); background: var(--panel); border: 0; border-top: var(--p-bw) solid var(--edge); }
.text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
.text b { font-size: 16px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.quiet { font-size: 14px; color: var(--text-quiet); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.check { width: 30px; height: 30px; flex: none; display: grid; place-items: center; font-weight: 900; color: transparent; background: var(--panel); border: 2px solid var(--p-box); border-radius: var(--p-r-sm); }
.check.all, .check.some { color: var(--tint-ink); background: var(--tint-drain); }
.more { width: 100%; min-height: 48px; font: inherit; font-size: 15px; font-weight: 800; color: var(--text); background: var(--panel); border: 0; border-top: var(--p-bw) solid var(--edge); }
.label { font-size: 15px; font-weight: 800; }
.seg { display: flex; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.seg button { flex: 1; min-height: 48px; font: inherit; font-size: 15px; font-weight: 700; color: var(--text); background: none; border: 0; border-right: var(--p-bw) solid var(--edge); }
.seg button:last-child { border-right: 0; }
.seg button.on { color: var(--p-on-ink); background: var(--p-on); }
.places { overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.place { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 52px; padding: 0 14px; font: inherit; font-size: 16px; font-weight: 700; text-align: left; color: var(--text); background: none; border: 0; border-top: var(--p-bw) solid var(--edge); }
.place:first-child { border-top: 0; }
</style>
