import { EditorState } from '@codemirror/state';
import { insertNewlineAndIndent } from '@codemirror/commands';
import { getIndentation } from '@codemirror/language';
import { mimas, mimasIndent } from '../src/lina.ts';

const mk = (doc: string, pos: number) =>
    EditorState.create({ doc, selection: { anchor: pos }, extensions: [mimas, mimasIndent] });
const enter = (doc: string, pos: number) => {
    const st = mk(doc, pos);
    let out = st;
    insertNewlineAndIndent({ state: st, dispatch: (tx) => (out = tx.state) } as any);
    return out.doc.toString();
};
const at = (s: string) => {
    const i = s.indexOf('|');
    return [s.slice(0, i) + s.slice(i + 1), i] as const;
};
const show = (label: string, s: string) => {
    const [doc, pos] = at(s);
    console.log(label, JSON.stringify(enter(doc, pos).split('\n')));
};

// `}` inside a block comment must not close the fn
show('block-}', 'fn f() {\n    /* } */\n    go()|\n}');
// multi-line block comment swallowing { and }
show('block-multi', 'fn f() {\n    /* {\n       }\n       { */\n    go()|\n}');
// line comment with } (already worked)
show('line-}', 'fn f() {\n    // }\n    go()|\n}');
// Enter after a real } still inline
show('impl-}', 'impl LL {\n    fn is_empty(self) -> bool {\n        return self.head == null\n    }|\n    fn push(T) {\n');
// } else {
show('else', 'fn f() {\n    if x {\n        a()\n    } else {|\n        b()\n    }\n}');
// one-line if
show('one-liner', 'fn f() {\n    if x { a() }|\n    b()\n}');
// cursor before }
show('before-}', 'fn f() {\n    if x {\n        go()\n    |}\n    return false\n}');
// nested }} on one line
show('double', 'fn f() {\n    if x { if y { a() }|\n    b()\n}');
// string containing }
show('str-}', 'fn f() {\n    let s = "}"|\n    go()\n}');
// unterminated block comment to EOL
show('block-eol', 'fn f() {\n    /* } extra { more\n    go()|\n}');
