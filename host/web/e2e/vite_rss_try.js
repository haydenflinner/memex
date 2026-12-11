// The dev server's memory stays bounded while pages load again and again
// (classroom dogfood 2026-12-10, P0: one vite grew to 9.3 GB and then
// 7.9 GB in 30 minutes, and earlyoom killed it and three Chromes twice).
//
// The script starts its own vite (never a warm shared one), loads the app
// in CLIENTS Chromes, reloads them RELOADS times, and samples vite's
// physical footprint after each round (`footprint` on macOS, rss on
// Linux). It fails when the peak after the first rebuild is more than
// LIMIT_MB above that first rebuild.
//
// Measured 2026-12-10 (devlog-classroom-2026-12-10.memex): vite levels
// off at about 4.7-5.7 GB in every mode (1 or 3 clients, edits or
// activity, macOS or big-vps). The 9.3 GB field case is not reproduced
// yet; see the todo row "classroom vite 9 GB".
//
// r[verify dev.vite.rss-bounded]
//
//     node e2e/vite_rss_try.js                      # 6 rebuilds, 1 client
//     CLIENTS=3 ACTIVITY=1 EDITS=0 node e2e/vite_rss_try.js
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const RELOADS = Number(process.env.RELOADS ?? 6);
// Each reload after an edit: a real session rebuilds as files change
// (tsgen re-ejects a module, an agent edits a page). The edited file is a
// generated one that tsgen rewrites, and the script restores it.
const EDITS = process.env.EDITS !== '0';
const EDITED = new URL('../src/classroom.gen.ts', import.meta.url);
const original = readFileSync(EDITED, 'utf8');
const LIMIT_MB = Number(process.env.LIMIT_MB ?? 600);

process.env.LIT_E2E_FRESH_VITE = '1';
const { base: BASE, close: closeVite } = await serve();
const port = new URL(BASE).port;
const vitePid = () => {
    if (process.platform === 'darwin') {
        const out = execFileSync('lsof', ['-ti', `tcp:${port}`, '-sTCP:LISTEN'], { encoding: 'utf8' }).trim();
        return Number(out.split('\n')[0]);
    }
    const out = execFileSync('ss', ['-ltnpH', `sport = :${port}`], { encoding: 'utf8' });
    return Number(/pid=(\d+)/.exec(out)?.[1]);
};
// macOS `ps -o rss` drops compressed and swapped pages, so a process under
// memory pressure looks smaller than it is. `footprint` reports the
// physical footprint, which counts them; fall back to rss elsewhere.
const UNIT = { B: 1 / 1048576, KB: 1 / 1024, MB: 1, GB: 1024 };
const rssMb = (pid) => {
    if (process.platform === 'darwin') {
        const out = execFileSync('footprint', ['-p', String(pid)], { encoding: 'utf8', maxBuffer: 16 << 20 });
        const m = /Footprint:\s*([\d.]+)\s*(B|KB|MB|GB)/.exec(out);
        if (m) return Number(m[1]) * UNIT[m[2]];
    }
    return Number(execFileSync('ps', ['-o', 'rss=', '-p', String(pid)], { encoding: 'utf8' }).trim()) / 1024;
};

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};

// CLIENTS browsers load the page each round, the way a classroom of three
// students and a TA share one dev server.
const CLIENTS = Math.max(1, Number(process.env.CLIENTS ?? 1));
const drivers = [];
for (let c = 0; c < CLIENTS; c++) drivers.push(await Driver.launch());
const d = drivers[0];
// ACTIVITY=1: after each boot every client opens its own page and adds a
// code card and a data card, which pulls the editor and table chunks
// through lazy bundling, as the classroom students did.
const ACTIVITY = process.env.ACTIVITY === '1';
let round = 0;
const act = async (x, c) => {
    if (!ACTIVITY) return;
    await x.openPage(`rss-${c}-${round}`);
    await x.eval(`(() => { __lit.doc.addCard(48, 140, 520, 'code', 'let n = ${round}\\ncheck n == ${round}');
        __lit.doc.addCard(48, 420, 520, 'data', 'name, url\\nsam, https://example.org/${round}');
        __lit.doc.dirty(); __lit.doc.flush(); __lit.syncCards(); })()`, true);
    await x.frames(10);
};
const bootAll = async () => {
    await Promise.all(drivers.map((x, c) => x.boot(BASE).then(() => act(x, c))));
    round++;
};
try {
    const pid = vitePid();
    const samples = [];
    await bootAll();
    samples.push(rssMb(pid));
    console.log(`  load 0: vite ${samples[0].toFixed(0)} MB`);
    for (let i = 1; i <= RELOADS; i++) {
        if (EDITS) {
            writeFileSync(EDITED, `${original}\nexport const RSS_PULSE_${i} = ${i};\n`);
            await d.waitFor(`fetch('/__build-health?passive=1').then((r) => r.json()).then((h) => h.ready && !h.stale)`, { timeout: 60000, label: 'rebuilt' }).catch(() => {});
        }
        await bootAll();
        samples.push(rssMb(pid));
        console.log(`  load ${i}: vite ${samples[i].toFixed(0)} MB`);
    }
    if (process.env.VMMAP === '1') {
        const sum = execFileSync('vmmap', ['--summary', String(pid)], { encoding: 'utf8', maxBuffer: 64 << 20 });
        const rows = sum.split('\n').filter((l) => /^(IOAccelerator|MALLOC_|Memory Tag|VM_ALLOCATE|mapped file|Physical footprint)/.test(l));
        for (const r of rows) console.log(`  vmmap ${r.replace(/\s+/g, ' ').slice(0, 110)}`);
    }
    // The first rebuild warms caches; after it, more rebuilds must not keep
    // adding memory. Compare the peak of the later loads with load 1.
    const warm = samples[Math.min(1, samples.length - 1)];
    const grew = Math.max(...samples.slice(1)) - warm;
    check(`vite grows less than ${LIMIT_MB} MB over ${RELOADS} reloads after the first rebuild`, grew < LIMIT_MB, `grew ${grew.toFixed(0)} MB: ${samples.map((s) => s.toFixed(0)).join(' → ')}`);
} catch (e) {
    console.log(`  FAIL ${e instanceof Error ? e.stack : e}`);
    fails++;
} finally {
    writeFileSync(EDITED, original);
    for (const x of drivers) await x.close().catch(() => {});
    await closeVite();
}
console.log(fails ? `vite_rss_try: ${fails} failed` : 'vite_rss_try: all ok');
process.exit(fails ? 1 : 0);
