// node test/fold.test.ts. §-section folding recognizes both comment
// spellings: `//` in the stored braces view and `#` in the projected
// Python-style view (the indent projection rewrites `// note` → `# note`).
import { EditorState } from '@codemirror/state';
import { foldAt, isSectionLine } from '../src/fold.ts';

let failed = 0;
const fail = (name: string, detail: string) => {
    failed++;
    console.log(`❌ ${name}\n${detail}`);
};

/// foldAt on line `n` of `doc`, as the folded slice of source (or null).
function foldedText(doc: string, n: number): string | null {
    const state = EditorState.create({ doc });
    const l = state.doc.line(n);
    const r = foldAt(state, l.from, l.to);
    return r && doc.slice(r.from, r.to);
}

/// A section fold covers the body between the header and the boundary,
/// in fixtures, everything through `lastIn` and nothing of `after`.
function want(name: string, doc: string, lastIn: string, after: string) {
    const folded = foldedText(doc, 1);
    if (!folded) return fail(name, '  header line did not fold');
    if (!folded.includes(lastIn)) return fail(name, `  fold missed ${JSON.stringify(lastIn)}\n  got ${JSON.stringify(folded)}`);
    if (folded.includes(after)) return fail(name, `  fold swallowed ${JSON.stringify(after)}\n  got ${JSON.stringify(folded)}`);
    if (foldedText(doc, 1) === null) fail(name, '  inconsistent');
}

const BRACES = '// §constants -------------------------------------------------\nconst A = 1;\nconst B = 2;\n\n\nfn f() {\n    1\n}';
const INDENT = '# §constants --------------------------------------------------\nconst A = 1\nconst B = 2\n\n\ndef f():\n    1';

// the canonical case: a `// §` header folds to the double-blank boundary
want('braces § section', BRACES, 'const B = 2;', 'fn f()');

// the reported bug: the same section in the Python-style view (`#`)
want('indent § section', INDENT, 'const B = 2', 'def f()');

// a divider-run comment is a section start under either marker
want('braces divider', '// ---\nconst A = 1;\n\n\nlet x = 0;', 'const A = 1;', 'let x');
want('indent divider', '# ---\nconst A = 1\n\n\nlet x = 0', 'const A = 1', 'let x');

// `§end` closes a section and folds away with it
want('§end closes', '# § setup\nlet x = 1\n# §end\nlet y = 2', '§end', 'let y');

// `#[attr]` is not a section comment. The `#[` guard
{
    const got = foldedText('#[attr]\nfn f() {\n    1\n}', 1);
    // a bracket fold on the fn line would be fine; only a section fold is
    // wrong, a section's `from` is the line end, covering line 2 onward
    if (got !== null && got.includes('1\n}')) fail('#[attr] is not a section', `  got ${JSON.stringify(got)}`);
}

// isSectionLine names the section under either marker
if (isSectionLine('# §constants ---') !== 'constants ---') fail('# § name', `got ${isSectionLine('# §constants ---')}`);
if (isSectionLine('// §constants ---') !== 'constants ---') fail('// § name', `got ${isSectionLine('// §constants ---')}`);
if (isSectionLine('# §end') !== 'end') fail('# §end names end', `got ${isSectionLine('# §end')}`);
if (isSectionLine('// §end') !== 'end') fail('// §end names end', `got ${isSectionLine('// §end')}`);
if (isSectionLine('#[attr]') !== null) fail('#[attr] names nothing', `got ${isSectionLine('#[attr]')}`);

// a divider-run comment names the section by the text between its runs
if (isSectionLine('// ---- art ----') !== 'art') fail('// ---- name', `got ${isSectionLine('// ---- art ----')}`);
if (isSectionLine('// ==== x ====') !== 'x') fail('// ==== name', `got ${isSectionLine('// ==== x ====')}`);
if (isSectionLine('// ——— name ———') !== 'name') fail('// ——— name', `got ${isSectionLine('// ——— name ———')}`);
if (isSectionLine('# ---- name ----') !== 'name') fail('# ---- name', `got ${isSectionLine('# ---- name ----')}`);
// a bare run names `''`, skipped by the TOC's `if (s)` like a bare `// §`
if (isSectionLine('// ----------') !== '') fail('bare divider names nothing', `got ${isSectionLine('// ----------')}`);
if (isSectionLine('// §') !== '') fail('bare § names nothing', `got ${isSectionLine('// §')}`);
// a 2-glyph run is no divider, and § still wins over a divider tail
if (isSectionLine('// -- not a divider --') !== null) fail('2-run is no divider', `got ${isSectionLine('// -- not a divider --')}`);
if (isSectionLine('// §name ----') !== 'name ----') fail('§ wins over divider', `got ${isSectionLine('// §name ----')}`);

if (!failed) console.log('fold tests passed');
process.exit(failed ? 1 : 0);
