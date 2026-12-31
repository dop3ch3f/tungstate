<!-- The photo tools run, as one sheet over whatever screen it began on: the
     size for Resize, how far it has got, keep or replace each original
     until told to do the same for the rest, and how it went. -->
<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { plural } from "../../lib/format";
import { askLines, doneLines, runningTitle, SIDES } from "../lib/photoTools";
import { usePhotoTools } from "../state/usePhotoTools";
import PButton from "../ui/PButton.vue";
import PSheet from "../ui/PSheet.vue";

const run = usePhotoTools();
const same = ref(false);
watch(run.asking, () => (same.value = false));

const kind = computed(() => run.kind.value);
const ask = computed(() => (run.asking.value ? askLines(kind.value, run.asking.value) : null));
const done = computed(() => (run.ran.value ? doneLines(kind.value, run.ran.value, run.replaced.value) : null));
const share = computed(() => {
  const t = run.tick.value;
  return t && t.count ? Math.round((100 * t.done) / t.count) : 0;
});
const where = computed(() => {
  const t = run.tick.value;
  if (!t || !t.count) return "Getting ready";
  return t.current ? `${t.done + 1} of ${t.count} · ${t.current}` : `${t.done} of ${t.count}`;
});
</script>

<template>
  <PSheet v-if="run.phase.value === 'size'" title="Resize to" @close="run.close()">
    <div class="options">
      <button v-for="s in SIDES" :key="s.side" class="option" @click="run.resize(s.side)">
        <b>{{ s.label }}</b>
        <span class="quiet">{{ s.detail }}</span>
      </button>
    </div>
  </PSheet>

  <!-- Running has nothing to close: Stop is the way out, and leaving the app
       leaves it running. -->
  <PSheet v-else-if="run.phase.value === 'running' || run.phase.value === 'replacing'" :title="runningTitle(kind)" @close="() => {}">
    <template v-if="run.phase.value === 'running'">
      <p class="where">{{ where }}</p>
      <span class="bar" role="progressbar" :aria-valuenow="share" aria-valuemin="0" aria-valuemax="100"><i :style="{ width: `${share}%` }"></i></span>
      <PButton quiet @press="run.stop()">Stop</PButton>
    </template>
    <p v-else class="where">Android asks before it deletes the originals.</p>
  </PSheet>

  <PSheet v-else-if="run.phase.value === 'asking' && ask && run.asking.value" :title="ask.title" :says="ask.says" @close="() => {}">
    <label v-if="run.asking.value.left" class="all"><input v-model="same" type="checkbox" /> Do the same for the other {{ plural(run.asking.value.left, "photo") }}</label>
    <PButton @press="run.answer(true, same)">Replace the original</PButton>
    <PButton quiet @press="run.answer(false, same)">Keep both</PButton>
  </PSheet>

  <PSheet v-else-if="run.phase.value === 'done'" :title="done?.title ?? 'That didn\'t work'" @close="run.close()">
    <p v-for="line in done?.lines ?? []" :key="line" class="line">{{ line }}</p>
    <p v-if="run.problem.value" class="line bad">{{ run.problem.value }}</p>
    <PButton @press="run.close()">Done</PButton>
  </PSheet>
</template>

<style scoped>
.options { display: flex; flex-direction: column; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.option { display: flex; flex-direction: column; gap: 2px; padding: 12px 16px; font: inherit; text-align: left; color: var(--text); background: none; border: 0; border-top: var(--p-bw) solid var(--edge); }
.option:first-child { border-top: 0; }
.option:active { background: var(--surface-hover); }
.option b { font-size: 16px; }
.quiet { font-size: 14px; color: var(--text-quiet); }
.where { margin: 0; font-size: 15px; color: var(--text-quiet); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.bar { display: block; height: 12px; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: 4px; }
.bar i { display: block; height: 100%; background: var(--kind-image); transition: width 0.2s; }
.all { display: flex; align-items: center; gap: 10px; min-height: 44px; font-size: 16px; font-weight: 700; }
.all input { width: 24px; height: 24px; }
.line { margin: 0; font-size: 15px; line-height: 1.4; }
.bad { color: var(--bad); }
</style>
