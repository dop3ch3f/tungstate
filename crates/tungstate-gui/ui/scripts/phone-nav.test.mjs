// Connections lives inside Settings: the tab bar shows Settings while it is open.
import { test } from "node:test";
import assert from "node:assert/strict";
import { tabOf } from "../src/phone/nav.ts";

test("Connections counts as the Settings tab; every tab is its own", () => {
  assert.equal(tabOf("connections"), "settings");
  for (const t of ["files", "free", "dupes", "organise", "settings"]) assert.equal(tabOf(t), t);
});
