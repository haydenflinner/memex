#!/usr/bin/env node
// CLI for src/corpusquery.ts. Examples:
//   node scripts/corpus-query.mjs --involving Img --limit 8
//   node scripts/corpus-query.mjs --topic 'money decimal checks'
//   node scripts/corpus-query.mjs "SELECT name,page FROM functions WHERE involves('DataFrame') LIMIT 5"
//   node scripts/corpus-query.mjs --stats
import { unlinkSync } from 'node:fs';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
    scanCorpus,
    queryCorpus,
    queryCypher,
    functionsInvolvingSql,
    topicSql,
    rowsCsv,
} from '../src/corpusquery.ts';

const here = join(fileURLToPath(import.meta.url), '..');
const defaultRoot = join(here, '..');

function usage() {
    console.log(`corpus-query — SQL-shaped search over Nina's .memex/.lina corpus

usage:
  node scripts/corpus-query.mjs [options] [sql]

query shortcuts:
  --involving TYPE     functions involving TYPE (exact type token, case-insensitive fallback)
  --topic WORDS        pages/primers matching a topic, ranked by the local inverted index
  --cypher TEXT        tiny Cypher-shaped graph match (INVOLVES and LINKS edges)
  --stats              print index counts and timings

options:
  --root DIR           corpus root (default: this host/web tree)
  --limit N            shortcut row limit (default 12)
  --format table|json|csv
  --no-cache           scan source files instead of using host/web/.devnet cache
  --refresh            rebuild the cache even when it is current

sql subset:
  SELECT columns FROM functions|types|checks|pages
  WHERE involves('Img') | topic('binary search') | contains(name,'trace') | col = 'x'
  ORDER BY column DESC LIMIT n

examples:
  SELECT name,owner,page,line,signature FROM functions WHERE involves('Img') ORDER BY checks DESC LIMIT 8
  SELECT page,title,checks,_score FROM pages WHERE topic('money decimal checks') ORDER BY _score DESC LIMIT 8
`);
}

const args = process.argv.slice(2);
if (args.includes('--help') || args.includes('-h')) {
    usage();
    process.exit(0);
}

let root = defaultRoot;
let limit = 12;
let format = 'table';
let involving = '';
let topic = '';
let cypher = '';
let stats = false;
let useCache = true;
let refresh = false;
const sqlParts = [];
for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === '--root') root = args[++i];
    else if (a === '--limit') limit = Number(args[++i]);
    else if (a === '--format') format = args[++i];
    else if (a === '--involving') involving = args[++i];
    else if (a === '--topic') topic = args[++i];
    else if (a === '--cypher') cypher = args[++i];
    else if (a === '--stats') stats = true;
    else if (a === '--no-cache') useCache = false;
    else if (a === '--refresh') refresh = true;
    else if (a.startsWith('--')) throw new Error(`unknown option ${a}`);
    else sqlParts.push(a);
}

const cachePath = join(root, '.devnet', 'corpus-query-cache.json');
if (refresh) {
    try { unlinkSync(cachePath); } catch {}
}
const scanStart = performance.now();
const index = scanCorpus({
    root,
    cachePath,
    useCache,
});
const scanMs = performance.now() - scanStart;
if (stats) {
    console.log(JSON.stringify({
        root,
        files: index.files.length,
        pages: index.pages.length,
        functions: index.functions.length,
        types: index.types.length,
        checks: index.checks.length,
        scanMs: Number(scanMs.toFixed(2)),
        cache: useCache ? cachePath : null,
    }, null, 2));
}

let sql = sqlParts.join(' ').trim();
if (!sql && involving) sql = functionsInvolvingSql(involving, limit);
if (!sql && topic) sql = topicSql(topic, limit);
if (!sql && cypher) sql = cypher;
if (!sql) {
    if (!stats) usage();
    process.exit(stats ? 0 : 2);
}

const queryStart = performance.now();
const result = /^\s*MATCH\b/i.test(sql) ? queryCypher(index, sql) : queryCorpus(index, sql);
const queryMs = performance.now() - queryStart;

if (format === 'json') {
    console.log(JSON.stringify({ ms: Number(queryMs.toFixed(3)), ...result }, null, 2));
} else if (format === 'csv') {
    console.log(rowsCsv(result.columns, result.rows));
} else if (format === 'table') {
    const rows = result.rows;
    const cols = result.columns;
    const widths = cols.map((c) => Math.min(64, Math.max(c.length, ...rows.map((r) => String(r[c] ?? '').length))));
    const cell = (v, w) => {
        const s = String(v ?? '');
        return s.length > w ? `${s.slice(0, Math.max(0, w - 1))}…` : s.padEnd(w);
    };
    console.log(cols.map((c, i) => cell(c, widths[i])).join('  '));
    console.log(widths.map((w) => '─'.repeat(w)).join('  '));
    for (const r of rows) console.log(cols.map((c, i) => cell(r[c], widths[i])).join('  '));
    console.log(`\n${rows.length} rows in ${queryMs.toFixed(2)} ms · scan ${scanMs.toFixed(1)} ms · ${basename(root)}`);
} else throw new Error(`unknown format ${format}`);
