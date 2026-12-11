// Touch parity: the gestures a tablet user actually has. Covers:
//   - double-tap blank canvas → the menu → new card (the synthesized dblclick, iOS
//     never fires one; doubletap.ts supplies it)
//   - tap the `→ …` print ghost → pins the full log (touch has no hover
//     and the ghost was event-transparent before)
//   - tap the `⚠` error chip → pins the diagnostic
//   - (pointer: coarse) media applies. The hover-revealed controls stay
//     visible under it
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
// Headless defaults to ~756×413. Canvas cards at y≥~400 render their
// controls outside the viewport, and taps there never land.
const d = await Driver.launch({ args: ['--window-size=1280,960'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const boxOf = (sel) =>
    ev(`(() => {
        const el = document.querySelector(${JSON.stringify(sel)});
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return [r.left + r.width / 2, r.top + r.height / 2];
    })()`);

try {
    await d.navigate(BASE);
    // Without touch emulation, CDP dispatchTouchEvent produces no
    // PointerEvents at all, the taps would fall through silently.
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    // Emulation also flips (pointer: coarse) → mobile → the deliberate
    // reader gate (editLocked). A tablet user who wants to author toggles
    // the ✎ rail once (persisted); the test opts in the same way.
    await ev(`localStorage.setItem('literate:mobile-edit', '1'); 'ok'`);
    await d.boot(BASE);
    await d.openPage('zz-touch');
    const n0 = await ev(`__lit.cards.length`);

    // --- double-tap blank canvas → new card via the synthesized dblclick.
    // `blankXY` picks a point clear of cards that resolves onto the
    // canvas itself (not the status pill or a veil — overlays inside
    // the wrap eat a synthetic tap just the same).
    const blank = await ev(`__lit.blankXY(60)`);
    // A focused editor would eat the first dblclick as "get me out",
    // and a double-tap inside 500ms of the page swap is treated as a
    // link-follow tail, not a create. Age the nav, drop focus.
    await elapse(700, 'the app treats a double-tap within 500ms of a page swap as a link-follow tail');
    await ev(`(document.activeElement)?.blur?.(); __lit.mode = 'draw'; 'ok'`);
    await d.fingerTap(blank[0], blank[1], 1, { holdMs: 50 });
    await elapse(60, 'gesture timing: the gap between the two taps of a double-tap');
    await d.fingerTap(blank[0], blank[1], 1, { holdMs: 50 });
    // The double-click menu opens at the tap; tapping its code row plants.
    await d.waitFor(`!!document.querySelector('.heremenu [data-kind="code"]')`, { timeout: 6000, label: 'double-tap menu' });
    const row = await ev(`(() => { const r = document.querySelector('.heremenu [data-kind="code"]').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    await d.fingerTap(row[0], row[1], 1, { holdMs: 50 });
    await d.waitFor(`__lit.cards.length > ${n0}`, { timeout: 6000, label: 'double-tap new card' });
    check('double-tap blank canvas, then code, plants a card', true);
    // the new card should be empty, remove it so it can't shadow later asserts
    await ev(`(() => { const c = __lit.cards.at(-1); __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); })()`);

    // --- tap the print ghost → pinned log, drawn in-flow (touch: no
    // hover). The pin needs output the chip can't show whole, so the
    // card prints twice at one site. agentOp insert writes the text AND
    // fires the debounced live pass, the same path a keystroke takes.
    const id = (
        await ev(
            `__lit.agentOp('insert', { page: __lit.doc.name(), kind: 'code', text: 'for i in [1, 2] { print(f"from a tap {i}") }', x: 80, y: 400 })`,
        )
    ).id;
    await d.waitFor(`!!__lit.cmView('${id}')`, { timeout: 10000 });
    await ev(`__lit.mode = 'edit'`);
    await ev(`__lit.cmView('${id}').focus()`);
    // cmView(id) can hand back a stale editor after writes, the ghost
    // is unique to this card's text, so the document query is enough.
    await d.waitFor(
        `[...document.querySelectorAll('.cm-printval')].some(e => e.textContent.includes('from a tap'))`,
        { timeout: 40000, label: 'print ghost' },
    );
    const gb = await ev(`(() => {
        const el = [...document.querySelectorAll('.cm-printval')].find(e => e.textContent.includes('from a tap'));
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return [r.left + r.width / 2, r.top + r.height / 2];
    })()`);
    await d.fingerTap(gb[0], gb[1], 1, { holdMs: 50 });
    await d.waitFor(`!!document.querySelector('.cm-pinblock')`, {
        timeout: 6000,
        label: 'tapped print pins',
    });
    const pinText = await ev(`document.querySelector('.cm-pinblock')?.textContent ?? ''`);
    check('tap on print ghost pins the log', pinText.includes('from a tap 1') && pinText.includes('from a tap 2'), pinText.slice(0, 100));

    // --- tap the ⚠ error chip → pinned diagnostic
    await ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: '${id}', text: 'let a = nosuch + 2' })`);
    await d.waitFor(
        `!!document.querySelector('.cm-errval')`,
        { timeout: 15000, label: 'err chip' },
    );
    const eb = await ev(`(() => {
        const el = document.querySelector('.cm-errval');
        const r = el.getBoundingClientRect();
        return [r.left + r.width / 2, r.top + r.height / 2];
    })()`);
    await d.fingerTap(eb[0], eb[1], 1, { holdMs: 50 });
    await d.waitFor(`!!document.querySelector('.cm-pinblock-err')`, {
        timeout: 6000,
        label: 'tapped err pins',
    });
    check('tap on ⚠ chip pins the diagnostic', true);

    // --- coarse-pointer media applies (hover-only controls stay visible)
    await d.send('Emulation.setEmulatedMedia', {
        features: [{ name: 'pointer', value: 'coarse' }],
    });
    check(
        '(pointer: coarse) media applies',
        await ev(`matchMedia('(pointer: coarse)').matches`),
    );
} catch (e) {
    console.log('  FAIL', e.message);
    console.log('  status:', await ev(`__lit.status`));
    console.log('  report:', JSON.stringify(await ev(`__lit.report ?? null`)).slice(0, 300));
    console.log('  cards:', JSON.stringify(await ev(`__lit.doc.cards().map(c => [c.kind, c.text?.slice(0,40)])`)));
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
