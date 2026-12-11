// game_soak_try.js: one page, one game, left running. Does memory grow?
//
//   node e2e/game_soak_try.js --page games/pong [--minutes 4] [--every 20]
//                             [--phone] [--idle|--drag] [--snap] [--out file.jsonl]
//   LIT_BASE=http://127.0.0.1:5192/ node e2e/game_soak_try.js ...  (reuse a vite)
//
// It opens the page, starts its game (the same call as ▶ play), and
// then samples every `--every` seconds for `--minutes`: the JS heap
// after a forced GC, each wasm instance's linear memory (`eval`, the
// game host, the main thread's lite module, darkly), the DOM counters,
// canvases, live WebGL/WebGPU contexts, listeners, timers and the
// browser's resident memory (e2e/probes/resprobe.js counts the timers
// and contexts). Unless `--idle`, it presses arrow keys and space
// every second, so a game with a game over keeps being played.
//
// `--snap` takes a heap snapshot after the second sample and another
// at the end, and prints the kinds of object that grew most between
// the two, with retainer paths for a few new ones of each kind
// (e2e/probes/heapgrow.js). Parsing a snapshot takes this node process
// to about 800 MB, so run one `--snap` run at a time.
//
// It prints one row per sample, then slopes per minute: one from the
// second sample on, and a late one over the second half of the run.
// A ring that fills and stops (the trace ring, the game console's 300
// lines) shows in the first slope only. A leak shows in both. Runs of
// more than 4 minutes do not fit one build-lock hold. A single page in
// one Chrome is light enough to run outside it.
//
// docs/devlog/game-memory-2026-11-28.md has the table it made.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { heapSnap, heapGrow } from './probes/heapgrow.js';
import { appendFileSync, readFileSync } from 'node:fs';
import { execSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const arg = (k, d) => {
    const i = process.argv.indexOf(k);
    return i >= 0 ? process.argv[i + 1] : d;
};
const PAGE = arg('--page', 'games/pong');
const MINUTES = Number(arg('--minutes', 4));
const EVERY = Number(arg('--every', 20));
const PHONE = process.argv.includes('--phone');
const IDLE = process.argv.includes('--idle');
// `--drag`: a held mouse button circling over the game at 60 Hz, so the
// input JSON changes every frame (the worst case for the game tape).
const DRAG = process.argv.includes('--drag');
const SNAP = process.argv.includes('--snap');
const NOSTART = process.argv.includes('--no-start');
const OUT = arg('--out', null);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const { base, close: closeVite } = await serve();
const driver = await Driver.launch();

function browserRssMB() {
    try {
        const out = execSync('ps -eo pid,ppid,rss,command', { encoding: 'utf8', maxBuffer: 64 << 20 });
        const rows = out
            .trim()
            .split('\n')
            .slice(1)
            .map((l) => l.trim().split(/\s+/));
        const kids = new Map();
        for (const [pid, ppid] of rows) kids.set(+ppid, [...(kids.get(+ppid) ?? []), +pid]);
        const info = new Map(rows.map(([pid, , rss, ...cmd]) => [+pid, { rss: +rss, cmd: cmd.join(' ') }]));
        const r = { all: 0, rend: 0, gpu: 0 };
        const walk = (p) => {
            const i = info.get(p);
            if (i) {
                r.all += i.rss;
                if (/--type=renderer/.test(i.cmd)) r.rend += i.rss;
                else if (/--type=gpu-process/.test(i.cmd)) r.gpu += i.rss;
            }
            for (const k of kids.get(p) ?? []) walk(k);
        };
        walk(driver.proc.pid);
        return { rssMB: Math.round(r.all / 1024), rendMB: Math.round(r.rend / 1024), gpuMB: Math.round(r.gpu / 1024) };
    } catch {
        return { rssMB: -1, rendMB: -1, gpuMB: -1 };
    }
}

async function sample() {
    const heapRaw = await driver.send('Runtime.getHeapUsage').catch(() => ({ usedSize: 0 }));
    await driver.send('HeapProfiler.collectGarbage').catch(() => {});
    const res = await driver.eval(
        `(async () => { const s = __res.snap(); s.rafPerFrame = +(await __res.rafRate(500)).toFixed(2);
          s.gameOn = !!__lit.game?.on(); s.frames = __lit.game?.frames?.() ?? -1;
          try { const h = await __lit.wasmHeaps(); s.liteMB = Math.round(h.literate); s.darklyMB = Math.round(h.darkly); s.evalMB = Math.round(h.eval ?? -1); s.gameMB = Math.round(h.game ?? -1); } catch { s.liteMB = -1; }
          try { const z = __lit.game.tapeSize(); s.tapeRuns = z.runs; s.tapeKB = Math.round(z.chars / 1024); } catch { s.tapeRuns = -1; }
          s.page = __lit.doc?.name?.(); s.status = String(__lit.status ?? '').slice(0, 60);
          return s; })()`,
        true,
    );
    const heap = await driver.send('Runtime.getHeapUsage').catch(() => ({ usedSize: 0 }));
    const dom = await driver.send('Memory.getDOMCounters').catch(() => ({}));
    return {
        ...res,
        heapRawMB: +(heapRaw.usedSize / 1048576).toFixed(1),
        heapMB: +(heap.usedSize / 1048576).toFixed(1),
        nodes: dom.nodes,
        jsListeners: dom.jsEventListeners,
        documents: dom.documents,
        ...browserRssMB(),
    };
}

const COLS = ['t', 'heapMB', 'heapRawMB', 'evalMB', 'gameMB', 'liteMB', 'darklyMB', 'rssMB', 'rendMB', 'gpuMB', 'nodes', 'domNodes', 'canvases', 'gl', 'jsListeners', 'listeners', 'intervals', 'timeouts', 'rafPending', 'rafPerFrame', 'workers', 'frames', 'tapeRuns', 'tapeKB', 'gameOn'];
const row = (r) => COLS.map((c) => String(typeof r[c] === 'boolean' ? (r[c] ? 'Y' : '-') : r[c] ?? '').padStart(c === 't' ? 5 : 8)).join(' ');

function slope(rows, k, from = 1) {
    // least squares from sample `from` on, per minute
    const pts = rows.slice(from).filter((r) => typeof r[k] === 'number' && r[k] >= 0);
    if (pts.length < 3) return NaN;
    const n = pts.length;
    const mx = pts.reduce((a, r) => a + r.t, 0) / n;
    const my = pts.reduce((a, r) => a + r[k], 0) / n;
    let num = 0,
        den = 0;
    for (const r of pts) {
        num += (r.t - mx) * (r[k] - my);
        den += (r.t - mx) ** 2;
    }
    return (60 * num) / den;
}

let fail = null;
try {
    await driver.send('Page.addScriptToEvaluateOnNewDocument', { source: readFileSync(join(here, 'probes/resprobe.js'), 'utf8') });
    if (PHONE) await driver.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    else await driver.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await driver.boot(base, { bundle: true });
    await driver.openPage(PAGE, { timeout: 60000 });
    await sleep(2000);
    if (!NOSTART) {
        await driver.eval(`__lit.game.on() || __lit.game.start()`, true).catch(() => {});
        await driver.waitFor(`!!__lit.game?.on()`, { timeout: 30000, label: 'game running' }).catch(() => console.log('  (no game session: page renders by itself)'));
    }
    await sleep(3000);
    console.log(`# ${PAGE} ${PHONE ? 'phone 390x844' : 'desktop 1440x900'} ${MINUTES} min, every ${EVERY} s${DRAG ? ', drag' : IDLE ? ', idle' : ', keys'}`);
    console.log(COLS.map((c) => c.slice(0, 8).padStart(c === 't' ? 5 : 8)).join(' '));
    const rows = [];
    const t0 = Date.now();
    const keys = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', ' '];
    let snap0 = null;
    let nextSample = 0;
    while (true) {
        const t = (Date.now() - t0) / 1000;
        if (t >= nextSample) {
            const r = { t: Math.round(t), ...(await sample()) };
            rows.push(r);
            console.log(row(r));
            if (OUT) appendFileSync(OUT, JSON.stringify({ page: PAGE, phone: PHONE, ...r }) + '\n');
            if (SNAP && rows.length === 2) snap0 = await heapSnap(driver);
            nextSample += EVERY;
            if (t >= MINUTES * 60) break;
        }
        if (DRAG) {
            const r = await driver.eval(`(() => { const b = __lit.game.rootRect(); return b && b.width ? [b.x + b.width / 2, b.y + b.height / 2, Math.min(b.width, b.height) / 3] : [400, 300, 100]; })()`).catch(() => [400, 300, 100]);
            const end = Date.now() + 1000;
            await driver.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: r[0] + r[2], y: r[1], button: 'left', buttons: 1, clickCount: 1 }).catch(() => {});
            for (let a = 0; Date.now() < end; a += 0.1) {
                await driver.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: r[0] + r[2] * Math.cos(a), y: r[1] + r[2] * Math.sin(a), button: 'left', buttons: 1 }).catch(() => {});
                await sleep(16);
            }
        } else if (!IDLE) {
            const k = keys[Math.floor(Math.random() * keys.length)];
            // a held key for ~150 ms, the way a player taps
            const def = k === ' ' ? { key: ' ', code: 'Space', windowsVirtualKeyCode: 32 } : { key: k, code: k, windowsVirtualKeyCode: { ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40 }[k] };
            await driver.send('Input.dispatchKeyEvent', { type: 'keyDown', ...def }).catch(() => {});
            await sleep(150);
            await driver.send('Input.dispatchKeyEvent', { type: 'keyUp', ...def }).catch(() => {});
            await sleep(850);
        } else await sleep(1000);
    }
    const a = rows[1] ?? rows[0];
    const z = rows[rows.length - 1];
    console.log(
        `\nslope/min from t=${a.t}s: heap ${slope(rows, 'heapMB').toFixed(2)} MB, eval ${slope(rows, 'evalMB').toFixed(2)} MB, game ${slope(rows, 'gameMB').toFixed(2)} MB, rss ${slope(rows, 'rssMB').toFixed(1)} MB, nodes ${slope(rows, 'nodes').toFixed(0)}, jsListeners ${slope(rows, 'jsListeners').toFixed(1)}`,
    );
    const half = Math.floor(rows.length / 2);
    console.log(`late slope/min from t=${rows[half].t}s: heap ${slope(rows, 'heapMB', half).toFixed(2)} MB, game ${slope(rows, 'gameMB', half).toFixed(2)} MB, eval ${slope(rows, 'evalMB', half).toFixed(2)} MB, nodes ${slope(rows, 'nodes', half).toFixed(0)}`);
    console.log(`summary ${PAGE} ${PHONE ? 'phone' : 'desktop'} ${(z.t / 60).toFixed(1)} min: heap ${rows[0].heapMB} → ${z.heapMB} MB, eval ${rows[0].evalMB} → ${z.evalMB} MB, game ${rows[0].gameMB} → ${z.gameMB} MB, rss ${rows[0].rssMB} → ${z.rssMB} MB, nodes ${rows[0].nodes} → ${z.nodes}, canvases ${rows[0].canvases} → ${z.canvases}, gl ${rows[0].gl} → ${z.gl}`);
    if (driver.consoleErrors.length) console.log(`console errors: ${driver.consoleErrors.length}, first: ${String(driver.consoleErrors[0]).slice(0, 200)}`);
    if (SNAP && snap0) {
        const g = await heapGrow(driver, snap0, { top: 10, paths: 3 });
        console.log('\nheap growth between snapshots (by bytes): kind:name  count0 → count1  +KB');
        for (const [k, n0, n, kb] of g.grew.slice(0, 25)) console.log(`  ${k.slice(0, 70).padEnd(70)} ${String(n0).padStart(7)} → ${String(n).padStart(7)}  +${kb} KB`);
        console.log('\nretainers of new nodes:');
        for (const [k, ps] of Object.entries(g.paths)) for (const p of ps) console.log(`  ${k.slice(0, 40)}: ${p}`);
    }
} catch (e) {
    console.error(e);
    fail = e;
} finally {
    await driver.close?.();
    closeVite();
}
process.exit(fail ? 1 : 0);
