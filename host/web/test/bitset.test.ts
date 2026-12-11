// node test/bitset.test.ts. The Verus/Lean/Nina bitset book: the kit's
// generated pact laws pass, the article's exhaustive auditors execute and
// pass, every prose card typesets, and the book stays registered.
// r[verify lina.pact.law.impl]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { expandProtocols } from '../src/protocolkit.ts';
import { pageSource, web } from '../scripts/pagesrc.ts';
import { SHELVES } from '../src/shelves.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
const page = new PageHandle();

const kit = readFileSync(join(web, 'lessons/bitset-kit.lina'), 'utf8');
const kitRep = JSON.parse(page.runChecksSource(kit));
check('bitset kit compiles', !kitRep.compileError, kitRep.compileError?.split('\n')[0]);
check('bitset kit checks pass', (kitRep.results ?? []).length >= 4 && (kitRep.results ?? []).every((r: { ok: boolean }) => r.ok),
    (kitRep.results ?? []).filter((r: { ok: boolean }) => !r.ok).map((r: { name: string; message: string }) => `${r.name}: ${r.message}`).join(' | '));
check('bitset kit compiles without lint warnings', (kitRep.compileWarnings ?? []).length === 0,
    (kitRep.compileWarnings ?? []).map((w: { code?: string; line: number }) => `${w.code}:${w.line}`).join(' | '));
for (const law of ['membership', 'insert_correct', 'subset_correct', 'union_correct'])
    check(`generated law ${law}`, (kitRep.results ?? []).some((r: { name: string; ok: boolean }) => r.ok && r.name.includes(`law FiniteBitset for Bitset: ${law}`)));

const articlePath = join(web, 'lessons/bitset.memex');
const rep = JSON.parse(page.runChecksSource(pageSource(articlePath)));
check('bitset article compiles', !rep.compileError, rep.compileError?.split('\n')[0]);
const bad = (rep.results ?? []).filter((r: { ok: boolean }) => !r.ok);
check('bitset article checks pass', (rep.results ?? []).length >= 40 && bad.length === 0,
    bad.map((r: { name: string; message: string }) => `${r.name}: ${r.message}`).slice(0, 4).join(' | '));
check('bitset article compiles without lint warnings', (rep.compileWarnings ?? []).length === 0,
    (rep.compileWarnings ?? []).map((w: { code?: string; line: number }) => `${w.code}:${w.line}`).join(' | '));
for (const evidence of [
    'verify_membership_upto(8) == (true, 3586)',
    'verify_insert_upto(8) == (true, 3586)',
    'verify_pairs_upto(7) == (true, 21845)',
    'verify_boundary_insert() == (true, 768)',
    'verify_boundary_pairs() == (true, 4096)',
])
    check(`evidence executes: ${evidence}`, (rep.results ?? []).some((r: { name: string; ok: boolean }) => r.ok && r.name === evidence));

for (const f of ['bitset.memex', 'devlog-verus-lean-nina-bitset-2026-12-05.memex']) {
    const cards = parseChapter(expandProtocols(readFileSync(join(web, 'lessons', f), 'utf8'), {}));
    const badProse = cards
        .filter((c) => c.kind === 'prose')
        .map((c, i) => [i, JSON.parse(page.typesetMarkup(c.text, 820, '#1b1b1b', 4)).error])
        .filter((r) => r[1]);
    check(`${f} prose typesets`, badProse.length === 0, JSON.stringify(badProse).slice(0, 300));
}

// The book is registered in Nina; src/bitset.ts only re-exports its ejected module.
const registration = readFileSync(join(web, 'memex/bitset.lina'), 'utf8');
check('bitset book has article, kit and devlog', ['bitset', 'bitset-article', 'bitset-kit', 'devlog-verus-lean-nina-bitset-2026-12-05']
    .every((n) => registration.includes(`name: "${n}"`)));
check('bitset book is on the reference shelf', !!SHELVES.find((s) => s.id === 'reference')?.members.includes('bitset'));
const articleText = readFileSync(articlePath, 'utf8');
check('licence honesty is on the page', articleText.includes('no licence file') && articleText.includes('not a symbolic proof'));
check('Nina limit is stated plainly', articleText.includes('Nina does not') && articleText.includes('no SMT solver'));

console.log(failed ? `${failed} failed` : 'all ok');
process.exit(failed ? 1 : 0);
