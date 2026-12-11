// node test/commentskin.test.ts. The comment family now lives in the
// mimas StreamLanguage's syntax tree — `commentNodes` walks it,
// `commentSpans` groups the nodes into bakeable spans. Most cases run
// the real pipeline end to end in node (EditorState + ensureSyntaxTree
// parse headlessly); a few feed `commentSpans` synthetic nodes directly
// so the grouping itself stays checkable without a parse.
// r[verify lina.prose.island]
// r[verify lina.comment.doc]
// r[verify lina.comment.literal]
import { EditorState } from '@codemirror/state';
import { mimas } from '../src/lina.ts';
import { commentNodes, commentSpans, commentIsProse, ruleTitle, type CommentNode } from '../src/commentskin.ts';

let failed = 0;
const fail = (name: string, detail: string) => {
    failed++;
    console.log(`❌ ${name}\n${detail}`);
};

/// The comment-family nodes the real stream parse finds in `src` — the
/// same walk the editor's decoration field makes.
function nodesOf(src: string): CommentNode[] {
    const state = EditorState.create({ doc: src, extensions: mimas });
    return commentNodes(state);
}

function spans(src: string): { kind: string; text: string; body: string; block: boolean; tail: boolean }[] {
    return commentSpans(src, nodesOf(src)).map((s) => ({
        kind: s.kind,
        text: src.slice(s.from, s.to),
        body: s.body,
        block: s.block,
        tail: s.tail,
    }));
}

function want(name: string, src: string, out: { kind: string; body: string }[]) {
    const got = spans(src).map((s) => ({ kind: s.kind, body: s.body }));
    if (JSON.stringify(got) !== JSON.stringify(out))
        fail(name, `  want ${JSON.stringify(out)}\n  got  ${JSON.stringify(got)}`);
}

function eq(name: string, got: unknown, exp: unknown) {
    if (JSON.stringify(got) !== JSON.stringify(exp)) fail(name, `  want ${JSON.stringify(exp)}\n  got  ${JSON.stringify(got)}`);
}

// ---- the tree carries the kinds (stream parser = lexer.rs's tables)

{
    // each opener's node name and text, in doc order
    const names = (src: string) => nodesOf(src).map((n) => `${n.kind}:${src.slice(n.from, n.to)}`);
    eq('kinds: // run', names('// a\n// b'), ['comment:// a', 'comment:// b']);
    eq('kinds: ///', names('/// d'), ['docComment:/// d']);
    eq('kinds: //!', names('//! d'), ['innerDocComment://! d']);
    eq('kinds: ////', names('//// x'), ['literalComment://// x']);
    eq('kinds: //#', names('//# page: x'), ['pragma://# page: x']);
    eq('kinds: /*', names('/* a */'), ['comment:/* a */']);
    eq('kinds: /**', names('/** a */'), ['docComment:/** a */']);
    eq('kinds: /*!', names('/*! a */'), ['innerDocComment:/*! a */']);
    eq('kinds: /***', names('/*** a */'), ['literalComment:/*** a */']);
    eq('kinds: /**/ is plain', names('/**/'), ['comment:/**/']);
    eq('kinds: island', names('```\nhi\n```'), ['proseIsland:```', 'proseIsland:hi', 'proseIsland:```']);
    // `/*/` can't open-and-close: the comment runs to the real `*/`
    eq('kinds: /*/ nests', names('/*/ */'), ['comment:/*/ */']);
    eq('kinds: /*/ open tail', names('/*/ x */ y'), ['comment:/*/ x */']);
    // ``` mid-line is just text, never an island
    eq('kinds: mid-line ```', names('let x = a ``` b'), []);
    // a ``` inside a block comment is comment text, not an island
    eq('kinds: ``` in block', names('/*\n```\n*/'), ['comment:/*', 'comment:```', 'comment:*/']);
    // `//` inside a docstring is string text, not a comment
    eq('kinds: // in """', names('"""\n// x\n"""'), []);
    // `//` inside a string is string text
    eq('kinds: // in string', names('let s = "// x"'), []);
    // a nested block is one comment of the opener's kind
    eq('kinds: nested', names('/* a /* b */ c */'), ['comment:/* a /* b */ c */']);
    // an unterminated block runs to end of input
    eq('kinds: unclosed block', names('/* a\nstill comment'), ['comment:/* a', 'comment:still comment']);
}

// ---- prose islands

want('island', 'let x = 1\n```\nhi there\n```\nlet y = 2', [{ kind: 'island', body: 'hi there' }]);

// a ``` mid-line is not a fence
want('island needs line start', 'let x = a ``` b', []);

// island text is verbatim — comment markers inside are island text
want('island swallows comments', '```\n// not a comment\n/* nor this */\n```', [
    { kind: 'island', body: '// not a comment\n/* nor this */' },
]);

// an unclosed island runs to end of input
want('unclosed island', 'let x = 1\n```\nopen prose', [{ kind: 'island', body: 'open prose' }]);

// a ``` line with text beside it does not close
want('close must be exact', '```\nbody\n``` tail\nmore\n```', [{ kind: 'island', body: 'body\n``` tail\nmore' }]);

// two islands back to back are two cards, not one
want('adjacent islands', '```\none\n```\n```\ntwo\n```', [
    { kind: 'island', body: 'one' },
    { kind: 'island', body: 'two' },
]);

// ---- // runs and kinds

want('plain run joins', '// first line\n// second line\nlet x = 1', [
    { kind: 'comment', body: 'first line\nsecond line' },
]);

// an indented run joins too, and the span covers whole lines
{
    const s = spans('fn f() {\n    // a note\n    // more note\n    x\n}');
    eq('indented run is one block span', s.map((x) => [x.kind, x.body, x.block]), [
        ['comment', 'a note\nmore note', true],
    ]);
}

// different kinds do not join
want('kinds split runs', '// plain\n/// doc\nlet x = 1', [
    { kind: 'comment', body: 'plain' },
    { kind: 'doc', body: 'doc' },
]);

want('doc comment', '/// documents the fn\nfn f() {}', [{ kind: 'doc', body: 'documents the fn' }]);
want('inner doc', '//! module docs\nfn f() {}', [{ kind: 'innerdoc', body: 'module docs' }]);

// //// is a literal comment — never a span
want('literal slashes skip', '//// dead code\n// live note', [{ kind: 'comment', body: 'live note' }]);
want('literal block skip', '/*** let x = 1 */\n// live note', [{ kind: 'comment', body: 'live note' }]);

// //# pragmas produce no span and break runs
want('pragma skips and splits', '// note one\n//# page: x\n// note two', [
    { kind: 'comment', body: 'note one' },
    { kind: 'comment', body: 'note two' },
]);

// ---- /* */ forms

want('block comment', '/* a note */', [{ kind: 'comment', body: 'a note' }]);
want('doc block', '/** the docs */', [{ kind: 'doc', body: 'the docs' }]);
want('inner block', '/*! inner docs */', [{ kind: 'innerdoc', body: 'inner docs' }]);
want('empty block is plain', '/**/', [{ kind: 'comment', body: '' }]);

// nested blocks close at the right */
want('nested block', '/* out /* in */ still out */ tail', [{ kind: 'comment', body: 'out /* in */ still out' }]);

// `* ` continuation lines are furniture, not content
want('doc block stars', '/**\n * first\n * second\n */', [{ kind: 'doc', body: 'first\nsecond' }]);

// a lone `*` on the first line is content (Typst markup)
want('block first line keeps stars', '/* *x* */', [{ kind: 'comment', body: '*x*' }]);

// a block spanning lines is one span across its per-line nodes
want('multi-line block', '/* first\nsecond\nthird */', [{ kind: 'comment', body: 'first\nsecond\nthird' }]);

// ---- masking: comment-like text inside strings is not a comment

want('string masks //', 'let s = "// not a comment"\n// real note', [{ kind: 'comment', body: 'real note' }]);
want('docstring masks //', '"""\n// inside the doc\n"""\n// real note', [
    { kind: 'comment', body: 'real note' },
]);
want('comment masks string', '// a "quote" note\nlet x = 1', [{ kind: 'comment', body: 'a "quote" note' }]);

// ---- placement

{
    const s = spans('x += 1 // bump the counter');
    eq('end-of-line is a tail', s.map((x) => [x.kind, x.tail, x.block]), [['comment', true, false]]);
}
{
    const s = spans('// a note here');
    eq('own-line single is an inline chip', s.map((x) => [x.kind, x.tail, x.block]), [
        ['comment', false, false],
    ]);
}
{
    // an end-of-line // does not join the next line's run — it annotates
    // its own line
    const s = spans('x += 1 // tail note\n// own line');
    eq('tail does not join', s.map((x) => [x.body, x.tail]), [
        ['tail note', true],
        ['own line', false],
    ]);
}

// ---- synthetic nodes: the grouping itself, without a parse

{
    // same-kind // nodes on consecutive lines join; the run breaks on a
    // kind change and on a line gap
    const src = '// a\n// b\n\n// c';
    const nodes: CommentNode[] = [
        { from: 0, to: 4, kind: 'comment' },
        { from: 5, to: 9, kind: 'comment' },
        { from: 11, to: 15, kind: 'comment' },
    ];
    eq('synthetic run joins', commentSpans(src, nodes).map((s) => [s.body, s.block]), [
        ['a\nb', true],
        ['c', false],
    ]);
}
{
    // a merged node — `/*a*///b` lexes adjacent same-kind tokens as one;
    // the block's tail comes back as a `//` span of its own
    const src = '/*a*///b';
    const nodes: CommentNode[] = [{ from: 0, to: 8, kind: 'comment' }];
    eq('merged node re-feeds', commentSpans(src, nodes).map((s) => [s.kind, s.body, s.tail]), [
        ['comment', 'a', false],
        ['comment', 'b', true],
    ]);
}
{
    // a mid-`/*` continuation node outside block tracking is skipped,
    // not misread as a line comment
    const src = '// looks line\n// real';
    const nodes: CommentNode[] = [
        { from: 5, to: 15, kind: 'comment' }, // "ks line\n//" — a fragment
        { from: 14, to: 21, kind: 'comment' },
    ];
    const got = commentSpans(src, nodes).map((s) => s.body);
    if (got.length !== 1 || got[0] !== 'real')
        fail('stray fragment skipped', `  want ["real"]\n  got  ${JSON.stringify(got)}`);
}

// ---- the prose gate

eq('prose: sentence', commentIsProse('the cat sat.'), true);
eq('prose: space + lowercase', commentIsProse('two words'), true);
eq('prose: typst bold', commentIsProse('see *this* bit'), true);
eq('prose: heading', commentIsProse('= Heading'), true);
eq('prose: list', commentIsProse('- item one'), true);
eq('prose: colon', commentIsProse('note: a thing'), true);
eq('prose: apostrophe', commentIsProse("don't"), true);
eq('code: assignment', commentIsProse('x += 1'), false);
// `let x = 1` trips the ` x` phrase tell — the approved gate checks
// prose tells first, so commented-out statements with words typeset
eq('code: let', commentIsProse('let x = 1'), true);
eq('code: call', commentIsProse('foo()'), false);
eq('code: member', commentIsProse('x.y'), false);
eq('code: single word', commentIsProse('TODO'), false);
eq('code: decoration', commentIsProse('----------------'), false);
eq('empty stays mono', commentIsProse(''), false);
// the order matters: prose tells beat the code fallback — `x = compute it`
// has ` it`, so it typesets even though the body also lexes as mimas
eq('prose beats code', commentIsProse('x = compute it'), true);

// r[verify app.code.section-rule]
// a title between rule runs is a heading; the runs never reach it
eq('rule: box drawing', ruleTitle('── the little house ────────────'), 'the little house');
eq('rule: heavy, no tail', ruleTitle('━━ Physics'), 'Physics');
eq('rule: dashes', ruleTitle('--- setup ---'), 'setup');
eq('rule: equals', ruleTitle('=== the boat ==='), 'the boat');
eq('rule: bare rule stays', ruleTitle('────────────────'), null);
eq('rule: bare dashes stay', ruleTitle('----------------'), null);
eq('rule: prose is not a rule', ruleTitle('each roof half: a slab pitched'), null);
eq('rule: two dashes is not a rule', ruleTitle('-- maybe later'), null);
eq('rule: numbers alone are not a title', ruleTitle('── 42 ──'), null);

console.log(failed ? `\n${failed} failed` : 'commentskin tests passed');
process.exit(failed ? 1 : 0);
