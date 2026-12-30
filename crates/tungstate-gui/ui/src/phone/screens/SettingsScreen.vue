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
import { useOldFiles } from "../state/useOldFiles";
import { MONTHS, monthsLabel } from "../lib/oldfiles";
import { useUnlock } from "../state/useUnlock";
import { useWindows } from "../state/useWindows";
import { useSmart } from "../state/useSmart";
import { ACTION_LABEL, downloadsLine, smartLine, type SmartAction } from "../lib/smart";
import { useTheme } from "../../state/useTheme";
import { LOOKS, TONES } from "../../lib/theme";
import { bytes } from "../../lib/format";
import PButton from "../ui/PButton.vue";
import PRow from "../ui/PRow.vue";
import PScreen from "../ui/PScreen.vue";
import PSheet from "../ui/PSheet.vue";
import PTile from "../ui/PTile.vue";
import PTrouble from "../ui/PTrouble.vue";

const nav = usePhoneNav();
const conns = useConnections();
const run = useFreeUp();
const old = useOldFiles();
const w = useWindows();
const unlock = useUnlock();
const theme = useTheme();
const smart = useSmart();
const SWATCH = { clean: "sw-clean", retro: "sw-retro", paper: "sw-paper" } as const;

const version = ref<string | null>(null);
let clock: ReturnType<typeof setInterval> | undefined;
onMounted(() => {
  void conns.load();
  void smart.load();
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

const smartNow = computed(() => smart.state.value);
const line = computed(() => (smartNow.value ? smartLine(smartNow.value) : null));
function press(action: SmartAction) {
  void (action === "pause" ? smart.pause() : smart.build());
}
const removing = ref(false);
async function removeSmart() {
  await smart.remove();
  removing.value = false;
}
const removingLooks = ref(false);
async function removeLooks() {
  await smart.removeLooks();
  removingLooks.value = false;
}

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

    <h2>Look</h2>
    <div class="list" role="radiogroup" aria-label="Look">
      <button
        v-for="l in LOOKS"
        :key="l.id"
        class="pick"
        role="radio"
        :aria-checked="theme.pick.value.look === l.id"
        @click="theme.set({ ...theme.pick.value, look: l.id })"
      >
        <span class="swatch" :class="SWATCH[l.id]" aria-hidden="true"><i>Aa</i><i>Aa</i></span>
        <span class="text"><b>{{ l.label }}</b><span class="sub">{{ l.note }}</span></span>
        <span class="radio" :class="{ on: theme.pick.value.look === l.id }" aria-hidden="true"></span>
      </button>
      <div class="pad tones">
        <div class="seg" role="radiogroup" aria-label="Light or dark">
          <button
            v-for="t in TONES"
            :key="t.id"
            role="radio"
            :class="{ on: theme.pick.value.tone === t.id }"
            :aria-checked="theme.pick.value.tone === t.id"
            @click="theme.set({ ...theme.pick.value, tone: t.id })"
          >{{ t.label }}</button>
        </div>
        <p v-if="theme.pick.value.tone === 'system'" class="says">Light or dark with your phone</p>
      </div>
    </div>

    <h2>Free up</h2>
    <div class="list pad">
      <b class="label">Check each copy before its original goes</b>
      <div class="seg">
        <button v-for="c in CHECKS" :key="c.id" :class="{ on: run.check.value === c.id }" :aria-pressed="run.check.value === c.id" @click="run.setCheck(c.id)">{{ c.label }}</button>
      </div>
      <p class="says">{{ checkSays }}</p>
      <b class="label">Old chat files start at</b>
      <div class="seg ages">
        <button v-for="m in MONTHS" :key="m" :class="{ on: old.startMonths.value === m }" :aria-pressed="old.startMonths.value === m" @click="old.setStart(m)">{{ monthsLabel(m) }}</button>
      </div>
      <p class="says">Free up lists chat files older than this. You can change it there each time.</p>
    </div>

    <h2>Files</h2>
    <div class="list">
      <button class="switchrow" role="switch" :aria-checked="w.hidden.value" @click="w.setHidden(!w.hidden.value)">
        <span class="text"><b>Show hidden files</b><span class="sub">Files and folders whose names start with a dot</span></span>
        <span class="switch" :class="{ on: w.hidden.value }" aria-hidden="true"><i></i></span>
      </button>
    </div>

    <template v-if="smartNow">
      <h2>Smart search</h2>
      <PTrouble v-if="smart.trouble.value" :error="smart.trouble.value" />
      <div class="list">
        <button class="switchrow" role="switch" :aria-checked="smartNow.on" @click="smart.turn(!smartNow.on)">
          <span class="text"><b>Read text in photos and documents</b><span class="sub">So search finds a file by a word inside it. Done on this phone; nothing leaves it.</span></span>
          <span class="switch" :class="{ on: smartNow.on }" aria-hidden="true"><i></i></span>
        </button>
        <template v-if="smartNow.on && line">
          <div class="pad ruled" role="status">
            <b class="label">{{ line.title }}</b>
            <span v-if="line.part !== null" class="meter"><i :style="{ width: `${Math.round(line.part * 1000) / 10}%` }"></i></span>
            <p v-if="line.says" class="says">{{ line.says }}</p>
            <PButton v-for="(a, i) in line.actions" :key="a" :quiet="i > 0 || a === 'pause'" :busy="smart.busy.value" @press="press(a)">{{ ACTION_LABEL[a] }}</PButton>
          </div>
          <button class="switchrow ruled" role="switch" :aria-checked="smartNow.looks" @click="smart.looks(!smartNow.looks)">
            <span class="text"><b>Find photos by what they show</b><span class="sub">Search “dog on a beach” to find that photo. {{ smartNow.looksGot < smartNow.looksNeed ? `Needs a ${bytes(smartNow.looksNeed)} download.` : "Done on this phone; nothing leaves it." }}</span></span>
            <span class="switch" :class="{ on: smartNow.looks }" aria-hidden="true"><i></i></span>
          </button>
          <button class="switchrow ruled" role="switch" :aria-checked="smartNow.wifiOnly" @click="smart.wifiOnly(!smartNow.wifiOnly)">
            <span class="text"><b>Download on Wi-Fi only</b><span class="sub">{{ downloadsLine(smartNow) }}</span></span>
            <span class="switch" :class="{ on: smartNow.wifiOnly }" aria-hidden="true"><i></i></span>
          </button>
          <PRow v-if="!smartNow.looks && smartNow.looksGot > 0" class="ruled" title="Remove the photo model" sub="And what it saw in your photos" :end="bytes(smartNow.looksGot)" chevron @press="removingLooks = true" />
        </template>
        <PRow v-else-if="smartNow.bytes > 0" title="Remove its files" :sub="smartNow.looksGot > 0 ? 'The text reader, the photo model and what they found' : 'The text reader and what it read'" :end="bytes(smartNow.bytes)" chevron @press="removing = true" />
      </div>
    </template>

    <PSheet
      v-if="removing"
      title="Remove smart search's files?"
      says="Turning it back on downloads the text reader again and reads everything again."
      @close="removing = false"
    >
      <PButton tint="var(--bad)" :busy="smart.busy.value" @press="removeSmart">Remove</PButton>
      <PButton quiet @press="removing = false">Keep them</PButton>
    </PSheet>

    <PSheet
      v-if="removingLooks"
      title="Remove the photo model?"
      says="Search still finds the words in your photos. Turning it back on downloads the model again and looks at every photo again."
      @close="removingLooks = false"
    >
      <PButton tint="var(--bad)" :busy="smart.busy.value" @press="removeLooks">Remove</PButton>
      <PButton quiet @press="removingLooks = false">Keep it</PButton>
    </PSheet>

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
.list { overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.pad { display: flex; flex-direction: column; gap: 10px; padding: 14px; }
.label { font-size: 16px; }
.seg { display: flex; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: var(--p-r); }
.seg button { flex: 1; min-height: 48px; font: inherit; font-size: 15px; font-weight: 700; color: var(--text); background: none; border: 0; border-right: var(--p-bw) solid var(--edge); }
.seg button:last-child { border-right: 0; }
.seg button.on { color: var(--p-on-ink); background: var(--p-on); }
/* Four ages across a padded card: "3 months" wraps at the usual size. */
.ages button { padding: 0 2px; font-size: 14px; white-space: nowrap; }
.says { margin: 0 2px; font-size: 14px; line-height: 1.4; color: var(--text-quiet); }
.pick { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 68px; padding: 10px 14px; font: inherit; text-align: left; color: var(--text); background: var(--panel); border: 0; border-bottom: var(--p-bw) solid var(--rule); }
.pick:active { background: var(--surface-hover); }
.radio { position: relative; flex: none; width: 26px; height: 26px; background: var(--panel); border: 2px solid var(--p-box); border-radius: 99px; }
.radio.on::after { content: ""; position: absolute; inset: 4px; border-radius: 99px; background: var(--p-dot); }
/* Each look in miniature, its day and its night side by side, in its own
   shapes: retro's outline and square corners, paper's hairline and curve. */
.swatch { flex: none; display: flex; width: 56px; height: 40px; overflow: hidden; }
.swatch i { flex: 1; display: grid; place-items: center; font-size: 13px; font-style: normal; font-weight: 800; }
.sw-retro { border: 2px solid var(--swatch-retro-ink); border-radius: 6px; }
.sw-retro i:first-child { color: var(--swatch-retro-ink); background: var(--swatch-retro-desk); }
.sw-retro i:last-child { color: var(--swatch-retro-dark-ink); background: var(--swatch-retro-dark-desk); }
.sw-paper { border: 1px solid var(--edge-strong); border-radius: 12px; }
.sw-paper i:first-child { color: var(--swatch-paper-ink); background: var(--swatch-paper-desk); }
.sw-paper i:last-child { color: var(--swatch-graphite-ink); background: var(--swatch-graphite-desk); }
.sw-clean { border-radius: 14px; box-shadow: 0 0 0 1px var(--edge); }
.sw-clean i:first-child { color: var(--swatch-clean-ink); background: var(--swatch-clean-desk); }
.sw-clean i:last-child { color: var(--swatch-clean-dark-ink); background: var(--swatch-clean-dark-desk); }
.tones { gap: 8px; }
.switchrow { display: flex; align-items: center; gap: 12px; width: 100%; min-height: 64px; padding: 12px 14px; font: inherit; text-align: left; color: var(--text); background: var(--panel); border: 0; }
.switchrow:active { background: var(--surface-hover); }
.text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
.text b { font-size: 16px; }
.sub { font-size: 14px; color: var(--text-quiet); }
/* The desktop Toggle's shape at thumb size: an outlined slot, the knob slides. */
.switch { flex: none; position: relative; width: 52px; height: 30px; background: var(--surface-raised, var(--panel)); border: 2px solid var(--p-box); border-radius: 999px; box-shadow: var(--lift); }
.switch i { position: absolute; top: 3px; left: 3px; width: 20px; height: 20px; background: var(--text); border-radius: 50%; transition: transform 0.12s ease; }
/* Files' own colour: hidden files and smart search are both Files settings. */
.switch.on { background: var(--tint-home); }
.switch.on i { transform: translateX(22px); background: var(--tint-home-ink); }
.ruled { border-top: var(--p-bw) solid var(--edge); }
.meter { display: block; height: 12px; overflow: hidden; background: var(--panel); border: var(--p-bw) solid var(--edge); border-radius: 4px; }
.meter i { display: block; height: 100%; background: var(--tint-home); }
.note { margin: 0 2px 10px; font-size: 15px; font-weight: 700; line-height: 1.4; }
.off { opacity: 0.55; }
@media (prefers-reduced-motion: reduce) { .switch i { transition: none; } }
</style>
