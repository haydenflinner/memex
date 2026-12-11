// node scripts/page-probe.ts <file.memex>
//
// A `.memex` chapter run the way the app compiles it: code cells concat,
// `use "…"` includes resolve from lessons/, and `data`/`chart` cells
// lower to generated Mimas via datakit. Then liveDraws + runChecks.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { assembleSource } from '../src/assemble.ts';
import { ownSource, warmedResolver, web } from './pagesrc.ts';
import { createForger } from './bundleforge.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

// Forged bundle chapters resolve through the same lazy forger pair
// uses; a page with no forged includes never boots vite.
const forger = createForger(PageHandle);
const cells = parseChapter(readFileSync(process.argv[2], 'utf8'));
const own = ownSource(cells);
const resolve = await warmedResolver([dirname(process.argv[2])], own, forger);
const { src } = assembleSource(cells, own, resolve);

const page = new PageHandle();
const r = JSON.parse(page.runChecksSource(src));
if (r.compileError) {
    console.log(`COMPILE ERROR\n${r.compileError}`);
    const m = /<compile>:(\d+):(\d+)/.exec(r.compileError);
    if (m) console.log(`  > ${src.split('\n')[+m[1] - 1]}`);
    process.exit(1);
}
for (const c of r.results)
    console.log(`${c.ok ? 'ok  ' : 'FAIL'} ${c.line}: ${c.left} is ${c.right}${c.ok ? '' : ` — ${c.message}`}`);
console.log(r.summary);

const d = JSON.parse(page.liveDrawsSource(src));
for (const s of d.scenes ?? []) {
    console.log(`\n${s.name}${s.error ? ` ERROR ${s.error}` : ''}: ${s.prims.length} prims`);
    for (const p of s.prims.slice(0, +(process.env.PRIMS ?? 12)))
        console.log('  ', JSON.stringify(Object.fromEntries(Object.entries(p).filter(([k]) => k !== 'node'))).slice(0, +(process.env.WIDE ?? 150)));
}

// a booted forge keeps vite/esbuild handles past close; the run ends here
await forger.close();
process.exit(0);
