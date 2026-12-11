// bake-page.mjs: bake one Nina page's code into a wasm module plus the
// data a static page needs to run it (⚡/page-bake).
//
//   node tools/bake/bake-page.mjs @handle/page out-dir [--port 4415] [--force]
//
// It reads the page through a thin body, then:
//   1. turns each `number lo..hi = d` widget into a run-time input:
//      `let a10 = __num(sys::arg(1) ?? "141")`. A baked page has no
//      compiler, so a slider move re-runs the module with new inputs.
//   2. joins the code cards in reading order and rewrites a top-level
//      `const` array, string or call result as `let` (the wasm lane skips
//      an entry that has to materialize a const object).
//   3. appends one bare line for each `m.<hole>` the prose reads, so the
//      module echoes the holes last, in that order.
//   4. runs bake_emit (host/eval/examples) for page.wasm + page.json.
// It writes page.lina, page.wasm, page.json and meta.json:
//   {page, widgets: [{name, lo, hi, def, arg}], holes: [...], prose: [...]}
// and refuses, naming the card, anything it can't bake yet. meta.json keeps
// the content hash; a second bake of an unchanged page is a no-op.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync, readFileSync, existsSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { makeHost } from './glue.mjs';
import { bridgeHeaders } from '../bridge-auth.mjs';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const argv = process.argv.slice(2);
const portAt = argv.indexOf('--port');
const port = portAt >= 0 ? argv.splice(portAt, 2)[1] : '4415';
const [page, outDir] = argv;
if (!page || !outDir) {
    console.error('usage: node tools/bake/bake-page.mjs @handle/page out-dir [--port 4415]');
    process.exit(2);
}

async function issue(op, args) {
    const r = await fetch(`http://127.0.0.1:${port}/agent/issue`, { method: 'POST', headers: bridgeHeaders(port), body: JSON.stringify({ op, args }) });
    const j = await r.json();
    if (!j.ok) throw new Error(`${op}: ${j.error}`);
    return j.result;
}

const refuse = (why) => { console.error(`bake: refused: ${why}`); process.exit(1); };

const doc = await issue('readpage', { page });
const cards = [...doc.cards].sort((a, b) => a.y - b.y || a.x - b.x);

// The bake is a pure function of the page's content (spec item 1): the
// cards' kinds, places, widths and texts, plus the bake tools themselves.
// Not heights: a body measures a card again after its text changes, and
// that second write would bake the same content twice. Same hash
// as the out-dir's last bake: nothing to do.
const HERE = dirname(fileURLToPath(import.meta.url));
const tools = ['bake-page.mjs', 'glue.mjs', 'html.mjs'].map((f) => readFileSync(join(HERE, f), 'utf8')).join('\0');
const hash = createHash('sha256').update(JSON.stringify(cards.map((c) => [c.kind, c.x, c.y, c.w, c.text, !!c.internal]))).update(tools).digest('hex').slice(0, 16);
const prev = existsSync(resolve(outDir, 'meta.json')) ? JSON.parse(readFileSync(resolve(outDir, 'meta.json'), 'utf8')) : null;
if (prev?.hash === hash && existsSync(resolve(outDir, 'page.wasm')) && !process.argv.includes('--force')) {
    console.log(JSON.stringify({ page, hash, cached: true }));
    process.exit(0);
}

// 1. widgets. An internal widget (r[impl app.internal.exports]) stays
// out of the baked page: its value is fixed at its default.
const widgets = [];
const fixed = [];
for (const c of cards.filter((c) => c.kind === 'widget')) {
    const [name, spec = ''] = c.text.trim().split('\n').map((s) => s.trim());
    const m = /^number\s+(-?\d+)\s*\.\.\s*(-?\d+)\s*=\s*(-?\d+)$/.exec(spec);
    if (!m) refuse(`widget ${c.id.slice(0, 8)} (${name}): only \`number lo..hi = d\` with whole numbers bakes so far, not "${spec}"`);
    const [lo, hi, def] = m.slice(1).map(Number);
    if (lo < 0) refuse(`widget ${name}: a negative range does not bake yet (the digit reader has no sign)`);
    if (c.internal) fixed.push({ name, def });
    else widgets.push({ name, lo, hi, def, arg: widgets.length + 1 });
}

// 2. code
const code = cards.filter((c) => c.kind === 'code').map((c) => c.text).join('\n\n');
if (!code.trim()) refuse('the page has no code card');
if (/^\s*use\s+"@/m.test(code)) refuse('the page uses a kit (`use "@…"`); kits do not bake yet');
const letted = code.replace(
    /^const(\s+[^\s:=]+(?:\s*:[^=\n]+)?\s*=\s*(?:\[|"|[\p{L}_][\p{L}\p{N}_]*\())/gmu,
    'let$1',
);

// 3. holes, in first-read order across the prose cards
// internal prose stays out of the bake; code is never shown, so all of
// it still runs, internal or not
const prose = cards.filter((c) => (c.kind === 'prose' || c.kind === 'md') && !c.internal);
const holes = [];
for (const c of prose) for (const m of c.text.matchAll(/\bm\.([\p{L}_][\p{L}\p{N}_]*)/gu)) if (!holes.includes(m[1])) holes.push(m[1]);

const head = [
    'use std::sys;',
    '// the bake: each widget reads its value at run time (sys::arg), parsed here',
    'fn __num(s: str) -> int {',
    '  let n = 0',
    '  for i in 0..s.len() { n = n * 10 + (s.slice(i, i + 1).ord() ?? 48) - 48 }',
    '  n',
    '}',
    ...widgets.map((w) => `let ${w.name} = __num(sys::arg(${w.arg}) ?? "${w.def}")`),
    ...fixed.map((w) => `let ${w.name} = ${w.def}`),
    '',
].join('\n');
const src = `${head}\n${letted}\n\n// the holes the prose reads, echoed last in this order\n${holes.join('\n')}\n`;

mkdirSync(outDir, { recursive: true });
const out = (f) => resolve(outDir, f);
writeFileSync(out('page.lina'), src);

// 4. compile
execFileSync(join(ROOT, 'tools/build-lock'), ['cargo', 'run', '-q', '-p', 'literate-eval', '--example', 'bake_emit', '--', out('page.lina'), out('page.wasm'), out('page.json')], { cwd: join(ROOT, 'host'), stdio: ['ignore', 'inherit', 'inherit'] });
const man = JSON.parse(readFileSync(out('page.json'), 'utf8'));
if (man.skipped.length) refuse(`wasmgen skipped ${man.skipped.length} bodies: ${man.skipped.map((s) => s.reason).join('; ')}`);

// a run at the defaults: every native served, every hole echoed
const mod = new WebAssembly.Module(readFileSync(out('page.wasm')));
const host = makeHost(man, [page]);
const inst = new WebAssembly.Instance(mod, host.imports(mod));
host.bind(inst.exports);
const t0 = performance.now();
try { inst.exports.b0(); } catch (e) { refuse(`the module traps at the defaults: ${e.message}${host.missing.size ? ` (no JS form for ${[...host.missing].join(', ')})` : ''}`); }
const ms = performance.now() - t0;
if (host.echoes.length < holes.length) refuse(`the module echoed ${host.echoes.length} values, fewer than the ${holes.length} holes`);
const vals = host.echoes.slice(-holes.length).map((e) => host.value(e));

writeFileSync(out('meta.json'), JSON.stringify({ page, hash, roster: doc.roster, widgets, holes, prose: prose.map((c) => ({ id: c.id, kind: c.kind, x: c.x, y: c.y, w: c.w, h: c.h, text: c.text })) }, null, 1));
console.log(JSON.stringify({ page, hash, cached: false, bytes: man.bytes, ms: Math.round(ms), widgets: widgets.map((w) => w.name), holes: Object.fromEntries(holes.map((h, i) => [h, typeof vals[i] === 'string' ? vals[i].slice(0, 40) : vals[i]])) }, null, 1));
