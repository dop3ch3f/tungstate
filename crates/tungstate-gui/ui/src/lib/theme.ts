// Which look the window wears.
//
// Kept in the webview's own storage rather than the journal: it is a
// preference about this window, not something the engine remembers, and it
// has to be known before the first paint so the window never flashes the
// wrong colours while a command answers.
//
// What is remembered is a pick: a look, and light, dark or the system's. The
// phone offers the two separately; the desktop offers one list of five, each
// of which is a pick with a name (`LEGACY`).

/** The desktop's list, unchanged since 9f. */
export const THEMES = [
  { id: "system", label: "Match the system", note: "Retro, light or dark with your Mac" },
  { id: "retro", label: "Retro", note: "Cream, outlined, hard shadows" },
  { id: "retro-dark", label: "Retro dark", note: "The same shapes after dark" },
  { id: "graphite", label: "Graphite", note: "Dark and smooth" },
  { id: "paper", label: "Paper", note: "Light and quiet" },
] as const;

/** The phone's looks. Paper and graphite are one look's two sides. */
export const LOOKS = [
  { id: "clean", label: "Clean", note: "Soft colour, white cards" },
  { id: "retro", label: "Retro", note: "Cream, outlines, hard shadows" },
  { id: "paper", label: "Paper & graphite", note: "Light paper, dark graphite" },
] as const;

export const TONES = [
  { id: "system", label: "System" },
  { id: "light", label: "Light" },
  { id: "dark", label: "Dark" },
] as const;

export type Choice = (typeof THEMES)[number]["id"];
export type LookId = (typeof LOOKS)[number]["id"];
export type ToneChoice = (typeof TONES)[number]["id"];
export type Tone = "light" | "dark";
export interface Pick {
  look: LookId;
  tone: ToneChoice;
}
/** What goes on <html>: `data-theme` picks the shapes, `data-tone` the palette. */
export interface Look {
  theme: "retro" | "graphite" | "paper" | "clean";
  tone: Tone;
}

export const KEY = "tungstate.theme";

/** Nothing picked yet: the desktop keeps retro, the phone starts on Clean. */
export const DEFAULT_PICK: Pick = { look: "retro", tone: "system" };
export const PHONE_DEFAULT: Pick = { look: "clean", tone: "system" };

/** Each desktop choice as a pick. */
export const LEGACY: Record<Choice, Pick> = {
  system: { look: "retro", tone: "system" },
  retro: { look: "retro", tone: "light" },
  "retro-dark": { look: "retro", tone: "dark" },
  graphite: { look: "paper", tone: "dark" },
  paper: { look: "paper", tone: "light" },
};

const same = (a: Pick, b: Pick) => a.look === b.look && a.tone === b.tone;

export function choiceOf(stored: string | null): Choice {
  return THEMES.some((t) => t.id === stored) ? (stored as Choice) : "system";
}

/** The desktop's name for a pick, or null for one its list lacks (paper
 *  following the system). */
export function choiceOfPick(pick: Pick): Choice | null {
  return (Object.keys(LEGACY) as Choice[]).find((c) => same(LEGACY[c], pick)) ?? null;
}

/** What is stored: a desktop name, or "look/tone". A desktop name is written
 *  whenever there is one, so an older build reading it still understands. */
export function pickOf(stored: string | null, fallback: Pick = DEFAULT_PICK): Pick {
  if (stored && stored in LEGACY) return LEGACY[stored as Choice];
  const [look, tone] = (stored ?? "").split("/");
  return LOOKS.some((l) => l.id === look) && TONES.some((t) => t.id === tone)
    ? { look: look as LookId, tone: tone as ToneChoice }
    : fallback;
}

export const storedOf = (pick: Pick): string => choiceOfPick(pick) ?? `${pick.look}/${pick.tone}`;

export function wearing(pick: Pick, systemDark: boolean): Look {
  const tone: Tone = pick.tone === "system" ? (systemDark ? "dark" : "light") : pick.tone;
  if (pick.look === "paper") return { theme: tone === "dark" ? "graphite" : "paper", tone };
  if (pick.look === "clean") return { theme: "clean", tone };
  return { theme: "retro", tone };
}

export const resolve = (choice: Choice, systemDark: boolean): Look => wearing(LEGACY[choice], systemDark);
