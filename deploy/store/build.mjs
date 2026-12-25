#!/usr/bin/env node
/**
 * Makes Google Play's pictures into android/: the icon, the feature graphic
 * and the phone screenshots. The screens are the app's own code answering
 * sample data (ui/src/dev/phone-mock.ts, `?shop`), photographed in Chrome.
 *
 *   node deploy/store/build.mjs            # everything, about two minutes
 *   node deploy/store/build.mjs icon       # or: feature, phone
 *   node deploy/store/build.mjs 03-moving  # one screenshot
 *
 * Needs Chrome, ImageMagick (`magick`), `rsvg-convert` and ui's node_modules.
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const ui = join(here, "../../crates/tungstate-gui/ui");
const out = join(here, "android");
mkdirSync(join(out, "phone"), { recursive: true });

const INK = "#151515", PAPER = "#fdfdf8";
const CAMERA = "/storage/emulated/0/DCIM/Camera";
/** In the order Google shows them. The first three are what most people see,
 *  and managing files has to lead: it is why the app may ask for all of them. */
const SHOTS = [
  { name: "01-files", ground: "#f7a501", ink: INK, says: "Your phone and your NAS in one file manager", query: "" },
  { name: "02-folder", ground: "#7fd4ff", ink: INK, says: "See what’s in a folder before you open anything", query: `open=${CAMERA}&view=tiles` },
  { name: "03-moving", ground: "#1d4aff", ink: PAPER, says: "Every copy is checked before the original goes", query: "busy", wait: 45_000, tap: "Show current file" },
  { name: "04-free-up", ground: "#ff7a90", ink: INK, says: "Move old photos and videos to your NAS", query: "tab=free&view=tiles" },
  { name: "05-connections", ground: "#7b3fe4", ink: PAPER, says: "Finds the servers on your Wi-Fi", query: "tab=connections" },
  { name: "06-duplicates", ground: "#2f8f4e", ink: PAPER, says: "Clear duplicates. One copy always stays.", query: "tab=dupes&press=Find duplicates" },
  { name: "07-organise", ground: "#f54e00", ink: PAPER, says: "Sort a messy folder, and put it back if you like", query: "tab=organise&press=See what would move|See where they go" },
];

const want = process.argv[2];
const known = ["icon", "feature", "phone", ...SHOTS.map((s) => s.name)];
if (want && !known.includes(want)) {
  console.error(`no picture "${want}"; there is ${known.join(", ")}`);
  process.exit(1);
}
const shots = SHOTS.filter((s) => !want || want === "phone" || want === s.name);

const font = `data:font/ttf;base64,${readFileSync(join(ui, "src/dev/shop/Roboto.ttf")).toString("base64")}`;
const page = (body, css) => `<!doctype html><meta charset="utf-8"><style>
@font-face { font-family: Roboto; src: url("${font}"); font-weight: 100 900; font-stretch: 75% 100%; }
* { box-sizing: border-box; margin: 0; } body { font-family: Roboto; overflow: hidden; } ${css}</style>${body}`;

const frame = (shot, png) => page(`<h1>${shot.says}</h1><img src="data:image/png;base64,${png}">`, `
body { width: 1080px; height: 1920px; background: ${shot.ground}; color: ${shot.ink}; }
h1 { position: absolute; left: 150px; right: 110px; top: 88px; height: 220px; display: flex; align-items: end; font-size: 86px; line-height: 1.06; font-weight: 800; letter-spacing: -0.025em; text-wrap: balance; }
img { position: absolute; left: 150px; top: 364px; width: 780px; height: 1440px; border: 6px solid ${INK}; border-radius: 34px; box-shadow: 16px 16px 0 ${INK}; }`);

/** The app's own picture of a send (phone/ui/PScene.vue), with paper inside the phone. */
const SEND = [
  ".xxxxx..............xxxx", ".xpppx.............xoooo", ".xpopx.............xxxxx", ".xpppx...a..a..a...xoooo", ".xpppx....a..a..a..xxxxx",
  ".xpppx...a..a..a...xoooo", ".xpppx.............xxxxx", ".xpppx.............xoooo", ".xxxxx.............xxxxx", "..xx...............xx.xx",
];
const FILL = { x: INK, o: "#1d4aff", p: PAPER, a: PAPER };
const squares = SEND.flatMap((row, y) => [...row].map((c, x) => (FILL[c] ? `<path d="M${x} ${y}h1v1h-1z" fill="${FILL[c]}"/>` : ""))).join("");
const banner = page(`<h1>Tungstate</h1><p>Move files from your phone to your NAS, with every copy checked.</p><svg viewBox="1 0 23 10" shape-rendering="crispEdges">${squares}</svg>`, `
body { width: 1024px; height: 500px; background: #f7a501; color: ${INK}; }
h1 { position: absolute; left: 64px; top: 132px; font-size: 88px; line-height: 1; font-weight: 800; letter-spacing: -0.035em; }
p { position: absolute; left: 68px; top: 250px; width: 370px; font-size: 32px; line-height: 1.28; font-weight: 500; }
svg { position: absolute; right: 64px; top: 155px; width: 437px; height: 190px; }`);

// ── the phone preview, on a port of its own so a preview already open is left alone ──
const APP = "http://localhost:5189";
const preview = shots.length ? spawn(process.execPath, [join(ui, "node_modules/vite/bin/vite.js"), "--port", "5189", "--strictPort"], { cwd: ui, stdio: "ignore" }) : null;
for (let i = 0; preview; i++) {
  if (preview.exitCode !== null || i > 100) throw new Error("the preview did not start (is port 5189 taken, or `npm ci` missing in ui/?)");
  if (await fetch(`${APP}/phone.html`).then((r) => r.ok, () => false)) break;
  await new Promise((r) => setTimeout(r, 200));
}

// ── Chrome, driven over its own protocol: headless `--screenshot` cannot make
// a window this narrow, and cannot wait for a transfer to get part-way. ──
const profile = mkdtempSync(join(tmpdir(), "play-art-"));
const chrome = spawn("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", ["--headless=new", "--hide-scrollbars", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const port = await new Promise((done, fail) => {
  let said = "";
  chrome.stderr.on("data", (d) => { said += d; const at = /127\.0\.0\.1:(\d+)/.exec(said); if (at) done(at[1]); });
  chrome.on("exit", () => fail(new Error(said)));
});
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

async function shoot({ url, html, width, height, scale, wait = 0, tap }) {
  const target = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: "PUT" })).json();
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  let id = 0;
  const waiting = new Map();
  ws.onmessage = (m) => { const got = JSON.parse(m.data); if (got.id) { waiting.get(got.id)?.(got); waiting.delete(got.id); } };
  const send = async (method, params = {}) => {
    const mine = ++id;
    const got = await new Promise((done) => { waiting.set(mine, done); ws.send(JSON.stringify({ id: mine, method, params })); });
    if (got.error) throw new Error(`${method}: ${got.error.message}`);
    return got.result;
  };
  const evaluate = async (expression) => (await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result.value;
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
  await send("Page.enable");
  await send("Page.bringToFront");
  if (url) {
    await send("Page.navigate", { url });
    for (let i = 0; (await evaluate("document.documentElement.dataset.ready")) !== "1"; i++) {
      if (i > 100) throw new Error(`never ready: ${url}`);
      await pause(200);
    }
    const title = await evaluate("document.title");
    if (title !== "Tungstate") throw new Error(title);
  } else {
    const { frameTree } = await send("Page.getFrameTree");
    await send("Page.setDocumentContent", { frameId: frameTree.frame.id, html });
  }
  await evaluate("document.fonts.ready.then(() => 1)");
  await pause(1500 + wait);
  if (tap) {
    // While a long video is on its way, so the list still shows it when photographed.
    const starting = String.raw`/VID_\S+\s+\d+ MB\s+Sending\s+[1-4]?\d%/.test(document.body.innerText)`;
    for (let i = 0; !(await evaluate(starting)); i++) {
      if (i > 600) throw new Error("no video ever started");
      await pause(50);
    }
    await evaluate(`[...document.querySelectorAll("button")].find((b) => b.textContent.includes(${JSON.stringify(tap)}))?.click()`);
    await pause(1200);
  }
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  ws.close();
  await fetch(`http://127.0.0.1:${port}/json/close/${target.id}`);
  return data;
}
/** Google refuses a picture with a transparent layer (the icon may have one). */
function save(name, png) {
  const at = join(out, `${name}.png`);
  writeFileSync(at, Buffer.from(png, "base64"));
  execFileSync("magick", [at, "-alpha", "off", "-strip", `PNG24:${at}`]);
  console.log(at);
}

try {
  if (!want || want === "icon") {
    execFileSync("rsvg-convert", ["-w", "512", "-h", "512", join(here, "src/icon.svg"), "-o", join(out, "icon-512.png")]);
    console.log(join(out, "icon-512.png"));
  }
  if (!want || want === "feature") save("feature-graphic-1024x500", await shoot({ html: banner, width: 1024, height: 500, scale: 1 }));
  // One at a time: Chrome slows pages that are not in front, and the Moving
  // list then stops following its file.
  for (const shot of shots) {
    const screen = await shoot({ url: `${APP}/phone.html?shop&android&tall=720&${encodeURI(shot.query)}`, width: 390, height: 720, scale: 2, wait: shot.wait, tap: shot.tap });
    save(`phone/${shot.name}`, await shoot({ html: frame(shot, screen), width: 1080, height: 1920, scale: 1 }));
  }
} finally {
  preview?.kill();
  chrome.kill();
  await new Promise((r) => chrome.once("exit", r));
  // Chrome's helpers can still be writing here for a moment after it goes.
  rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
