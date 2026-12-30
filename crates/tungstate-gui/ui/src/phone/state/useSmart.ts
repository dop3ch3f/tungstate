// Smart search's switch and status, for Settings. The engine runs it and
// says how it is going as `smart://progress`; this keeps the latest answer.

import { ref, shallowRef } from "vue";
import { listen } from "@tauri-apps/api/event";
import { smart } from "../../engine/commands";
import type { SmartState } from "../../engine/types";

const state = shallowRef<SmartState | null>(null);
const trouble = ref<string | null>(null);
/** A button pressed and not yet answered, so it is not pressed twice. */
const busy = ref(false);
let listening: Promise<unknown> | null = null;

async function load() {
  listening ??= listen<SmartState>("smart://progress", (e) => (state.value = e.payload)).catch(() => null);
  try {
    state.value = await smart.state();
  } catch (e) {
    trouble.value = String(e);
  }
}

async function act(ask: () => Promise<SmartState>) {
  if (busy.value) return;
  busy.value = true;
  trouble.value = null;
  try {
    state.value = await ask();
  } catch (e) {
    trouble.value = String(e);
  } finally {
    busy.value = false;
  }
}

export function useSmart() {
  return {
    state,
    trouble,
    busy,
    load,
    turn: (on: boolean) => act(() => smart.turn(on)),
    wifiOnly: (on: boolean) => act(() => smart.wifiOnly(on)),
    build: () => act(smart.build),
    pause: () => act(smart.pause),
    remove: () => act(smart.remove),
    looks: (on: boolean) => act(() => smart.looks(on)),
    removeLooks: () => act(smart.removeLooks),
  };
}
