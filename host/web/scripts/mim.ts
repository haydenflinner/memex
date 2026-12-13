// node scripts/mim.ts <file.lina | file.memex | -e 'code'> [--live] [--all] [--env a,b]
//
// `--env a,b` prints the named top-level bindings as JSON (the values a
// prose card reads as `#m.a`), for scripts that consume a page's numbers.
// Use the same page assembly as the editor and the page checker.
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { assembleSource } from '../src/assemble.ts';
import { litResolver, ownSource, web } from './pagesrc.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

const args = process.argv.slice(2);
const flag = (f: string) => {
    const i = args.indexOf(f);
    return i >= 0 ? (args.splice(i, 1), true) : false;
};
const live = flag('--live');
const envAt = args.indexOf('--env');
const envNames = envAt >= 0 ? args.splice(envAt, 2)[1].split(',') : null;
const all = flag('--all');
const e = args.indexOf('-e');
const path = e < 0 ? args[0] : '';
const chapter = path.endsWith('.memex');
const text = e >= 0 ? args[e + 1] : (chapter ? args : [path]).map(p => readFileSync(p, 'utf8')).join('\n\n');
const cards = chapter ? parseChapter(text) : [];
const own = chapter ? ownSource(cards) : text;
const { src, missing, ownAt } = assembleSource(cards, own, litResolver(path ? [dirname(resolve(path))] : []));
if (missing.length) {
    console.error('Unresolved imports', missing);
    process.exit(1);
}
const ownFirst = src.slice(0, ownAt).split('\n').length;

const page = new PageHandle();
const r = JSON.parse(page.runChecksSource(src));
if (r.compileError) {
    const m = /<compile>:(\d+):(\d+)/.exec(r.compileError);
    const line = m ? +m[1] : 0;
    const where = m ? (line >= ownFirst ? `own line ${line - ownFirst + 1}` : `include line ${line}`) : '';
    console.log(`COMPILE ERROR ${where}\n${r.compileError}`);
    if (m) console.log(`  > ${src.split('\n')[line - 1]}`);
    process.exit(1);
}
if (envNames) {
    const d = JSON.parse(page.liveDrawsSource(src, null, null, true));
    const env = d.env ?? {};
    console.log(JSON.stringify(Object.fromEntries(envNames.map((n) => [n, env[n] ?? null]))));
    process.exit(r.results.some((c: { ok: boolean }) => !c.ok) ? 1 : 0);
}
let bad = 0;
for (const c of r.results) {
    if (!c.ok) bad++;
    if (all || !c.ok) console.log(`${c.ok ? 'ok  ' : 'FAIL'} ${c.line}: ${c.left} is ${c.right}${c.ok ? '' : ` — ${c.message}`}`);
}
console.log(r.summary);
if (live) {
    const d = JSON.parse(page.liveDrawsSource(src));
    for (const s of d.scenes ?? []) {
        console.log(`\n${s.name}${s.error ? ` ERROR ${s.error}` : ''}: ${s.prims.length} prims`);
        for (const p of s.prims.slice(0, 40)) {
            const { node, ...rest } = p;
            console.log('  ', JSON.stringify(rest).slice(0, 160));
        }
    }
}
process.exitCode = bad ? 1 : 0;
