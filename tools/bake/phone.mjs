// phone.mjs: time a baked page (tools/bake/html.mjs) on an emulated phone.
//
//   node tools/bake/phone.mjs out-dir/index.html [--cpu 4] [--net 4g|none]
//
// Headless Chrome, a fresh profile, cache off, a 390x844 phone viewport,
// the CPU slowed --cpu times (DevTools' "mid-tier mobile" is 4) and, with
// --net 4g, a 9 Mbps / 170 ms round-trip link. The page is served over
// local HTTP so the network setting applies. Prints one JSON line:
//   readyMs    navigation start to the first run's values on screen
//   slideMs    one slider move: the module's re-run, as the page times it
//   requests, bytes   what the load fetched
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const argv = process.argv.slice(2);
const opt = (k, d) => { const i = argv.indexOf(k); if (i < 0) return d; const v = argv[i + 1]; argv.splice(i, 2); return v; };
const cpu = Number(opt('--cpu', '4'));
const net = opt('--net', 'none');
const [file] = argv;
if (!file) { console.error('usage: node tools/bake/phone.mjs index.html [--cpu 4] [--net 4g|none]'); process.exit(2); }
const body = readFileSync(file);
// only the page itself: a browser's own /favicon.ico gets a 404, not a second copy
const srv = createServer((req, res) => {
    if (req.url !== '/') { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' });
    res.end(body);
});
await new Promise((r) => srv.listen(0, '127.0.0.1', r));
const url = `http://127.0.0.1:${srv.address().port}/`;

const CH = process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
const port = 9660 + Math.floor(Math.random() * 200), prof = mkdtempSync(join(tmpdir(), 'bake-'));
const c = spawn(CH, ['--headless=new', `--user-data-dir=${prof}`, `--remote-debugging-port=${port}`, '--no-first-run', 'about:blank'], { stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let list; for (let i = 0; i < 40 && !list; i++) { await sleep(250); list = await fetch(`http://127.0.0.1:${port}/json/list`).then((r) => r.json()).catch(() => null); }
const ws = new WebSocket(list.find((x) => x.type === 'page').webSocketDebuggerUrl);
let id = 0, requests = 0, bytes = 0; const pend = new Map();
ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    if (d.id && pend.has(d.id)) { pend.get(d.id)(d); pend.delete(d.id); return; }
    // data: URLs (the inline PNGs) fire this too; only a network fetch counts
    if (d.method === 'Network.requestWillBeSent' && /^https?:/.test(d.params.request.url) && !d.params.request.url.endsWith('/favicon.ico')) requests++;
    if (d.method === 'Network.loadingFinished') bytes += d.params.encodedDataLength;
};
const call = (method, params = {}) => new Promise((res) => { const i = ++id; pend.set(i, res); ws.send(JSON.stringify({ id: i, method, params })); });
const ev = async (e) => (await call('Runtime.evaluate', { expression: e, returnByValue: true, awaitPromise: true })).result?.result?.value;
await new Promise((r) => (ws.onopen = r));
await call('Network.enable');
await call('Network.setCacheDisabled', { cacheDisabled: true });
if (net === '4g') await call('Network.emulateNetworkConditions', { offline: false, latency: 170, downloadThroughput: (9e6 / 8), uploadThroughput: (9e6 / 8) });
await call('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
await call('Emulation.setCPUThrottlingRate', { rate: cpu });
await call('Page.navigate', { url });
let ready = null;
for (let i = 0; i < 120 && ready == null; i++) { await sleep(100); ready = await ev('window.__bake ? window.__bake.ready : null'); }
const slide = await ev(`new Promise((done) => {
  const el = document.querySelector('#widgets input');
  el.value = Number(el.max) - 1; el.dispatchEvent(new Event('input'));
  const start = window.__bake.runs;
  const t = setInterval(() => { if (window.__bake.runs > start) { clearInterval(t); done(window.__bake.runMs); } }, 20);
})`);
console.log(JSON.stringify({ file, cpu, net, readyMs: ready == null ? null : Math.round(ready), slideMs: slide == null ? null : Math.round(slide), requests, kb: Math.round(bytes / 1024) }));
ws.close(); c.kill(); srv.close();
