// Free up's old chat files: what is old enough, where it came from, and
// what starts ticked.
import { test } from "node:test";
import assert from "node:assert/strict";

const { oldFiles, groupsOf, originOf, startsTicked, cutoffOf } = await import("../src/phone/lib/oldfiles.ts");

const WA = "/storage/emulated/0/Android/media/com.whatsapp/WhatsApp/Media";
const NOW = Date.UTC(2026, 11, 27);
const DAY = 86_400_000;
const file = (path, size, daysOld) => ({ path, name: path.split("/").pop(), size, modifiedMs: daysOld === null ? 0 : NOW - daysOld * DAY });

test("statuses and sent files are told apart from received ones", () => {
  assert.equal(originOf(`${WA}/.Statuses/a.jpg`, "whatsapp"), "status");
  assert.equal(originOf(`${WA}/WhatsApp Images/Sent/IMG-1.jpg`, "whatsapp"), "sent");
  assert.equal(originOf(`${WA}/WhatsApp Images/IMG-2.jpg`, "whatsapp"), "received");
  assert.equal(originOf("/storage/emulated/0/Telegram/Telegram Images/x.jpg", "telegram"), "received");
  assert.equal(originOf("/storage/emulated/0/Download/x.pdf", "downloads"), "download");
});

test("only files older than the cutoff are kept, biggest first", () => {
  const cutoff = cutoffOf(6, NOW);
  const found = oldFiles(
    [["whatsapp", [file(`${WA}/WhatsApp Images/new.jpg`, 9, 10), file(`${WA}/WhatsApp Images/old.jpg`, 5, 400), file(`${WA}/WhatsApp Video/older.mp4`, 50, 900), file(`${WA}/undated.jpg`, 7, null), file(`${WA}/.Statuses/.nomedia`, 0, 900)]]],
    cutoff,
  );
  assert.deepEqual(found.map((f) => f.name), ["older.mp4", "old.jpg"]);
});

test("a file in two lists is kept once, under the chat app", () => {
  const tg = file("/storage/emulated/0/Download/Telegram/doc.pdf", 4, 400);
  const found = oldFiles([["telegram", [tg]], ["downloads", [tg]]], cutoffOf(1, NOW));
  assert.equal(found.length, 1);
  assert.equal(found[0].source, "telegram");
});

test("sent files and statuses start ticked; received ones and downloads do not", () => {
  const found = oldFiles(
    [
      ["whatsapp", [file(`${WA}/.Statuses/s.jpg`, 1, 400), file(`${WA}/WhatsApp Images/Sent/a.jpg`, 2, 400), file(`${WA}/WhatsApp Images/b.jpg`, 4, 400)]],
      ["downloads", [file("/storage/emulated/0/Download/c.zip", 8, 400)]],
    ],
    cutoffOf(1, NOW),
  );
  const ticked = new Set(found.filter(startsTicked).map((f) => f.path));
  const groups = groupsOf(found, ticked);
  assert.deepEqual(groups.map((g) => [g.origin, g.items.length, g.ticked, g.tickedBytes]), [
    ["status", 1, 1, 1],
    ["sent", 1, 1, 2],
    ["received", 1, 0, 0],
    ["download", 1, 0, 0],
  ]);
});

test("the cutoff goes back by calendar months", () => {
  assert.equal(new Date(cutoffOf(1, Date.UTC(2026, 2, 15, 12))).getUTCMonth(), 1);
  assert.equal(new Date(cutoffOf(12, Date.UTC(2026, 2, 15, 12))).getUTCFullYear(), 2025);
});
