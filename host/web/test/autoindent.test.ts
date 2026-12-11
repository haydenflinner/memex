// node test/autoindent.test.ts. The braces view's Enter indent service.
import { EditorState } from '@codemirror/state';
import { insertNewlineAndIndent } from '@codemirror/commands';
import { getIndentation } from '@codemirror/language';
import { mimas, mimasIndent } from '../src/lina.ts';

let failed = 0;
const fail = (name: string, detail: string) => {
    failed++;
    console.log(`❌ ${name}\n${detail}`);
};
const eq = (name: string, got: unknown, want: unknown) => {
    if (got !== want) fail(name, `  want ${JSON.stringify(want)}\n  got  ${JSON.stringify(got)}`);
};

const mk = (doc: string, pos: number) =>
    EditorState.create({ doc, selection: { anchor: pos }, extensions: [mimas, mimasIndent] });

/// Enter at `pos`. Run the same command the keymap binds.
const enter = (doc: string, pos: number) => {
    const st = mk(doc, pos);
    let out = st;
    insertNewlineAndIndent({ state: st, dispatch: (tx) => (out = tx.state) } as any);
    return { text: out.doc.toString(), head: out.selection.main.head };
};

/// `|` marks the cursor in the doc strings below.
const at = (s: string) => {
    const i = s.indexOf('|');
    return [s.slice(0, i) + s.slice(i + 1), i] as const;
};

// — Enter at EOL after an opener lands one level in —
{
    const [doc, pos] = at('fn f() {|');
    const r = enter(doc, pos);
    eq('open at eol: text', r.text, 'fn f() {\n    ');
    eq('open at eol: head', r.head, 'fn f() {\n    '.length);
}

//, enter between matching brackets explodes: indented blank line, the
//   closer keeps the outer line's indent.
{
    const [doc, pos] = at('fn f() {|}');
    const r = enter(doc, pos);
    eq('explode: text', r.text, 'fn f() {\n    \n}');
    eq('explode: head', r.head, 'fn f() {\n    '.length);
}

//, nested opens stack.
{
    const [doc, pos] = at('if a {\n    if b {|');
    const r = enter(doc, pos);
    eq('nested: text', r.text, 'if a {\n    if b {\n        ');
    eq('nested: head', r.head, 'if a {\n    if b {\n        '.length);
}

//, enter before a closer lands at the outer level.
{
    const [doc, pos] = at('x = [1,|]');
    const r = enter(doc, pos);
    eq('before closer: text', r.text, 'x = [1,\n]');
    eq('before closer: head', r.head, 'x = [1,\n'.length);
}

//, parens and calls indent the same way.
{
    const [doc, pos] = at('let q = foo(|');
    const r = enter(doc, pos);
    eq('call arg: text', r.text, 'let q = foo(\n    ');
}

//, openers inside strings/comments don't count.
{
    const [doc, pos] = at('let s = "{"; // {\nlet x = 1;|');
    const r = enter(doc, pos);
    eq('string/comment brackets: text', r.text, 'let s = "{"; // {\nlet x = 1;\n');
    eq('string/comment brackets: head', r.head, doc.length + 1);
}

//, the indent service itself (what `o`/`O` and a typed `}` consult).
{
    const st = mk('fn f() {\n    go();\n}', 0);
    const closer = st.doc.line(3);
    eq('typed } dedents', getIndentation(st, closer.from), 0);
    const body = st.doc.line(2);
    eq('body line indent', getIndentation(st, body.from), 4);
    // `o` on the opener line → next line's indent
    const open = st.doc.line(1);
    eq('o after {', getIndentation(st, open.to), 4);
}

//, a `.`-chain line inside a call rides one level deeper.
{
    const st = mk('let q = a(\n    .b()\n)', 0);
    const chain = st.doc.line(2);
    eq('. chain indent', getIndentation(st, chain.from), 8);
}

//, a plain statement keeps the surrounding level.
{
    const [doc, pos] = at('let x = 1;|');
    const r = enter(doc, pos);
    eq('plain line: text', r.text, 'let x = 1;\n');
}

//, enter after a `}` starts inline with the `}`, not the function.
{
    const [doc, pos] = at('impl LL {\n    fn is_empty(self) -> bool {\n        return self.head == null\n    }|\n    fn push(T) {\n');
    const r = enter(doc, pos);
    eq('after }: text', r.text.split('\n').slice(3, 6).join('\n'), '    }\n    \n    fn push(T) {');
}
{
    const [doc, pos] = at('fn f() {\n    if x {\n        go()\n    }|\n    return false\n}');
    const r = enter(doc, pos);
    eq('after } mid-fn: text', r.text.split('\n').slice(3, 6).join('\n'), '    }\n    \n    return false');
}
{
    const [doc, pos] = at('fn f() {\n    go()\n}|');
    const r = enter(doc, pos);
    eq('after top }: text', r.text.split('\n').slice(2, 4).join('\n'), '}\n');
}
{
    const [doc, pos] = at('fn f() {\n    if x { a() }|\n    b()\n}');
    const r = enter(doc, pos);
    eq('after one-line }: text', r.text.split('\n').slice(1, 4).join('\n'), '    if x { a() }\n    \n    b()');
}
{
    const [doc, pos] = at('fn f() {\n    if x {\n        a()\n    } else {|\n        b()\n    }\n}');
    const r = enter(doc, pos);
    eq('after } else {: text', r.text.split('\n').slice(3, 6).join('\n'), '    } else {\n        \n        b()');
}
{
    const [doc, pos] = at('fn f() {\n    if x {\n        go()\n    |}\n    return false\n}');
    const r = enter(doc, pos);
    eq('before }: text', r.text.split('\n').slice(2, 6).join('\n'), '        go()\n    \n    }\n    return false');
}

//, brackets inside /* */ block comments don't count (nested, multi-line).
{
    const [doc, pos] = at('fn f() {\n    /* } */\n    go()|\n}');
    const r = enter(doc, pos);
    eq('block comment }: text', r.text.split('\n').slice(1, 4).join('\n'), '    /* } */\n    go()\n    ');
}
{
    const [doc, pos] = at('fn f() {\n    /* {\n       }\n       { */\n    go()|\n}');
    const r = enter(doc, pos);
    eq('multi-line comment: text', r.text.split('\n').slice(4, 7).join('\n'), '    go()\n    \n}');
}

console.log(failed ? `${failed} failed` : 'all ok');
process.exitCode = failed ? 1 : 0;
