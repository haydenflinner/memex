// The proof page compiles through the real wasm and its lowink bracket
// produces hatch-carrying wireframes, not solid fills.

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

const lit = readFileSync(join(web, 'lessons/lowink-proof.memex'), 'utf8');
const src = [...lit.matchAll(/```lina\n([\s\S]*?)```/g)].map((m) => m[1]).join('\n\n');
let failed = 0;
const check = (name: string, ok: boolean, detail: unknown = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : ` — ${JSON.stringify(detail).slice(0, 500)}`}`);
    if (!ok) failed++;
};
check('proof page has a lina block', src.includes('Img::Lowink'));
const page = new PageHandle();
const rep = JSON.parse(page.runChecksSource(src));
check('proof page compiles', !rep.compileError, rep.compileError);
const live = JSON.parse(page.liveDrawsSource(src, undefined, undefined, true));
const prims = Object.values(live.envDraw ?? {}).flat() as any[];
const solid = prims.filter((p) => p.kind === 'rect' && Array.isArray(p.fill) && p.fill.join() === '217,79,61,255');
const lowRects = prims.filter((p) => p.kind === 'rect' && p.hatch && !p.fill);
const explicit = prims.filter((p) => p.hatch && p.fill);
check('normal column keeps the solid red fill', solid.length === 1, solid.length);
check('lowink column removes fills and carries hatch', lowRects.length >= 2, lowRects.slice(0, 2));
check('explicit hatch column keeps background fill plus metadata', explicit.length >= 4, explicit.length);
check('wire hatch carries spacing and width', lowRects.every((p) => p.hatch.spacing > 0 && p.hatch.width > 0), lowRects[0]?.hatch);
process.exitCode = failed ? 1 : 0;
