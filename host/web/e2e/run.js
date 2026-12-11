// Run the e2e suites against ONE shared vite, several at a time.
//
//   node e2e/run.js              # smoke + every *_try.js, 4 at a time
//   node e2e/run.js -j 2 tape    # just suites whose name contains "tape"
//   LIT_BASE=http://localhost:5173/ node e2e/run.js   # reuse a running dev server
//
// Each suite still launches its own Chrome with a throwaway profile.
// IndexedDB is per profile, so suites can't see each other's pages,
// but none pays for a cold vite start and dependency pre-bundle. A
// suite fails on a non-zero exit, or on a `FAIL` / `ABORTED` line in
// its output (older suites only print those). Exit 2 with no FAIL line
// is a SKIP (a missing precondition: no WebGPU, a manual-only suite).
// Failures get one retry, run alone. A pass on the retry is FLAKY, not
// a pass: the summary prints the first run's failure and the runner
// exits non-zero unless `--allow-flaky`. A suite that fails one run in
// N is reporting a real race, in the app or in the suite.
//
// Only smoke.js and *_try.js are suites. One-off probes, profilers
// and screenshot bakers live in e2e/probes/ and never run here; a probe
// that becomes a regression check moves up as a *_try.js that exits
// non-zero on failure and waits on conditions, not sleeps.
//
//   node e2e/run.js --allow-flaky   # flaky suites warn instead of fail
//   node e2e/run.js --no-retry      # the first failure is final
import { spawn } from 'node:child_process';
import { mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { cpus, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { serve } from './serve.js';

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const jAt = args.indexOf('-j');
const jobs = jAt >= 0 ? Number(args.splice(jAt, 2)[1]) : Math.max(1, Math.min(4, cpus().length >> 1));
const flag = (f) => (args.includes(f) ? (args.splice(args.indexOf(f), 1), true) : false);
const allowFlaky = flag('--allow-flaky');
const noRetry = flag('--no-retry');
const filters = args;

const suites = readdirSync(here)
    .filter((f) => f === 'smoke.js' || f.endsWith('_try.js'))
    .filter((f) => !filters.length || filters.some((p) => f.includes(p)))
    .sort();
if (!suites.length) {
    console.log('no suites match', filters.join(' '));
    process.exit(2);
}

// Each suite's full output lands here (overwritten per run).
const logDir = join(tmpdir(), 'lit-e2e-logs');
mkdirSync(logDir, { recursive: true });

const t0 = Date.now();
const { base, close } = await serve();
console.log(`vite ${base} ready in ${Date.now() - t0}ms — ${suites.length} suites, ${jobs} at a time\n`);

function run(file) {
    return new Promise((resolve) => {
        const started = Date.now();
        const child = spawn(process.execPath, [join(here, file)], {
            env: { ...process.env, LIT_BASE: base },
            stdio: ['ignore', 'pipe', 'pipe'],
        });
        let out = '';
        child.stdout.on('data', (d) => (out += d));
        child.stderr.on('data', (d) => (out += d));
        const timer = setTimeout(() => child.kill('SIGKILL'), 10 * 60_000);
        child.on('close', (code) => {
            clearTimeout(timer);
            const failedLines = out.split('\n').filter((l) => /^\s*(FAIL|ABORTED)\b/.test(l));
            const skipped = code === 2 && !failedLines.length;
            const skipLine = skipped ? (out.split('\n').find((l) => /^\s*SKIP\b/.test(l)) ?? 'SKIP (exit 2)').trim() : '';
            const logFile = join(logDir, file.replace(/\.js$/, '.log'));
            try {
                writeFileSync(logFile, out);
            } catch {}
            resolve({ file, code, out, logFile, ms: Date.now() - started, ok: (code === 0 || skipped) && !failedLines.length, skipped, skipLine, failedLines });
        });
    });
}

const queue = [...suites];
const results = [];
await Promise.all(
    Array.from({ length: jobs }, async () => {
        while (queue.length) {
            const r = await run(queue.shift());
            results.push(r);
            console.log(`${r.skipped ? '-' : r.ok ? '✓' : '✗'} ${r.file.padEnd(24)} ${(r.ms / 1000).toFixed(1).padStart(6)}s${r.skipped ? `  ${r.skipLine}` : ''}`);
        }
    }),
);
// A suite that fails gets one more try, alone. Passing then is FLAKY,
// reported with the first run's failure, and fatal unless --allow-flaky.
const flaky = [];
for (const r of noRetry ? [] : results.filter((r) => !r.ok)) {
    const again = await run(r.file);
    console.log(`${again.ok ? '~' : '✗'} ${r.file.padEnd(24)} ${(again.ms / 1000).toFixed(1).padStart(6)}s  (retried alone)`);
    if (again.ok) flaky.push({ ...r, retryMs: again.ms });
    else Object.assign(r, again);
}
close();

const flakyFiles = new Set(flaky.map((r) => r.file));
const bad = results.filter((r) => !r.ok && !flakyFiles.has(r.file));
// FAIL/ABORTED lines first, then the output's tail for context; the
// whole output is kept on disk.
const failure = (r) => {
    const tail = r.out.trim().split('\n').slice(-15);
    const head = r.failedLines.filter((l) => !tail.includes(l));
    return [...head, ...(head.length ? ['  …'] : []), ...tail, `  (full output: ${r.logFile})`].join('\n');
};
for (const r of bad) console.log(`\n── FAILED ${r.file} (exit ${r.code}) ──\n${failure(r)}`);
for (const r of flaky) console.log(`\n── FLAKY ${r.file} — failed first (exit ${r.code}), passed alone ──\n${failure(r)}`);
const skipped = results.filter((r) => r.skipped);
const wall = ((Date.now() - t0) / 1000).toFixed(1);
const serial = (results.reduce((n, r) => n + r.ms, 0) / 1000).toFixed(1);
const passed = results.length - bad.length - flaky.length - skipped.length;
console.log(
    `\n${passed} passed, ${bad.length} failed, ${flaky.length} flaky, ${skipped.length} skipped` +
        ` of ${results.length} suites in ${wall}s (${serial}s of suite time)`,
);
if (skipped.length) console.log(`skipped: ${skipped.map((r) => `${r.file} (${r.skipLine})`).join(', ')}`);
if (flaky.length)
    console.log(`FLAKY: ${flaky.map((r) => r.file).join(', ')}${allowFlaky ? ' (allowed by --allow-flaky)' : ' — failing the run; pass --allow-flaky to tolerate'}`);
process.exitCode = bad.length || (flaky.length && !allowFlaky) ? 1 : 0;
