// 🎨/gpu-commons-oom: opening the commons must not blow Chrome's GPU
// process. The fixture is the 2026-11-23 @devon/commons (1517 strokes,
// ink to y≈13700), frozen. The run adopts it with `?open=`, cold-loads
// it by its hash route in headless Chrome with WebGPU, and samples the
// physical footprint of the browser's --type=gpu-process child every
// 250 ms while the ink replays, then while the page pans and zooms.
//
// It checks that:
// - the GPU process stays under 1.5 GB while the ink replays;
// - it stays under 1.5 GB while the page pans and zooms, and comes back
//   near where the load settled;
// - a second replay (`resync`, the remote-change path) gives every layer
//   the same pixels (each layer's 36 px thumbnail, hashed);
// - the console shows no WebGPU validation error (a destroyed texture
//   that a later submit still names would show here).
//
// Numbers, headless Chrome 158 on an M3 Max, GPU process footprint:
//   before (darkly 153b2873, rAF yield every 4 strokes):
//     replay peak 2608 MB, settled 2100 MB, 1103 MB only after a forced GC
//   after (darkly destroys retired stroke buffers, replay drains the
//   queue every 16 MB of stroke buffers):
//     replay peak ~1210 MB, settled ~650 MB, pan/zoom 640-1060 MB
//
// Exit 2 with a SKIP line when the browser has no WebGPU adapter.
// Run heavy browser suites under tools/build-lock (AGENTS.md).
//
// r[verify ink.replay.memory] r[verify ink.replay.frees] r[verify ink.replay.paced]
import { execFile, execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const execFileP = promisify(execFile);
const LIMIT_MB = 1536;
const STROKES = 1517;
const FIXTURE = 'test/fixtures/commons-2026-11-23.loro';
const web = fileURLToPath(new URL('..', import.meta.url));
const SERVED = 'e2e-fixtures/commons-2026-11-23.loro';
copyFileSync(web + FIXTURE, web + 'public/' + SERVED);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// The GPU process of the Chrome we launched.
function gpuPid(root) {
    const out = execFileSync('ps', ['-axo', 'pid=,ppid=,command='], { encoding: 'utf8' });
    for (const l of out.split('\n')) {
        const m = /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(l);
        if (m && +m[2] === root && m[3].includes('--type=gpu-process')) return +m[1];
    }
    return null;
}

/// Physical footprint in MB: macOS `footprint` counts the Metal
/// allocations that the resident set misses. Elsewhere, the resident set.
const FOOTPRINT = existsSync('/usr/bin/footprint');
async function gpuMB(pid) {
    try {
        if (FOOTPRINT) {
            const { stdout } = await execFileP('/usr/bin/footprint', ['-pid', String(pid)]);
            const m = /Footprint:\s*(\d[\d,.]*)\s*(KB|MB|GB)/.exec(stdout);
            if (!m) return null;
            const n = Number(m[1].replace(/,/g, ''));
            return Math.round(m[2] === 'GB' ? n * 1024 : m[2] === 'KB' ? n / 1024 : n);
        }
        const { stdout } = await execFileP('ps', ['-o', 'rss=', '-p', String(pid)]);
        return Math.round(Number(stdout.trim()) / 1024);
    } catch {
        return null;
    }
}

// Counts replayed strokes from the first engine call on, so the run
// knows when the replay is over.
const HOOK = `(() => {
  window.__gc = { ends: 0, lastEnd: 0 };
  const iv = setInterval(() => {
    const eng = window.__lit?.engine;
    const api = eng?.api;
    if (!api || api.__gcWrapped) return;
    api.__gcWrapped = true;
    if (typeof eng.__strokeEnds === 'function') {
      __gc.ends = eng.__strokeEnds();
      __gc.lastEnd = typeof eng.__lastStrokeEnd === 'function' ? eng.__lastStrokeEnd() : performance.now();
    }
    const end = api.endStroke.bind(api);
    api.endStroke = (a) => { __gc.ends++; __gc.lastEnd = performance.now(); return end(a); };
    clearInterval(iv);
  }, 1);
})()`;

// Every engine layer's thumbnail, in layer-key order, hashed. darkly
// fills the 36 px thumbnails a frame after a layer's pixels change.
const THUMBS = `(async () => {
  const doc = __lit.doc, api = __lit.engine.api;
  const keys = [...doc.engineLayers.keys()].sort();
  const parts = [];
  let inked = 0;
  for (const k of keys) {
    const { bytes } = await api.nodeThumbnail({ node_id: doc.engineLayers.get(k), width: 36, height: 36 });
    if (bytes.some((b) => b !== 0)) inked++;
    parts.push(bytes);
  }
  const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of parts) { all.set(p, o); o += p.length; }
  const h = new Uint8Array(await crypto.subtle.digest('SHA-256', all));
  return JSON.stringify({ layers: keys.length, inked, hash: [...h.slice(0, 8)].map((b) => b.toString(16).padStart(2, '0')).join('') });
})()`;

let fails = 0;
const check = (name, ok, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : ` — ${detail}`}`);
    if (!ok) fails++;
};

const { base: BASE, close: closeVite } = await serve();
let d;
const series = [];
let stop = false;
let sampler = Promise.resolve();
try {
    d = await Driver.launch({ headless: true, args: ['--window-size=1400,900'] });
    await d.navigate(`${BASE}?home`);
    const gpu = await d.eval(`navigator.gpu ? navigator.gpu.requestAdapter().then((a) => (a ? 'yes' : 'null')) : 'none'`, true);
    if (gpu !== 'yes') {
        console.log(`SKIP — headless WebGPU unavailable (adapter: ${gpu})`);
        process.exitCode = 2;
    } else {
        await d.waitForApp({ timeout: 120000 });
        await d.navigate(`${BASE}?open=/${SERVED}`);
        await d.waitForApp({ timeout: 120000 });
        const route = await d.waitFor(
            `(() => { const sh = __lit.shelf; const cur = sh?.current; if (!cur) return false;` +
                ` const n = sh.names?.[cur]; return n && n !== 'welcome' ? n : false; })()`,
            { timeout: 60000, label: 'fixture adopted onto the shelf' },
        );
        await d.send('Page.addScriptToEvaluateOnNewDocument', { source: HOOK });
        await d.navigate('about:blank');
        await sleep(1000);

        const t0 = Date.now();
        const mark = () => series.length;
        sampler = (async () => {
            while (!stop) {
                const pid = gpuPid(d.proc.pid);
                const mb = pid ? await gpuMB(pid) : null;
                if (mb != null) series.push({ t: (Date.now() - t0) / 1000, mb });
                await sleep(250);
            }
        })();
        const peak = (from, to = series.length) => Math.max(0, ...series.slice(from, to).map((s) => s.mb));

        // Cold load: the hash route mounts the page and replays its ink.
        await d.navigate(`${BASE}#/${route}`);
        const replay = await d.waitFor(
            `(() => { const n = __lit?.doc?.strokes?.().length ?? 0; const g = window.__gc;` +
                ` return n > 0 && g && g.ends >= n && performance.now() - g.lastEnd > 1500 ? { n, ends: g.ends } : false; })()`,
            { timeout: 120000, label: 'the commons ink replayed', interval: 200 },
        );
        const loadPeak = peak(0);
        const settled = series.at(-1)?.mb ?? 0;
        console.log(`replayed ${replay.ends} strokes in ${((Date.now() - t0) / 1000).toFixed(1)} s; GPU peak ${loadPeak} MB, settled ${settled} MB`);
        check(`the fixture replays its ${STROKES} strokes`, replay.n === STROKES, `${replay.n} strokes`);
        check('the GPU process stays under 1.5 GB while the ink replays', loadPeak > 0 && loadPeak < LIMIT_MB, `peak ${loadPeak} MB`);

        // Pan and zoom: wheel scrolls, with a ctrl-wheel zoom every sixth.
        const panFrom = mark();
        for (let i = 0; i < 24; i++) {
            const zoom = i % 6 === 5;
            await d.send('Input.dispatchMouseEvent', {
                type: 'mouseWheel', x: 700, y: 450,
                deltaX: i % 4 < 2 ? 300 : -200,
                deltaY: zoom ? (i % 12 < 6 ? -300 : 300) : 400,
                modifiers: zoom ? 2 : 0,
            });
            await sleep(300);
        }
        await sleep(2500);
        const panPeak = peak(panFrom);
        const panEnd = series.at(-1)?.mb ?? 0;
        console.log(`pan/zoom: GPU peak ${panPeak} MB, end ${panEnd} MB`);
        check('the GPU process stays under 1.5 GB while the page pans and zooms', panPeak > 0 && panPeak < LIMIT_MB, `peak ${panPeak} MB`);
        check('panning and zooming leave the GPU process near where the load settled', panEnd < settled + 512, `settled ${settled} MB, after ${panEnd} MB`);

        // A second replay through the remote-change path: same pixels.
        const before = JSON.parse(await d.waitFor(
            `(async () => { const r = JSON.parse(await ${THUMBS}); return r.inked > 0 ? JSON.stringify(r) : false; })()`,
            { timeout: 30000, label: 'layer thumbnails', interval: 500 },
        ));
        const resyncFrom = mark();
        await d.eval(`__lit.doc.resync(__lit.engine).then(() => true)`, true, 120000);
        // The new layers' thumbnails land a frame or two after their
        // pixels; poll until they match or 20 s pass.
        let after = null;
        for (let i = 0; i < 40; i++) {
            await sleep(500);
            after = JSON.parse(await d.eval(THUMBS, true));
            if (after.hash === before.hash) break;
        }
        await sleep(1500);
        const resyncPeak = peak(resyncFrom);
        console.log(`thumbnails: ${before.layers} layers (${before.inked} inked) ${before.hash} -> ${after.hash}; resync GPU peak ${resyncPeak} MB`);
        check('a second replay gives every layer the same pixels', after.hash === before.hash && after.layers === before.layers, `${before.hash} vs ${after.hash}`);

        const gpuErrors = d.consoleErrors.filter((e) => /destroyed|GPUValidationError|Validation Error|WebGPU/i.test(e));
        check('no WebGPU validation error reaches the console', gpuErrors.length === 0, gpuErrors.slice(0, 3).join(' | '));
    }
} catch (e) {
    console.error(e);
    fails++;
} finally {
    stop = true;
    await sampler.catch(() => {});
    await d?.close().catch(() => {});
    await closeVite();
    rmSync(web + 'public/' + SERVED, { force: true });
}
if (series.length) {
    const step = Math.max(1, Math.floor(series.length / 30));
    console.log('GPU MB over time: ' + series.filter((_, i) => i % step === 0).map((s) => `${s.t.toFixed(1)}s:${s.mb}`).join(' '));
}
if (fails) process.exitCode = 1;
process.exit(process.exitCode ?? 0);
