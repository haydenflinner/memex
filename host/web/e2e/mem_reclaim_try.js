// mem_reclaim_try.js — Real Headless Chrome 10-page memory & idle-worker
// reclamation benchmark + end-to-end verification.
//
// Usage:
//   node e2e/mem_reclaim_try.js                    (full verification gates)
//   node e2e/mem_reclaim_try.js --baseline         (record unmodified baseline)
//   node e2e/mem_reclaim_try.js --json /tmp/out.json
//
// Measures CDP Performance.getMetrics (JSHeapUsedSize, Nodes, Documents),
// resprobe live Worker / WebGL census, and window.__lit.memStats() across
// 10 diverse heavy shipped pages with ?reclaimIdleMs=1000.

import { Driver } from './drive.js';
import { serve } from './serve.js';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const BASELINE = process.argv.includes('--baseline');
const arg = (k, d) => {
    const i = process.argv.indexOf(k);
    return i >= 0 ? process.argv[i + 1] : d;
};
const JSON_OUT = arg('--json', '');
const IDLE_MS = Number(arg('--idle-ms', 1000));

const HEAVY_PAGES = [
    'welcome',
    'dsa/dsa-live-list',
    'applied/shelf-statics',
    'games/racer3d',
    'games/voxelroyale',
    'games/beachbrawl',
    'make/cad',
    'gpu/living-vortex',
    'games/simhunt',
    'chart-kit',
];

const REVISIT_PAGES = ['games/racer3d', 'dsa/dsa-live-list'];

const { base, close: closeVite } = await serve();
const driver = await Driver.launch();
await driver.send('Emulation.setDeviceMetricsOverride', {
    width: 1280,
    height: 900,
    deviceScaleFactor: 1,
    mobile: false,
});

const isBenignConsoleErr = (s) => /favicon|ERR_CONNECTION_REFUSED|WebGPU|__diff\/health/i.test(String(s ?? ''));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);

async function sample(label) {
    await driver.send('HeapProfiler.collectGarbage').catch(() => {});
    await new Promise((r) => setTimeout(r, 120));
    const perf = await driver.send('Performance.getMetrics').catch(() => ({ metrics: [] }));
    const m = Object.fromEntries((perf.metrics ?? []).map((x) => [x.name, x.value]));
    const heapMB = +((m.JSHeapUsedSize ?? 0) / 1048576).toFixed(2);
    const nodes = Math.round(m.Nodes ?? 0);
    const docs = Math.round(m.Documents ?? 0);
    const app = await driver.eval(
        `(() => {
            const res = window.__res?.snap?.() ?? null;
            const mem = typeof window.__lit?.memStats === 'function' ? window.__lit.memStats() : null;
            return {
                page: window.__lit?.doc?.name?.() ?? null,
                resWorkers: res?.workers ?? -1,
                resWorkerUrls: res?.workerUrls ?? [],
                resGl: res?.gl ?? -1,
                resGlDetached: res?.glDetached ?? -1,
                // A world/fight/derby card that threw while mounting shows a
                // .worlderr line and logs nothing to the console. world3d and
                // voxelgame keep an empty .worlderr line for later errors.
                cardErrs: [...document.querySelectorAll('.worlderr')].map((e) => e.textContent.trim()).filter(Boolean),
                mem,
            };
        })()`,
        true,
    );
    return {
        label,
        page: app.page,
        heapMB,
        nodes,
        docs,
        resWorkers: app.resWorkers,
        resWorkerUrls: app.resWorkerUrls,
        resGl: app.resGl,
        resGlDetached: app.resGlDetached,
        cardErrs: app.cardErrs ?? [],
        activeWorkers: app.mem?.activeWorkers ?? -1,
        reclaimedCount: app.mem?.reclaimedCount ?? 0,
        respawnCount: app.mem?.respawnCount ?? 0,
        webglActive: app.mem?.webgl?.active ?? -1,
        webglDisposed: app.mem?.webgl?.disposed ?? 0,
        rapierActive: app.mem?.rapier?.active ?? -1,
        rapierDisposed: app.mem?.rapier?.disposed ?? 0,
        mem: app.mem,
    };
}

function printTable(rows) {
    const hdr = [
        'step'.padEnd(28),
        'heapMB'.padStart(8),
        'nodes'.padStart(7),
        'docs'.padStart(5),
        'wrk(res)'.padStart(9),
        'wrk(mem)'.padStart(9),
        'reclaim'.padStart(8),
        'respawn'.padStart(8),
        'gl(act)'.padStart(8),
        'gl(det)'.padStart(8),
        'rap(act)'.padStart(9),
    ].join(' ');
    console.log('\n' + hdr);
    console.log('-'.repeat(hdr.length));
    for (const r of rows) {
        console.log(
            [
                r.label.padEnd(28),
                r.heapMB.toFixed(2).padStart(8),
                String(r.nodes).padStart(7),
                String(r.docs).padStart(5),
                String(r.resWorkers).padStart(9),
                String(r.activeWorkers).padStart(9),
                String(r.reclaimedCount).padStart(8),
                String(r.respawnCount).padStart(8),
                String(r.webglActive).padStart(8),
                String(r.resGlDetached).padStart(8),
                String(r.rapierActive).padStart(9),
            ].join(' '),
        );
    }
    console.log('');
}

const rows = [];
try {
    await driver.send('Page.addScriptToEvaluateOnNewDocument', {
        source: readFileSync(join(here, 'probes/resprobe.js'), 'utf8'),
    });
    await driver.send('Runtime.enable');
    await driver.send('Performance.enable');
    await driver.send('Log.enable').catch(() => {});

    const bootUrl = new URL(base);
    if (!BASELINE) {
        bootUrl.searchParams.set('reclaimIdleMs', String(IDLE_MS));
    }
    await driver.boot(bootUrl.toString(), {
        bundle: HEAVY_PAGES,
        timeout: 90000,
    });
    lap('booted with 10-page bundle');

    const bootRow = await sample('00: boot (welcome)');
    rows.push(bootRow);

    let peakWebgl = 0;
    let peakRapier = 0;
    let peakWorkers = 0;
    let maxSweepHeap = 0;

    for (let i = 0; i < HEAVY_PAGES.length; i++) {
        const pageName = HEAVY_PAGES[i];
        await driver.openPage(pageName, { listed: true, timeout: 45000 });
        // Give heavy 3D/physics/shader/prose pages a moment to mount & spawn workers
        const waitMs =
            pageName.includes('racer3d') ||
            pageName.includes('voxelroyale') ||
            pageName.includes('beachbrawl') ||
            pageName.includes('shader') ||
            pageName.includes('vortex')
                ? 2200
                : 1200;
        await new Promise((r) => setTimeout(r, waitMs));
        const r = await sample(`${String(i + 1).padStart(2, '0')}: ${pageName}`);
        rows.push(r);
        if (r.webglActive > peakWebgl) peakWebgl = r.webglActive;
        if (r.rapierActive > peakRapier) peakRapier = r.rapierActive;
        if (r.activeWorkers > peakWorkers) peakWorkers = r.activeWorkers;
        if (r.heapMB > maxSweepHeap) maxSweepHeap = r.heapMB;
        lap(`visited ${pageName} (heap=${r.heapMB}MB, wrk=${r.resWorkers}/${r.activeWorkers}, gl=${r.webglActive}, rap=${r.rapierActive})`);
    }

    // Navigate back to a light page and let the idle grace window elapse
    await driver.openPage('welcome', { listed: true, timeout: 30000 });
    await new Promise((r) => setTimeout(r, 300));
    const afterLeave = await sample('11: welcome (immediate)');
    rows.push(afterLeave);

    await new Promise((r) => setTimeout(r, IDLE_MS + 1200));
    const afterIdle = await sample(`12: welcome (+${IDLE_MS + 1200}ms idle)`);
    rows.push(afterIdle);
    lap(`after idle: reclaimed=${afterIdle.reclaimedCount}, resWorkers=${afterIdle.resWorkers}, heap=${afterIdle.heapMB}MB`);

    // Revisit heavy pages to verify seamless transparent worker respawn & 3D remount
    for (let j = 0; j < REVISIT_PAGES.length; j++) {
        const rev = REVISIT_PAGES[j];
        await driver.openPage(rev, { listed: true, timeout: 45000 });
        await new Promise((r) => setTimeout(r, 2000));
        const r = await sample(`1${3 + j}: revisit ${rev}`);
        rows.push(r);
        lap(`revisited ${rev} (respawns=${r.respawnCount}, heap=${r.heapMB}MB)`);
    }

    // Return to welcome and trigger ⌘K "Reclaim idle memory now" command
    await driver.openPage('welcome', { listed: true, timeout: 30000 });
    await new Promise((r) => setTimeout(r, 600));
    const beforeCmd = await sample('15: welcome (pre-cmd)');
    rows.push(beforeCmd);

    let cmdResult = null;
    if (!BASELINE) {
        // Trigger through the real ⌘K / Ctrl+K command palette with real browser input
        await driver.eval(`(document.activeElement)?.blur?.(); 'ok'`);
        await driver.key('k', { modifiers: 2 });
        await driver.waitFor(`!!document.querySelector('.cmdmenu input')`, {
            timeout: 5000,
            label: '⌘K command menu open',
        });
        await driver.typeKeys('Reclaim idle memory');
        const topRow = await driver.waitFor(
            `(() => {
                const t = document.querySelector('.cmdmenu .cmdrow')?.textContent ?? '';
                return t.toLowerCase().includes('reclaim idle memory') ? t : '';
            })()`,
            { timeout: 5000, label: 'Reclaim idle memory now row visible' },
        );
        await driver.key('Enter');
        await new Promise((r) => setTimeout(r, 400));
        const status = await driver.eval(`__lit.status ?? ''`, true);
        cmdResult = { found: topRow, ran: 'ran', status };
    }
    const afterCmd = await sample('16: welcome (post-cmd)');
    rows.push(afterCmd);

    printTable(rows);

    const consoleErrors = (driver.consoleErrors ?? []).filter((e) => !isBenignConsoleErr(e));
    if (JSON_OUT) {
        writeFileSync(
            JSON_OUT,
            JSON.stringify({ baseline: BASELINE, idleMs: IDLE_MS, cmdResult, consoleErrors, uncaught: driver.uncaughtExceptions, rows }, null, 2),
        );
        console.log(`  wrote ${JSON_OUT}`);
    }

    if (!BASELINE) {
        check('0 uncaught JS exceptions across 10-page sweep + revisit', driver.uncaughtExceptions.length === 0, JSON.stringify(driver.uncaughtExceptions));
        check('0 console.error messages across 10-page sweep + revisit', consoleErrors.length === 0, JSON.stringify(consoleErrors));
        const cardErrs = rows.flatMap((r) => r.cardErrs.map((e) => `${r.label}: ${e}`));
        check('0 card mount errors (.worlderr) across 10-page sweep + revisit', cardErrs.length === 0, JSON.stringify(cardErrs));
        check('__lit.memStats() is installed and returns diagnostics', afterIdle.mem != null, String(afterIdle.mem));
        check(`3D pages created and disposed WebGL handles (peak=${peakWebgl}, disposed=${afterLeave.webglDisposed})`, peakWebgl >= 1 && afterLeave.webglDisposed >= 1, JSON.stringify(afterLeave.mem?.webgl));
        check(`Physics pages created and disposed Rapier handles (peak=${peakRapier}, disposed=${afterLeave.rapierDisposed})`, peakRapier >= 1 && afterLeave.rapierDisposed >= 1, JSON.stringify(afterLeave.mem?.rapier));
        check('(a) active WebGL handles == 0 immediately after leaving 3D pages', afterLeave.webglActive === 0 && afterCmd.webglActive === 0, `afterLeave=${afterLeave.webglActive}, afterCmd=${afterCmd.webglActive}`);
        check('(a) active Rapier handles == 0 immediately after leaving physics pages', afterLeave.rapierActive === 0 && afterCmd.rapierActive === 0, `afterLeave=${afterLeave.rapierActive}, afterCmd=${afterCmd.rapierActive}`);
        check('(a) 0 detached WebGL contexts left in browser', afterLeave.resGlDetached === 0 && afterCmd.resGlDetached === 0, `afterLeave=${afterLeave.resGlDetached}, afterCmd=${afterCmd.resGlDetached}`);
        check(`(b) idle heavy workers terminated & reclaimed (reclaimedCount=${afterIdle.reclaimedCount} >= 1)`, afterIdle.reclaimedCount >= 1, JSON.stringify(afterIdle.mem));
        check(`(b) active tracked workers dropped after idle (peak=${peakWorkers} -> afterIdle=${afterIdle.activeWorkers})`, afterIdle.activeWorkers < peakWorkers, `peak=${peakWorkers}, afterIdle=${afterIdle.activeWorkers}`);
        check(`(c) revisiting heavy pages transparently respawned workers (respawnCount=${afterCmd.respawnCount} >= 1)`, afterCmd.respawnCount >= 1, JSON.stringify(afterCmd.mem));
        check(`(d) final JSHeapUsedSize bounded (afterCmd=${afterCmd.heapMB}MB <= maxSweep=${maxSweepHeap}MB + 15MB and < 200MB)`, afterCmd.heapMB <= maxSweepHeap + 15 && afterCmd.heapMB < 200, `afterCmd=${afterCmd.heapMB}MB, maxSweep=${maxSweepHeap}MB`);
        check('⌘K "Reclaim idle memory now" command registered and ran cleanly', Boolean(cmdResult?.found && cmdResult.found.includes('Reclaim idle memory now') && cmdResult.ran === 'ran'), JSON.stringify(cmdResult));
    } else {
        console.log('  (baseline mode: assertions skipped)');
    }
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await driver.close?.().catch(() => {});
    await Promise.resolve(closeVite?.()).catch(() => {});
}

console.log(ok ? `mem_reclaim_try: all ok (${((Date.now() - t0) / 1000).toFixed(1)}s)` : 'mem_reclaim_try: FAILED');
process.exit(ok ? 0 : 1);
