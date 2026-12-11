// node test/report.test.ts. The `env/report` lab-report page: the page
// source compiles, its `#m` env carries the `runs` dataframe as a
// {cols, rows, dropped} dict, and every prose card typesets with the env
// spliced. The tables, the figures, the math and the cross-refs.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { pageSource, web } from '../scripts/pagesrc.ts';
import { parseChapter } from '../src/chapter.ts';
import { withEnv } from '../src/liveenv.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

const litPath = join(web, 'lessons/env/report.memex');
const page = new PageHandle();
const src = pageSource(litPath);

const rep = JSON.parse(page.runChecksSource(src));
check('compiles', !rep.compileError, rep.compileError?.split('\n')[0]);

const live = JSON.parse(page.liveDrawsSource(src, undefined, undefined, true));
const env = live.env;
check('env has the frame', env?.runs?.cols?.join() === 'run,len,t10' && env.runs.rows.length === 9,
    JSON.stringify(env?.runs).slice(0, 140));
check('env has the fit', typeof env?.g === 'number' && env.g > 9.0 && env.g < 10.5 && Array.isArray(env.res),
    `g=${env?.g}`);
const sceneErrs = (live.scenes ?? []).filter((s: { error?: string }) => s.error);
check('chart card drew', sceneErrs.length === 0, JSON.stringify(sceneErrs));

const prose = parseChapter(readFileSync(litPath, 'utf8')).filter((c) => c.kind === 'prose');
prose.forEach((c, i) => {
    const r = JSON.parse(page.typesetMarkup(withEnv(c.text, env), 520, '#1b1b1b', 2));
    check(`prose ${i} typesets`, !r.error, r.error);
});

console.log(failed ? `${failed} failed` : 'all ok');
process.exitCode = failed ? 1 : 0;
