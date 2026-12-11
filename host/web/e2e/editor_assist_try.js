// Editor assistance keys, through real browser key events:
//   1. Enter with a completion open writes a newline, it never accepts.
//   2. Tab with a completion open accepts it.
//   3. Typing the dogfood's `const HERO_W = 34.0px` case keeps the caret
//      in place; the const table forms only after the caret leaves the run.
import { Driver, elapse, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const results = [];
const T0 = Date.now();
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}  (${((Date.now() - T0) / 1000).toFixed(1)}s)`);
const ev = (expr) => d.eval(expr, true);
const js = JSON.stringify;

/// One input transaction per character, the timing of real typing.
/// Letters and digits go through real key events (their virtual key
/// codes land close enough that Chrome inserts), punctuation through
/// `Input.insertText`: the driver maps a printable key's
/// windowsVirtualKeyCode from its charCode, which for `.` is 46 —
/// forward-delete — so that keydown never inserts. The distinction
/// matters: only real key events can teleport through a replace
/// decoration (the browser inserts at the DOM selection), so the digit
/// keys are the canaries for the caret corruption. Enter and Tab, the
/// keys under test, are real key events throughout.
async function typeKeys(text) {
    for (const ch of text) {
        if (/[a-z0-9]/.test(ch)) await d.key(ch);
        else await d.send('Input.insertText', { text: ch });
    }
}

try {
    await d.boot(BASE);
    await d.openPage('zz-editor-assist');
    const [acard, ccard] = await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const a = __lit.doc.addCard(80, 180, 460, 'code', 'fn alphabet() { 1 }\\n');
        const c = __lit.doc.addCard(80, 620, 520, 'code', '');
        __lit.doc.dirty(); __lit.syncCards();
        return [a, c];
    })()`);
    await d.waitForEl(`.card[data-card-id="${acard}"]`, { label: 'autocomplete card mounted' });
    await d.waitForEl(`.card[data-card-id="${ccard}"]`, { label: 'const card mounted' });
    await ev(`__lit.mountAllCardViews()`);

    // -- Enter never accepts -------------------------------------------
    const av = `__lit.cmView('${acard}')`;
    await ev(`(() => { const v = ${av}; v.dispatch({ selection: { anchor: v.state.doc.length } }); v.focus(); })()`);
    await d.waitFor(`${av}.hasFocus`, { label: 'completion editor focused' });
    await typeKeys('alp');
    await d.waitFor(
        `[...document.querySelectorAll('.cm-tooltip-autocomplete li')].some((x) => x.textContent.includes('alphabet'))`,
        { timeout: 6000, label: 'alphabet completion open' },
    );
    // The old Enter binding had a 200 ms age guard. Let that guard expire:
    // this key must still be a newline, never a completion.
    await elapse(230, 'the old completion accept window is the behavior under test');
    await d.key('Enter');
    const afterEnter = await d.settle(
        `(() => { const v = ${av}; const t = v.state.doc.toString(); return t.endsWith('alp\\n') || t.endsWith('alphabet') ? t : false; })()`,
        (t) => typeof t === 'string',
        { timeout: 4000 },
    );
    ok(
        'Enter writes a newline with the completion open',
        typeof afterEnter === 'string' && afterEnter.endsWith('alp\n'),
        JSON.stringify(afterEnter),
    );
    await d.waitForGone('.cm-tooltip-autocomplete', { timeout: 4000 });

    // -- Tab accepts ----------------------------------------------------
    await typeKeys('alp');
    await d.waitFor(
        `[...document.querySelectorAll('.cm-tooltip-autocomplete li')].some((x) => x.textContent.includes('alphabet'))`,
        { timeout: 6000, label: 'alphabet completion open again' },
    );
    // CodeMirror's own interactionDelay (75 ms) guards every accept
    // against blind type-ahead; let it lapse, the way a reader would.
    await elapse(120, 'completion interaction delay');
    await d.key('Tab');
    const afterTab = await d.settle(
        `(() => { const v = ${av}; const t = v.state.doc.toString(); return t.endsWith('alphabet') || t.endsWith('alp') ? t : false; })()`,
        (t) => typeof t === 'string' && t.endsWith('alphabet'),
        { timeout: 4000 },
    );
    ok('Tab accepts the open completion', typeof afterTab === 'string' && afterTab.endsWith('alphabet'), JSON.stringify(afterTab));
    ok('the accepted completion popup closes', await d.holds(`!document.querySelector('.cm-tooltip-autocomplete')`, { timeout: 3000 }));

    // -- The const table waits for the caret to leave -------------------
    const cv = `__lit.cmView('${ccard}')`;
    await ev(`(() => { const v = ${cv}; v.dispatch({ selection: { anchor: v.state.doc.length } }); v.focus(); })()`);
    await d.waitFor(`${cv}.hasFocus`, { label: 'const editor focused' });
    // The first line alone cannot tabulate. Insert it as one chunk, then
    // type the dogfood's second line. The digit keys are separate real key
    // events: the run becomes parseable at `3`, mid-line, exactly as in D1.
    await d.type('const FIELD_W = 320.0px\nconst HERO_W = ');
    await typeKeys('3');
    await d.frames(2);
    const mid = await ev(`(() => { const v = ${cv}; return {
        text: v.state.doc.toString(), head: v.state.selection.main.head,
        table: !!document.querySelector('.card[data-card-id="${ccard}"] .cm-consttable'),
    }; })()`);
    ok('the first digit does not form the table under the caret', !mid.table, JSON.stringify(mid));
    ok('the caret stays after the first digit', mid.text.endsWith('const HERO_W = 3') && mid.head === mid.text.length, JSON.stringify(mid));
    await typeKeys('4.0px');
    await d.frames(2);
    const typed = await ev(`(() => { const v = ${cv}; return {
        text: v.state.doc.toString(), head: v.state.selection.main.head,
        table: !!document.querySelector('.card[data-card-id="${ccard}"] .cm-consttable'),
    }; })()`);
    const wantTyped = 'const FIELD_W = 320.0px\nconst HERO_W = 34.0px';
    ok('the dogfood line types intact', typed.text === wantTyped, JSON.stringify(typed));
    ok('no const table replaces the run while the caret is inside', !typed.table, JSON.stringify(typed));
    ok('the caret remains at the end of the typed line', typed.head === wantTyped.length, JSON.stringify(typed));

    await d.key('Enter');
    await d.waitFor(
        `!!document.querySelector('.card[data-card-id="${ccard}"] .cm-consttable')`,
        { timeout: 4000, label: 'const table after the caret leaves' },
    );
    const afterLeave = await ev(`(() => { const v = ${cv}; return {
        text: v.state.doc.toString(), head: v.state.selection.main.head, len: v.state.doc.length,
    }; })()`);
    ok(
        'forming the table after the run keeps the caret on the next line',
        afterLeave.head === afterLeave.len,
        JSON.stringify(afterLeave),
    );

    // -- A third const line opens the table back up ---------------------
    // The film's program is three consecutive consts. With the table
    // formed over the first two lines, line 3's first digit grows the
    // run over the caret: the table must open back to source rather
    // than replace the text out from under the caret. The digit keys
    // are real key events — the only input that can scatter through a
    // teleported DOM selection.
    await typeKeys('const HERO_H = ');
    await typeKeys('1');
    await d.frames(2);
    const grown = await ev(`(() => { const v = ${cv}; return {
        text: v.state.doc.toString(), head: v.state.selection.main.head,
        table: !!document.querySelector('.card[data-card-id="${ccard}"] .cm-consttable'),
    }; })()`);
    ok('the run growing over the caret opens the table back up', !grown.table, JSON.stringify(grown));
    await typeKeys('6.0px');
    await d.frames(2);
    const third = await ev(`(() => { const v = ${cv}; return {
        text: v.state.doc.toString(), head: v.state.selection.main.head, len: v.state.doc.length,
        table: !!document.querySelector('.card[data-card-id="${ccard}"] .cm-consttable'),
    }; })()`);
    const wantThird = 'const FIELD_W = 320.0px\nconst HERO_W = 34.0px\nconst HERO_H = 16.0px';
    ok('the third const line types intact over real digit keys', third.text === wantThird, JSON.stringify(third));
    ok('the caret survives the regrown run in place', third.head === wantThird.length, JSON.stringify(third));
    await d.key('Enter');
    await d.waitFor(
        `!!document.querySelector('.card[data-card-id="${ccard}"] .cm-consttable')`,
        { timeout: 4000, label: 'three-row table after the caret leaves' },
    );
    const rows = await ev(`document.querySelectorAll('.card[data-card-id="${ccard}"] .cm-consttable tr').length`);
    ok('the reformed table carries all three consts', rows === 3, `rows: ${rows}`);

    // -- Seeded consts still tabulate on mount --------------------------
    // The caret is nowhere near a freshly planted card: deferral must
    // not keep pre-existing runs as source.
    const scard = await ev(`(() => {
        const s = __lit.doc.addCard(620, 180, 460, 'code', 'const A = 1.0\\nconst B = 2.0\\n');
        __lit.doc.dirty(); __lit.syncCards();
        return s;
    })()`);
    await d.waitFor(
        `!!document.querySelector('.card[data-card-id="${scard}"] .cm-consttable')`,
        { timeout: 6000, label: 'seeded consts tabulate on mount' },
    );
    ok('seeded consts tabulate on mount', true);
} catch (e) {
    console.error(e);
    results.push(`FAIL suite threw — ${e?.message ?? e}`);
} finally {
    await d.close().catch(() => {});
    closeVite();
}
for (const r of results) console.log(r);
const fails = results.filter((l) => l.startsWith('FAIL')).length;
console.log(fails ? `\n${fails} failed` : '\neditor assist: all green');
process.exit(fails ? 1 : 0);
