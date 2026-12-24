// node test/litscan.test.ts. Every top-level `.memex` in lessons/ compiles
// standalone, in one process — the harvest instrument for ledger pages a
// language change quietly broke (the spacetime devlog's unit table was
// one until 2026-12-07). A ledger is data: a compile error in one is a
// defect to fix or consciously retire. Two files legitimately cannot
// compile alone, each because of how the app builds its real page:
//
//   plowbatch.memex     a fragment fields.ts concatenates into the forged
//                     plowquote page (its `use "geo"` and helpers live in
//                     plowquote.memex; the concatenation compiles 74/74 in
//                     bundlecompile)
//   (rank-my-pages.memex needed both until 2026-12-07: assembleSource
//    now injects the empty-edges card as compile.ts does, and the
//    scan's resolver forges bundle chapters through bundleforge)
//
// plowbatch is covered in context by test/bundlecompile.test.ts; the
// skip must name that coverage, the same discipline as its SKIP list.
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { assembleSource } from '../src/assemble.ts';
import { gooseCompilerNode } from '../scripts/goosenode.ts';
import { mergeGoose, ninaPrelude } from '../src/goosegen.ts';
import { ownSource, warmedResolver, web } from '../scripts/pagesrc.ts';
import { createForger } from '../scripts/bundleforge.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
const gooseCompile = await gooseCompilerNode();

function gooseTail(cells: { kind: string; text: string }[]): string {
    const goose = cells.filter((c) => c.kind === 'goose' && c.text.trim());
    if (!goose.length) return '';
    const results = goose.map((c) => gooseCompile(c.text));
    return ninaPrelude(mergeGoose(results));
}

const SKIP: [RegExp, string][] = [
    [/^plowbatch\.memex$/, 'a fragment of the forged plowquote page (fields.ts); bundlecompile covers the concatenation'],
];

// One forger across the scan: vite boots at most once, on the first
// include loose files cannot answer, and only a scan that meets one pays.
const forger = createForger(PageHandle);

const dir = join(web, 'lessons');
const files = readdirSync(dir).filter((f) => f.endsWith('.memex')).sort();
let failed = 0;
// a scan that finds no page checks nothing, so it must fail
// (421 pages on 2026-12-23)
if (files.length < 400) {
    failed++;
    console.log(`❌ the scan found ${files.length} .memex pages in ${dir}, expected at least 400`);
}
let clean = 0;
let skipped = 0;
for (const f of files) {
    const why = SKIP.find(([re]) => re.test(f))?.[1];
    if (why) {
        skipped++;
        console.log(`skip ${f} — ${why}`);
        continue;
    }
    const path = join(dir, f);
    try {
        const cells = parseChapter(readFileSync(path, 'utf8'));
        const own = ownSource(cells);
        const resolve = await warmedResolver([dirname(path)], [own, gooseTail(cells)].filter(Boolean).join('\n\n'), forger);
        const { src } = assembleSource(cells, own, resolve, [], gooseTail(cells));
        const rep = JSON.parse(new PageHandle().runChecksSource(src));
        if (rep.compileError) {
            failed++;
            console.log(`❌ ${f} ${String(rep.compileError).split('\n')[0].slice(0, 150)}`);
        } else clean++;
    } catch (e) {
        failed++;
        console.log(`❌ ${f} scan crashed: ${String((e as Error).message).slice(0, 120)}`);
    }
}
await forger.close();
console.log(failed ? `litscan: ${failed} compile error(s)` : `litscan: all ok — ${clean} compile clean, ${skipped} covered in context`);
process.exit(failed ? 1 : 0);
