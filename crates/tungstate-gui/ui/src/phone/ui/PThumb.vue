<!-- A file's preview: the picture where there is one, its kind's mark where
     there is not (yet). The mark is drawn first and the picture laid over it
     once it arrives, so a slow NAS never leaves a hole in the list. -->
<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from "vue";
import { filePicture, keptPicture, wantPicture } from "../../engine/pictures";
import { artOf, badgeOf, hasPicture, tintOf } from "../lib/look";
import PTile from "./PTile.vue";

const props = withDefaults(defineProps<{ name: string; path: string; isDir?: boolean; size?: number; fill?: boolean }>(), {
  isDir: false,
  size: 44,
  fill: false,
});

const entry = computed(() => ({ name: props.name, is_dir: props.isDir, path: props.path }));
const url = computed(() => (!props.isDir && hasPicture(entry.value) ? filePicture(props.path) : null));
/** What the <img> shows: the kept copy, fetched once for every row that
 *  shows this file, so a row scrolled back into view does not blink. */
const src = ref<string | null>(null);
/** Seen before: shown at once, over the mark, rather than faded in. */
const known = ref(false);
const loaded = ref(false);
let drop: (() => void) | undefined;
watch(url, (at) => {
  drop?.();
  drop = undefined;
  loaded.value = false;
  const have = at ? keptPicture(at) : undefined;
  known.value = !!have;
  src.value = have ?? null;
  if (!at || have) return;
  const ask = wantPicture(at);
  drop = ask.drop;
  void ask.done.then((got) => {
    if (url.value === at) src.value = got;
  });
}, { immediate: true });
onUnmounted(() => drop?.());
const video = computed(() => artOf(entry.value) === "video");
/** Its ending, so a ZIP and an ISO with the same mark are told apart. Kept
 *  on a page of a PDF or a text file too, which could be any of several
 *  kinds; dropped on a photo or a video frame, which speak for themselves. */
const badge = computed(() => {
  if (!props.fill && props.size < 44) return "";
  const art = artOf(entry.value);
  return loaded.value && (art === "photo" || art === "video") ? "" : badgeOf(entry.value);
});
</script>

<template>
  <span class="thumb" :class="{ fill: fill }" :style="fill ? undefined : { width: `${size}px`, height: `${size}px` }">
    <PTile v-if="!loaded" class="mark" :art="artOf(entry)" :tint="tintOf(entry)" :size="fill ? 64 : size" />
    <img v-if="src" :src="src" alt="" decoding="async" :class="{ on: loaded || known }" @load="loaded = true" @error="src = null" />
    <span v-if="video && loaded" class="play" aria-hidden="true">▶</span>
    <span v-if="badge" class="badge" aria-hidden="true">{{ badge }}</span>
  </span>
</template>

<style scoped>
.thumb { position: relative; flex: none; display: grid; place-items: center; overflow: hidden; border-radius: var(--p-r-sm); }
.thumb.fill { width: 100%; aspect-ratio: 1; border: var(--p-bw) solid var(--edge); background: var(--panel); box-shadow: var(--p-lift); }
.thumb.fill .mark { border: 0; border-radius: 0; width: 100% !important; height: 100% !important; }
img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; opacity: 0; border: var(--p-bw) solid var(--edge); border-radius: var(--p-r-sm); }
.fill img { border: 0; border-radius: 0; }
img.on { opacity: 1; }
.badge { position: absolute; right: 3px; bottom: 3px; padding: 0 4px; font-size: 9px; font-weight: 800; line-height: 14px; letter-spacing: 0.02em; color: var(--badge-ink); background: var(--badge); border-radius: 3px; }
.fill .badge { right: 6px; bottom: 6px; font-size: 11px; line-height: 16px; padding: 0 5px; }
.play { position: absolute; left: 4px; bottom: 4px; padding: 0 5px; font-size: 10px; line-height: 16px; color: var(--badge-ink); background: var(--badge); border-radius: 3px; }
</style>
