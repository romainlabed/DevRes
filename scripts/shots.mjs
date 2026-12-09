// Screenshots of every page, light and dark, through WebView2's DevTools port.
// Usage: node scripts/shots.mjs <outDir> [port]
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const out = process.argv[2] ?? "shots";
const port = process.argv[3] ?? "9223";
mkdirSync(out, { recursive: true });
const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const page = targets.find((t) => t.type === "page");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0;
const pending = new Map();
ws.addEventListener("message", (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
});
const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const evalJs = async (expr) => (await send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true })).result?.result?.value;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const n = await evalJs("document.querySelectorAll('.sidebar .nav').length");
const only = process.env.SHOTS_ONLY; // e.g. "0,3"
for (const theme of (process.env.SHOTS_THEMES ?? "dark,light").split(",")) {
  await evalJs(`document.documentElement.dataset.theme = '${theme}'`);
  for (let i = 0; i < n; i++) {
    if (only && !only.split(",").includes(String(i))) continue;
    await evalJs(`document.querySelectorAll('.sidebar .nav')[${i}].click()`);
    await sleep(Number(process.env.SHOTS_WAIT ?? 1800));
    const name = await evalJs(`document.querySelectorAll('.sidebar .nav')[${i}].innerText.trim()`);
    const shot = await send("Page.captureScreenshot", { format: "png" });
    const file = join(out, `${theme}-${i}-${name.replace(/[^\w]+/g, "_")}.png`);
    writeFileSync(file, Buffer.from(shot.result.data, "base64"));
    console.log(file);
    const scroll = process.env.SHOTS_SCROLL; // "1": also capture the page bottom; a CSS selector: scroll it into view
    if (scroll) {
      await evalJs(scroll === "1" ? "document.querySelector('.main').scrollTo(0, 1e6)" : `[...document.querySelectorAll(${JSON.stringify(scroll)})].pop()?.scrollIntoView()`);
      await sleep(500);
      const s2 = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(file.replace(/\.png$/, "-bottom.png"), Buffer.from(s2.result.data, "base64"));
      await evalJs("document.querySelector('.main').scrollTo(0, 0)");
    }
    const tabs = process.env.SHOTS_TABS; // CSS selector of in-page tabs (e.g. ".settings-nav .nav"): one capture per tab
    const nt = tabs ? await evalJs(`document.querySelectorAll(${JSON.stringify(tabs)}).length`) : 0;
    for (let j = 0; j < nt; j++) {
      const label = await evalJs(`(() => { const b = document.querySelectorAll(${JSON.stringify(tabs)})[${j}]; b.click(); return b.innerText.trim(); })()`);
      await sleep(700);
      const s3 = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(file.replace(/\.png$/, `-${j}-${label.replace(/[^\w]+/g, "_")}.png`), Buffer.from(s3.result.data, "base64"));
    }
  }
}
const errors = await evalJs("JSON.stringify(window.__errors ?? [])");
console.log("errors:", errors);
ws.close();
