// node scripts/mim.ts <file.lina | file.memex | -e 'code'> [--live] [--all] [--env a,b]
//
// `--env a,b` prints the named top-level bindings as JSON (the values a
// prose card reads as `#m.a`), for scripts that consume a page's numbers.
// Compile a Mimas page the way the app does (own code + `// includes:`
// pages from lessons/, games/, story/, mel/, transitively) and print its
// check results; `--live` also prints what each `live*` fn draws. A
// `.memex` chapter (prose + ```mimas fences) runs its code cells joined.
// For writing lesson pages without a browser round trip.
import { readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { includeNames } from '../src/includes.ts';
import { widgetSource } from '../src/widgetkit.ts';
import { dataSource } from '../src/datakit.ts';
import { tableSource } from '../src/tablekit.ts';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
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
let own: string;
const e = args.indexOf('-e');
if (e >= 0) own = args[e + 1];
else {
    const path = args[0];
    const text = ((path.endsWith('.memex') || path.endsWith('.memex')) ? args : [path]).map(p => readFileSync(p, 'utf8')).join('\n\n');
    if ((path.endsWith('.memex') || path.endsWith('.memex'))) {
        const cards = parseChapter(text);
        const code = cards
              .filter((c) => c.kind === 'code')
              .map((c) => c.text)
              .join('\n\n');
        // the app's order (src/assemble.ts): widgets and table columns
        // ahead of the code, the `data()` lookup after it
        const pre = [widgetSource(cards, code), tableSource(cards, code).src].filter(Boolean).join('\n');
        const tables = dataSource(cards, code);
        own = pre + (pre ? '\n\n' : '') + code + (tables ? '\n\n' + tables : '');
    } else own = text;
}

const DIRS = ['lessons', 'games', 'story', 'mel'];
const find = (name: string) => {
    for (const d of DIRS) {
        const p = join(web, d, `${name}.lina`);
        if (existsSync(p)) return readFileSync(p, 'utf8');
    }
    return null;
};
// Includes go first, each after the pages it uses, and the page's own
// code last: the order the app splices in (`include_order`). A kit's
// top-level `const` is then set before the page's own top level reads
// it. With the page first, `const T = kit_fn()` saw the kit's constants
// as null and every check failed with "unwrapped a null value".
const seen = new Set<string>();
const parts: string[] = [];
const visit = (n: string) => {
    if (!n || seen.has(n)) return;
    seen.add(n);
    const inc = find(n);
    if (inc === null) {
        console.log(`missing include: ${n}`);
        return;
    }
    for (const d of includeNames(inc)) visit(d);
    parts.push(inc);
};
for (const n of includeNames(own)) visit(n);
const before = parts.length ? parts.join('\n\n') + '\n\n' : '';
const src = before + own;
const ownFirst = before.split('\n').length;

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
