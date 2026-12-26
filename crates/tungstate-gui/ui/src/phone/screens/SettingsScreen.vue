<!-- Settings: every default in one place. Connections open as a page of their
     own; the rest change on the spot, with nothing to save. A choice that a
     screen also offers (Free up's check) is the same setting, so changing it
     in either place changes both. -->
<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import { phone } from "../../engine/commands";
import { useConnections } from "../../state/useConnections";
import { usePhoneNav } from "../nav";
import { CHECKS } from "../lib/checks";
import { standingLine } from "../lib/unlock";
import { useFreeUp } from "../state/useFreeUp";
import { useUnlock } from "../state/useUnlock";
import { useWindows } from "../state/useWindows";
import PRow from "../ui/PRow.vue";
import PScreen from "../ui/PScreen.vue";
import PTile from "../ui/PTile.vue";
import PTrouble from "../ui/PTrouble.vue";

const nav = usePhoneNav();
const conns = useConnections();
const run = useFreeUp();
const w = useWindows();
const unlock = useUnlock();

const version = ref<string | null>(null);
let clock: ReturnType<typeof setInterval> | undefined;
onMounted(() => {
  void conns.load();
  unlock.clear();
  void getVersion().then((v) => (version.value = v)).catch(() => {});
  // The trial's "17 h left" counts down while Settings stays open.
  unlock.now.value = Date.now();
  clock = setInterval(() => (unlock.now.value = Date.now()), 30_000);
});
onUnmounted(() => clearInterval(clock));

const reachable = computed(() => conns.all.value.filter((c) => c.scheme !== "fs"));
const connectionsLine = computed(() => {
  const names = reachable.value.map((c) => c.name);
  if (!names.length) return "None added yet";
  return names.length <= 2 ? names.join(", ") : `${names.slice(0, 2).join(", ")} and ${names.length - 2} more`;
});
const checkSays = computed(() => CHECKS.find((c) => c.id === run.check.value)!.says);

const PAGES = {
  privacy: "https://ifeanyiibekie.com/tungstate/privacy/",
  help: "https://ifeanyiibekie.com/tungstate/support/",
  source: "https://github.com/dop3ch3f/tungstate",
};
const trouble = ref<string | null>(null);
async function visit(url: string) {
  trouble.value = null;
  try {
    await phone.visit(url);
  } catch (e) {
    trouble.value = String(e);
  }
}
</script>

<template>
  <PScreen title="Settings" :tile="{ art: 'settings', tint: 'var(--tint-history)', light: true }">
    <div class="list">
      <PRow title="Connections" :sub="connectionsLine" chevron @press="nav.go('connections')">
        <template #lead><PTile art="connections" tint="var(--tint-connections)" light :size="40" /></template>
      </PRow>
    </div>

    <h2>Free up</h2>
    <div class="list pad">
      <b class="label">Check each copy before its original goes</b>
      <div class="seg">
        <button v-for="c in CHECKS" :key="c.id" :class="{ on: run.check.value === c.id }" :aria-pressed="run.check.value === c.id" @click="run.setCheck(c.id)">{{ c.label }}</button>
      </div>
      <p class="says">{{ checkSays }}</p>
    </div>

    <h2>Files</h2>
    <div class="list">
      <button class="switchrow" role="switch" :aria-checked="w.hidden.value" @click="w.setHidden(!w.hidden.value)">
        <span class="text"><b>Show hidden files</b><span class="sub">Files and folders whose names start with a dot</span></span>
        <span class="switch" :class="{ on: w.hidden.value }" aria-hidden="true"><i></i></span>
      </button>
    </div>

    <template v-if="unlock.sold.value">
      <h2>Purchase</h2>
      <PTrouble v-if="unlock.trouble.value" :error="unlock.trouble.value.says" :detail="unlock.trouble.value.detail ?? undefined" />
      <p v-if="unlock.note.value" class="note" role="status">{{ unlock.note.value }}</p>
      <div class="list">
        <PRow v-if="unlock.state.value === 'owned'" title="Tungstate" end="Bought" />
        <template v-else>
          <PRow
            title="Buy Tungstate"
            :sub="standingLine(unlock.view.value!, unlock.now.value)"
            :end="unlock.view.value!.price ?? undefined"
            chevron
            :class="{ off: !!unlock.busy.value }"
            @press="!unlock.busy.value && unlock.buy()"
          />
          <PRow title="Restore a purchase" chevron :class="{ off: !!unlock.busy.value }" @press="!unlock.busy.value && unlock.restore()" />
        </template>
      </div>
    </template>

    <h2>About</h2>
    <PTrouble v-if="trouble" :error="trouble" />
    <div class="list">
      <PRow title="Version" :end="version ?? '…'" />
      <PRow title="Privacy" sub="What Tungstate keeps, and where" chevron @press="visit(PAGES.privacy)" />
      <PRow title="Get help" sub="Questions and problems" chevron @press="visit(PAGES.help)" />
      <PRow title="Source and licence" sub="Read the code on GitHub" chevron @press="visit(PAGES.source)" />
    </div>
  </PScreen>
</template>

<style scoped>
h2 { margin: 20px 0 8px; font-size: 15px; font-weight: 800; }
.list { overflow: hidden; background: var(--panel); border: 2px solid var(--edge); border-radius: 8px; }
.pad { display: flex; flex-direction: column; gap: 10px; padding: 14px; }
.label { font-size: 16px; }
.seg { display: flex; overflow: hidden; background: var(--panel); border: 2px solid var(--edge); border-radius: 8px; }
.seg button { flex: 1; min-height: 48px; font: inherit; font-size: 15px; font-weight: 700; color: var(--text); background: none; border: 0; border-right: 2px solid var(--edge); }
.seg button:last-child { border-right: 0; }
.seg button.on { color: var(--panel); background: var(--edge); }
.says { margin: 0 2px; font-size: 14px; line-height: 1.4; color: var(--text-quiet); }
.switchrow { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 64px; padding: 12px 14px; font: inherit; text-align: left; color: var(--text); background: var(--panel); border: 0; }
.switchrow:active { background: var(--surface-hover); }
.text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
.text b { font-size: 16px; }
.sub { font-size: 14px; color: var(--text-quiet); }
/* The desktop Toggle's shape at thumb size: an outlined slot, the knob slides. */
.switch { flex: none; position: relative; width: 52px; height: 30px; background: var(--surface-raised, var(--panel)); border: 2px solid var(--edge); border-radius: 999px; box-shadow: var(--lift); }
.switch i { position: absolute; top: 3px; left: 3px; width: 20px; height: 20px; background: var(--text); border-radius: 50%; transition: transform 0.12s ease; }
/* Files' own colour: this is a Files setting. */
.switch.on { background: var(--tint-home); }
.switch.on i { transform: translateX(22px); background: var(--tint-home-ink); }
.note { margin: 0 2px 10px; font-size: 15px; font-weight: 700; line-height: 1.4; }
.off { opacity: 0.55; }
@media (prefers-reduced-motion: reduce) { .switch i { transition: none; } }
</style>
