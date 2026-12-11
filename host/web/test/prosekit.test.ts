// node test/prosekit.test.ts. The prose skin's markup scan and its
// format-edit builders, all pure functions on EditorState.
import { EditorState, type ChangeSpec, type SelectionRange } from '@codemirror/state';
import {
    proseEnter,
    proseHeading,
    proseLink,
    proseList,
    proseBlankSpace,
    proseMark,
    proseScan,
    proseWrap,
    type ProseEdit,
} from '../src/prosekit.ts';

let failed = 0;
const fail = (name: string, detail: string) => {
    failed++;
    console.log(`❌ ${name}\n${detail}`);
};

/// `|` marks the anchor, `>` the head (a bare `|` is a cursor).
function stateOf(fixture: string): EditorState {
    const anchor = fixture.indexOf('|');
    const head = fixture.indexOf('>');
    const text = fixture.replace(/[|>]/g, '');
    if (anchor < 0) throw new Error('no | cursor in fixture');
    return EditorState.create({
        doc: text,
        selection: { anchor, head: head < 0 ? anchor : head - 1 },
    });
}

/// Apply an edit builder and show the result with the same markers.
function apply(fixture: string, edit: (s: EditorState) => ProseEdit | null): string | null {
    const st = stateOf(fixture);
    const e = edit(st);
    if (!e) return null;
    const nst = st.update({ changes: e.changes, selection: e.sel }).state;
    const { anchor, head } = nst.selection.main;
    const doc = nst.doc.toString();
    const a = Math.min(anchor, head),
        b = Math.max(anchor, head);
    let out = doc.slice(0, a) + (anchor === head ? '|' : anchor < head ? '|' : '>') + doc.slice(a);
    if (anchor !== head) out = out.slice(0, b + 1) + (head > anchor ? '>' : '|') + out.slice(b + 1);
    return out;
}

/// Just the resulting document text. For line-level commands where the
/// selection story is "mapped through the edit" and the text is the spec.
function applyText(fixture: string, edit: (s: EditorState) => ProseEdit | null): string | null {
    const st = stateOf(fixture);
    const e = edit(st);
    if (!e) return null;
    return st.update({ changes: e.changes, selection: e.sel }).state.doc.toString();
}

function want(name: string, got: unknown, expect: unknown) {
    if (JSON.stringify(got) !== JSON.stringify(expect))
        fail(name, `  want ${JSON.stringify(expect)}\n  got  ${JSON.stringify(got)}`);
}

// ---------------- proseScan ----------------

/// Collect kind-tagged text pieces for a quick shape check.
function shapes(text: string): [string, string][] {
    const { spans } = proseScan(text);
    return spans
        .slice()
        .sort((a, b) => a.from - b.from || a.to - b.to)
        .map((s) => [s.kind, text.slice(s.from, s.to)]);
}

want('strong', shapes('a *bold* b'), [
    ['mark', '*'],
    ['strong', 'bold'],
    ['mark', '*'],
]);
want('emph', shapes('a _em_ b'), [
    ['mark', '_'],
    ['emph', 'em'],
    ['mark', '_'],
]);
want('mid-word underscore literal', shapes('a snake_case b'), []);
want('mid-word star literal', shapes('a*b*'), []);
want('spaced stars literal', shapes('2 * 3 * 4'), []);
want('unpaired star literal', shapes('a * b'), []);
want('strong with inner star chars', shapes('*a*b*c*'), [
    ['mark', '*'],
    ['strong', 'a*b*c'],
    ['mark', '*'],
]);
want('empty pair skipped', shapes('a ** b'), []);
want('escaped star literal', shapes('a \\*b\\* c'), [
    ['mark', '\\'],
    ['mark', '\\'],
]);
want('inline raw', shapes('a `x*y_` b'), [
    ['mark', '`'],
    ['raw', 'x*y_'],
    ['mark', '`'],
]);
want('expr chain', shapes('see #m.list.at(0) end'), [['expr', '#m.list.at(0)']]);
want('expr index', shapes('#m["a key"]'), [['expr', '#m["a key"]']]);
want('expr call', shapes('#strong[x]'), [['expr', '#strong[x]']]);
want('hash alone literal', shapes('a # b'), []);
want('ref', shapes('see @fig.x: done'), [['ref', '@fig.x:']]);
want('comment', shapes('text // note'), [['comment', '// note']]);
want('url is not comment', shapes('see https://a.b/c'), []);
want('labeled link', shapes('go [[dsa-list|the list]] now'), [
    ['mark', '[[dsa-list|'],
    ['link', 'the list'],
    ['mark', ']]'],
]);
want('bare link', shapes('go [[dsa-list]] now'), [
    ['mark', '[['],
    ['link', 'dsa-list'],
    ['mark', ']]'],
]);
want('math', shapes('a $x_1$ b'), [
    ['mark', '$'],
    ['math', 'x_1'],
    ['mark', '$'],
]);
want('strong holds live value', shapes('*answer: #m.answer*'), [
    ['mark', '*'],
    ['strong', 'answer: #m.answer'],
    ['expr', '#m.answer'],
    ['mark', '*'],
]);
want('super styled', shapes('a #super[x] b'), [
    ['mark', '#super['],
    ['super', 'x'],
    ['mark', ']'],
]);
want('sub styled', shapes('#sub[i]'), [
    ['mark', '#sub['],
    ['sub', 'i'],
    ['mark', ']'],
]);
want('nested wrap', shapes('#underline[#super[x]]'), [
    ['mark', '#underline['],
    ['mark', '#super['],
    ['underline', '#super[x]'],
    ['super', 'x'],
    ['mark', ']'],
    ['mark', ']'],
]);
want('footnote stays expr', shapes('a #footnote[x] b'), [['expr', '#footnote[x]']]);
want('unclosed super stays expr', shapes('a #super[x'), [['expr', '#super']]);

// line constructs
const lines = proseScan('= Title\n== Sub\ntext\n- a\n- b\n+ x\n+ y\n/ Term: def\n```\ncode *not*\n```').lines;
want(
    'line kinds',
    lines.map((l) => [l.kind, l.label ?? '']),
    [
        ['h1', ''],
        ['h2', ''],
        ['bullet', ''],
        ['bullet', ''],
        ['enum', '1.'],
        ['enum', '2.'],
        ['term', ''],
        ['fence', ''],
        ['code', ''],
        ['fence', ''],
    ],
);
want('enum resets after plain line', proseScan('+ a\nx\n+ b').lines.filter(l=>l.kind==='enum').map(l=>l.label), ['1.','1.']);
want('fence content unparsed', shapes('```\n*not* bold\n```'), []);
want('block comment spans lines', proseScan('a /* hi\nbye */ b').spans, [
    { from: 2, to: 7, kind: 'comment' },
    { from: 8, to: 14, kind: 'comment' },
]);

// ---------------- proseMark ----------------

want('wrap selection', apply('a |word> b', (s) => proseMark(s, '*')), 'a *|word>* b');
want('unwrap inside marks', apply('a *|word>* b', (s) => proseMark(s, '*')), 'a |word> b');
want('unwrap selected marks', apply('a |*word*> b', (s) => proseMark(s, '*')), 'a |word> b');
want('caret wraps word', apply('a wo|rd b', (s) => proseMark(s, '*')), 'a *|word>* b');
want('caret unbolds word', apply('a *wo|rd* b', (s) => proseMark(s, '*')), 'a |word> b');
want('caret on space inserts pair', apply('a | b', (s) => proseMark(s, '_')), 'a _|_ b');
want('italic mark', apply('a |word> b', (s) => proseMark(s, '_')), 'a _|word>_ b');
want('code mark', apply('a |x = 1> b', (s) => proseMark(s, '`')), 'a `|x = 1>` b');

// ---------------- proseWrap ----------------

const sup = (s: EditorState) => proseWrap(s, '#super[', ']');
want('wrap selection', apply('a |word> b', sup), 'a #super[|word>] b');
want('unwrap inside call', apply('a #super[|word>] b', sup), 'a |word> b');
want('unwrap selected call', apply('a |#super[word]> b', sup), 'a |word> b');
want('caret wraps word', apply('a wo|rd b', sup), 'a #super[|word>] b');
want('caret unwraps word', apply('a #super[wo|rd] b', sup), 'a |word> b');
want('caret on space inserts call', apply('a | b', sup), 'a #super[|] b');
want('adjacent call not stripped', apply('a #super[x] |b> c', sup), 'a #super[x] #super[|b>] c');

// ---------------- proseHeading ----------------

want('set h1', applyText('|title', (s) => proseHeading(s, 1)), '= title');
want('raise level', applyText('= |title', (s) => proseHeading(s, 3)), '=== title');
want('clear to body', applyText('== |title', (s) => proseHeading(s, 0)), 'title');
want('multi-line', applyText('|a\nb\nc>', (s) => proseHeading(s, 2)), '== a\n== b\n== c');
want('keep indent', applyText('  = |t', (s) => proseHeading(s, 2)), '  == t');
want('blank line skipped', applyText('|a\n\nb>', (s) => proseHeading(s, 1)), '= a\n\n= b');

// ---------------- proseList ----------------

want('bullet lines', applyText('|a\nb>', (s) => proseList(s, '-')), '- a\n- b');
want('unbullet', applyText('|- a\n- b>', (s) => proseList(s, '-')), 'a\nb');
want('swap marker', applyText('|- a>', (s) => proseList(s, '+')), '+ a');
want('keep indent', applyText('  |x', (s) => proseList(s, '-')), '  - x');
want('numbered', applyText('|a\nb>', (s) => proseList(s, '+')), '+ a\n+ b');
want('term lines', applyText('|a\nb>', (s) => proseList(s, '/')), '/ a\n/ b');
want('unterm', applyText('|/ a\n/ b>', (s) => proseList(s, '/')), 'a\nb');
want('bullet swaps to term', applyText('|- a>', (s) => proseList(s, '/')), '/ a');

// ---------------- proseLink / proseEnter ----------------

want('link selection', apply('see |this>', proseLink), 'see [[|this>]]');
want('link empty caret', apply('see |', proseLink), 'see [[|]]');
want('link word under caret', apply('see wo|rd x', proseLink), 'see [[|word>]] x');
want(
    'enter continues bullet',
    apply('- a|b', proseEnter),
    '- a\n- |b',
);
want('enter drops empty item', apply('- |', proseEnter), '\n|');
want('enter on plain line falls through', apply('a|b', proseEnter), null);


// ---------------- proseBlankSpace ----------------
// r[verify prose.blank-lines.space]

const blank = (name: string, src: string, out: string) => {
    const got = proseBlankSpace(src);
    if (got !== out) fail(name, `  src  ${JSON.stringify(src)}\n  got  ${JSON.stringify(got)}\n  want ${JSON.stringify(out)}`);
};
blank('one break stays', 'a\n\nb', 'a\n\nb');
blank('soft newline stays', 'a\nb', 'a\nb');
blank('two blanks, one line of space', 'a\n\n\nb', 'a\n\n#v(1.3em)\n\nb');
blank('four blanks, three lines', 'a\n\n\n\n\nb', 'a\n\n#v(3.9em)\n\nb');
blank('leading run', '\n\n\na', '#v(2.6em)\n\na');
blank('trailing run', 'a\n\n\n', 'a\n\n#v(2.6em)');
blank('trailing newline stays', 'a\n', 'a\n');
blank('spaces count as blank', 'a\n  \n\t\nb', 'a\n\n#v(1.3em)\n\nb');
blank('fence keeps its blank lines', '```\nx\n\n\ny\n```', '```\nx\n\n\ny\n```');
blank('after the fence counts again', '```\nx\n```\n\n\nb', '```\nx\n```\n\n#v(1.3em)\n\nb');
blank('open bracket is left alone', '#figure[\na\n\n\nb\n]', '#figure[\na\n\n\nb\n]');
blank('code block is left alone', '#let f() = {\n  1\n\n\n  2\n}', '#let f() = {\n  1\n\n\n  2\n}');
blank('block comment is left alone', '/* a\n\n\nb */', '/* a\n\n\nb */');
blank('math is left alone', '$ x\n\n\ny $', '$ x\n\n\ny $');
blank('closed brackets count again', '(a) [b] {c}\n\n\nd', '(a) [b] {c}\n\n#v(1.3em)\n\nd');
blank('escaped bracket is text', 'a \\[\n\n\nb', 'a \\[\n\n#v(1.3em)\n\nb');
blank('raw span hides a bracket', 'a `[` b\n\n\nc', 'a `[` b\n\n#v(1.3em)\n\nc');
blank('url is not a comment', 'see https://x.y/(a\n\n\nb', 'see https://x.y/(a\n\n\nb');

console.log(failed ? `\n${failed} failed` : 'prosekit tests passed');
process.exit(failed ? 1 : 0);
