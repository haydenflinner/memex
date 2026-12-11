// Atlas link-graph layout. Node-side test of src/atlas.ts. The only
// browser-bound pieces are the worker plumbing: `layout` ops run the
// real elkjs in-process and `force` ops run the real
// elkworker.forceLayout. Every line of partition/pack code under
// test is unchanged.
//
// Numbers worth keeping: 4k nodes × 14k links was ~45s in one ELK
// stress pass (and ~2min+ on a 1200-node subgraph, stress costs
// ~60µs·V·E on link-heavy graphs); the decomposed path does it in ~1s.
import { readFileSync, rmSync, writeFileSync } from 'node:fs';
import { forceLayout } from '../src/elkworker.ts';

const src = readFileSync(new URL('../src/atlas.gen.ts', import.meta.url), 'utf8');
let patched = src
    .replace(/import atlasWorkerUrl[^\n]*\n/, '')
    .replace(
        /import \{ WorkerRpc \}[^\n]*\n/,
        'import ELK from "elkjs/lib/elk.bundled.js";\nimport { forceLayout } from "../src/elkworker.ts";\n',
    );
patched = patched.replace(
    /const ELK_WORKERS[\s\S]*?(?:const elkForce[^;]*;|function elkForce[\s\S]*?\n\})/,
    `const __elk = new ELK();
const elkLayout = (g: unknown): Promise<ElkChild> => __elk.layout(g as never) as Promise<ElkChild>;
const elkForce = (g: unknown): Promise<number[]> => {
    const a = g as { count: number; widths: number[]; heights: number[]; links: [number, number][] };
    return Promise.resolve(forceLayout(a.count, a.widths, a.heights, a.links));
};`,
);
if (!patched.includes('__elk') || !patched.includes('forceLayout'))
    throw new Error('patch failed — shims not applied');
const gen = new URL('./.atlas.gen.mts', import.meta.url);
writeFileSync(gen, patched);

const { layoutAtlas } = await import(gen.pathname);

// mulberry32. The test graph is fixed, so results don't flake.
const rnd = (() => {
    let s = 0x9e3779b9;
    return () => {
        s |= 0; s = (s + 0x6d2b79f5) | 0;
        let t = Math.imul(s ^ (s >>> 15), 1 | s);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
})();

function makeGraph(N: number, E: number, nBooks = 0, bookShare = 0.6) {
    const nodes = Array.from({ length: N }, (_, i) => ({ id: `p${i}`, name: `page ${i}` }));
    const bookOf: Record<string, string> = {};
    for (let b = 0; b < nBooks; b++)
        for (let i = 0; i < N; i++)
            if (rnd() < bookShare / Math.max(nBooks, 1)) bookOf[`p${i}`] = `book-${b}`;
    const edges: { from: string; to: string }[] = [];
    const seen = new Set<string>();
    while (edges.length < E) {
        const a = `p${(rnd() * N) | 0}`, b = `p${(rnd() * N) | 0}`;
        if (a === b) continue;
        const k = `${a}→${b}`;
        if (seen.has(k)) continue;
        seen.add(k);
        edges.push({ from: a, to: b });
    }
    return { nodes, edges, bookOf };
}

function check(name: string, out: any[], nodes: { id: string; name: string }[]) {
    const ids = new Set(out.map((o: any) => o.id));
    const missing = nodes.filter((n) => !ids.has(n.id));
    const bad = out.filter((o: any) => ![o.x, o.y, o.w, o.h].every(Number.isFinite));
    if (missing.length) throw new Error(`${name}: ${missing.length} nodes missing (e.g. ${missing[0]?.id})`);
    if (bad.length) throw new Error(`${name}: ${bad.length} nodes with non-finite geometry`);
    console.log(`${name}: ${out.length} nodes placed, finite`);
}

async function run(name: string, N: number, E: number, books: number, budgetMs: number) {
    const { nodes, edges, bookOf } = makeGraph(N, E, books);
    const t0 = performance.now();
    const out = await layoutAtlas(nodes, edges, bookOf);
    const ms = (performance.now() - t0) | 0;
    check(`${name} [${ms}ms]`, out, nodes);
    if (ms > budgetMs) throw new Error(`${name}: ${ms}ms over ${budgetMs}ms budget`);
}

await run('small whole (elk stress)', 200, 300, 3, 20_000);
await run('isolates only', 500, 0, 0, 20_000);
// decomposed path: spring layout + pack instead of one ELK pass
await run('dense decomposed 4k×14k', 4000, 14000, 8, 30_000);
await run('huge decomposed 8k×28k', 8000, 28000, 12, 60_000);

rmSync(gen);
console.log('atlas: ok');
