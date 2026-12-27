// Free up's second mode: old files in the chat apps' folders and Downloads,
// listed with the safe ones ticked, then deleted for good. Module-level, so
// Settings and Free up share the starting age.
//
// The age chosen on the screen lasts until the app closes; the one in
// Settings is where each visit starts.

import { computed, ref, shallowRef } from "vue";
import { files as fileOps, phone } from "../../engine/commands";
import type { ClearedFiles } from "../../engine/types";
import { MONTHS, SOURCES, cutoffOf, groupsOf, oldFiles, startsTicked, type Months, type OldFile, type Source } from "../lib/oldfiles";
import { useUnlock } from "./useUnlock";

const MONTHS_KEY = "tungstate.oldfiles.months";
const unlock = useUnlock();

function readMonths(): Months {
  const n = Number(localStorage.getItem(MONTHS_KEY));
  return (MONTHS as readonly number[]).includes(n) ? (n as Months) : 6;
}

/** Which Free up mode is showing. */
const mode = ref<"photos" | "chats">("photos");
/** Where each visit starts, set in Settings. */
const startMonths = ref<Months>(readMonths());
const months = ref<Months>(startMonths.value);
const sources = ref<Set<Source>>(new Set(SOURCES.map((s) => s.id)));
const found = shallowRef<OldFile[]>([]);
const ticked = ref<Set<string>>(new Set());
const loading = ref(false);
const problem = ref<string | null>(null);
const busy = ref(false);
const cleared = shallowRef<ClearedFiles | null>(null);
let asked = 0;

async function load() {
  // A slower answer to an older question must not replace a newer one.
  const mine = ++asked;
  loading.value = true;
  problem.value = null;
  try {
    // In SOURCES order, so a chat app claims its files before Downloads does.
    const chosen = SOURCES.map((s) => s.id).filter((id) => sources.value.has(id));
    const lists = await Promise.all(chosen.map(async (id) => [id, await phone.categoryFiles(id)] as [Source, Awaited<ReturnType<typeof phone.categoryFiles>>]));
    if (mine !== asked) return;
    found.value = oldFiles(lists, cutoffOf(months.value, Date.now()));
    ticked.value = new Set(found.value.filter(startsTicked).map((f) => f.path));
  } catch (e) {
    if (mine === asked) problem.value = String(e);
  } finally {
    if (mine === asked) loading.value = false;
  }
}

function setMonths(m: Months) {
  months.value = m;
  void load();
}

function setStart(m: Months) {
  startMonths.value = m;
  months.value = m;
  localStorage.setItem(MONTHS_KEY, String(m));
}

function toggleSource(id: Source) {
  const next = new Set(sources.value);
  if (!next.delete(id)) next.add(id);
  sources.value = next;
  void load();
}

function toggle(path: string) {
  const next = new Set(ticked.value);
  if (!next.delete(path)) next.add(path);
  ticked.value = next;
}

/** All of a group ticked becomes none; anything less becomes all. */
function toggleGroup(items: OldFile[]) {
  const next = new Set(ticked.value);
  const all = items.every((f) => next.has(f.path));
  for (const f of items) {
    if (all) next.delete(f.path);
    else next.add(f.path);
  }
  ticked.value = next;
}

const groups = computed(() => groupsOf(found.value, ticked.value));
const chosen = computed(() => {
  let bytes = 0;
  let count = 0;
  for (const f of found.value) {
    if (!ticked.value.has(f.path)) continue;
    count += 1;
    bytes += f.size;
  }
  return { count, bytes };
});

/** Deletes what is ticked. False when they said not now at the unlock sheet. */
async function clear(): Promise<boolean> {
  busy.value = true;
  problem.value = null;
  try {
    const paths = found.value.filter((f) => ticked.value.has(f.path)).map((f) => f.path);
    const done = await unlock.run("old files", () => fileOps.clear(paths));
    if (!done) return false;
    cleared.value = done;
    await load();
    return true;
  } catch (e) {
    problem.value = String(e);
    return false;
  } finally {
    busy.value = false;
  }
}

export function useOldFiles() {
  return {
    mode, startMonths, months, sources, found, ticked, loading, problem, busy, cleared, groups, chosen,
    load, setMonths, setStart, toggleSource, toggle, toggleGroup, clear,
  };
}
