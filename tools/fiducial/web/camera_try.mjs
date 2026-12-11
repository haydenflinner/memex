// Headless proof that a browser page sees an AprilTag through the camera API.
// Serves web/ on localhost (a secure context), opens index.html in Chrome for
// Testing with a Y4M clip as the fake camera, waits, reads window.__fid and
// saves a screenshot. usage: node web/camera_try.mjs out/tags.y4m [out/shot.png]
import { spawn } from 'node:child_process';
import { readdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const clip = resolve(process.argv[2]);
const shot = resolve(process.argv[3] ?? 'out/camera-shot.png');
const port = 5000 + Math.floor(Math.random() * 900);
const dport = 9300 + Math.floor(Math.random() * 600);
const cft = join(homedir(), '.cache/puppeteer/chrome');
const chrome = join(cft, readdirSync(cft).sort().at(-1), 'chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing');

const server = spawn('python3', ['-m', 'http.server', String(port), '--bind', '127.0.0.1', '-d', here], { stdio: 'ignore' });
const profile = join(dirname(clip), 'chrome-profile');
const browser = spawn(chrome, [
  '--headless=new', `--remote-debugging-port=${dport}`, `--user-data-dir=${profile}`,
  '--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', `--use-file-for-fake-video-capture=${clip}`,
  '--no-first-run', '--window-size=1400,1000', 'about:blank',
], { stdio: 'ignore' });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const done = (code) => { browser.kill(); server.kill(); process.exit(code); };
try {
  let tabs;
  for (let i = 0; i < 50 && !tabs; i++) { await sleep(200); tabs = await fetch(`http://127.0.0.1:${dport}/json`).then((r) => r.json()).catch(() => null); }
  const page = tabs.find((t) => t.type === 'page');
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener('open', r, { once: true }));
  let id = 0; const wait = new Map();
  ws.addEventListener('message', (e) => { const m = JSON.parse(e.data); wait.get(m.id)?.(m); });
  const call = (method, params = {}) => new Promise((r) => { wait.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
  const evaluate = async (expr) => (await call('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true })).result?.result?.value;
  await call('Page.navigate', { url: `http://127.0.0.1:${port}/index.html` });
  await sleep(8000);
  const fid = await evaluate(`(() => { const f = window.__fid; if (!f) return null; const ms = [...f.ms].sort((a, b) => a - b);
    return { error: f.error, frames: f.frames, framesWithTag: f.hits, ids: f.ids, medianMs: ms[ms.length >> 1], p95Ms: ms[Math.floor(ms.length * 0.95)],
             size: [document.getElementById('view').width, document.getElementById('view').height], last: f.last.map(t => t.id), ua: navigator.userAgent }; })()`);
  fid.barcodeDetector = await evaluate(`(async () => typeof BarcodeDetector === 'undefined' ? 'absent' : (await BarcodeDetector.getSupportedFormats()).join(' '))()`);
  const png = await call('Page.captureScreenshot', { format: 'png' });
  writeFileSync(shot, Buffer.from(png.result.data, 'base64'));
  console.log(JSON.stringify(fid, null, 1));
  done(fid && !fid.error && fid.framesWithTag > 0 ? 0 : 1);
} catch (e) { console.error(e); done(2); }
