#!/usr/bin/env node
// Benchmark harness for corpus-assisted agent work.
//
// This slice measures the retrievable-work substrate honestly: retrieval
// latency, context size, evidence coverage, and a deterministic scaffold
// completion. A model adapter is a subprocess interface, so a tiny local
// model or a hosted model can be dropped in without changing the prompts
// or scoring. The scaffold adapter is not claimed to be intelligence; it
// is the control arm proving the harness and measurements are real.
import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { performance } from 'node:perf_hooks';
import { scanCorpus, queryCorpus, queryCypher, functionsInvolvingSql, topicSql } from '../src/corpusquery.ts';

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');
const args = process.argv.slice(2);
const opt = (name, fallback = '') => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : fallback;
};
const adapter = opt('--adapter', 'scaffold');
const command = opt('--cmd', '');
const out = opt('--out', join(web, '.devnet', 'corpus-benchmark-latest.json'));
const limit = Number(opt('--limit', '8'));

const prompts = [
    {
        id: 'type-img',
        prompt: 'I am rendering sprites and images in Nina. Show me functions involving the type Img, with pages and line numbers.',
        mode: 'involving', key: 'Img', expect: ['name', 'page', 'line'], kind: 'retrieval',
    },
    {
        id: 'money-fx-primer',
        prompt: 'I am working with money. Show me pages that offer a good primer on currency conversion and FX risk, preferably with tested decimal code.',
        mode: 'topic', key: 'currency conversion fx risk money decimal', expect: ['lessons/corpus/money-fx-risk', 'checks'], kind: 'primer',
    },
    {
        id: 'type-dataframe',
        prompt: 'I am transforming tabular data. Find functions involving DataFrame and point me at their owning pages.',
        mode: 'involving', key: 'DataFrame', expect: ['page', 'owner'], kind: 'retrieval',
    },
    {
        id: 'binary-search-primer',
        prompt: 'Find a primer on binary search or interval bisection in the Nina corpus, with live checks when available.',
        mode: 'topic', key: 'binary search bisect interval', expect: ['page', 'title'], kind: 'primer',
    },
    {
        id: 'pagerank-primer',
        prompt: 'Find the page that computes PageRank over Nina page links, because I need a graph ranking example.',
        mode: 'topic', key: 'pagerank page rank links graph', expect: ['rank-my-pages'], kind: 'primer',
    },
    {
        id: 'graph-dsa-kit',
        prompt: 'Which pages link to or use dsa-kit? Answer as a graph query over the corpus.',
        mode: 'cypher', key: "MATCH (p:Page)-[:LINKS]->(q:Page) WHERE q.page = 'dsa-kit' RETURN p.page AS page LIMIT 8", expect: ['page'], kind: 'graph',
    },
    {
        id: 'decimal-money',
        prompt: 'Find exact decimal money arithmetic examples and checked rounding behavior in the corpus.',
        mode: 'topic', key: 'decimal money usd round exact currency', expect: ['page', 'checks'], kind: 'primer',
    },
    {
        id: 'monte-carlo',
        prompt: 'Find Nina pages about Monte Carlo sampling or lazy probabilistic exploration that can inform a state-graph benchmark.',
        mode: 'topic', key: 'monte carlo probability sampling random search', expect: ['page', 'title'], kind: 'primer',
    },
];

const index = scanCorpus({ root: web, exclude: (rel) => rel === 'lessons/corpus-inspector.memex' });

function retrieve(spec) {
    const started = performance.now();
    let result;
    if (spec.mode === 'involving') result = queryCorpus(index, functionsInvolvingSql(spec.key, limit));
    else if (spec.mode === 'cypher') result = queryCypher(index, spec.key);
    else result = queryCorpus(index, topicSql(spec.key, limit));
    return { result, elapsedMs: performance.now() - started };
}

function evidenceText(rows) {
    return rows.map((r) => Object.entries(r).map(([k, v]) => `${k}=${String(v).slice(0, 180)}`).join(' ')).join('\n');
}

function scaffoldCompletion(spec, rows) {
    const cites = rows.slice(0, 5).map((r, i) => `${i + 1}. ${r.page ?? r.name ?? '(row)'} ${r.line ? `line ${r.line}` : ''} ${r.title ? `— ${r.title}` : ''} ${r.checks != null ? `(${r.checks} checks)` : ''}`);
    return [
        `Corpus answer for ${spec.id}:`,
        ...cites,
        rows.length ? `The evidence table has ${rows.length} rows; use the owning page before writing fresh code.` : 'No corpus evidence found; do not pretend there is a best-way entry.',
    ].join('\n');
}

function runAdapter(spec, packet) {
    const started = performance.now();
    if (adapter === 'scaffold') {
        return { text: scaffoldCompletion(spec, packet.evidenceRows), elapsedMs: performance.now() - started, adapter };
    }
    if (!command) throw new Error('--adapter command needs --cmd "your-model-command"');
    const proc = spawnSync(command, {
        input: JSON.stringify(packet),
        encoding: 'utf8',
        shell: true,
        timeout: 120000,
        maxBuffer: 16 * 1024 * 1024,
    });
    return {
        text: proc.stdout || proc.stderr || '',
        elapsedMs: performance.now() - started,
        adapter: command,
        exitStatus: proc.status,
    };
}

function score(spec, evidence, completion) {
    const hay = `${evidence}\n${completion}`.toLowerCase();
    const expectedHits = spec.expect.filter((x) => hay.includes(x.toLowerCase()));
    const liveChecked = /checks|check\b/.test(hay);
    return {
        expectedHits: expectedHits.length,
        expectedTotal: spec.expect.length,
        coverage: expectedHits.length / spec.expect.length,
        liveChecked,
        quality: (expectedHits.length / spec.expect.length) * (liveChecked ? 1 : 0.75),
    };
}

const startedAll = performance.now();
const results = [];
for (const spec of prompts) {
    const r = retrieve(spec);
    const evidence = evidenceText(r.result.rows);
    const packet = {
        prompt: spec.prompt,
        taskKind: spec.kind,
        evidenceRows: r.result.rows,
        evidenceText: evidence,
        corpus: { functions: index.functions.length, pages: index.pages.length, links: index.links.length },
    };
    const completion = runAdapter(spec, packet);
    const sc = score(spec, evidence, completion.text);
    results.push({
        id: spec.id,
        prompt: spec.prompt,
        retrievalMs: Number(r.elapsedMs.toFixed(3)),
        completionMs: Number(completion.elapsedMs.toFixed(3)),
        evidenceRows: r.result.rows.length,
        evidenceChars: evidence.length,
        completionChars: completion.text.length,
        ...sc,
        topRows: r.result.rows.slice(0, 3),
        completionPreview: completion.text.slice(0, 500),
    });
}

const summary = {
    adapter,
    corpus: { functions: index.functions.length, types: index.types.length, pages: index.pages.length, links: index.links.length },
    prompts: results.length,
    totalMs: Number((performance.now() - startedAll).toFixed(3)),
    meanRetrievalMs: Number((results.reduce((a, r) => a + r.retrievalMs, 0) / results.length).toFixed(3)),
    meanCompletionMs: Number((results.reduce((a, r) => a + r.completionMs, 0) / results.length).toFixed(3)),
    meanEvidenceChars: Math.round(results.reduce((a, r) => a + r.evidenceChars, 0) / results.length),
    meanQuality: Number((results.reduce((a, r) => a + r.quality, 0) / results.length).toFixed(3)),
    results,
};
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, JSON.stringify(summary, null, 2));
console.log(JSON.stringify({ ...summary, results: undefined, out }, null, 2));
