// Which tab the phone app is on. Module-level, like the desktop's `nav.ts`,
// so any screen can send you to another tab ("+ Add" › Connections).

import { ref } from "vue";

/** "connections" is a page inside Settings, not a tab of its own: the tab
 *  bar shows Settings as current while it is open, and back returns there. */
export type Tab = "files" | "free" | "dupes" | "organise" | "settings" | "connections";

const tab = ref<Tab>("files");
/** A folder another screen asked Duplicates to look in (the storage map's
 *  "Find duplicates here"); Duplicates takes it and clears it. */
const lookIn = ref<string | null>(null);

/** The tab bar entry that is current for a page. */
export const tabOf = (page: Tab): Tab => (page === "connections" ? "settings" : page);

export function usePhoneNav() {
  return { tab, lookIn, go: (to: Tab) => (tab.value = to) };
}
