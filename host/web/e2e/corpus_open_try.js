// Corpus sweep: open every shipped page the way a reader does and
// record each error the reader would see. The corpus is
// `bundleSpecs()` (welcome, shelves, indexes, games, parts, banks,
// lesson books). One JSONL line per page goes to the results file, so
// a run that stops early resumes where it left off.
//
// What counts as an error shown:
//   - a prose card that failed to typeset (`.prosefail` with a
//     diagnostic) or that still shows its raw source after the page
//     settled;
//   - the page's compile error (`__lit.compileError`);
//   - a failing `check` line (`__lit.report.results`, `ok: false`);
//   - an error chip or diagnostic in the card DOM (`.cm-errval`, a
//     faulted line's `.cm-warnval`, `.charterr`, `.simfail`, `.diag`, ...);
//   - a status line that reports a failure (`live: ...`, error words);
//   - console errors and uncaught exceptions while the page opened.
//
// Each batch boots one headless Chrome against the running dev server
// and opens pages until its time budget runs out, so a batch fits
// inside one build-lock hold (5 minutes):
//
//   LIT_BASE=http://127.0.0.1:5173/ ../../tools/build-lock node e2e/corpus_open_try.js
//
// With no `--from`, the batch takes the pages that have no line in the
// results file yet; repeat it until it prints `left 0`. `--from N
// --count M` takes a fixed slice of the corpus instead, `--names a,b`
// an explicit list, `--fresh` empties the results file first.
// `--report` prints the summary of the results file and exits; it
// exits 1 while any page has an error record that is not intentional
// (see INTENT in corpus_probe.js).
//
// r[verify app.corpus.clean]
import { appendFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { CONSOLE_ENV, intent, settlePage, snapKinds } from './corpus_probe.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const argv = process.argv.slice(2);
const opt = (k, dflt) => {
    const i = argv.indexOf(k);
    return i >= 0 ? argv[i + 1] : dflt;
};
const flag = (k) => argv.includes(k);
const OUT = opt('--out', process.env.CORPUS_SWEEP_OUT ?? join(web, '.devnet', 'corpus-sweep.jsonl'));
// Seconds this batch may spend opening pages after boot. The lock
// stops a job at 300 s; boot plus Chrome teardown take the rest.
const BUDGET = Number(opt('--budget', '240')) * 1000;
const SETTLE_CAP = Number(opt('--settle', '10')) * 1000;
/// A query string for the boot URL, e.g. `--query typeset=eval` to sweep
/// with prose baking in the eval worker (the path before ⚡/typeset-module).
const QUERY = opt('--query', '');
const PROSE_CAP = 35000;

function readResults() {
    const by = new Map();
    if (!existsSync(OUT)) return by;
    for (const line of readFileSync(OUT, 'utf8').split('\n')) {
        if (!line.trim()) continue;
        try {
            const r = JSON.parse(line);
            by.set(r.name, r); // a later line for the same page wins
        } catch {}
    }
    return by;
}

function summary(by, all) {
    const bad = [...by.values()].filter((r) => r.errors > 0);
    for (const r of bad) r.intent = intent(r);
    const left = all ? all.filter((n) => !by.has(n)).length : null;
    const byKind = {};
    for (const r of bad) for (const k of r.kinds) byKind[k] = (byKind[k] ?? 0) + 1;
    console.log(`pages ${by.size}${left !== null ? `, left ${left}` : ''}, with errors ${bad.length}`);
    for (const [k, n] of Object.entries(byKind).sort((a, b) => b[1] - a[1])) console.log(`  ${k}: ${n}`);
    const hard = bad.filter((r) => !r.intent);
    console.log(`errors ${hard.length}, intentional ${bad.length - hard.length}`);
    for (const r of bad) console.log(`  ${r.intent ? 'intended' : 'ERROR'} ${r.name}: ${r.kinds.join(', ')}${r.intent ? ` (${r.intent})` : ''}`);
    return hard.length;
}

if (flag('--report')) {
    const by = readResults();
    const hard = summary(by, null);
    process.exit(hard ? 1 : 0);
}

// Never let this sweep rebuild the wasm packages: the shared dev
// server restarts itself after a pkg rebuild, which breaks every
// other session on it. Rebuild by hand (`npm run wasm`).
process.env.LIT_WASM_REBUILD ??= '0';
const { Driver } = await import('./drive.js');
const { serve } = await import('./serve.js');


mkdirSync(dirname(OUT), { recursive: true });
if (flag('--fresh')) writeFileSync(OUT, '');

const { base: BASE, close: closeVite } = await serve();
const t0 = Date.now();
// One Chrome profile kept between batches: the dev boot then finds the
// bundle pages it minted last time in IndexedDB instead of minting all
// of them again (minutes of boot and gigabytes of renderer memory).
// `--fresh-profile` starts it over.
const PROFILE = opt('--profile', join(dirname(OUT), 'corpus-sweep-chrome'));
if (flag('--fresh-profile')) rmSync(PROFILE, { recursive: true, force: true });
mkdirSync(PROFILE, { recursive: true });
// A batch stopped hard (the lock's limit, earlyoom) can leave its Chrome
// running on the profile, and a second Chrome then refuses the profile.
// Only processes started with this exact profile dir match.
spawnSync('pkill', ['-f', `--user-data-dir=${PROFILE}`]);
for (const f of ['SingletonLock', 'SingletonSocket', 'SingletonCookie']) rmSync(join(PROFILE, f), { force: true });
const d = await Driver.launch({ profile: PROFILE });

// The prose pass logs each typeset failure as a console warning with
// the full diagnostic; the card's chip shows only its first line.
// Keep the warnings too, they name the cause.
const warns = [];
d.ws.addEventListener('message', (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.method === 'Runtime.consoleAPICalled' && msg.params.type === 'warning') {
        const line = msg.params.args?.map((a) => a.value ?? a.description).join(' ') ?? '';
        if (/^\[(prose|live|compile)\]/.test(line)) warns.push(line);
    }
});

async function sweepOne(name) {
    const c0 = d.consoleErrors.length;
    const w0 = warns.length;
    const tOpen = Date.now();
    await d.eval(`window.__swRep = window.__lit?.report ?? null; 0`, false, 10000).catch(() => {});
    let openErr = null;
    try {
        await d.openPage(name, { timeout: 30000 });
    } catch (e) {
        openErr = String(e?.message ?? e).split('\n')[0].slice(0, 300);
    }
    const { snap } = await settlePage(d, { settleCap: SETTLE_CAP, proseCap: PROSE_CAP });
    const consoleAll = d.consoleErrors.slice(c0).map((s) => String(s).slice(0, 400));
    const consoleErrs = consoleAll.filter((l) => !CONSOLE_ENV.some((re) => re.test(l)));
    const consoleEnv = consoleAll.filter((l) => CONSOLE_ENV.some((re) => re.test(l)));
    const proseWarns = warns.slice(w0).map((s) => String(s).slice(0, 1200));
    const kinds = [];
    if (openErr) kinds.push('open');
    kinds.push(...snapKinds(snap).filter((k) => k !== 'lint')); // lint is not an error
    if (consoleErrs.length) kinds.push('console');
    const rec = {
        name,
        at: new Date().toISOString(),
        ms: Date.now() - tOpen,
        errors: kinds.length,
        kinds,
        openErr,
        page: snap?.page ?? null,
        cards: snap?.cards ?? 0,
        prose: snap?.prose ?? 0,
        settled: !!(snap?.reportIn && snap?.resolved),
        proseFail: snap?.proseFail ?? [],
        proseRaw: snap?.proseRaw ?? [],
        compileError: snap?.compileError ?? null,
        report: snap?.report ?? null,
        dom: snap?.dom ?? null,
        status: snap?.status ?? null,
        tourErr: snap?.tourErr ?? null,
        console: consoleErrs.slice(0, 12),
        consoleEnv: consoleEnv.slice(0, 4),
        warns: proseWarns.slice(0, 8),
    };
    appendFileSync(OUT, JSON.stringify(rec) + '\n');
    return rec;
}

/// The page answers a trivial eval within 20 s.
async function responsive() {
    for (let i = 0; i < 4; i++) {
        try {
            await d.eval('1', false, 5000);
            return true;
        } catch {}
    }
    return false;
}

let exitCode = 0;
try {
    await d.boot(QUERY ? `${BASE}?${QUERY}` : BASE, { bundle: true });
    const tBoot = Date.now() - t0;
    const all = await d.eval(`(async () => (await __lit.mod('bundle')).bundleSpecs().map((s) => s.name))()`, true, 60000);
    let names;
    if (opt('--names')) names = opt('--names').split(',');
    else if (opt('--from') !== undefined) {
        const from = Number(opt('--from'));
        names = all.slice(from, from + Number(opt('--count', '40')));
    } else {
        const done = readResults();
        names = all.filter((n) => !done.has(n));
        if (opt('--count')) names = names.slice(0, Number(opt('--count')));
    }
    console.log(`corpus ${all.length} pages; boot ${(tBoot / 1000).toFixed(1)}s; this batch up to ${names.length}`);
    // Boot noise (relay, library join) is not any page's error.
    d.consoleErrors.length = 0;
    const tStart = Date.now();
    let n = 0;
    let prev = null;
    for (const name of names) {
        if (Date.now() - tStart > BUDGET) break;
        // A page that keeps the main thread busy after it settled
        // (a runaway live pass, a solver burn) stalls every page after
        // it. Charge the stall to that page and end the batch; the next
        // batch boots a fresh Chrome and goes on from here.
        if (!(await responsive())) {
            if (prev) {
                const hung = { ...prev, at: new Date().toISOString(), errors: prev.errors + 1, kinds: [...prev.kinds, 'hang'] };
                appendFileSync(OUT, JSON.stringify(hung) + '\n');
                console.log(`  HANG ${prev.name} — the page kept the app busy for 20 s after it opened`);
            }
            break;
        }
        const r = await sweepOne(name);
        prev = r;
        n++;
        console.log(`  ${r.errors ? 'ERR ' : 'ok  '} ${(r.ms / 1000).toFixed(1)}s ${name}${r.errors ? ` — ${r.kinds.join(', ')}` : ''}`);
    }
    const by = readResults();
    console.log(`batch: ${n} pages in ${((Date.now() - tStart) / 1000).toFixed(0)}s`);
    summary(by, all);
} catch (e) {
    exitCode = 1;
    console.log('  FAIL threw —', e?.stack ?? e);
} finally {
    await d.close();
    await closeVite();
}
process.exit(exitCode);
