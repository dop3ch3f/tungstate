// The mark a place carries on its tab and rows: home, this phone, a card, or
// a connection in its kind's colour.
import { test } from "node:test";
import assert from "node:assert/strict";

const { CARD_LOOK, PHONE_LOOK, connectionLook, folderLook } = await import("../src/phone/lib/look.ts");
const volumes = [
  { label: "Internal storage", path: "/storage/emulated/0", removable: false },
  { label: "SD card", path: "/storage/1A2B-3C4D", removable: true },
];
const schemes = { Area51: "smb", "Area51-Photos": "ftp" };
const schemeOf = (name) => schemes[name];

test("folders on the phone, a card and connections each get their own mark", () => {
  assert.equal(folderLook("/storage/emulated/0/DCIM", volumes, schemeOf), PHONE_LOOK);
  assert.equal(folderLook("/storage/1A2B-3C4D/Music", volumes, schemeOf), CARD_LOOK);
  assert.deepEqual(folderLook("Area51:Photos", volumes, schemeOf), connectionLook("smb"));
});

test("an FTP and an SMB connection are told apart by colour", () => {
  assert.notEqual(connectionLook("ftp").tint, connectionLook("smb").tint);
  assert.equal(connectionLook("ftps").tint, connectionLook("ftp").tint, "FTP over TLS is still FTP");
  assert.equal(connectionLook(undefined).art, "nas", "a connection not loaded yet still looks like one");
});

test("Files home's grid is three full rows, and Chat apps stands for every chat app", async () => {
  const { CATEGORIES, CHATS, TILES } = await import("../src/phone/lib/look.ts");
  assert.equal(TILES.length % 3, 0);
  assert.equal(new Set(CATEGORIES.map((c) => c.id)).size, CATEGORIES.length);
  // Every category is reachable: from its own tile, or through Chat apps.
  const reachable = new Set([...TILES.map((t) => t.id), ...CHATS]);
  for (const c of CATEGORIES) assert.ok(reachable.has(c.id), c.id);
  assert.ok(TILES.some((t) => t.id === "chats"));
  assert.ok(!TILES.some((t) => CHATS.includes(t.id)));
});
