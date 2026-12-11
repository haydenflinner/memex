// A failing check is an example object: its row opens an overlay of the
// values it compared — each operand's Inspect tree beside the picture
// its own `draw` pact made. The ribbon's ⧉ button, the gutter ✕ and the
// line-end `✕ message` all open it.
//
//     node e2e/checkops_try.js
//
// r[verify app.check-marks]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });
const ev = (e) => d.eval(e, true);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const ok = (cond, name) => { if (cond) { pass++; console.log('  ok', name); } else { fail++; console.log('  FAIL', name); } };

const closeOps = async () => {
    await ev(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))`);
    await d.waitForGone('.ckops', { timeout: 5000 });
};

try {
    await d.boot(BASE);
    await d.openPage(`zz-checkops`);

    // Clear stale cards from earlier runs, then one card with a plain
    // int-mismatch check and a draw-bearing struct check.
    const id = await ev(`(() => {
        for (const c of __lit.cards) __lit.doc.deleteCard(c.id);
        const id = __lit.doc.addCard(80, 400, 460, 'code', [
            'let x = 39',
            'check x == 40',
            'struct Rect { x: float, y: float, w: float, h: float }',
            'struct Chip { n: int }',
            'impl Chip { fn draw(self) -> [Rect] { [Rect { x = 0.0, y = 0.0, w = 30.0, h = 20.0 }] } }',
            'fn same(a: Chip, b: Chip) -> bool { a.n == b.n }',
            'check same(Chip { n = 7 }, Chip { n = 8 })',
            '',
        ].join('\\n'));
        __lit.doc.dirty(); __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${id}')`, { timeout: 10000, label: 'editor mounted' });
    await ev(`__lit.mode = 'edit'`);
    await ev(`__lit.centerOn(310, 460)`);
    await d.frames(2);

    await ev(`__lit.runChecks()`);
    await d.waitFor(`(__lit.report?.results ?? []).filter((r) => !r.ok).length === 2`, {
        timeout: 30000, label: 'two failing checks',
    });

    // The report carried the values themselves. Read them in-page:
    // `report` is a $state proxy — fine for the DOM, but CDP flattens
    // proxied arrays into `{"0":..}` objects on the way to node.
    ok(await ev(`__lit.report.results[0].operands?.[0] === 39 && __lit.report.results[0].operands[1] === 40`),
        'check x == 40 keeps [39,40]');
    ok(await ev(`__lit.report.results[1].operands?.length === 2 && __lit.report.results[1].operands[0].n === 7 && __lit.report.results[1].operands[1].n === 8`),
        'struct check keeps its instances');
    ok((await ev(`__lit.report.results[1].draws?.[0]?.length`)) > 0, 'a Chip operand drew itself');

    // The ribbon row: ⧉ opens the operand overlay.
    await d.waitFor(`document.querySelectorAll('.ck li.fail .ckops-open').length === 2`, { timeout: 5000, label: '⧉ buttons' });
    await ev(`document.querySelector('.ck li.fail .ckops-open').click()`);
    await d.waitFor(`!!document.querySelector('.ckops')`, { timeout: 5000, label: 'operand overlay' });
    const rows = await ev(`[...document.querySelectorAll('.ckops .ckop')].map((r) => r.textContent.trim())`);
    ok(rows.length === 2, `two operand rows (got ${rows.length})`);
    ok(rows?.[0]?.includes('x') && rows[0].includes('39'), `left operand labeled x = 39 (got ${JSON.stringify(rows?.[0])})`);
    ok(rows?.[1]?.includes('40') && rows[1].includes('40'), `right operand labeled 40 (got ${JSON.stringify(rows?.[1])})`);
    // Ints draw nothing — text only, no canvas.
    ok((await ev(`document.querySelectorAll('.ckops .ckopview').length`)) === 0, 'int operands show no canvas');
    await closeOps();

    // The struct check: two drawn Chips, each a canvas beside its tree.
    await ev(`document.querySelectorAll('.ck li.fail .ckops-open')[1].click()`);
    await d.waitFor(`document.querySelectorAll('.ckops .ckopview').length === 2`, {
        timeout: 5000, label: 'two drawn operands',
    });
    const tree = await ev(`document.querySelector('.ckops')?.textContent ?? ''`);
    ok(tree.includes('n') && tree.includes('7') && tree.includes('8'), `operand trees show the fields (got ${tree.slice(0, 160)})`);
    await closeOps();

    // The gutter ✕ opens the same overlay. `__lit.ckOps` is the state
    // — it flips synchronously, no DOM-flush wait needed.
    await d.waitFor(`!!document.querySelector('.cm-ck-fail')`, { timeout: 5000, label: 'gutter ✕' });
    let [gx, gy] = await ev(`(() => {
        const r = document.querySelector('.cm-ck-fail').getBoundingClientRect();
        return [r.left + r.width / 2, r.top + r.height / 2];
    })()`);
    await d.mouse('mousePressed', gx, gy);
    await d.mouse('mouseReleased', gx, gy);
    await d.waitFor(`!!__lit.ckOps`, { timeout: 5000, label: 'gutter ✕ opens operands' });
    await closeOps();

    // The line-end `✕ message` note too — near its left edge, the bit
    // always on-screen even when the message overflows the card. The
    // press must reach covUi's own pointerdown: the number scrub claims
    // pointerdown on a line ending in a literal (`40` here), and a
    // canceled pointerdown suppresses the compat mousedown entirely.
    [gx, gy] = await ev(`(() => {
        const r = document.querySelector('.cm-ckfail-note').getBoundingClientRect();
        return [r.left + 8, r.top + r.height / 2];
    })()`);
    await d.mouse('mousePressed', gx, gy);
    await d.mouse('mouseReleased', gx, gy);
    await d.waitFor(`!!__lit.ckOps`, { timeout: 5000, label: 'line-end note opens operands' });
    await d.waitFor(`!!document.querySelector('.ckops')`, { timeout: 5000, label: 'operand overlay rendered' });
    await closeOps();

    console.log(`\n${pass} ok, ${fail} failed`);
} finally {
    await d.close();
    await closeVite();
}
process.exit(fail ? 1 : 0);
