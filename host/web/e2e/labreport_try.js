// The lab report's chart trap: a reader double-clicks the chart, gets
// its spec, and before the fix there was no way back. The spec editor
// and its `done` button lived on the pointer-transparent card layer, so
// `done` was dead ink, Esc never reached chartEditId, and a second
// double-click fell through to the canvas → enter-edit → every card on
// the ¶paged page swapped to its editor and the container reflowed
// ~1500px under the reader's feet.
//
// This test walks the whole gesture loop on the seeded `report` page
// and asserts the camera never jumps:
//   1. dblclick the chart → spec opens, still draw mode, no camera move
//   2. `done` is a real clickable button (elementFromPoint hits it)
//   3. dblclick inside the spec selects a word, no edit-mode reflow
//   4. Esc with the spec unfocused closes it → the chart is back
//   5. Esc with the spec's editor focused closes it too (after unwinding
//      the in-editor state: selection/vim, one press per level)
//   6. clicking `done` for real also closes it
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

let CID = null;
const cardQ = (sel) => `[data-card-id="${CID}"] ${sel}`;
const has = (sel) => ev(`!!document.querySelector('${cardQ(sel)}')`);
const centerOf = async (sel) => ev(`__lit.rectXY('${cardQ(sel)}')`);
/// The card's chrome reveal (cardbar/chartcap) slides content a few px
/// when it appears. A click point measured mid-slide lands on whatever
/// was there a frame ago. Re-measure frame by frame until the rect holds
/// still across a frame.
const settledCenter = async (sel) => {
    let last = null, p = null;
    for (let i = 0; i < 60; i++) {
        p = await centerOf(sel);
        if (!p) return null;
        if (last && Math.abs(p[0] - last[0]) < 0.5 && Math.abs(p[1] - last[1]) < 0.5) return p;
        last = p;
        await d.frames(1);
    }
    return p;
};
/// A real dblclick at the element's center: wait until the point is
/// actually hit-testable into `sel` (a stray tap can pin/reorder the
/// card and carry it offscreen), then fire the whole gesture (press,
/// release, press2, release2) at one point so a late layout shift
/// can't split it.
const dblclick = async (sel) => {
    let p = null;
    for (let i = 0; i < 30 && !p; i++) {
        p = await settledCenter(sel);
        if (!p) throw new Error(`nothing at ${sel}`);
        const atop = await ev(`(() => {
            const root = document.querySelector('${cardQ(sel)}');
            const el = document.elementFromPoint(${p[0]}, ${p[1]});
            return !!(root && root.contains(el));
        })()`);
        if (atop) break;
        await d.frames(2);
        p = null;
    }
    if (!p) throw new Error(`${sel} never hit-testable`);
    await d.mouse('mousePressed', p[0], p[1], { clickCount: 1 });
    await d.mouse('mouseReleased', p[0], p[1], { clickCount: 1 });
    await d.mouse('mousePressed', p[0], p[1], { clickCount: 2 });
    await d.mouse('mouseReleased', p[0], p[1], { clickCount: 2 });
    await d.frames(3); // a reflow/camera jump would land within these frames
};
const cam = () => ev('__lit.pan.slice()');
const specOpen = () => has('.cm-editor');
const openSpec = async () => {
    const p = await centerOf('.chartview');
    check('chart is rendered (not just its code)', !!p);
    // spec opens/closes change the card's height, the ¶paged flow can
    // carry the chart partly off-viewport; re-center when its middle
    // isn't hit-testable.
    const onscreen = await ev(`(() => {
        const r = document.querySelector('${cardQ('.chartview')}')?.getBoundingClientRect();
        if (!r) return false;
        return !!document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    })()`);
    if (!onscreen) {
        await ev(`(() => {
            const r = document.querySelector('[data-card-id="${CID}"]').getBoundingClientRect();
            __lit.centerOn(...__lit.s2p(r.left + r.width / 2, r.top + r.height / 2));
        })()`);
        await d.frames(2);
    }
    await dblclick('.chartview');
    await d.waitFor(
        `!!document.querySelector('${cardQ('.cm-editor')}')`,
        { timeout: 8000, label: 'spec editor' },
    );
};
const esc = async () => {
    await d.key('Escape');
    await d.frames(2); // the keydown's close lands on the next paint
};

try {
    await d.boot(BASE);
    await d.send('Emulation.setDeviceMetricsOverride', {
        width: 1440, height: 900, deviceScaleFactor: 1, mobile: false,
    });
    await d.frames(2);
    await d.openPage('report', { listed: true });

    CID = await ev(`__lit.cards.find((c) => c.kind === 'chart')?.id`);
    check('report page has a chart card', !!CID);
    await d.waitFor(`!!document.querySelector('${cardQ('.chartview')}')`, {
        timeout: 60000,
        label: 'chart rendered',
    });
    // park the chart mid-viewport so camera moves are loud
    await ev(`(() => {
        const r = document.querySelector('[data-card-id="${CID}"]').getBoundingClientRect();
        __lit.centerOn(...__lit.s2p(r.left + r.width / 2, r.top + r.height / 2));
    })()`);
    await d.frames(2);
    const pan0 = await cam();

    // 1, dblclick the chart: spec opens in place.
    await openSpec();
    check('spec stays in draw mode', (await ev('__lit.mode')) === 'draw', await ev('__lit.mode'));
    const pan1 = await cam();
    check(
        'opening the spec does not move the camera',
        Math.abs(pan1[1] - pan0[1]) < 50,
        `pan ${pan0[1].toFixed(0)} → ${pan1[1].toFixed(0)}`,
    );

    // 2, the done button is actually clickable: elementFromPoint must
    // hit it, not the canvas under the pointer-transparent card.
    const hit = await ev(`(() => {
        const b = document.querySelector('${cardQ('.chartdone')}');
        if (!b) return null;
        const r = b.getBoundingClientRect();
        return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === b;
    })()`);
    check('done button is hittable', hit === true);

    // 3, dblclick inside the spec: word-select, not "enter full-page
    // edit + reflow". The camera must stay put and mode stays draw.
    await dblclick('.cm-content');
    // positive barrier: the dblclick selected a word in the spec editor
    await d.holds(`(() => { const v = __lit.cmView('${CID}'); return !!v && !v.state.selection.main.empty; })()`, { timeout: 3000 });
    check('spec dblclick keeps draw mode', (await ev('__lit.mode')) === 'draw', await ev('__lit.mode'));
    const pan2 = await cam();
    check(
        'no reflow jump from the spec dblclick',
        Math.abs(pan2[1] - pan1[1]) < 50,
        `pan ${pan1[1].toFixed(0)} → ${pan2[1].toFixed(0)}`,
    );

    // 4, esc out of a focused spec editor: first press may unwind the
    // editor's own state (selection/vim), the next drops the spec.
    await esc();
    if (await specOpen()) await esc();
    check('Esc returns to the chart', !(await specOpen()) && (await has('.chartview')));
    check('still draw mode', (await ev('__lit.mode')) === 'draw', await ev('__lit.mode'));
    const pan3 = await cam();
    check(
        'closing the spec does not jump either',
        Math.abs(pan3[1] - pan2[1]) < 120,
        `pan ${pan2[1].toFixed(0)} → ${pan3[1].toFixed(0)}`,
    );

    // 5, esc also closes a spec nobody ever focused (the press lands
    // at page level, the old code only cleared it on the editor layer).
    await openSpec();
    await esc();
    check('Esc closes an unfocused spec', !(await specOpen()), 'spec editor still mounted');

    // 6, and the done button itself works when clicked. The `◧ spec`
    // cap sits at the top of a tall card, recenter on it, a card-centred
    // camera can leave it above the fold.
    await openSpec();
    await ev(`(() => {
        const r = document.querySelector('${cardQ('.chartdone')}')?.getBoundingClientRect();
        if (r) __lit.centerOn(...__lit.s2p(r.left + r.width / 2, r.top + r.height / 2));
    })()`);
    await d.frames(2);
    const bp = await settledCenter('.chartdone');
    if (!bp) {
        check('done button closes the spec', false, 'no .chartdone rect');
        throw new Error('stop');
    }
    const hit2 = await ev(`(() => {
        const b = document.querySelector('${cardQ('.chartdone')}');
        if (!b) return 'no button';
        const el = document.elementFromPoint(${bp[0]}, ${bp[1]});
        return b.contains(el) ? 'button' : 'blocked by ' + (el?.className || el?.tagName);
    })()`);
    await d.click(bp[0], bp[1]);
    check(
        'done button closes the spec',
        await eventually(async () => !(await specOpen()) && (await has('.chartview'))),
        `hit=${hit2} specOpen=${await specOpen()} chartview=${await has('.chartview')}`,
    );
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
