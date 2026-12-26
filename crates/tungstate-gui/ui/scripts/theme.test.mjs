// Which look a stored choice and the system setting come to.
import { test } from "node:test";
import assert from "node:assert/strict";
import { choiceOf, resolve } from "../src/lib/theme.ts";

test("matching the system is retro, light or dark with it", () => {
  assert.deepEqual(resolve("system", false), { theme: "retro", tone: "light" });
  assert.deepEqual(resolve("system", true), { theme: "retro", tone: "dark" });
});

test("a pinned theme ignores the system", () => {
  assert.deepEqual(resolve("paper", true), { theme: "paper", tone: "light" });
  assert.deepEqual(resolve("graphite", false), { theme: "graphite", tone: "dark" });
  assert.deepEqual(resolve("retro-dark", false), { theme: "retro", tone: "dark" });
});

test("nothing stored, or something this version does not know, is the system", () => {
  assert.equal(choiceOf(null), "system");
  assert.equal(choiceOf("neon"), "system");
  assert.equal(choiceOf("paper"), "paper");
});

// The phone's picker: a look, and light, dark or the system's.
import { pickOf, storedOf, wearing, choiceOfPick } from "../src/lib/theme.ts";

test("every desktop name reads back as the pick it always meant", () => {
  assert.deepEqual(pickOf("system"), { look: "retro", tone: "system" });
  assert.deepEqual(pickOf("retro-dark"), { look: "retro", tone: "dark" });
  assert.deepEqual(pickOf("graphite"), { look: "paper", tone: "dark" });
  assert.deepEqual(pickOf("paper"), { look: "paper", tone: "light" });
});

test("a pick with a desktop name is stored under it, so an older build still reads it", () => {
  assert.equal(storedOf({ look: "paper", tone: "dark" }), "graphite");
  assert.equal(storedOf({ look: "retro", tone: "system" }), "system");
  assert.equal(storedOf({ look: "paper", tone: "system" }), "paper/system");
  assert.deepEqual(pickOf("paper/system"), { look: "paper", tone: "system" });
});

test("nothing stored, or a pick this version does not know, is retro with the system", () => {
  for (const stored of [null, "", "neon/dark", "paper/dusk"]) {
    assert.deepEqual(pickOf(stored), { look: "retro", tone: "system" });
  }
});

test("paper and graphite are one look's two sides, chosen by the tone", () => {
  assert.deepEqual(wearing({ look: "paper", tone: "system" }, false), { theme: "paper", tone: "light" });
  assert.deepEqual(wearing({ look: "paper", tone: "system" }, true), { theme: "graphite", tone: "dark" });
  assert.deepEqual(wearing({ look: "paper", tone: "light" }, true), { theme: "paper", tone: "light" });
  assert.deepEqual(wearing({ look: "retro", tone: "dark" }, false), { theme: "retro", tone: "dark" });
});

test("the desktop list has no entry for paper following the system", () => {
  assert.equal(choiceOfPick({ look: "paper", tone: "system" }), null);
  assert.equal(choiceOfPick({ look: "retro", tone: "light" }), "retro");
});

import { PHONE_DEFAULT } from "../src/lib/theme.ts";

test("a phone that never picked starts on Clean with the system; a desktop on retro", () => {
  assert.deepEqual(pickOf(null, PHONE_DEFAULT), { look: "clean", tone: "system" });
  assert.deepEqual(pickOf(null), { look: "retro", tone: "system" });
  // Having picked retro with the system is stored as "system", and stays retro.
  assert.deepEqual(pickOf(storedOf({ look: "retro", tone: "system" }), PHONE_DEFAULT), { look: "retro", tone: "system" });
});

test("Clean wears its own theme in both tones, and round-trips through storage", () => {
  assert.deepEqual(wearing({ look: "clean", tone: "system" }, true), { theme: "clean", tone: "dark" });
  assert.deepEqual(wearing({ look: "clean", tone: "light" }, true), { theme: "clean", tone: "light" });
  assert.equal(storedOf({ look: "clean", tone: "dark" }), "clean/dark");
  assert.deepEqual(pickOf("clean/dark"), { look: "clean", tone: "dark" });
});
