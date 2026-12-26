<!-- A Copy or Move from the clipboard, running: how far overall, the file on
     its way in a card that keeps its place, then every file in a list that
     never scrolls by itself. "Keep browsing" leaves it running behind a bar
     above the tabs; Pause and Stop both finish the file in hand first, so
     nothing is left half sent. -->
<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowRef, watch } from "vue";
import { bytes, duration, plural } from "../../lib/format";
import { useTransfer } from "../../state/useTransfer";
import { nameOf } from "../lib/paths";
import { BEAT_MS, isMoving, markOf, nextShown, onScreen, percentOf, rowWord, scrollToShow, tally, unfinished, type Shown } from "../lib/progress";
import { useScroll, useSpan } from "../lib/virtual";
import { useClipboard } from "../state/useClipboard";
import PButton from "../ui/PButton.vue";
import PScene from "../ui/PScene.vue";
import PTrouble from "../ui/PTrouble.vue";

defineEmits<{ hide: [] }>();

const board = useClipboard();
const t = useTransfer();
const run = computed(() => board.started.value!);

const ended = computed(() => t.finished.value.find((r) => r.job.id === run.value.job) ?? null);
const live = computed(() => !ended.value && t.current.value?.id === run.value.job);
/** Waiting behind another transfer: the engine runs one at a time. */
const queued = computed(() => !ended.value && !live.value);
// A copy once it has ended: the ledger hands over the very array it was
// filling, and an unchanged reference would leave the counts from mid-run.
const rows = computed(() => (ended.value ? [...ended.value.rows] : live.value ? t.rows.value : []));

// The totals and the list are drawn from a copy taken on a beat, not from the
// ledger itself, which changes with every file event. The copy also turns
// 10,000 rows into one count twice a second rather than sixty times.
const seen = shallowRef(rows.value.map((r) => ({ ...r })));
const shown = shallowRef<Shown | null>(null);
function beat() {
  seen.value = rows.value.map((r) => ({ ...r }));
  shown.value = nextShown(shown.value, seen.value, Date.now());
}
beat();
// The ending, and a new transfer's first rows, do not wait for the beat.
watch([ended, () => run.value.job, () => rows.value.length], beat);
const n = computed(() => tally(seen.value));
/** The file on the card, with its progress as it is now. */
const card = computed(() => (shown.value ? (rows.value[shown.value.at] ?? null) : null));
/** Others on their way beside it: the engine can send several at once. */
const beside = computed(() => Math.max(0, seen.value.filter((r) => isMoving(r.state)).length - 1));

const moving = computed(() => run.value.op === "move");
/** Pause was pressed: the same stop, but the ending offers the rest. */
const paused = ref(false);

// The time left is the pace so far, re-read each second.
const now = ref(Date.now());
const since = ref(Date.now());
let timer: ReturnType<typeof setInterval> | undefined;
let beats: ReturnType<typeof setInterval> | undefined;
onMounted(() => {
  timer = setInterval(() => (now.value = Date.now()), 1000);
  beats = setInterval(() => !ended.value && beat(), BEAT_MS);
});
onUnmounted(() => {
  clearInterval(timer);
  clearInterval(beats);
});
watch(live, (on) => on && (since.value = Date.now()));
const left = computed(() => {
  const elapsed = (now.value - since.value) / 1000;
  if (!live.value || n.value.bytes <= 0 || elapsed < 5) return null;
  return ((n.value.total - n.value.bytes) / n.value.bytes) * elapsed;
});

const BLOCKS = 20;
const filled = computed(() => (n.value.total ? Math.round((n.value.bytes / n.value.total) * BLOCKS) : 0));

const title = computed(() => {
  const verb = moving.value ? "Moving" : "Copying";
  if (!ended.value) return `${verb} ${run.value.what}`;
  const s = ended.value.summary;
  if (!s) return `${verb} stopped`;
  if (s.cancelled) return paused.value ? "Paused" : "Stopped";
  if (n.value.failed) return `${plural(n.value.checked, "item")} ${moving.value ? "moved" : "copied"}`;
  // Picked up again: its count is of the whole run, not of what was chosen.
  if (run.value.resumed) return `${moving.value ? "Move" : "Copy"} finished`;
  return `${run.value.what} ${moving.value ? "moved" : "copied"}`;
});

const rest = computed(() => (ended.value?.summary?.cancelled ? unfinished(run.value.paths, rows.value, nameOf) : []));

// ── the file list ───────────────────────────────────────────────────────
/** Every line is this tall, so which lines are on screen is
 *  arithmetic and a 10,000-photo Free up scrolls as freely as 20 files. */
const LINE = 60;
const box = ref<HTMLElement | null>(null);
const scroll = useScroll(box);
const span = useSpan(scroll, () => LINE, () => seen.value.length);
const drawn = computed(() => seen.value.slice(span.value[0], span.value[1]));
// A lookup, not an interpolated class: `check-css.mjs` must see every mark.
const MARK = { waiting: "m-waiting", sending: "m-sending", checking: "m-checking", done: "m-done", same: "m-same", held: "m-held", failed: "m-failed" } as const;
const GLYPH = { waiting: "", sending: "›", checking: "›", done: "✓", same: "=", held: "–", failed: "✕" } as const;

/** Why each file failed. The engine says so in the run's summary, not on the
 *  file's own line, so a failed line looks its reason up here. */
const why = computed(() => new Map((ended.value?.summary?.failures ?? []).map((f) => [f.path, f.reason])));
const reasonOf = (r: { path: string; detail: string | null }) => r.detail ?? why.value.get(r.path) ?? null;
/** The reasons behind the failure bar's Details, a few of them. */
const reasons = computed(() => (ended.value?.summary?.failures ?? []).slice(0, 5).map((f) => `${nameOf(f.path) || f.path}: ${f.reason}`).join("\n"));

// The list stays where the person left it. It moves only when asked to.
const away = computed(() => !ended.value && !!shown.value && scroll.height.value > 0 && !onScreen(shown.value.at, scroll.top.value, scroll.height.value, LINE));
const still = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
function showCurrent(glide = true) {
  const el = box.value;
  if (!el || !shown.value) return;
  const top = scrollToShow(shown.value.at, LINE);
  // A glide over thousands of rows is a blur of blank lines: start it near.
  const near = el.clientHeight;
  if (Math.abs(top - el.scrollTop) > 2 * near) el.scrollTop = top + (top > el.scrollTop ? -near : near);
  el.scrollTo({ top, behavior: glide && !still ? "smooth" : "auto" });
}
// Opened again part-way through: start at the file on its way, not the top.
onMounted(() => away.value && showCurrent(false));

async function again() {
  paused.value = false;
  try {
    await board.again(rest.value);
  } catch (e) {
    t.problem.value = String(e);
  }
}

function pause() {
  paused.value = true;
  void t.cancel();
}
</script>

<template>
  <section class="screen">
    <button v-if="!ended" class="keep" @click="$emit('hide')">‹ Keep browsing</button>
    <div class="top">
      <h1>{{ title }}</h1>
      <p class="quiet lead">To {{ run.to }}</p>

      <template v-if="!ended">
        <PScene of="send" :moving="live && !t.waitingSince.value" class="art" />
        <p v-if="live && t.waitingSince.value" class="waiting" role="status">
          Waiting for {{ run.to }} to answer. It carries on by itself when the connection is back, even with the screen off.
        </p>
        <div class="sum">
          <b class="big">{{ bytes(n.bytes) }}</b>
          <span class="quiet of">{{ queued ? "Waiting for the transfer before it to finish" : !n.count ? "Getting ready…" : left === null ? `of ${bytes(n.total)}` : `of ${bytes(n.total)} · about ${duration(left)} left` }}</span>
        </div>
        <div class="blocks" aria-hidden="true"><i v-for="b in BLOCKS" :key="b" :class="{ on: b <= filled, lead: live && b === filled + 1 }"></i></div>
        <div class="now">
          <template v-if="card">
            <span class="name">{{ nameOf(card.path) || card.path }}</span>
            <span class="size">{{ bytes(card.size) }}</span>
            <span class="bar" :class="{ checking: card.state === 'checking' }" role="progressbar" :aria-label="nameOf(card.path)" :aria-valuenow="percentOf(card)" aria-valuemin="0" aria-valuemax="100"><i :key="card.path" :style="{ transform: `scaleX(${percentOf(card) / 100})` }"></i></span>
            <span class="word">{{ rowWord(card, run.op) }}<template v-if="beside"> · {{ beside }} more at the same time</template></span>
            <span class="pc">{{ percentOf(card) }}%</span>
          </template>
          <span v-else class="word">The first file shows here once it starts.</span>
        </div>
      </template>
      <PScene v-else-if="n.checked && !n.failed && !ended.summary?.cancelled" of="done" class="art small" />

      <div class="counts">
        <span><b>{{ n.sent.toLocaleString() }}</b> of {{ n.count.toLocaleString() }} sent</span>
        <span><b>{{ n.checked.toLocaleString() }}</b> checked</span>
        <span v-if="n.failed" class="failed"><b>{{ n.failed.toLocaleString() }}</b> failed</span>
      </div>

      <template v-if="ended">
        <PTrouble v-if="ended.problem" :error="ended.problem" :where="run.to" />
        <PTrouble v-if="n.failed" :error="`${plural(n.failed, 'file')} could not be ${moving ? 'moved' : 'copied'}, and ${n.failed === 1 ? 'stays' : 'stay'} where ${n.failed === 1 ? 'it was' : 'they were'}.`" :detail="reasons || undefined" />
        <p v-if="ended.summary?.cancelled" class="quiet">
          {{ rest.length ? `${plural(rest.length, "item")} not ${moving ? "moved" : "copied"} yet ${rest.length === 1 ? "stays where it was" : "stay where they were"}.` : "Everything chosen was done before it stopped." }}
        </p>
      </template>
      <PTrouble v-if="t.problem.value" :error="t.problem.value" :where="run.to" />
    </div>

    <div v-show="seen.length" class="list">
      <div ref="box" class="files">
        <div class="spacer" :style="{ height: `${seen.length * LINE}px` }">
          <ul class="slice" :style="{ transform: `translateY(${span[0] * LINE}px)` }">
            <li v-for="r in drawn" :key="r.path" class="file">
              <span class="mark" :class="MARK[markOf(r.state)]" aria-hidden="true">{{ GLYPH[markOf(r.state)] }}</span>
              <span class="name">{{ nameOf(r.path) || r.path }}</span>
              <span class="size">{{ bytes(r.size) }}</span>
              <span class="word" :class="{ failed: markOf(r.state) === 'failed' }">{{ rowWord(r, run.op) }}<template v-if="reasonOf(r)">: {{ reasonOf(r) }}</template></span>
            </li>
          </ul>
        </div>
      </div>
      <button v-if="away" class="find" @click="showCurrent()">Show current file</button>
    </div>

    <div class="act">
      <div v-if="!ended" class="pair">
        <PButton quiet :busy="t.stopping.value && paused" :disabled="t.stopping.value" @press="pause">{{ t.stopping.value && paused ? "Pausing…" : "Pause" }}</PButton>
        <PButton quiet :busy="t.stopping.value && !paused" :disabled="t.stopping.value" @press="t.cancel()">{{ t.stopping.value && !paused ? "Stopping…" : "Stop" }}</PButton>
      </div>
      <div v-else class="col">
        <PButton v-if="rest.length" @press="again">{{ moving ? "Move" : "Copy" }} the rest</PButton>
        <PButton :quiet="rest.length > 0" @press="board.done()">Done</PButton>
      </div>
    </div>
  </section>
</template>

<style scoped>
.screen { flex: 1; min-height: 0; display: flex; flex-direction: column; }
.keep { align-self: flex-start; min-height: 44px; margin: 0 20px; padding: 0; font: inherit; font-size: 17px; font-weight: 700; color: var(--text); background: none; border: 0; }
.top { flex: none; display: flex; flex-direction: column; gap: 12px; padding: 4px 20px 12px; }
h1 { margin: 0; font-size: 28px; line-height: 1.08; font-weight: 800; letter-spacing: -0.5px; }
.lead { margin: -8px 0 0; }
.quiet { font-size: 15px; line-height: 1.4; color: var(--text-quiet); }
.top > p.quiet { margin: 0; }
.art { width: 200px; height: 100px; }
.art.small { width: 140px; height: 70px; }
/* Two lines whatever the numbers say: a line that wrapped and unwrapped as
   they changed moved the list below up and down. */
.sum { display: flex; flex-direction: column; gap: 4px; }
.big { font-size: 40px; font-weight: 800; letter-spacing: -1px; line-height: 1; font-variant-numeric: tabular-nums; }
.of { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-variant-numeric: tabular-nums; }
.blocks { display: grid; grid-template-columns: repeat(20, 1fr); gap: 3px; height: 26px; }
.blocks i { border: var(--p-bw) solid var(--edge); border-radius: 3px; background: var(--panel); }
.blocks i.on { background: var(--tint-drain); }
/* The next block to fill blinks, in whole steps like the pixels. */
.blocks i.lead { animation: blink 1s steps(1) infinite; }
@keyframes blink { 50% { background: var(--tint-drain); } }
/* Not a failure: nothing is lost, it is only waiting. The warning bar's yellow. */
.waiting { margin: 0; padding: 10px 12px; font-size: 15px; line-height: 1.4; font-weight: 700; color: var(--warn-ink); background: var(--warn-bar); border: 2px solid var(--warn-ink); border-radius: var(--p-r); }
.counts { display: flex; gap: 16px; overflow: hidden; white-space: nowrap; font-size: 15px; color: var(--text-quiet); font-variant-numeric: tabular-nums; }
.counts b { font-size: 17px; font-weight: 800; color: var(--text); }
.counts .failed b { color: var(--bad); }

/* The files: one list, every line one height (LINE). */
.list { position: relative; flex: 1; min-height: 0; display: flex; margin: 0 20px; }
.files { flex: 1; min-width: 0; overflow-y: auto; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.spacer { position: relative; }
.slice { margin: 0; padding: 0; list-style: none; will-change: transform; }
.file { box-sizing: border-box; height: 60px; display: grid; grid-template-columns: 24px minmax(0, 1fr) auto; grid-template-rows: auto auto; align-content: center; column-gap: 10px; row-gap: 4px; padding: 0 12px; border-top: var(--p-bw) solid var(--rule); }
.file:first-child { border-top: 0; }
.mark { grid-row: 1 / 3; align-self: center; width: 22px; height: 22px; display: grid; place-items: center; font-size: 13px; font-weight: 900; line-height: 1; border: var(--p-bw) solid var(--edge); border-radius: 5px; }
.m-waiting { border-color: var(--text-faint); }
.m-sending { color: var(--accent-ink); background: var(--accent); }
.m-checking { color: var(--warn-ink); background: var(--ok); }
.m-done { color: var(--warn-ink); background: var(--ok); }
.m-same { color: var(--text); background: var(--surface-hover); }
.m-held { color: var(--warn-ink); background: var(--hold); }
.m-failed { color: var(--warn-ink); background: var(--bad); }
.name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 15px; font-weight: 700; }
.size { font-size: 13px; color: var(--text-faint); white-space: nowrap; font-variant-numeric: tabular-nums; }
.word { grid-column: 2 / -1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 13px; color: var(--text-quiet); }
.word.failed { color: var(--bad); font-weight: 700; }
/* Over the list, so coming and going moves nothing. */
.find { position: absolute; left: 50%; bottom: 12px; transform: translateX(-50%); min-height: 44px; padding: 0 18px; font: inherit; font-size: 15px; font-weight: 800; white-space: nowrap; color: var(--accent-ink); background: var(--accent); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); box-shadow: var(--p-lift); }

/* The file on its way. One height whatever it says, so nothing below moves. */
.now { box-sizing: border-box; height: 86px; display: grid; grid-template-columns: minmax(0, 1fr) auto; align-content: center; gap: 6px 10px; padding: 0 12px; background: var(--surface-raised); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.now .word { grid-column: 1; }
.now .pc { font-size: 13px; font-weight: 800; text-align: right; font-variant-numeric: tabular-nums; }
.bar { grid-column: 1 / -1; height: 12px; background: var(--surface); border: var(--p-bw) solid var(--edge); border-radius: 3px; overflow: hidden; }
.bar i { display: block; height: 100%; background: var(--accent); transform-origin: left; transition: transform 0.3s ease-out; }
/* Checking reads it back from where it went: "it arrived" green, so it is
   not mistaken for a copy going backwards. */
.bar.checking i { background: var(--ok); }
@media (prefers-reduced-motion: reduce) {
  .blocks i.lead { animation: none; }
  .bar i { transition: none; }
}
.act { flex: none; padding: 10px 20px 12px; }
.pair { display: grid; grid-template-columns: 1fr 1fr; gap: 14px; }
.col { display: flex; flex-direction: column; gap: 12px; }
</style>
