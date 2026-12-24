<!-- The unlock sheet: a free day the first time a tool is used, or the
     purchase once the day has ended. What was tapped goes ahead as soon as it
     can. Matches the approved unlock mockups (fresh and over). -->
<script setup lang="ts">
import { computed } from "vue";
import { TOOLS, endsLine } from "../lib/unlock";
import { useUnlock } from "../state/useUnlock";
import PButton from "./PButton.vue";
import PSheet from "./PSheet.vue";
import PTrouble from "./PTrouble.vue";

const u = useUnlock();
const ask = computed(() => u.asking.value!);
const tool = computed(() => TOOLS[ask.value.tool]);
const fresh = computed(() => ask.value.state === "fresh");
const price = computed(() => (u.view.value?.price ? ` · ${u.view.value.price}` : ""));
const DAY = 24 * 60 * 60 * 1000;
const ends = computed(() => endsLine(u.now.value, u.view.value?.trialMs ?? DAY));
const FREE = "Browsing, renaming, deleting and Put back are always free.";
const INK = { color: "var(--panel)" };
</script>

<template>
  <PSheet
    :title="fresh ? 'Try Tungstate free for a day' : 'Your free day has ended'"
    :says="fresh ? `${tool.named} and every other tool work for the next 24 hours. ${FREE}` : `${tool.named} and the other tools need Tungstate now. ${FREE}`"
    @close="ask.answer(false)"
  >
    <PTrouble v-if="u.trouble.value" class="flush" :error="u.trouble.value.says" :detail="u.trouble.value.detail ?? undefined" />
    <p v-if="u.note.value" class="note" role="status">{{ u.note.value }}</p>
    <template v-if="fresh">
      <PButton tint="var(--edge)" :style="INK" :busy="!!u.busy.value" @press="u.startTrial()">Start free day and {{ tool.then }}</PButton>
      <PButton quiet :busy="!!u.busy.value" @press="u.buy()">Buy now{{ price }}</PButton>
      <p class="small">{{ ends }} Nothing is charged when it ends. One payment through {{ u.store() }}, no subscription.</p>
    </template>
    <template v-else>
      <PButton tint="var(--edge)" :style="INK" :busy="!!u.busy.value" @press="u.buy()">Buy Tungstate{{ price }}</PButton>
      <p class="small">One payment through {{ u.store() }}, no subscription.</p>
    </template>
    <div class="ends">
      <button @click="ask.answer(false)">Not now</button>
      <button :disabled="!!u.busy.value" @click="u.restore()">Restore a purchase</button>
    </div>
  </PSheet>
</template>

<style scoped>
.flush { margin: 0; }
.note { margin: 0; font-size: 15px; font-weight: 700; line-height: 1.4; }
.small { margin: 2px 0 0; font-size: 14px; line-height: 1.4; text-align: center; text-wrap: balance; color: var(--text-quiet); }
.ends { display: flex; justify-content: space-between; }
.ends button { min-height: 44px; padding: 0 4px; font: inherit; font-size: 15px; font-weight: 700; color: var(--text); text-decoration: underline; text-underline-offset: 3px; background: none; border: 0; }
.ends button:disabled { opacity: 0.55; }
</style>
