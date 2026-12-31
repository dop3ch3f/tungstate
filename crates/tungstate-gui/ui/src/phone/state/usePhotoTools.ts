// One photo tools run: which tool, on which photos, where it has got to,
// the question it is waiting on, and how it ended. Module-level, so the
// sheet over every screen and the window it was started from read the same
// run.
//
// Replacing originals comes once, after the run, and only while the app is
// on screen: Android's delete prompt needs it there.

import { ref, shallowRef } from "vue";
import { photoTools } from "../../engine/commands";
import { toolEvents, type UnlistenFn } from "../../engine/events";
import type { PhotoTool, PhotoToolKind, ResizeSide, ToolsAsk, ToolsRan, ToolsTick } from "../../engine/types";
import { useUnlock } from "./useUnlock";

const unlock = useUnlock();

/** `size` is Resize waiting for its size; `replacing` is the delete prompt. */
export type Phase = "idle" | "size" | "running" | "asking" | "replacing" | "done";

const phase = ref<Phase>("idle");
const kind = ref<PhotoToolKind>("shrink");
const tick = shallowRef<ToolsTick | null>(null);
const asking = shallowRef<ToolsAsk | null>(null);
const ran = shallowRef<ToolsRan | null>(null);
const replaced = ref(0);
const problem = ref<string | null>(null);
/** Counts finished runs, so a window showing their folder lists it again. */
const finished = ref(0);
let paths: string[] = [];

let listening: Promise<UnlistenFn[]> | null = null;

/** Listen before the first run starts, so its first event is not missed. */
function attach(): Promise<UnlistenFn[]> {
  listening ??= Promise.all([
    toolEvents.progress((t) => {
      tick.value = t;
    }),
    toolEvents.ask((a) => {
      asking.value = a;
      phase.value = "asking";
    }),
    toolEvents.done((r) => onScreen(() => void ended(r))),
  ]);
  return listening;
}

/** Starts `tool` on `chosen`, or asks Resize's size first. */
function begin(tool: PhotoToolKind, chosen: string[]) {
  if (!chosen.length || (phase.value !== "idle" && phase.value !== "done")) return;
  kind.value = tool;
  paths = chosen;
  if (tool === "resize") phase.value = "size";
  else void go({ kind: tool } as PhotoTool);
}

function resize(side: ResizeSide) {
  void go({ kind: "resize", side });
}

async function go(tool: PhotoTool) {
  await attach();
  ran.value = asking.value = null;
  replaced.value = 0;
  problem.value = null;
  tick.value = { done: 0, count: paths.length, current: "", saved: 0 };
  phase.value = "running";
  try {
    const began = await unlock.run(tool.kind, () => photoTools.start(tool, paths).then(() => true));
    if (began === null) phase.value = "idle";
  } catch (e) {
    problem.value = String(e);
    phase.value = "done";
  }
}

async function ended(r: ToolsRan) {
  if (phase.value === "idle" || ran.value) return;
  ran.value = r;
  asking.value = null;
  if (r.toReplace > 0) {
    phase.value = "replacing";
    try {
      replaced.value = (await photoTools.replace()).count;
    } catch (e) {
      problem.value = String(e);
    }
  }
  phase.value = "done";
  finished.value++;
}

function answer(replace: boolean, all: boolean) {
  asking.value = null;
  phase.value = "running";
  void photoTools.answer({ replace, all });
}

function stop() {
  void photoTools.stop();
}

function close() {
  phase.value = "idle";
  ran.value = asking.value = tick.value = null;
  problem.value = null;
}

/** Run `then` now if the app is on screen, or as soon as it is back. */
function onScreen(then: () => void) {
  if (document.visibilityState === "visible") return then();
  const back = () => {
    if (document.visibilityState !== "visible") return;
    document.removeEventListener("visibilitychange", back);
    then();
  };
  document.addEventListener("visibilitychange", back);
}

/** A phone pauses a hidden web view, so events can be missed: on coming
 *  back, ask the engine where the run is. */
async function catchUp() {
  if (phase.value === "idle" || phase.value === "size" || phase.value === "done" || phase.value === "replacing") return;
  try {
    const now = await photoTools.status();
    tick.value = now.tick;
    if (now.asking) {
      asking.value = now.asking;
      phase.value = "asking";
    } else if (!now.running && now.ended) {
      await ended(now.ended);
    }
  } catch {
    // The events will say.
  }
}
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") void catchUp();
});

export function usePhotoTools() {
  return { phase, kind, tick, asking, ran, replaced, problem, finished, begin, resize, answer, stop, close };
}
