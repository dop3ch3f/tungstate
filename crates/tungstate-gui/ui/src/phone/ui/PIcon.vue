<!-- A mark: pixel art in retro, a line icon in every other look. Both are
     drawn and the theme hides one, so changing look needs no re-render. -->
<script setup lang="ts">
import Pixels from "../../ui/Pixels.vue";
import type { Art } from "../../lib/pixels";
import { LINES } from "../lib/lines";

withDefaults(defineProps<{ of: Art; size?: number }>(), { size: 16 });
</script>

<template>
  <Pixels :class="{ 'pi-pixels': !!LINES[of] }" :of="of" :size="size" />
  <component :is="LINES[of]" v-if="LINES[of]" class="pi-line" :size="size" :stroke-width="2" aria-hidden="true" />
</template>

<style scoped>
/* `svg.` outweighs Pixels' own `display: block`; the retro rules come
   after, so they win the tie. */
svg.pi-pixels { display: none; }
.pi-line { flex: none; }
:global([data-theme="retro"] svg.pi-pixels) { display: block; }
:global([data-theme="retro"] svg.pi-line) { display: none; }
</style>
