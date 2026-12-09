// Guided tour of DevRes recorded through the WebView2 CDP screencast (run through run.ps1).
// Frames -> <dir>\frames\*.jpg + <dir>\frames.json. Optional <dir>\map.js anonymizes names (kept local, never committed).
import { readFileSync, writeFileSync, mkdirSync, rmSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
const dir = process.argv[2];
const here = dirname(fileURLToPath(import.meta.url));
const W = 1280, H = 800;
rmSync(join(dir, "frames"), { recursive: true, force: true }); mkdirSync(join(dir, "frames"));
const targets = await (await fetch("http://127.0.0.1:9223/json")).json();
const ws = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0; const pending = new Map(); const frames = [];
const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
ws.addEventListener("message", (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
  if (msg.method === "Page.screencastFrame") {
    const f = `${String(frames.length).padStart(5, "0")}.jpg`;
    writeFileSync(join(dir, "frames", f), Buffer.from(msg.params.data, "base64"));
    frames.push({ f, t: msg.params.metadata.timestamp });
    send("Page.screencastFrameAck", { sessionId: msg.params.sessionId });
  }
});
const ev = async (e) => (await send("Runtime.evaluate", { expression: e, awaitPromise: true, returnByValue: true })).result?.result?.value;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

await send("Page.enable");
await send("Page.addScriptToEvaluateOnNewDocument", { source: (existsSync(join(dir, "map.js")) ? readFileSync(join(dir, "map.js"), "utf8") : "") + readFileSync(join(here, "inject.js"), "utf8") });
await send("Emulation.setDeviceMetricsOverride", { width: W, height: H, deviceScaleFactor: 1, mobile: false });
await send("Page.reload"); await sleep(4900);
if (await ev("document.documentElement.dataset.theme === 'light'")) { await ev(`document.querySelector('button[title="Thème"]').click()`); await sleep(1200); }
// fake cursor
await ev(`(() => { const c = document.createElement('div'); c.id = 'demo-cursor';
  c.innerHTML = '<svg width="26" height="26" viewBox="0 0 24 24"><path d="M4 2l15 9.5-6.6 1.2 3.9 7.3-2.9 1.5-3.9-7.3L4 19z" fill="#fff" stroke="#111" stroke-width="1.4" stroke-linejoin="round"/></svg><i></i>';
  const st = document.createElement('style'); st.textContent = '#demo-cursor{position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;transition:transform .7s cubic-bezier(.45,.05,.25,1);filter:drop-shadow(0 3px 6px rgba(0,0,0,.45))}#demo-cursor i{position:absolute;left:-14px;top:-14px;width:28px;height:28px;border-radius:50%;background:rgba(124,92,255,.55);transform:scale(0);opacity:0}#demo-cursor.clk i{animation:clk .5s ease-out}@keyframes clk{0%{transform:scale(.2);opacity:1}100%{transform:scale(1.6);opacity:0}}*{scrollbar-width:none}::-webkit-scrollbar{display:none}';
  document.head.append(st); document.body.append(c); c.style.transform = 'translate(640px, 420px)'; })()`);
let cx = 640, cy = 420;
const rect = (sel, i = 0) => ev(`(() => { const e = [...document.querySelectorAll(${JSON.stringify(sel)})][${i}]; if (!e) return null; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, w: r.width, h: r.height }; })()`);
const moveTo = async (x, y, ms = 750) => {
  await ev(`document.getElementById('demo-cursor').style.transitionDuration='${ms}ms'; document.getElementById('demo-cursor').style.transform='translate(${x}px, ${y}px)'`);
  const steps = 8;
  for (let s = 1; s <= steps; s++) { await sleep(ms / steps); await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: cx + ((x - cx) * s) / steps, y: cy + ((y - cy) * s) / steps }); }
  cx = x; cy = y;
};
const click = async (button = "left") => {
  await ev(`(() => { const c = document.getElementById('demo-cursor'); c.classList.remove('clk'); void c.offsetWidth; c.classList.add('clk'); })()`);
  await send("Input.dispatchMouseEvent", { type: "mousePressed", x: cx, y: cy, button, clickCount: 1 });
  await sleep(60);
  await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: cx, y: cy, button, clickCount: 1 });
};
const go = async (sel, i = 0, dx = 0, dy = 0, ms) => { const r = await rect(sel, i); if (!r) { console.log("missing", sel, i); return null; } await moveTo(r.x + dx, r.y + dy, ms); return r; };
const nav = async (i) => { await go(".sidebar .nav", i, -40); await sleep(105); await click(); await ev("document.querySelector('.main')?.scrollTo(0,0)"); };
const scroll = async (y, ms = 900) => { // smooth scroll of the main area
  await ev(`document.querySelector('.main').scrollTo({ top: ${y}, behavior: 'smooth' })`); await sleep(ms); };

await send("Page.startScreencast", { format: "jpeg", quality: 92, maxWidth: W, maxHeight: H, everyNthFrame: 1 });
await sleep(840);
// 1. Overview
await go(".stat.clickable", 0, 30, 10, 900); await sleep(1120);
await go(".stat.clickable", 1, -20, 10); await sleep(909);
await scroll(420, 1200); await sleep(350);
// 2. Memory
await nav(1); await sleep(1050);
await ev(`(() => { const e = [...document.querySelectorAll('.section-title')][1]; document.querySelector('.main').scrollTo({ top: e.offsetTop - 20, behavior: 'smooth' }); })()`); await sleep(909);
if (await go(".search input", 0)) { await click(); for (const ch of "edge") { await send("Input.insertText", { text: ch }); await sleep(98); } await sleep(770);
  for (let k = 0; k < 4; k++) await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 }).then(() => send("Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 }));
  await sleep(350); }
// 3. Docker
await nav(2); await sleep(1540);
// 4. Storage: open the analysed drive, hover the file map
await nav(3); await sleep(1050);
const di = await ev(`[...document.querySelectorAll('.drive')].findIndex((d) => /Analys|il y a/.test(d.innerText) && !/Cliquer/.test(d.innerText))`);
await go(".drive", Math.max(0, di)); await sleep(210); await click();
for (let k = 0; k < 40 && !(await ev("!!document.querySelector('.fmap .chip')")); k++) await sleep(175); await sleep(280);
const m = await rect(".fmap canvas");
if (m) {
  await ev(`(() => { const e = document.querySelector('.fmap'); document.querySelector('.main').scrollTo({ top: e.getBoundingClientRect().top + document.querySelector('.main').scrollTop - 90, behavior: 'smooth' }); })()`); await sleep(840);
  const r = await rect(".fmap canvas");
  for (const [fx, fy] of [[0.18, 0.3], [0.32, 0.62], [0.55, 0.35], [0.72, 0.7], [0.86, 0.25]]) { await moveTo(r.x - r.w / 2 + r.w * fx, r.y - r.h / 2 + r.h * fy, 650); await sleep(489); }
}
// 5. Programs: tiles, size map with logos, open one program's detail (never uninstall)
await nav(4); await sleep(1400);
for (let k = 0; k < 40 && !(await ev("!!document.querySelector('.tm-cell image')")); k++) await sleep(175);
await go(".pg-tile", 0, 0, -40); await sleep(700);
await go(".pg-tile", 2, 0, -40); await sleep(700);
await ev(`(() => { const e = document.querySelector('.tm-cell'); const m = document.querySelector('.main'); m.scrollTo({ top: e.getBoundingClientRect().top + m.scrollTop - 160, behavior: 'smooth' }); })()`); await sleep(900);
for (const i of [0, 2, 4, 1]) { await go(".tm-cell rect", i, 0, 0, 600); await sleep(420); }
await ev(`(() => { const e = document.getElementById('pg-list'); const m = document.querySelector('.main'); m.scrollTo({ top: e.getBoundingClientRect().top + m.scrollTop - 90, behavior: 'smooth' }); })()`); await sleep(900);
await go(".pg-row button[aria-expanded]", 1); await click(); await sleep(1400);
// 6. Cleanup: toggle a few rows, gauge in the button follows
await nav(5); await sleep(1260);
await go(".stat.clickable", 0, 20, 0); await sleep(840);
await ev(`document.querySelector('.main').scrollTo({ top: document.querySelector('.cl-group').offsetTop - 20, behavior: 'smooth' })`); await sleep(770);
for (const i of [0, 1]) { await go(".cl-group.safe .cl-row input", i); await click(); await sleep(489); }
await go(".cl-group.safe .cl-row input", 0); await click(); await sleep(489);
await go(".cl-group.check .cl-row input", 0); await click(); await sleep(420);
await go(".cl-group.check .cl-row input", 1); await click(); await sleep(630);
await go(".cl-group.safe .cl-row button[aria-expanded]", 0); await click(); await sleep(1120);
// 7. WSL settings: switch Auto off and drag the slider
await nav(6); await sleep(1050);
await go(".wsl-slider .auto-chip", 0); await click(); await sleep(420);
const sr = await rect(".wsl-slider input[type=range]", 0);
if (sr) { const thumbX = await ev(`(() => { const i = document.querySelector('.wsl-slider input'); const r = i.getBoundingClientRect(); return r.x + (r.width - 20) * ((+i.value - +i.min) / (+i.max - +i.min)) + 10; })()`);
  await moveTo(thumbX, sr.y, 500);
  await send("Input.dispatchMouseEvent", { type: "mousePressed", x: cx, y: cy, button: "left", clickCount: 1 });
  const to = sr.x - sr.w / 2 + sr.w * 0.3;
  for (let s = 1; s <= 20; s++) { cx = thumbX + ((to - thumbX) * s) / 20; await ev(`document.getElementById('demo-cursor').style.transitionDuration='0ms'; document.getElementById('demo-cursor').style.transform='translate(${cx}px, ${cy}px)'`); await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: cx, y: cy, button: "left", buttons: 1 }); await sleep(45); }
  await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: cx, y: cy, button: "left", clickCount: 1 }); await sleep(630);
}
await go(".pmenu-btn", 0); await click(); await sleep(1050);
await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 }); await sleep(280);
// 8. Light theme, back to the overview
await go('button[title="Thème"]', 0); await click(); await sleep(350);
await nav(0); await sleep(1680);
await send("Page.stopScreencast"); await sleep(210);
writeFileSync(join(dir, "frames.json"), JSON.stringify(frames));
console.log("frames:", frames.length, "duration:", (frames.at(-1).t - frames[0].t).toFixed(1), "s");
console.log("leaks:", await ev(`(() => { const t = document.body.innerText; return (window.__DEMO_MAP || []).filter(([a]) => new RegExp(a, "i").test(t)).length; })()`));
ws.close();
