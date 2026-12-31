// What the unlock sheet says and when. Pure, so the wording and the clock
// can be tested.

import type { Standing, UnlockView } from "../../engine/types";
import type { Plain } from "./errors";

/** The tools a free day or a purchase opens. */
export type Tool =
  | "move" | "copy" | "free up" | "old files" | "duplicates" | "organise"
  | "shrink" | "resize" | "jpeg" | "location";

/** `named` starts the sentence, `then` ends the button: "Start free day and
 *  move". The tool goes ahead as soon as the day starts. */
export const TOOLS: Record<Tool, { named: string; then: string }> = {
  move: { named: "Move", then: "move" },
  copy: { named: "Copy", then: "copy" },
  "free up": { named: "Free up", then: "free up" },
  "old files": { named: "Old chat files", then: "clear them" },
  duplicates: { named: "Duplicates", then: "clear" },
  organise: { named: "Organise", then: "organise" },
  shrink: { named: "Shrink", then: "shrink" },
  resize: { named: "Resize", then: "resize" },
  jpeg: { named: "Convert to JPG", then: "convert" },
  location: { named: "Remove location", then: "remove it" },
};

/** The engine's refusal, as opposed to a failure. */
export const isLocked = (e: unknown): boolean => /^locked:/.test(e instanceof Error ? e.message : String(e));

/** The day can run out between two answers from the engine, so the clock
 *  has the last word. */
export function standingNow(view: Standing, now: number): Standing["state"] {
  return view.state === "trial" && now >= view.endsMs ? "over" : view.state;
}

export const mayRun = (view: Standing, now: number): boolean => ["owned", "trial"].includes(standingNow(view, now));

/** "17 h left". Hours round down: never promise time that is not there. */
export function leftLine(endsMs: number, now: number): string {
  const minutes = Math.max(1, Math.ceil((endsMs - now) / 60_000));
  return minutes < 60 ? `${minutes} min left` : `${Math.floor(minutes / 60)} h left`;
}

/** "Ends tomorrow at 9:41", for a day started now. */
export function endsLine(now: number, trialMs: number): string {
  const end = new Date(now + trialMs);
  const day = end.toDateString() === new Date(now).toDateString() ? "today" : "tomorrow";
  return `Ends ${day} at ${end.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}.`;
}

/** The menu row's second line. */
export function standingLine(view: UnlockView, now: number): string {
  const state = standingNow(view, now);
  if (state === "trial" && view.state === "trial") return `Free day · ${leftLine(view.endsMs, now)}`;
  if (state === "over") return "Your free day has ended";
  return "One payment, no subscription";
}

/** RevenueCat's failures, by the name of their code. */
const STORE_SAYS: [RegExp, (store: string) => string][] = [
  [/PaymentPending/, (s) => `${s} is still waiting for your payment. Tungstate unlocks once it goes through.`],
  [/ProductAlreadyPurchased/, () => "You already own this. Tap Restore a purchase."],
  [/NetworkError|OfflineConnection/, (s) => `Couldn't reach ${s}. Check the internet connection and try again.`],
  [/PurchaseNotAllowed/, (s) => `${s} doesn't allow purchases on this phone or account.`],
];

export function storeError(raw: unknown, store: string): Plain {
  const text = String(raw instanceof Error ? raw.message : raw);
  const hit = STORE_SAYS.find(([pattern]) => pattern.test(text));
  return { says: hit ? hit[1](store) : `${store} couldn't do that. Try again in a moment.`, detail: text };
}
