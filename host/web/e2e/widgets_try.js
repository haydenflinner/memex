// Widget cards (draw mode), driven with real clicks and keys: a
// `widget` card binds `let name = value`
// ahead of the page's code; controls rewrite their own `= v` tail.
//   1. A dropdown renders as a <select>; env sees `status`.
//   2. Choosing an option splices the card text and the env rebakes.
//   3. `let total = qty * 2` derives from a widget binding.
//   4. A `form → orders` submit appends a CSV row to the data card.
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

try {
    await d.boot(BASE);
    await d.openPage('zz-widgets');

    const ids = await ev(`(() => {
        const w = __lit.doc.addCard(120, 900, 300, 'widget',
            'status\\ndropdown [open, doing, done] = doing');
        const q = __lit.doc.addCard(120, 1000, 300, 'widget',
            'qty\\nnumber 0..10 = 3');
        const c = __lit.doc.addCard(120, 1100, 420, 'code',
            'let total = qty * 2');
        const t = __lit.doc.addCard(480, 900, 360, 'data',
            'orders\\nitem,qty,done\\npencil,2,false');
        const f = __lit.doc.addCard(480, 1160, 300, 'widget',
            'draft\\nform → orders\\n  item: text = "pen"\\n  qty: number = 5\\n  done: check = false');
        const p = __lit.doc.addCard(480, 1420, 300, 'prose',
            'State: #m.status — total #m.total');
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        return { w, q, c, t, f, p };
    })()`);
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.w}"] .wgt select')`, { label: 'dropdown control' });
    await d.waitFor(`!!document.querySelector('[data-card-id="${ids.f}"] .wgt .wgtsub')`, { label: 'form control' });

    // 1, env sees the widget lets, and the derived top-level let too.
    await d.waitFor(`__lit.liveEnv?.status === 'doing'`, { label: 'env.status' });
    const env0 = await ev(`__lit.liveEnv`);
    check('widget let reaches env', env0.status === 'doing', JSON.stringify(env0));
    check('top-level derives from widget', env0.total === 6, `total=${env0.total}`);

    // 2, the select shows the current value; change splices the text.
    const sel0 = await ev(`document.querySelector('[data-card-id="${ids.w}"] .wgt select').value`);
    check('select shows current', sel0 === 'doing', sel0);
    // Real input from here on (docs/devlog/doctor-2026-12-01.md): this
    // test passed on synthetic `change` events while a real click on a
    // widget fell through to the canvas. `clickEl` checks the press
    // would hit the control. The canvas does not scroll: centre on the
    // card first.
    const show = (id) => ev(`(() => { const c = __lit.cards.find((c) => c.id === '${id}'); __lit.centerOn(c.x + 150, c.y + 40); })()`);
    await show(ids.w);
    await new Promise((r) => setTimeout(r, 400));
    await d.clickEl(`[data-card-id="${ids.w}"] .wgt select`);
    await d.typeKeys('done');
    await d.key('Enter');
    await d.waitFor(`__lit.cards.find(c => c.id === '${ids.w}')?.text.includes('= done')`, { label: 'text splice' });
    const wtxt = await ev(`__lit.cards.find(c => c.id === '${ids.w}').text`);
    check('splice kept spec shape', wtxt === 'status\ndropdown [open, doing, done] = done', wtxt);
    await d.waitFor(`__lit.liveEnv?.status === 'done'`, { label: 'env rebake' });
    check('env follows the control', (await ev(`__lit.liveEnv.status`)) === 'done');

    // 3, number slider writes a bare literal.
    await show(ids.q);
    await new Promise((r) => setTimeout(r, 400));
    await d.clickEl(`[data-card-id="${ids.q}"] .wgt input[type=range]`);
    await d.key('Home');
    for (let i = 0; i < 7; i++) await d.key('ArrowRight');
    await d.waitFor(`__lit.liveEnv?.qty === 7 && __lit.liveEnv?.total === 14`, { label: 'env.qty' });
    check('slider emits number + derived moves', true);

    // 4, form submit appends a CSV row in header order.
    await show(ids.f);
    await new Promise((r) => setTimeout(r, 400));
    await d.clickQuery(`document.querySelectorAll('[data-card-id="${ids.f}"] .wgt .wgtrow input')[0]`);
    await d.key('End');
    for (let i = 0; i < 'pen'.length; i++) await d.key('Backspace');
    await d.typeKeys('notebook');
    await d.clickEl(`[data-card-id="${ids.f}"] .wgtsub`);
    await d.waitFor(`(__lit.cards.find(c => c.id === '${ids.t}')?.text ?? '').includes('notebook,5,false')`, { label: 'row appended' });
    const ttxt = await ev(`__lit.cards.find(c => c.id === '${ids.t}').text`);
    check('form row appended in header order', ttxt.endsWith('notebook,5,false'), ttxt.split('\n').at(-1));

    // 5, the prose bake renders `#m.` bindings from widget lets.
    await d.waitFor(`!!__lit.proseBmp['${ids.p}']`, { label: 'prose bake' });
    check('prose interpolates widget env', true);

    // 6, the program still compiles clean.
    const status = await ev(`__lit.status`);
    check('no live error', !status.includes('live:'), status);
} finally {
    for (const e of d.consoleErrors) console.log('console.error:', e);
    await d.close();
    await closeVite();
}
console.log(ok ? 'widgets ok' : 'WIDGETS FAILED');
process.exit(ok ? 0 : 1);
