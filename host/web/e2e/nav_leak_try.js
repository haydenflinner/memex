// nav_leak_try.js: leaving a page releases what it started.
//
//   node e2e/nav_leak_try.js [--laps 2] [--pages a,b,c] [--table] [--settle 1500]
//                            [--phone] [--heap] [--verbose]
//   LIT_BASE=http://localhost:5191/ node e2e/nav_leak_try.js   (reuse a vite)
//
// One tab visits a fixed list of pages, `--laps` times around. After
// each visit it takes a census through e2e/probes/resprobe.js (live
// workers, rAF callbacks per frame, intervals, WebGL/WebGPU contexts,
// AudioContexts, window/document listeners, sockets), the JS heap after
// a forced GC, the wasm heaps, the main thread's busy share and the
// browser's resident memory. `--table` prints one row per visit, the
// table docs/devlog/navperf-2026-11-28.md keeps. `--phone` runs the
// whole census in a phone emulation. `--heap` ends with a heap snapshot
// that counts live Docs, EditorViews and detached DOM nodes and prints a
// retainer path for a few (e2e/probes/heapcount.js).
//
// It needs about 4 minutes, inside the build lock's 5-minute hold:
//   ../../tools/build-lock node e2e/nav_leak_try.js
//
// The pass/fail claims, measured on a neutral page (`welcome`, no game,
// no ambient score) after lap 1 and again after the last lap:
//   * the census counts come back to the first neutral visit's counts
//     (a small slack for timers in flight);
//   * the heap grows less than HEAP_SLACK_MB from lap 1 to the last lap
//     (the first lap warms caches and lazy chunks, so it is the base);
//   * a game started on page A is not running after a nav to page B:
//     no session, no display, no game rAF callbacks; on the desktop and
//     again in a phone emulation, where the app has no GPU engine (the
//     owner's report: pong kept playing in its corner on carp-kit).
// r[verify app.nav.teardown]
import { Driver } from './drive.js';
import { heapCensus } from './probes/heapcount.js';
import { serve } from './serve.js';
import { readFileSync } from 'node:fs';
import { execSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const arg = (k, d) => {
    const i = process.argv.indexOf(k);
    return i >= 0 ? process.argv[i + 1] : d;
};
const LAPS = Number(arg('--laps', 2));
const SETTLE = Number(arg('--settle', 1500));
const TABLE = process.argv.includes('--table');
const VERBOSE = process.argv.includes('--verbose');
const HEAP = process.argv.includes('--heap');
// `--phone`: the whole census in a phone emulation (390x844, no GPU engine).
const PHONE = process.argv.includes('--phone');
const HEAP_SLACK_MB = Number(arg('--heap-slack', 40));
const NEUTRAL = 'welcome';
const PROBE = arg('--probe', 'dsa/dsa-sort');
// Two laps of this list fit the build lock's 5-minute hold. The long
// census for the devlog passes its own `--pages` with `--laps 1`.
const PAGES = (
    arg('--pages', null) ??
    [
        'games/pong',
        'games/tetris',
        'carp/carp-kit',
        'games/mimo',
        'games/hypercard',
        'paint/build-your-own-paint',
        'music/piano',
        'make/cad',
        'games/racer3d',
        'evalworld/n2d',
        'learn/how-to-code',
        'guide/nina',
    ].join(',')
).split(',');

const { base, close: closeVite } = await serve();
const driver = await Driver.launch();
const fails = [];
const check = (ok, what) => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
    if (!ok) fails.push(what);
};

/// Resident memory of the renderer and the GPU process, MB.
function procRssMB() {
    const out = { rend: -1, gpu: -1 };
    try {
        const ps = execSync('ps -eo pid,ppid,rss,command', { encoding: 'utf8', maxBuffer: 64 << 20 });
        const mine = new Set([driver.proc.pid]);
        const lines = ps.trim().split('\n').slice(1).map((l) => l.trim().split(/\s+/));
        for (let grew = true; grew; ) {
            grew = false;
            for (const [pid, ppid] of lines) if (mine.has(+ppid) && !mine.has(+pid)) (mine.add(+pid), (grew = true));
        }
        out.rend = 0;
        out.gpu = 0;
        for (const [pid, , rss, ...cmd] of lines) {
            if (!mine.has(+pid)) continue;
            const c = cmd.join(' ');
            if (/--type=renderer/.test(c)) out.rend += +rss;
            else if (/--type=gpu-process/.test(c)) out.gpu += +rss;
        }
        out.rend = Math.round(out.rend / 1024);
        out.gpu = Math.round(out.gpu / 1024);
    } catch {
        /* ps missing */
    }
    return out;
}

/// Resident memory of the whole browser (main + renderer + GPU), MB.
function browserRssMB() {
    try {
        const out = execSync('ps -eo pid,ppid,rss', { encoding: 'utf8' });
        const rows = out.trim().split('\n').slice(1).map((l) => l.trim().split(/\s+/).map(Number));
        const kids = new Map();
        for (const [pid, ppid] of rows) kids.set(ppid, [...(kids.get(ppid) ?? []), pid]);
        const rss = new Map(rows.map(([pid, , r]) => [pid, r]));
        let sum = 0;
        const walk = (p) => {
            sum += rss.get(p) ?? 0;
            for (const k of kids.get(p) ?? []) walk(k);
        };
        walk(driver.proc.pid);
        return Math.round(sum / 1024);
    } catch {
        return -1;
    }
}

/// Main-thread busy share over the rAF window: TaskDuration grows by
/// the seconds the renderer's main thread spent in tasks.
async function taskSeconds() {
    const m = await driver.send('Performance.getMetrics').catch(() => ({ metrics: [] }));
    return m.metrics.find((x) => x.name === 'TaskDuration')?.value ?? 0;
}

async function census() {
    await driver.send('HeapProfiler.collectGarbage').catch(() => {});
    const t0 = await taskSeconds();
    const w0 = Date.now();
    const res = await driver.eval(
        `(async () => { const s = __res.snap(); s.rafPerFrame = +(await __res.rafRate(1000)).toFixed(2);
          s.gameOn = !!__lit.game?.on(); s.gameSess = (__lit.game?.auto() ?? []).length;
          const rr = __lit.game?.rootRect(); s.gameShown = !!(rr && rr.width > 0 && rr.height > 0);
          try { const h = await __lit.wasmHeaps(); s.liteMB = Math.round(h.literate); s.darklyMB = Math.round(h.darkly); s.evalMB = Math.round(h.eval ?? -1); s.gameMB = Math.round(h.game ?? -1); } catch { s.liteMB = -1; s.darklyMB = -1; }
          return s; })()`,
        true,
    );
    // % of the window (mostly the 1 s rAF count) the main thread was busy
    const busy = Math.round((100 * ((await taskSeconds()) - t0)) / ((Date.now() - w0) / 1000));
    const heap = await driver.send('Runtime.getHeapUsage').catch(() => ({ usedSize: 0 }));
    const dom = await driver.send('Memory.getDOMCounters').catch(() => ({}));
    return {
        ...res,
        heapMB: +(heap.usedSize / 1048576).toFixed(1),
        busy,
        docs: dom.documents,
        jsListeners: dom.jsEventListeners,
        documents: dom.documents,
        nodes: dom.nodes,
        rssMB: browserRssMB(),
        rendMB: procRssMB().rend,
        gpuMB: procRssMB().gpu,
    };
}

async function visit(name) {
    const t0 = Date.now();
    try {
        await driver.openPage(name, { timeout: 45000 });
    } catch (e) {
        console.log(`  (open ${name}: ${String(e.message).split('\n')[0]})`);
    }
    const openMs = Date.now() - t0;
    await new Promise((r) => setTimeout(r, SETTLE));
    return { name, openMs, ...(await census()) };
}

/// Time to interactive for the probe page: open → its cards mounted →
/// the live pass has values → one main-thread round trip.
async function probeTTI() {
    const t0 = Date.now();
    await driver.openPage(PROBE, { timeout: 60000 });
    await driver
        .waitFor(`(() => { const v = __lit.liveVals; return !!(v && (v.size ?? Object.keys(v).length)); })()`, {
            timeout: 30000,
            label: 'probe live values',
        })
        .catch(() => {});
    await driver.frames(1);
    return Date.now() - t0;
}

const COLS = ['openMs', 'busy', 'heapMB', 'liteMB', 'darklyMB', 'evalMB', 'gameMB', 'rssMB', 'rendMB', 'gpuMB', 'workers', 'rafPerFrame', 'intervals', 'timeouts', 'gl', 'glDetached', 'audio', 'audioRunning', 'listeners', 'jsListeners', 'nodes', 'documents', 'ws', 'blobs', 'gameOn', 'canvases', 'domNodes'];
const row = (r) => [r.name.padEnd(28), ...COLS.map((c) => String(typeof r[c] === 'boolean' ? (r[c] ? 'Y' : '-') : r[c] ?? '').padStart(7))].join(' ');

try {
    await driver.send('Page.addScriptToEvaluateOnNewDocument', { source: readFileSync(join(here, 'probes/resprobe.js'), 'utf8') });
    await driver.send('Runtime.enable');
    await driver.send('Performance.enable');
    if (PHONE) await driver.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await driver.boot(base, { bundle: true });
    const rows = [];
    if (TABLE) console.log(['page'.padEnd(28), ...COLS.map((c) => c.slice(0, 7).padStart(7))].join(' '));
    const out = (r) => {
        rows.push(r);
        if (TABLE) console.log(row(r));
        if (VERBOSE) console.log(`    gl ${JSON.stringify(r.glTypes)} workers ${JSON.stringify(r.workerUrls)}`);
    };
    const tti0 = await probeTTI();
    const base0 = await visit(NEUTRAL);
    out({ ...base0, name: `${NEUTRAL} (base)` });
    const neutralAfter = [];
    for (let lap = 1; lap <= LAPS; lap++) {
        for (const p of PAGES) out(await visit(p));
        const n = await visit(NEUTRAL);
        out({ ...n, name: `${NEUTRAL} (lap ${lap})` });
        neutralAfter.push(n);
    }
    const ttiN = await probeTTI();
    console.log(`probe ${PROBE} TTI: first ${tti0} ms, after ${LAPS * (PAGES.length + 1)} navs ${ttiN} ms`);

    // The game teardown claim: start pong, leave it, nothing of it runs.
    await driver.openPage('games/pong', { timeout: 45000 });
    // Started by hand when the page did not start it (`--phone`: the
    // reading column waits for ▶ play).
    await new Promise((r) => setTimeout(r, SETTLE));
    await driver.eval(`__lit.game.on() || __lit.game.start()`, true);
    await driver.waitFor(`!!__lit.game?.on()`, { timeout: 45000, label: 'pong running' }).catch(() => {});
    const onPong = await census();
    check(onPong.gameOn, 'pong runs');
    await driver.openPage('carp/carp-kit', { timeout: 45000 });
    await new Promise((r) => setTimeout(r, SETTLE));
    const off = await census();
    const shown = off.gameShown;
    check(!off.gameOn && off.gameSess === 0, `no game session after pong → carp-kit (gameOn=${off.gameOn}, sessions=${off.gameSess})`);
    check(!shown, 'no game display on screen after pong → carp-kit');
    check(off.rafPerFrame <= base0.rafPerFrame + 0.5, `rAF callbacks per frame back to base after leaving pong (${off.rafPerFrame} vs ${base0.rafPerFrame})`);

    // The same nav on a phone: no GPU engine there (the DOM path), and
    // before the fix the game played on in the corner of every page
    // that followed. This is the owner's report, as a test.
    await driver.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    // a fresh load, not Page.reload: waitForApp would pass on the old
    // document before the reload replaced it
    await driver.boot(base, { bundle: true });
    await driver.openPage('games/pong', { timeout: 45000 });
    // The reading column starts a game only on ▶ play (app.read.game);
    // the phone's sheet view starts it on open. Either way it runs.
    await new Promise((r) => setTimeout(r, SETTLE));
    await driver.eval(`__lit.game.on() || __lit.game.start()`, true);
    await driver.waitFor(`!!__lit.game?.on()`, { timeout: 45000, label: 'pong running (phone)' }).catch(() => {});
    const phoneOn = await driver.eval(`({ on: __lit.game.on(), engine: !!__lit.engine })`);
    check(phoneOn.on && !phoneOn.engine, `phone: pong runs with no GPU engine (on=${phoneOn.on}, engine=${phoneOn.engine})`);
    await driver.openPage('carp/carp-kit', { timeout: 45000 });
    await new Promise((r) => setTimeout(r, SETTLE));
    const phoneOff = await driver.eval(`(() => { const r = __lit.game.rootRect(); return { on: __lit.game.on(), fs: __lit.game.fs(), shown: !!(r && r.width > 0 && r.height > 0) }; })()`);
    check(!phoneOff.on && !phoneOff.fs && !phoneOff.shown, `phone: pong → carp-kit stops the game and its window (on=${phoneOff.on}, fs=${phoneOff.fs}, shown=${phoneOff.shown})`);

    // The census claims, lap 1 against the last lap (lap 1 pays the
    // warm-up: lazy chunks, worker boots, font loads).
    const first = neutralAfter[0];
    const last = neutralAfter[neutralAfter.length - 1];
    for (const k of ['workers', 'gl', 'audio', 'ws']) check(last[k] <= first[k], `${k}: lap 1 ${first[k]}, lap ${LAPS} ${last[k]} (base ${base0[k]})`);
    check(last.audioRunning <= base0.audioRunning, `running AudioContexts back to base (${last.audioRunning} vs ${base0.audioRunning})`);
    check(last.rafPerFrame <= base0.rafPerFrame + 0.5, `rAF callbacks per frame back to base (${last.rafPerFrame} vs ${base0.rafPerFrame})`);
    check(last.intervals <= base0.intervals + 2, `intervals back to base (${last.intervals} vs ${base0.intervals})`);
    check(last.listeners <= first.listeners + 4, `window/document listeners stay flat (${first.listeners} → ${last.listeners})`);
    check(last.glDetached === 0, `no WebGL context left on a detached canvas (${last.glDetached})`);
    if (LAPS > 1) check(last.heapMB - first.heapMB < HEAP_SLACK_MB, `heap lap 1 ${first.heapMB} MB → lap ${LAPS} ${last.heapMB} MB (< ${HEAP_SLACK_MB} MB growth)`);
    console.log(`browser RSS: base ${base0.rssMB} MB, lap 1 ${first.rssMB} MB, lap ${LAPS} ${last.rssMB} MB`);
    console.log(`workers left on the neutral page: ${JSON.stringify(last.workerUrls)}`);
    console.log(`intervals left: ${JSON.stringify(last.intervalSrc)}`);
    console.log(`gl left: ${JSON.stringify(last.glTypes)}`);
    // Last: a snapshot is slow and leaves the page sluggish for a while.
    if (HEAP) {
        const h = await heapCensus(driver, ['Doc', 'EditorView', 'Detached', 'SVGUseElement'], { paths: 3, depth: 14 });
        console.log('heap census:', JSON.stringify(h.counts));
        console.log('dom objects [all, detached]:', JSON.stringify(h.dom));
        for (const [k, v] of Object.entries(h.paths)) for (const p of v) console.log(`  ${k}: ${p}`);
    }
} catch (e) {
    console.error(e);
    fails.push(String(e?.message ?? e));
} finally {
    await driver.close?.();
    closeVite();
}
console.log(fails.length ? `\n${fails.length} failed` : '\nall passed');
process.exit(fails.length ? 1 : 0);
