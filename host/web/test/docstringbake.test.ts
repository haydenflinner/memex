// node test/docstringbake.test.ts. A baked `///` doc comment keeps its
// widget when an edit above it only moves it. CodeMirror keeps a widget's
// DOM when the new widget `eq`s the old one; a widget that compares
// unequal is destroyed and baked again, which blanked the `/// Part 2`
// canvas of dsa-live-list for a frame on every keystroke above line 19 and
// shoved the `l` picture out of the code card. The real decoration field
// runs here on a headless EditorState.
// r[verify app.code.prose-stable]
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { readFileSync } from 'node:fs';
import { BakedWidget, type DocBake } from '../src/docstring.ts';
import { commentTypst } from '../src/commentskin.ts';
import { mimas } from '../src/lina.ts';

let failed = 0;
const check = (name: string, cond: boolean, detail = '') => {
    if (cond) console.log(`✓ ${name}`);
    else {
        failed++;
        console.log(`❌ ${name}${detail ? `\n${detail}` : ''}`);
    }
};

const bake = (_t: string, _w: number): Promise<DocBake> => Promise.resolve({} as DocBake);

// eq leaves the position out and keeps the caret's offset in.
{
    const a = new BakedWidget('Part 2', 100, 103, bake, 'cm-docstring', null, undefined, 0);
    const moved = new BakedWidget('Part 2', 140, 143, bake, 'cm-docstring', null, undefined, 0);
    const otherCaret = new BakedWidget('Part 2', 140, 150, bake, 'cm-docstring', null, undefined, 0);
    const otherText = new BakedWidget('Part 3', 100, 103, bake, 'cm-docstring', null, undefined, 0);
    const otherEpoch = new BakedWidget('Part 2', 100, 103, bake, 'cm-docstring', null, undefined, 1);
    check('a widget that only moved is equal (its baked DOM stays)', a.eq(moved));
    check('a different caret offset is not equal', !a.eq(otherCaret));
    check('different text is not equal', !a.eq(otherText));
    check('a theme change (epoch) is not equal', !a.eq(otherEpoch));
    check('the caret offset is caretTo - from', moved.caretOff === 3, String(moved.caretOff));
}

/// The baked doc-comment widgets the real decoration field makes for a
/// state, in document order, with where each one starts.
function widgets(state: EditorState): { from: number; w: BakedWidget }[] {
    const out: { from: number; w: BakedWidget }[] = [];
    for (const d of state.facet(EditorView.decorations)) {
        const set = typeof d === 'function' ? null : d;
        if (!set) continue;
        set.between(0, state.doc.length, (from, _to, deco) => {
            const w = deco.spec.widget;
            if (w instanceof BakedWidget) out.push({ from, w });
        });
    }
    return out;
}

// The dsa-live-list page: type above the reversal doc comment, and the
// widget the field makes afterwards equals the one it made before.
{
    const src = readFileSync(new URL('../lessons/dsa-live-list.lina', import.meta.url), 'utf8');
    const lines = src.split('\n');
    const docLine = lines.findIndex((l) => l.startsWith('/// The classic three-pointer'));
    const codeLine = lines.findIndex((l) => l.startsWith('fn push_front('));
    check('the lesson has code above its reversal doc comment', codeLine >= 0 && docLine > codeLine, `${codeLine} ${docLine}`);
    // `///` comments bake through commentTypst on the Lina syntax tree.
    const state0 = EditorState.create({ doc: src, extensions: [mimas, commentTypst(bake)], selection: { anchor: src.length } });
    const before = widgets(state0).find((x) => x.w.text.includes('three-pointer'));
    check('the field bakes the reversal doc comment', !!before, JSON.stringify(widgets(state0).map((x) => x.w.text.slice(0, 20))));
    const at = state0.doc.line(codeLine + 1).to; // the `fn push_front(` line
    const state1 = state0.update({ changes: { from: at, insert: ' // typed above' } }).state;
    const after = widgets(state1).find((x) => x.w.text.includes('three-pointer'));
    check('the reversal widget moved by the typed length', !!before && !!after && after.from === before.from + ' // typed above'.length, `${before?.from} -> ${after?.from}`);
    check('the moved reversal widget equals the old one, so its canvas stays', !!before && !!after && after.w.eq(before.w));
}

if (failed) {
    console.log(`\n${failed} failed`);
    process.exit(1);
}
console.log('\ndocstring bake ok');
