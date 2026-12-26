// The theme in force, applied to <html> and kept in step with the system.

import { computed, ref } from "vue";
import { KEY, LEGACY, PHONE_DEFAULT, choiceOfPick, pickOf, storedOf, wearing, type Choice, type Look, type Pick } from "../lib/theme";
import { isAndroid, onPhone } from "../phone/platform";

const dark = window.matchMedia("(prefers-color-scheme: dark)");
const pick = ref<Pick>(onPhone() ? pickOf(localStorage.getItem(KEY), PHONE_DEFAULT) : pickOf(localStorage.getItem(KEY)));

/** Put a look on the page, and on the window's own title bar. */
export function wear(look: Look) {
  const html = document.documentElement;
  html.dataset.theme = look.theme;
  html.dataset.tone = look.tone;
  // Android draws its status bar over the page, so its icons follow the page's
  // tone, not the system's. Loaded only there.
  if (isAndroid()) {
    void import("../engine/commands").then(({ phone }) => phone.bars(look.tone === "dark")).catch(() => {});
    return;
  }
  // The native title bar and traffic lights; absent in a plain browser.
  void import("@tauri-apps/api/window")
    .then(({ getCurrentWindow }) => getCurrentWindow().setTheme(look.tone))
    .catch(() => {});
}

const apply = () => wear(wearing(pick.value, dark.matches));

/** Wear the stored theme, and follow the system while it is "system".
 *  Called once, before the app mounts. */
export function startTheme() {
  apply();
  dark.addEventListener("change", apply);
}

function set(next: Pick) {
  pick.value = next;
  localStorage.setItem(KEY, storedOf(next));
  apply();
}

export function useTheme() {
  return {
    pick,
    set,
    /** The desktop list's entry for the pick; null for one it has no name for. */
    choice: computed(() => choiceOfPick(pick.value)),
    choose: (next: Choice) => set(LEGACY[next]),
  };
}
