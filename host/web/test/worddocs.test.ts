// node test/worddocs.test.ts. The doc popover's inline-code splitter and
// book-chapter links stay honest: every backtick span splits cleanly,
// every `book:` name resolves to a real page or stays text, and the
// per-unit blurbs cover every unit lookup() knows.
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { docFor, mdInline, bookUrl } from '../src/worddocs.ts';
import { UNIT_NAMES } from '../src/units.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

// ---- mdInline

const flat = (segs: { s: string; code: boolean }[]) => segs.map((s) => s.s).join('');
const codes = (segs: { s: string; code: boolean }[]) => segs.filter((s) => s.code).map((s) => s.s);

check('plain text is one segment', mdInline('no code here').length === 1);
check('one code span', codes(mdInline('a `b` c')).join() === 'b');
check(
    'several spans keep order and text',
    (() => {
        const segs = mdInline('annotate with `let x: int = 1`. Reassign (`x = x + 1`). `let … else { … }` too.');
        return codes(segs).join('|') === 'let x: int = 1|x = x + 1|let … else { … }' && flat(segs).includes('Reassign (');
    })(),
);
check('rejoined segments equal the body minus ticks', flat(mdInline('a `b` c `d` e')) === 'a b c d e');
check('an unclosed tick stays literal text', flat(mdInline('a `b c')) === 'a `b c' && codes(mdInline('a `b c')).length === 0);
check('double-tick is not a code span', codes(mdInline('a `` b')).length === 0);

// every doc body survives the round-trip
{
    const bad: string[] = [];
    for (const w of ['let', 'fn', 'Vec2', 'query', 'float', 'Interval', 'null']) {
        const d = docFor(w, true);
        if (d && flat(mdInline(d.body)).replace(/`/g, '') !== d.body.replace(/`/g, '')) bad.push(w);
    }
    check('doc bodies round-trip', bad.length === 0, bad.join(','));
}

// ---- bookUrl

check('upstream chapter links mim.as', bookUrl('Variables') === 'https://mim.as/reference/variables.html');
check('fork-only chapter links the repo source', (bookUrl('Units') ?? '').includes('lina/book/src/reference/types/units.md'));
check('book name with no page stays text', bookUrl('Game library') === null && bookUrl('Tables') === null);
check('unknown book name stays text', bookUrl('Nonsense') === null);

// every doc's book label resolves somewhere, or is a chapter we know
// has no page (linked as text, not a 404).
{
    const web = join(dirname(fileURLToPath(import.meta.url)), '..');
    const src = readFileSync(join(web, 'src/worddocs.ts'), 'utf8');
    const docsBlock = src.slice(src.indexOf('const DOCS'), src.indexOf('const UNIT_INFO'));
    const words = [...docsBlock.matchAll(/^\s{4}(\w+):/gm)].map((m) => m[1]);
    const noPage = new Set(['Game library', 'Tables']);
    const bad = words.filter((w) => {
        const d = docFor(w, true);
        return d?.book && bookUrl(d.book) === null && !noPage.has(d.book);
    });
    check('every resolvable book name has a URL', bad.length === 0, bad.join(','));
}

// ---- UNIT_INFO covers every unit the editor highlights

{
    const noDoc = [...UNIT_NAMES].filter((u) => docFor(u, true) === null);
    check('every unit has a doc blurb', noDoc.length === 0, noDoc.join(','));
}

process.exit(failed ? 1 : 0);
