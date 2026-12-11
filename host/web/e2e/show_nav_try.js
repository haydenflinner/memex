// show_* output ↔ source navigation: a double-click on an inline
// `.cardout` jumps the camera + caret to the producing `fn`, and the
// symbol menu on a `show_` name offers "go to output". Centering on
// the inline block (paged) or the floating live-layer scene (freeform).
import { Driver } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close } = await serve();
const driver = await Driver.launch();
const results = [];
const ok = (name, cond) => results.push(`${cond ? 'ok' : 'FAIL'} ${name}`);
const ev = (e) => driver.eval(e, true);
const cardout = (name) => `[...document.querySelectorAll('.cardout')].find(x => x.dataset.scene === '${name}')`;
try {
    await driver.boot(BASE, { bundle: true });
    await driver.openPage('dcic-tables', { listed: true });
    // the chapter's tables are `let`s that draw beside themselves now; a
    // legacy `show_` fn still works, and still navigates, plant one
    await ev(`(() => {
        const d = __lit.doc;
        const last = __lit.cards.filter((c) => c.kind === 'code').at(-1);
        const id = d.addCard(last.x, last.y + last.h + 40, last.w, 'code', 'fn show_people() -> TableView! { table_view(people())! }');
        d.dirty();
        __lit.syncCards();
        __lit.kick();
        return id;
    })()`);
    await driver.waitFor(`${cardout('show_people')} !== undefined`, { timeout: 30000 });

    // --- output → source ------------------------------------------------
    // bring the output on screen, then double-click it
    const outPlane = await ev(
        `(() => { const r = ${cardout('show_people')}.getBoundingClientRect();
            return __lit.s2p(r.left + r.width / 2, r.top + r.height / 2); })()`,
    );
    await ev(`__lit.centerOn(${outPlane[0]}, ${outPlane[1]})`);
    await driver.frames(2); // the pan lands on the next paint
    const at = await ev(
        `(() => { const r = ${cardout('show_people')}.getBoundingClientRect();
            return [r.left + r.width / 2, r.top + r.height / 2]; })()`,
    );
    await driver.click(at[0], at[1]);
    await driver.click(at[0], at[1], { clickCount: 2 });
    const landed = await driver.settle(
        `(() => { const c = __lit.cards.find(c => /\\bfn\\s+show_people/.test(c.text));
            const v = c && __lit.cmView(c.id); if (!v) return null;
            const pos = v.state.selection.main.head;
            const fnAt = /\\bfn\\s+show_people/.exec(v.state.doc.toString()).index;
            return [v.state.doc.lineAt(pos).number, v.state.doc.lineAt(fnAt).number,
                    v.hasFocus, __lit.mode]; })()`,
        (l) => !!l && l[0] === l[1] && l[2] === true && l[3] === 'edit',
        { timeout: 5000 },
    );
    ok('dblclick output → caret on fn show_people', !!landed && landed[0] === landed[1]);
    ok('editor focused in edit mode', !!landed && landed[2] === true && landed[3] === 'edit');

    // --- source → output (paged) ----------------------------------------
    // the caret is on `fn show_people`; center the camera on the card so
    // the name is on screen (the output block below sits off-frame)
    await ev(
        `(() => { const c = __lit.cards.find(c => /\\bfn\\s+show_people/.test(c.text));
            __lit.centerOn(c.x + c.w / 2, c.y + 200); })()`,
    );
    await driver.frames(2); // the pan lands on the next paint
    const nameAt = await ev(
        `(() => { const c = __lit.cards.find(c => /\\bfn\\s+show_people/.test(c.text));
            const v = __lit.cmView(c.id);
            const idx = /\\bfn\\s+show_people/.exec(v.state.doc.toString()).index;
            const co = v.coordsAtPos(idx + 6);
            return co ? [(co.left + co.right) / 2, (co.top + co.bottom) / 2] : null; })()`,
    );
    ok('show_people name visible in editor', !!nameAt);
    // the symbol menu opens on a single click (71cda7c); a double-click
    // on a name is go-to-def
    await driver.click(nameAt[0], nameAt[1]);
    await driver.waitFor(`!!document.querySelector('.symmenu')`, { timeout: 10000 });
    ok('symbol menu opened for show_people', true);
    const hasOutBtn = await ev(
        `[...document.querySelectorAll('.symactions button')].some(b => /go to output/.test(b.textContent))`,
    );
    ok('menu offers "go to output"', hasOutBtn === true);
    await driver.clickQuery(
        `[...document.querySelectorAll('.symactions button')].find(b => /go to output/.test(b.textContent))`,
    );
    const centered = await driver.holds(
        `(() => { const r = ${cardout('show_people')}.getBoundingClientRect();
            const cv = document.querySelector('canvas').getBoundingClientRect();
            return Math.abs(r.left + r.width / 2 - (cv.left + cv.width / 2)) < 160 &&
                   Math.abs(r.top + r.height / 2 - (cv.top + cv.height / 2)) < 160; })()`,
        { timeout: 5000 },
    );
    ok('camera centered on the output block', centered === true);

    // --- source → output (freeform live layer) --------------------------
    await driver.openPage('zz-shownav');
    const cid = await ev(
        `(() => { const d = __lit.doc;
            for (const c of d.cards()) if (c.kind === 'code' && !c.text) d.deleteCard(c.id);
            const id = d.addCard(200, 300, 720, 'code', 'fn show_x() -> str { "hello" }');
            d.dirty(); __lit.syncCards(); return id; })()`,
    );
    await driver.waitFor(`!!__lit.cmView('${cid}')`, { timeout: 10000, label: 'show_x editor mounted' });
    // a real CM edit is what schedules the live re-eval
    await ev(`__lit.cmView('${cid}').dispatch({ changes: { from: 0, insert: ' ' }, userEvent: 'input' })`);
    await driver.waitFor(
        `[...__lit.live.owners.values()].some(o => o.name === 'show_x')`,
        { timeout: 20000 },
    );
    // park the camera far from the output, then dblclick the name
    await ev(`__lit.centerOn(200 + 360, 300 + 40)`);
    await driver.frames(2); // the pan lands on the next paint
    const xname = await ev(
        `(() => { const v = __lit.cmView('${cid}');
            const idx = v.state.doc.toString().indexOf('show_x');
            const co = v.coordsAtPos(idx + 3);
            return co ? [(co.left + co.right) / 2, (co.top + co.bottom) / 2] : null; })()`,
    );
    await driver.click(xname[0], xname[1]);
    await driver.waitFor(`!!document.querySelector('.symmenu')`, { timeout: 10000 });
    await driver.clickQuery(
        `[...document.querySelectorAll('.symactions button')].find(b => /go to output/.test(b.textContent))`,
    );
    const liveCentered = await driver.holds(
        `(async () => { const L = __lit.live;
            const oid = [...L.owners.entries()].find(([id, o]) => o.name === 'show_x' && !L.leaders.has(id))?.[0];
            if (oid === undefined) return null;
            const info = await __lit.engine.api.vectorObjectInfo({ id: L.layer, object: oid });
            const [a, b, tx, c, dd, ty] = info.matrix;
            const s = __lit.p2s(a * (info.ox + info.w / 2) + b * (info.oy + info.h / 2) + tx,
                                c * (info.ox + info.w / 2) + dd * (info.oy + info.h / 2) + ty);
            const cv = document.querySelector('canvas').getBoundingClientRect();
            return Math.abs(s[0] - (cv.left + cv.width / 2)) < 200 &&
                   Math.abs(s[1] - (cv.top + cv.height / 2)) < 200; })()`,
        { timeout: 5000 },
    );
    ok('camera centered on the live output', liveCentered === true);

    ok('no console errors', driver.consoleErrors.filter((e) => !/7347/.test(e)).length === 0);
    if (driver.consoleErrors.filter((e) => !/7347/.test(e)).length)
        console.log('console:', driver.consoleErrors.slice(0, 5));
} finally {
    console.log(results.join('\n'));
    await driver.close();
    await close();
}
