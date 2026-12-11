// node scripts/page-render.ts <file.memex> [outdir]. Every scene as a PNG (needs rsvg-convert)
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
const d = JSON.parse(page.liveDrawsSource(src));
import { primsToSvg } from '../src/chartsvg.ts';
import { writeFileSync, mkdirSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
const out = process.argv[3] ?? '/tmp/page-render';
mkdirSync(out, { recursive: true });
for (const s of d.scenes ?? []) {
    if (s.error) { console.log(`${s.name}: ERROR ${s.error}`); continue; }
    const box = primsToSvg(s.prims.filter((p: any) => p.kind !== 'prose' && p.kind !== 'image'), 720);
    if (!box.svg) { console.log(`${s.name}: (no vector prims)`); continue; }
    const svg = `${out}/${s.name}.svg`;
    writeFileSync(svg, box.svg.replace('<svg ', '<svg style="background:#fff" '));
    execFileSync('rsvg-convert', ['-b', 'white', '-o', `${out}/${s.name}.png`, svg]);
    console.log(`${out}/${s.name}.png`);
}

// a booted forge keeps vite/esbuild handles past close; the run ends here
await forger.close();
process.exit(0);
