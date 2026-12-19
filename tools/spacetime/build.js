#!/usr/bin/env node
// Build the trace corpus and the spacetime viewer.
//
//   node tools/spacetime/build.js            all sources this machine has
//   node tools/spacetime/build.js --viewer   only rebuild the viewer from the corpus
//   node tools/spacetime/build.js --foreman  also rerun the foreman crash harness (~20 s)
//
// Sources (each is skipped when missing, and the corpus keeps its last copy):
//   ~/.nina/quick-orca-outbox/*.sent     Nina Quick capture notices
//   ~/.nina/foreman/{journal,intents}.jsonl  the foreman loop's own logs
//   ~/.nina/spacetime/raw/orca.json      collect-orca.lina's snapshot of Orca
//   vannevar/public/chronoportals/chrono.js  the Chronoportals solver
//   tools/memex-foreman/foreman-spacetime.lina the foreman crash harness (--foreman)
//
// Writes tools/spacetime/corpus/*.trace.jsonl, corpus/measures.json and
// tools/spacetime/viewer/dist/ (index.html + traces.json, and spacetime.html
// with the traces inlined). dist/ is built, not committed.
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { measures, parseTrace, records, serialize, validate, digest } from './trace.js';
import { quickTrace, readOutbox } from './from-quick.js';
import { orcaTrace, gitOracle } from './from-orca.js';
import { foremanTrace } from './from-foreman.js';
import { loadSolver, searchTrace } from './from-chrono.js';
import { compileExpr, compilePark, placeTrace } from './from-place.js';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = join(HERE, '..', '..');
const CORPUS = join(HERE, 'corpus');
const NINA = join(homedir(), '.nina');
const args = process.argv.slice(2);
mkdirSync(CORPUS, { recursive: true });

const write = (tr) => {
    writeFileSync(join(CORPUS, `${tr.header.trace}.trace.jsonl`), serialize(tr));
    process.stderr.write(`  ${tr.header.trace}: ${tr.events.length} events, ${tr.header.worldlines.length} worldlines\n`);
};

if (!args.includes('--viewer')) {
    const snapPath = join(NINA, 'spacetime/raw/orca.json');
    const snap = existsSync(snapPath) ? JSON.parse(readFileSync(snapPath, 'utf8')) : null;
    const allMail = snap ? snap.runs.flatMap((r) => r.mail) : null;
    const outbox = join(NINA, 'quick-orca-outbox');
    if (existsSync(outbox)) write(quickTrace(readOutbox(outbox), { orcaMail: allMail }));
    if (existsSync(join(NINA, 'foreman/journal.jsonl'))) {
        write(foremanTrace({ journal: join(NINA, 'foreman/journal.jsonl'), intents: join(NINA, 'foreman/intents.jsonl'), mail: allMail ?? [] }));
    }
    if (snap) {
        const git = gitOracle(REPO);
        for (const run of snap.runs) if (run.tasks.length > 0) write(orcaTrace(run, { git, title: `Orca run: ${run.objective.slice(0, 70)}` }));
    }
    const S = loadSolver(join(REPO, 'vannevar/public/chronoportals/chrono.js'));
    write(searchTrace(S, 1));
    write(searchTrace(S, 2));
    // Eval world: the shipped starting Place's take as a plan, and levels
    // compiled from Nina expressions.
    const ew = readFileSync(join(REPO, 'host/web/evalworld/eval-world.lina'), 'utf8');
    const at = ew.indexOf('const START = "');
    const START = ew.slice(at + 15, ew.indexOf('";', at));
    write(placeTrace(START, { trace: 'evalworld-start', title: 'Eval world: the starting Place, its take as a stored plan (two laps)', source: { place: 'START in host/web/evalworld/eval-world.lina' } }));
    for (const [id, expr] of [['evalworld-level-1', '(1 + 2) * (3 + 4)'], ['evalworld-level-2', '2 * (3 + 4) - 10 / 5'], ['evalworld-level-3', 'check hyp(3.0, 4.0) == 5.0']]) {
        const place = compileExpr(expr);
        writeFileSync(join(CORPUS, `${id}.place`), place + '\n');
        write(placeTrace(place, { trace: id, title: `Eval world level compiled from the Nina ${expr.startsWith('check') ? 'line' : 'expression'} ${expr}`, laps: 1, source: { place: `tools/spacetime/corpus/${id}.place`, expr } }));
    }
    // Hello world, then the page's own checks: one park, one row a check,
    // run against the eval-world page's @machine functions.
    const HELLO = 'check greet("world") == "hello, world"';
    const park = compilePark(`${HELLO}\n${ew}`);
    writeFileSync(join(CORPUS, 'evalworld-park.place'), park.place + '\n');
    writeFileSync(join(CORPUS, 'evalworld-park.levels.json'), JSON.stringify({ levels: park.levels, skipped: park.skipped }, null, 1) + '\n');
    write(placeTrace(park.place, { trace: 'evalworld-park', title: 'Eval world park: hello world and the eval-world page\'s checks, one row each', laps: 1, source: { place: 'tools/spacetime/corpus/evalworld-park.place', page: 'host/web/evalworld/eval-world.lina', hello: HELLO } }));
    if (args.includes('--foreman')) {
        execFileSync(join(REPO, 'tools/lina'), ['run', join(REPO, 'tools/memex-foreman/foreman-spacetime.lina'), '--', '--out', join(CORPUS, 'foreman-crash-histories.trace.jsonl')], { stdio: 'inherit' });
    }
}

// Every trace in the corpus: validate, measure, and inline into the viewer.
const traces = readdirSync(CORPUS).filter((f) => f.endsWith('.trace.jsonl')).sort().map((f) => parseTrace(readFileSync(join(CORPUS, f), 'utf8')));
const summary = [];
for (const tr of traces) {
    const errs = validate(tr);
    if (errs.length) throw new Error(`${tr.header.trace}: ${errs[0]}`);
    const rows = measures(tr);
    summary.push({ trace: tr.header.trace, title: tr.header.title, clock: tr.header.clock, determinism: tr.header.determinism, events: tr.events.length, worldlines: tr.header.worldlines.length, digest: digest(tr), measures: rows, records: records(rows) });
}
writeFileSync(join(CORPUS, 'measures.json'), JSON.stringify(summary, null, 1) + '\n');

// The viewer page: the template with the corpus inlined. Order: the
// demonstrations first, then the big run.
const ORDER = ['quick-captures', 'foreman-cycle', 'foreman-crash-histories', 'evalworld-start', 'evalworld-level-1', 'evalworld-level-2', 'evalworld-level-3', 'evalworld-park', 'chrono-search-1', 'chrono-search-2', 'orca-run_54fe1d95ad4c'];
traces.sort((a, b) => {
    const ia = ORDER.indexOf(a.header.trace), ib = ORDER.indexOf(b.header.trace);
    return (ia < 0 ? 99 : ia) - (ib < 0 ? 99 : ib) || a.header.trace.localeCompare(b.header.trace);
});
const tpl = readFileSync(join(HERE, 'viewer/template.html'), 'utf8');
const js = readFileSync(join(HERE, 'viewer/viewer.js'), 'utf8');
const bundle = JSON.stringify({ built: new Date().toISOString(), traces: traces.map((t) => ({ header: t.header, events: t.events })) });
const DIST = join(HERE, 'viewer/dist');
mkdirSync(DIST, { recursive: true });
const page = (data) => tpl.replace('/*@DATA@*/', () => data).replace('/*@VIEWER@*/', () => js);
// index.html + traces.json: served beside each other (an Artifact, a site).
writeFileSync(join(DIST, 'index.html'), page(''));
writeFileSync(join(DIST, 'traces.json'), bundle);
// spacetime.html: one file with the traces inlined, opens from disk.
const standalone = '<!doctype html>\n<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">\n' + page(`window.SPACETIME = ${bundle.replace(/</g, '\\u003c')};`);
writeFileSync(join(DIST, 'spacetime.html'), standalone);
process.stderr.write(`viewer: tools/spacetime/viewer/dist/{index.html,traces.json,spacetime.html} (${(bundle.length / 1024).toFixed(0)} KB of traces, ${traces.length} traces)\n`);
