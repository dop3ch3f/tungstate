<!-- Free up's two jobs, side by side at the top of the tab: moving photos off
     the phone, or deleting old chat files. -->
<script setup lang="ts">
import { useOldFiles } from "../state/useOldFiles";

const old = useOldFiles();
const MODES = [
  { id: "photos", label: "Move photos off" },
  { id: "chats", label: "Old chat files" },
] as const;
</script>

<template>
  <div class="modes" role="tablist" aria-label="Free up">
    <button
      v-for="m in MODES"
      :key="m.id"
      role="tab"
      :aria-selected="old.mode.value === m.id"
      @click="old.mode.value = m.id"
    >{{ m.label }}</button>
  </div>
</template>

<style scoped>
.modes { display: flex; margin-bottom: 14px; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.modes button { flex: 1; min-height: 46px; font: inherit; font-size: 15px; font-weight: 700; color: var(--text); background: none; border: 0; border-right: var(--p-bw) solid var(--edge); }
.modes button:last-child { border-right: 0; }
.modes button[aria-selected="true"] { color: var(--p-on-ink); background: var(--p-on); }
</style>
