// Phone-column ink (flowInk): ink saved on the sheet keeps its content
// in the phone column. A stroke over a prose card rides the card as a
// .cardink overlay on its column rect, a stroke on bare paper takes an
// .inkblob slot at its sheet order, and a stroke the column cannot
// carry is named by an .inknote — nothing just vanishes.
//
//     node e2e/flow_ink_try.js
//
// r[verify app.phone.flow.ink]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};
const ev = (e) => d.eval(e, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));

try {
    // ---- sheet leg: a prose card, ink on it, ink on bare paper, one
    // stroke nothing can carry --------------------------------------
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc`, { timeout: 120000, label: 'boot' });
    const ids = await json(`
        await __lit.openPage("flow-ink-e2e"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        const doc = __lit.doc;
        for (const s of doc.strokes()) doc.page.deleteStrokes(JSON.stringify([s.id]));
        const card = doc.addCard(200, 300, 500, "prose", "= a caption\\n\\nthe ink below rides me");
        const seg = (x0, y0, x1, y1, n = 12) => Array.from({ length: n }, (_, i) => [x0 + (x1 - x0) * i / (n - 1), y0 + (y1 - y0) * i / (n - 1), 0.5, i]);
        doc.page.addStrokes("canvas", JSON.stringify([
            // on the card's top band — the squiggle under the title
            { r: 0.9, g: 0.1, b: 0.2, a: 1, size: 0.06, brush: "pen", erase: false,
              points: seg(220, 330, 400, 345) },
            // a free doodle on bare paper, far below the card
            { r: 0.1, g: 0.3, b: 0.9, a: 1, size: 0.06, brush: "pen", erase: false,
              points: [...seg(260, 900, 420, 920), ...seg(420, 920, 340, 960)] },
            // a second doodle further down — its own column slot, not
            // one mega-blob with the first (dense pages chain-merge)
            { r: 0.2, g: 0.7, b: 0.2, a: 1, size: 0.06, brush: "pen", erase: false,
              points: seg(300, 1400, 460, 1420) },
            // an empty entry — no element can carry it
            { r: 0, g: 0, b: 0, a: 1, size: 0.06, brush: "pen", erase: false, points: [] },
        ]));
        doc.dirty(); __lit.syncCards();
        await new Promise(r => setTimeout(r, 500));
        return { card, strokes: doc.strokes().length };`);
    check('sheet setup: card + 4 strokes planted', !!ids.card && ids.strokes === 4, JSON.stringify(ids));

    // ---- phone leg: same session, the media query flips the column on
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true }).catch(() => {});
    await d.waitFor(`__lit.mobile === true`, { timeout: 5000, label: 'mobile flip' });
    await d.waitFor(`document.querySelector('.cards.phoneflow')`, { timeout: 10000, label: 'phone column' });
    await d.waitFor(`document.querySelector('.card[data-card-id="${ids.card}"] .cardink')`, { timeout: 10000, label: 'card ink' });

    // The riding canvas sits inside the card's column rect where the
    // stroke sat on the sheet (top band here).
    const on = await ev(`(() => {
        const card = document.querySelector('.card[data-card-id="${ids.card}"]');
        const ink = card?.querySelector('.cardink');
        if (!card || !ink) return null;
        const er = card.getBoundingClientRect(), ir = ink.getBoundingClientRect();
        return { er: { l: er.left, t: er.top, r: er.right, b: er.bottom },
                 ir: { l: ir.left, t: ir.top, r: ir.right, b: ir.bottom } };
    })()`);
    // Anchored to the card: the canvas sits where the stroke sat on the
    // sheet rect — ink drawn past an edge may hang past the element,
    // the way it hung past the card on the sheet.
    check(
        'the card carries its ink where it was drawn',
        !!on && on.ir.l >= on.er.l - 1 && on.ir.t >= on.er.t - 1 && on.ir.l < on.er.r && on.ir.t < on.er.b,
        JSON.stringify(on),
    );
    check(
        "the riding ink sits at the card's top band, where it was drawn",
        !!on && on.ir.t - on.er.t < (on.er.b - on.er.t) * 0.5,
        JSON.stringify(on),
    );

    // Painted, not blank: both canvases put alpha down.
    const painted = await ev(`(() => {
        const lit = (sel) => {
            const c = document.querySelector(sel);
            if (!c) return null;
            const g = c.getContext('2d');
            const px = g.getImageData(0, 0, c.width, c.height).data;
            let n = 0;
            for (let i = 3; i < px.length; i += 4) if (px[i] > 0) n++;
            return n;
        };
        return { card: lit('.card .cardink'), blob: lit('.inkblob') };
    })()`);
    check('the card ink actually painted', (painted?.card ?? 0) > 200, JSON.stringify(painted));
    check('the free doodle painted as a column blob', (painted?.blob ?? 0) > 200, JSON.stringify(painted));

    // The free blobs are column items ordered after the card they sit
    // below on the sheet — two doodles, two slots, not one chain; the
    // un-carried stroke is named, not dropped.
    const order = await ev(`(() => {
        const card = document.querySelector('.card[data-card-id="${ids.card}"]');
        const blobs = [...document.querySelectorAll('.inkblob')];
        const note = document.querySelector('.inknote');
        const or = (el) => el ? +getComputedStyle(el).order : null;
        return { card: or(card), n: blobs.length, first: or(blobs[0]), note: note?.textContent ?? null };
    })()`);
    check('two far-apart doodles make two column slots', order?.n === 2, JSON.stringify(order));
    check('the free blobs order after the card, their sheet order', order?.first != null && order.first > order.card, JSON.stringify(order));
    check('the un-carried stroke is named', /1 ink stroke/.test(order?.note ?? ''), JSON.stringify(order?.note));

    // back to desktop, cleanup
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
    await ev(`(() => {
        const doc = __lit.doc;
        for (const s of doc.strokes()) doc.page.deleteStrokes(JSON.stringify([s.id]));
        doc.dirty(); __lit.syncCards(); doc.flush?.();
        return 1;
    })()`).catch(() => {});

    const errs = (d.consoleErrors ?? []).filter((e) => !/favicon|127\.0\.0\.1:7347|ERR_CONNECTION_REFUSED|__diff\/health|\/src\/bundle\.ts/i.test(e));
    check('no app console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} catch (e) {
    ok = false;
    console.log(`  FAIL ${e?.stack ?? e}`);
} finally {
    await d.close().catch(() => {});
    await closeVite();
}
console.log(ok ? 'flow_ink_try: PASS' : 'flow_ink_try: FAIL');
process.exit(ok ? 0 : 1);
