// Comment skin: a code card's comment family typesets in the editor —
// ``` islands bake as prose cards, `//`/`/*` prose comments get the
// comment tint, `///`/`//!` docs the doc tint, `////` literals and `//#`
// pragmas stay grey mono, and the prose gate keeps commented-out code
// mono.
// r[verify lina.prose.island]
// r[verify lina.comment.doc]
// r[verify lina.comment.literal]
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

const SRC = [
    '//! card docs',
    '```',
    '= A prose island',
    'Typeset *verbatim*.',
    '```',
    '// a prose comment that typesets',
    'x += 1 // a trailing note',
    'y += 1 // x += 2',
    '//// let dead = code',
    '//# page: nevermind',
    '/// documents the fn',
    'fn f() {}',
].join('\n');

const els = (id, sel) =>
    ev(`(() => { const e = document.querySelector('.card[data-card-id="${id}"]');` +
        ` return e ? e.querySelectorAll('${sel}').length : -1; })()`);

try {
    await d.boot(BASE);
    await d.openPage('zz-commentskin');
    const id = await ev(`(() => {
        const id = __lit.doc.addCard(80, 1200, 420, 'code', ${JSON.stringify(SRC)});
        __lit.doc.dirty();
        __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${id}')`, { timeout: 10000, label: 'code card mounted' });

    // the widgets mount with the decoration; the bake lands a canvas a
    // beat later when the eval worker answers
    check('island widget', await eventually(async () => (await els(id, '.cm-island')) === 1), await els(id, '.cm-island'));
    check('doc-comment widgets (//! + ///)', await eventually(async () => (await els(id, '.cm-docc')) >= 2), await els(id, '.cm-docc'));
    check('prose comment chip', await eventually(async () => (await els(id, '.cm-cmt.cm-chip')) >= 1), await els(id, '.cm-cmt.cm-chip'));
    check('trailing annotation', await eventually(async () => (await els(id, '.cm-cmt.cm-tail')) === 1), await els(id, '.cm-cmt.cm-tail'));
    check('a bake landed (canvas inside a widget)',
        await eventually(async () => (await els(id, '.cm-baked canvas')) >= 1, { timeout: 20000 }),
        await els(id, '.cm-baked canvas'));

    // the mono survivors: `x += 2` fails the prose gate, `////` and `//#`
    // never produce a span — the source text stays visible in the editor
    const visible = await ev(`__lit.cmView('${id}').state.doc.toString()`);
    check('stored source unchanged', visible === SRC);
    const rendered = await ev(`document.querySelector('.card[data-card-id="${id}"] .cm-content').textContent`);
    check('dead code stays text', rendered.includes('x += 2'), rendered.slice(0, 120));
    check('literal stays text', rendered.includes('let dead = code'));
    check('pragma stays text', rendered.includes('page: nevermind'));

    // caret inside the island lifts the card to raw source
    const at = await ev(`__lit.cmView('${id}').state.doc.toString().indexOf('prose island')`);
    await ev(`__lit.cmView('${id}').dispatch({ selection: { anchor: ${at} } })`);
    check('caret reveals the island raw', await eventually(async () => (await els(id, '.cm-island')) === 0), await els(id, '.cm-island'));
    await ev(`__lit.cmView('${id}').dispatch({ selection: { anchor: 0 } })`);
    check('caret out rebakes the island', await eventually(async () => (await els(id, '.cm-island')) === 1), await els(id, '.cm-island'));
} catch (e) {
    console.log('  FAIL exception', e?.message ?? e);
    ok = false;
} finally {
    for (const err of d.consoleErrors ?? []) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
