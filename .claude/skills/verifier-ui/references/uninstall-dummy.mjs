// End-to-end uninstall of the HKCU dummy entry "DevRes Test Dummy" only (see SKILL.md).
// Usage: node uninstall-dummy.mjs <outDir>   (debug app running with port 9223)
import { writeFileSync } from "node:fs";
const out = process.argv[2];
const targets = await (await fetch("http://127.0.0.1:9223/json")).json();
const ws = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0; const pending = new Map();
ws.addEventListener("message", (m) => { const msg = JSON.parse(m.data); if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); } });
const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const ev = async (e) => (await send("Runtime.evaluate", { expression: e, awaitPromise: true, returnByValue: true })).result?.result?.value;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = async (name) => { const s = await send("Page.captureScreenshot", { format: "png" }); writeFileSync(`${out}\\un-${name}.png`, Buffer.from(s.result.data, "base64")); console.log(name); };
await ev(`[...document.querySelectorAll('.sidebar .nav')].find(b => b.innerText.trim() === 'Programmes').click()`);
await sleep(15000);
// search the dummy (React-controlled input)
await ev(`(() => { const i = document.querySelector('.search input'); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; set.call(i, 'DevRes Test Dummy'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
await sleep(500);
const rows = await ev(`[...document.querySelectorAll('.pg-row')].map(r => r.innerText.split('\\n')[0])`);
console.log("rows", JSON.stringify(rows));
if (rows.length !== 1 || !rows[0].includes("DevRes Test Dummy")) { console.log("ABORT: dummy not alone"); process.exit(1); }
await ev(`document.querySelector('.pg-row .btn.danger').click()`); await sleep(600);
await shot("1-dialog");
const title = await ev(`document.querySelector('.modal h3').innerText`);
console.log("title", title);
if (!title.includes("DevRes Test Dummy")) { console.log("ABORT"); process.exit(1); }
await ev(`document.querySelector('.modal .foot .btn:last-child').click()`);
await sleep(8000);
await shot("2-leftovers");
const t2 = await ev(`document.querySelector('.modal h3')?.innerText ?? ''`);
console.log("second dialog", t2, await ev(`document.querySelector('.modal ul')?.innerText ?? ''`));
if (t2.includes("DevRes Test Dummy")) { await ev(`document.querySelector('.modal .foot .btn:last-child').click()`); await sleep(3000); }
await shot("3-done");
console.log("toasts", await ev(`[...document.querySelectorAll('.toast')].map(t => t.innerText).join(' | ')`));

ws.close();
