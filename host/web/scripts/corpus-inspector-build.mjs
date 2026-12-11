#!/usr/bin/env node
// Regenerate lessons/corpus-inspector.memex from the live corpus index.
// The inspector page is generated so its data cards are exactly the host
// index snapshot an agent can query inside Nina. `--check` verifies the
// committed page is current without writing it.
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { scanCorpus, rowsCsv } from '../src/corpusquery.ts';

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');
const outPath = join(web, 'lessons', 'corpus-inspector.memex');
const check = process.argv.includes('--check');

const index = scanCorpus({
    root: web,
    exclude: (rel) => rel === 'lessons/corpus-inspector.memex',
});

const fnCols = ['name', 'kind', 'page', 'file', 'line', 'owner', 'trait', 'signature', 'returns', 'types', 'checks'];
const pageCols = ['page', 'file', 'kind', 'title', 'functions', 'types', 'checks', 'bytes', 'topics', 'primer'];
const typeCols = ['name', 'kind', 'page', 'file', 'line', 'fields', 'types'];
const linkCols = ['src', 'dst', 'kind', 'page', 'file', 'line'];
const pick = (rows, cols) => rows.map((r) => Object.fromEntries(cols.map((c) => [c, r[c]])));

const csv = (name, cols, rows) => `\`\`\`data\n${name}\n${rowsCsv(cols, pick(rows, cols))}\n\`\`\``;

const src = `= Corpus inspector

This page is the Nina face of the corpus inspection prototype. The
host-side indexer (\`host/web/src/corpusquery.ts\`) reads the shipped
\`.memex\` and \`.lina\` corpus, extracts functions, types, checks, page
topics and links, and answers a small SQL-shaped language plus a tiny
Cypher-shaped graph surface. This page carries that index as ordinary
data cards, so Nina's own \`query { }\` language can inspect the same
rows live.

The split is deliberate. Parsing and ranking are host-side today
because Nina does not yet expose a filesystem-scanning parser or a
TF-IDF index to a page. The face is Nina-native: once the index is a
table, agents and people use ordinary Mimas queries, edit them, fork the
page, and keep the evidence beside the result.

== Ask with Nina's relational query

Functions involving a type. Edit \`Img\` to the type you are holding.
The row set below is not a canned answer; it is a live query over the
\`corpus_functions\` data card.

\`\`\`mimas
let img_hits = query {
    corpus_functions
    filter contains(types, "Img")
    select name,page,line,signature
    take 8
}
img_hits
check img_hits.pull("page")!.len() > 0
\`\`\`

Primer discovery by topic words already distilled into the index. The
money row exists because \`lessons/corpus/money-fx-risk.memex\` is the
first curated best-way entry: prose, checked decimal conversion code,
FX risk scenarios, and a named model boundary.

\`\`\`mimas
let money_primers = query {
    corpus_pages
    filter contains(topics, "currency") || contains(topics, "fx") || contains(topics, "money")
    select page,title,functions,checks,topics
    sort -checks
    take 8
}
money_primers
check money_primers.pull("page")!.contains("lessons/corpus/money-fx-risk")
\`\`\`

== Ask with the host query language

The CLI answers the sharper queries without making a page encode TF-IDF
or graph pattern matching:

\`\`\`shell
node scripts/corpus-query.mjs --involving Img --limit 8
node scripts/corpus-query.mjs --topic 'currency conversion fx risk'
node scripts/corpus-query.mjs --cypher "MATCH (f:Function)-[:INVOLVES]->(t:Type) WHERE t.name = 'Img' RETURN f.name AS name, f.page AS page LIMIT 8"
node scripts/corpus-query.mjs "SELECT page,title,checks,_score FROM pages WHERE topic('binary search') ORDER BY _score DESC LIMIT 8"
\`\`\`

The Cypher surface is deliberately small and honest: read-only
\`MATCH (a)-[:EDGE]->(b)\`, equality predicates joined by \`AND\`,
projection, and \`LIMIT\`. It knows \`INVOLVES\` edges from functions to
types and \`LINKS\` edges from pages to pages. It is not openCypher yet;
the design direction is in the corpus devlog.

== State-graph surface: explored and frontier

The graph face must show the difference between what an arrangement
contains and what it merely makes possible. The user's image is a globe
surrounded by little pink linked nodes: the explored space. Farther out
sit grey translucent nodes: states the arrangement has yokes to but has
not pulled into perspective. Those are options, not facts already
claimed. The frontier is exactly the set of empty yokes — edges that
exist in the model but have not been traversed. A frontier node is a
reachable-but-unexplored endpoint of at least one empty yoke. An
explored node can still carry open capacity when some of its outgoing
yokes remain empty.

\`\`\`data
state_graph_frontier_contract
term,meaning,visual,interaction,evidence
explored,"a state or edge already materialized, witnessed, or claimed by the arrangement","solid pink node and solid link","inspect provenance, certificate, sample, or path","claimed present content"
frontier,"an empty yoke: an edge the model exposes but nobody has traversed","translucent grey outer node or grey edge stub","survey, weigh, budget, or explicitly pull","open capacity, not a result"
yoke,"a possible transition generated by the model","thin attachment from an explored node toward the frontier","exists before traversal and may be cheap to sample","model-generated possibility"
option,"a frontier item lifted for comparison rather than automatically explored","grey until chosen; pink only after a witness lands","weigh cost, evidence class, symmetry, and expected value","explicit choice"
horizon,"the visible generated layer, never the whole state space","outer translucent shell fading out","expand only under a budget or query","lazy partial view"
\`\`\`

This contract is a design card, not a shipped globe renderer. It is kept
on this page because the same distinction will govern corpus backlinks,
state-space exploration, and Monte Carlo evidence: solid means contained
or witnessed; translucent means reachable and still optional.

\`\`\`mimas
let frontier_rows = query {
    state_graph_frontier_contract
    filter contains(meaning, "empty yoke")
    select term,meaning
}
frontier_rows
check frontier_rows.pull("term")!.contains("frontier")
\`\`\`

== Index data

${csv('corpus_pages', pageCols, index.pages)}

${csv('corpus_functions', fnCols, index.functions)}

${csv('corpus_types', typeCols, index.types)}

${csv('corpus_links', linkCols, index.links)}
`;

if (check) {
    const old = readFileSync(outPath, 'utf8');
    if (old !== src) {
        console.error('corpus-inspector.memex is stale; run node scripts/corpus-inspector-build.mjs');
        process.exit(1);
    }
    console.log(`corpus-inspector.memex current: ${index.functions.length} functions, ${index.pages.length} pages, ${index.links.length} links`);
} else {
    writeFileSync(outPath, src);
    console.log(`wrote ${outPath}: ${index.functions.length} functions, ${index.pages.length} pages, ${index.links.length} links, ${src.length} bytes`);
}
