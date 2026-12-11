// The market fixture: the 2026-11-20 market page, frozen, as a rendering
// test bed (contract 🏎️/market-fixture, 9f6d1cd2).
//
//   node e2e/market_fixture.js              # print the numbers
//   node e2e/market_fixture.js --json out   # also write them as JSON
//   BUDGET=1 node e2e/market_fixture.js     # also fail past the budgets
//   EAGER=1 node e2e/market_fixture.js      # every editor at load (control)
//   PROFILE=load.cpuprofile ...             # CPU profile of the cold load
//
// The dev server serves only the app and public/, so the run copies
// test/fixtures/market-2026-11-20.loro (456 cards, 380 Markdown, 29 Typst
// prose) into public/e2e-fixtures, adopts it with `?open=`, and cold-loads
// it by its hash route in headless Chrome for Testing with WebGPU. It
// records:
//
// - the app's floor: the one-card welcome page's peak memory, in a browser
//   of its own;
// - renderer and GPU process memory (resident set, sampled every 200 ms):
//   peak, settled, and peak over the floor; the JS heap and DOM node count
//   from Performance.getMetrics;
// - BIGALLOC lines: darkly's warning for a single wasm allocation of
//   64 MB or more (darkly/frontend/wasm/src/alloc_watch.rs);
// - the cold load to the first stable frame: the first frame after every
//   card is listed that starts a run of 10 frames each under 50 ms;
// - frame times while the wheel scrolls the page from top to bottom;
// - whether cards still waiting for their editor kept the doc's height;
// - a warm open: the app up on welcome, `openPage` to a stable frame;
// - a Typst baseline: the same 456 texts set as one document.
//
// Run heavy browser suites under tools/build-lock (AGENTS.md).
//
// r[verify app.open.budget] r[verify app.open.lazy-editor] r[verify app.open.editor-batch]
import { execFileSync } from 'node:child_process';
import { copyFileSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const FIXTURE = 'test/fixtures/market-2026-11-20.loro';
// The dev server serves only the app and public/, so the run copies the
// fixture into public/e2e-fixtures and removes it again at the end.
const web = fileURLToPath(new URL('..', import.meta.url));
const SERVED = 'e2e-fixtures/market-2026-11-20.loro';
copyFileSync(web + FIXTURE, web + 'public/' + SERVED);
const CARDS = 456;
const argv = process.argv.slice(2);
const jsonOut = argv.includes('--json') ? argv[argv.indexOf('--json') + 1] : null;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const MB = (b) => Math.round(b / (1024 * 1024));

/// Resident memory of the browser's renderer and GPU processes, in bytes.
/// Chrome's children all hang off the main process we spawned.
function procMem(rootPid) {
    const out = execFileSync('ps', ['-axo', 'pid=,ppid=,rss=,command='], { encoding: 'utf8' });
    const rows = out.split('\n').map((l) => l.trim().match(/^(\d+)\s+(\d+)\s+(\d+)\s+(.*)$/)).filter(Boolean);
    const kids = new Set([rootPid]);
    for (let grew = true; grew; ) {
        grew = false;
        for (const [, pid, ppid] of rows) if (kids.has(+ppid) && !kids.has(+pid)) (kids.add(+pid), (grew = true));
    }
    let renderer = 0;
    let gpu = 0;
    for (const [, pid, , rss, cmd] of rows) {
        if (!kids.has(+pid)) continue;
        if (cmd.includes('--type=renderer') && !cmd.includes('--extension-process')) renderer = Math.max(renderer, +rss * 1024);
        else if (cmd.includes('--type=gpu-process')) gpu += +rss * 1024;
    }
    return { renderer, gpu };
}

const pct = (xs, p) => {
    if (!xs.length) return 0;
    const s = [...xs].sort((a, b) => a - b);
    return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))];
};

const { base: BASE, close: closeVite } = await serve();
let driver;
let code = 0;

/// The app's own floor: the one-card welcome page cold-loaded in a
/// browser of its own (a second visit in the main one can reuse the
/// renderer and start from its memory). The fixture's cost is what it
/// adds on top.
async function floorPeak() {
    const d = await Driver.launch({ headless: process.env.HEADED !== '1', args: ['--window-size=1400,1000'] });
    try {
        let peak = { renderer: 0, gpu: 0 };
        let on = true;
        const loop = (async () => {
            while (on) {
                try {
                    const m = procMem(d.proc.pid);
                    peak = { renderer: Math.max(peak.renderer, m.renderer), gpu: Math.max(peak.gpu, m.gpu) };
                } catch { /* ps raced a dying process */ }
                await sleep(200);
            }
        })();
        await d.navigate(`${BASE}#/welcome`);
        await d.waitForApp({ timeout: 120000 });
        await sleep(4000);
        on = false;
        await loop;
        return peak;
    } finally {
        await d.close().catch(() => {});
    }
}

try {
    const floor = await floorPeak();
    driver = await Driver.launch({ headless: process.env.HEADED !== '1', args: ['--window-size=1400,1000'] });

    // Every console line that names a big allocation, from any frame.
    const bigallocs = [];
    driver.ws.addEventListener('message', (ev) => {
        const m = JSON.parse(ev.data);
        if (m.method !== 'Runtime.consoleAPICalled') return;
        const line = m.params.args?.map((a) => a.value ?? a.description).join(' ') ?? '';
        if (line.includes('BIGALLOC')) bigallocs.push({ t: Date.now(), line: line.slice(0, 120) });
    });
    await driver.send('Performance.enable');

    // A frame clock from the first script on: each rAF's timestamp.
    await driver.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `window.__mf = { frames: [], listedAt: 0 };
            (function tick(t) { window.__mf.frames.push(t); requestAnimationFrame(tick); })(performance.now());`,
    });

    // The memory sampler runs for the whole visit.
    const samples = [];
    let sampling = true;
    const sampler = (async () => {
        while (sampling) {
            try {
                samples.push({ t: Date.now(), ...procMem(driver.proc.pid) });
            } catch { /* ps raced a dying process */ }
            await sleep(200);
        }
    })();

    // Boot on the home shelf first: the WebGPU gate needs a secure origin.
    await driver.navigate(`${BASE}?home`);
    const gpu = await driver.eval(
        `navigator.gpu ? navigator.gpu.requestAdapter().then(a => a ? 'yes' : 'null') : 'none'`,
        true,
    );
    if (gpu !== 'yes') {
        console.log(`SKIP — headless WebGPU unavailable (adapter: ${gpu})`);
        process.exit(2);
    }
    await driver.waitForApp({ timeout: 120000 });

    // Adopt the fixture onto this shelf: `?open=` bakes it into a page
    // (`opened-<sha1>`) and makes it the shelf's current page, but the
    // boot has already mounted welcome. Then the visit under test is a
    // cold load of that page by its hash route, the way a reload lands.
    await driver.navigate(`${BASE}?open=/${SERVED}`);
    await driver.waitForApp({ timeout: 120000 });
    const route = await driver.waitFor(
        // the adopted page is the shelf's current page; route to its name
        `(() => { const sh = __lit.shelf; const cur = sh?.current; if (!cur) return false;` +
            ` const n = sh.names?.[cur]; return n && n !== 'welcome' ? n : false; })()`,
        { timeout: 60000, label: 'fixture adopted onto the shelf' },
    ).catch(async (e) => {
        const st = await driver.eval(
            `JSON.stringify({ cur: __lit.shelf?.current, curName: __lit.shelf?.names?.[__lit.shelf?.current], doc: __lit.doc?.name?.(), url: location.href,` +
                ` opened: Object.entries(__lit.shelf?.names ?? {}).filter(([, n]) => /market|opened/.test(n)),` +
                ` status: [...document.querySelectorAll('.status, [class*=status]')].map((e) => e.textContent.trim()).filter(Boolean).slice(0, 3) })`,
        ).catch(String);
        throw new Error(`${e.message}\n  pages: ${st}`);
    });
    // EAGER=1: every editor mounts at load (the pre-fix behaviour), the
    // control for the before column and the geometry comparison.
    if (process.env.EAGER === '1') await driver.eval(`localStorage.setItem('lit:lazy-editors', '0')`);
    await driver.navigate('about:blank');
    await sleep(1000);
    const bootMem = procMem(driver.proc.pid);
    const bigBefore = bigallocs.length;
    // PROFILE=<file>: a CPU profile of the measured load (sampling at
    // 1 ms), for finding where the long frames go.
    const profile = process.env.PROFILE;
    if (profile) {
        await driver.send('Profiler.enable');
        await driver.send('Profiler.setSamplingInterval', { interval: 1000 });
        await driver.send('Profiler.start');
    }
    const t0 = Date.now();
    samples.length = 0;
    await driver.navigate(`${BASE}#/${route}`);
    await driver.waitFor(
        `(() => { const n = (window.__lit?.cards ?? []).filter((c) => c.kind !== 'eye').length;` +
            ` if (n >= ${CARDS} && !__mf.listedAt) __mf.listedAt = performance.now(); return n >= ${CARDS}; })()`,
        { timeout: 120000, label: `${CARDS} fixture cards listed` },
    ).catch(async (e) => {
        const st = await driver.eval(
            `JSON.stringify({ doc: __lit?.doc?.name?.(), cards: (__lit?.cards ?? []).length, status: __lit?.status ?? document.querySelector('.status')?.textContent, url: location.href })`,
        ).catch((x) => String(x));
        throw new Error(`${e.message}\n  state: ${st}`);
    });
    const listedMs = Date.now() - t0;
    if (profile) {
        const { profile: prof } = await driver.send('Profiler.stop', {}, { timeout: 120000 });
        writeFileSync(profile, JSON.stringify(prof));
    }

    // Settle: wait for 10 calm frames after the cards are listed, or 20 s.
    const stable = await driver.poll(
        `(() => { const f = __mf.frames; const i0 = f.findIndex((t) => t >= __mf.listedAt);` +
            ` if (i0 < 0) return null;` +
            ` for (let i = i0; i + 10 < f.length; i++) {` +
            `   let ok = true; for (let k = 1; k <= 10; k++) if (f[i + k] - f[i + k - 1] >= 50) { ok = false; break; }` +
            `   if (ok) return { at: f[i] }; }` +
            ` return null; })()`,
        Boolean,
        { timeout: 20000, interval: 100 },
    ).then((r) => (r.ok ? r.value : null));
    const loadFrames = await driver.eval(
        `(() => { const f = __mf.frames; const d = []; for (let i = 1; i < f.length; i++) d.push(f[i] - f[i - 1]); return d; })()`,
    );
    const bigLoad = bigallocs.length - bigBefore;
    await sleep(1500);
    const metrics = Object.fromEntries((await driver.send('Performance.getMetrics')).metrics.map((m) => [m.name, m.value]));
    const settled = procMem(driver.proc.pid);

    // Scroll top to bottom with the wheel over the paper.
    const nScroll = await driver.eval(`__mf.frames.length`);
    for (let i = 0; i < 120; i++) {
        await driver.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 700, y: 500, deltaX: 0, deltaY: 400 });
        await sleep(40);
    }
    await sleep(500);
    const scrollFrames = await driver.eval(
        `(() => { const f = __mf.frames.slice(${nScroll}); const d = []; for (let i = 1; i < f.length; i++) d.push(f[i] - f[i - 1]); return d; })()`,
    );
    const bigTotal = bigallocs.length - bigBefore;
    const tVisitEnd = Date.now();

    // Mount every waiting editor and compare. The fixture's stored
    // heights come from a replica that laid the page out in view mode,
    // so its cards change size once their editors mount. An eager load
    // writes all of those at once; a lazy one only as cards come near.
    // Cards still waiting must keep their stored height (the doc is not
    // written by a visit); GEO=<file> writes the mounted page to diff
    // against an EAGER=1 run.
    const geo = `JSON.stringify(Object.fromEntries((__lit.cards ?? []).filter((c) => c.kind !== 'eye').map((c) => {
        const el = document.querySelector('.card[data-card-id="' + c.id + '"]');
        return [c.id, { x: c.x, y: c.y, h: el ? el.offsetHeight : -1 }]; })))`;
    const before = JSON.parse(await driver.eval(geo));
    const lazyLeft = await driver.eval(`document.querySelectorAll('.cm-lazy').length`);
    // r[verify app.open.view-free]: every waiting card is at its doc height
    const lazyKept = await driver.eval(`(() => { let bad = 0;
        for (const c of __lit.cards ?? []) { const el = document.querySelector('.card[data-card-id="' + c.id + '"]');
            if (el?.querySelector('.cm-lazy') && Math.abs(el.offsetHeight - c.h) > 1) bad++; }
        return bad === 0 ? true : bad; })()`);
    await driver.eval(`__lit.mountAllCardViews?.()`);
    await sleep(3000);
    const after = JSON.parse(await driver.eval(geo));
    // GEO=<file>: the page after every editor mounted, to diff a lazy
    // run against an EAGER=1 run (same page means same x, y, h).
    if (process.env.GEO) writeFileSync(process.env.GEO, JSON.stringify(after));
    let moved = 0;
    let hDiff = 0;
    const hDiffs = [];
    for (const [id, b] of Object.entries(before)) {
        const a = after[id];
        if (!a) continue;
        if (a.x !== b.x || a.y !== b.y) moved++;
        const d = Math.abs(a.h - b.h);
        if (d > 2) hDiffs.push(d);
        hDiff = Math.max(hDiff, d);
    }

    sampling = false;
    await sampler;
    // peak over the visit (load + scroll), not the mount-all check
    const peak = samples.filter((x) => x.t <= tVisitEnd).reduce(
        (a, s) => ({ renderer: Math.max(a.renderer, s.renderer), gpu: Math.max(a.gpu, s.gpu) }),
        { renderer: 0, gpu: 0 },
    );

    // Warm open: the app already up on welcome, open the fixture page by
    // name and time it to the first stable frame.
    await driver.navigate(`${BASE}#/welcome`);
    await driver.waitForApp({ timeout: 120000 });
    await sleep(2000);
    const warm = await driver.eval(
        `(async () => { const t0 = performance.now(); await __lit.openPage(${JSON.stringify(route)});
            const listed = () => (__lit.cards ?? []).filter((c) => c.kind !== 'eye').length >= ${CARDS};
            while (!listed()) { await new Promise((r) => setTimeout(r, 20)); if (performance.now() - t0 > 60000) return null; }
            const tl = performance.now();
            // then 10 frames in a row under 50 ms
            let last = performance.now(); let calm = 0; let at = tl;
            while (calm < 10) { const t = await new Promise((r) => requestAnimationFrame(r)); if (t - last < 50) { if (!calm) at = last; calm++; } else calm = 0; last = t;
                if (t - t0 > 60000) return null; }
            return { listed: Math.round(tl - t0), stable: Math.round(at - t0) }; })()`,
        true,
        90000,
    );

    // A Typst baseline: the same 456 card texts set in one document by
    // the in-client typesetter, as the bar the page should approach.
    // Markdown is not Typst markup, so each text goes in as a string.
    const texts = JSON.parse(readFileSync(web + 'test/fixtures/market-2026-11-20.cards.json', 'utf8')).cards.map((c) => c.text);
    const typstDoc = texts.map((t) => `#block(width: 100%)[#(${JSON.stringify(t)})]`).join('\n\n');
    const typst = await driver.eval(
        `(async () => { const ec = __lit.evalClient; if (!ec) return null; const t0 = performance.now();
            const j = JSON.parse(await ec.typesetSvg(${JSON.stringify(typstDoc)}, 720, '#1b1b1b'));
            return { ms: Math.round(performance.now() - t0), svg_kb: Math.round((j.svg ?? '').length / 1024), h: Math.round(j.h ?? 0), error: j.error ?? null }; })()`,
        true,
        180000,
    ).catch((e) => ({ error: String(e).slice(0, 200) }));
    const afterTypst = procMem(driver.proc.pid);

    const r = {
        fixture: FIXTURE,
        route,
        cards_listed_ms: listedMs,
        first_stable_frame_ms: stable ? Math.round(stable.at) : null,
        load_frame_ms: { p50: Math.round(pct(loadFrames, 50)), p95: Math.round(pct(loadFrames, 95)), max: Math.round(Math.max(0, ...loadFrames)) },
        scroll_frame_ms: { n: scrollFrames.length, p50: Math.round(pct(scrollFrames, 50)), p95: Math.round(pct(scrollFrames, 95)), max: Math.round(Math.max(0, ...scrollFrames)) },
        bigalloc_load: bigLoad,
        bigalloc_total: bigTotal,
        mem_mb: {
            boot: { renderer: MB(bootMem.renderer), gpu: MB(bootMem.gpu) },
            peak: { renderer: MB(peak.renderer), gpu: MB(peak.gpu), sum: MB(peak.renderer + peak.gpu) },
            settled: { renderer: MB(settled.renderer), gpu: MB(settled.gpu) },
            // the welcome page's peak: the app's own cost, page aside
            floor_peak: { renderer: MB(floor.renderer), gpu: MB(floor.gpu), sum: MB(floor.renderer + floor.gpu) },
            over_floor: MB(peak.renderer + peak.gpu - floor.renderer - floor.gpu),
        },
        warm_open_ms: warm,
        typst_baseline: { ...typst, renderer_mb_after: MB(afterTypst.renderer) },
        js_heap_mb: { used: MB(metrics.JSHeapUsedSize ?? 0), total: MB(metrics.JSHeapTotalSize ?? 0) },
        dom_nodes: metrics.Nodes ?? null,
        lazy_cards_after_scroll: lazyLeft,
        lazy_kept_stored_h: lazyKept,
        mount_all: { cards_moved: moved, cards_resized_over_2px: hDiffs.length, max_height_change_px: hDiff },
        bigalloc_lines: bigallocs.slice(bigBefore, bigBefore + 5).map((b) => b.line),
    };
    console.log(JSON.stringify(r, null, 2));
    if (jsonOut) writeFileSync(jsonOut, JSON.stringify(r, null, 2));

    // The contract's acceptance, enforced only when asked: the baseline
    // run must print, not fail.
    if (process.env.BUDGET === '1') {
        const fails = [];
        if (r.bigalloc_load > 0) fails.push(`bigalloc_load ${r.bigalloc_load} > 0`);
        if (r.lazy_kept_stored_h !== true) fails.push(`${r.lazy_kept_stored_h} waiting cards left their stored height`);
        if (!(r.warm_open_ms?.stable < 1000)) fails.push(`warm open stable ${r.warm_open_ms?.stable} ms >= 1000`);
        // the fixture's own cost was 2364 MB over the welcome floor before
        // the editor fixes; a quarter of that is the budget
        const overBudget = Number(process.env.OVER_FLOOR_MB ?? 591);
        if (r.mem_mb.over_floor > overBudget) fails.push(`peak over floor ${r.mem_mb.over_floor} MB > ${overBudget} MB`);
        for (const f of fails) console.log(`  FAIL ${f}`);
        if (fails.length) code = 1;
    }
} catch (e) {
    console.error('market_fixture:', e?.stack ?? e);
    code = 1;
} finally {
    await driver?.close().catch(() => {});
    closeVite();
    rmSync(web + 'public/' + SERVED, { force: true });
}
process.exit(code);
