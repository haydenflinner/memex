// A link's `?set=` tail starts a page's widgets at the reader's values
// (⚡/page-bake/open-in-nina). A baked page's "Open in Nina" link carries
// its sliders this way.
//   1. (with BAKE_HTML) the baked page: move a10 and cutoff, and the
//      link's tail follows the sliders.
//   2. The app opens that tail on the page: the sliders show the values,
//      the code sees them, and the cards' own text keeps the defaults.
//   3. The reader's own move writes the card and the link's value goes.
//   4. A name no widget holds is named on the status line.
//
//   BAKE_HTML=<out-dir>/index.html node e2e/bake_open_try.js
//
// The baked link names the page it was baked from (@owner/page). This
// app is a fresh local store, so the test lands the link's tail on a
// local page with the same widgets. Name resolution is the nav machine's
// job and test/wirenav.test.ts covers it, with the `?set=` tail.
// r[verify app.link.set]
import { existsSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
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
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

try {
    // 1, the baked page
    let tail = '?set=a10:175,t10:10,cutoff:100';
    const bake = process.env.BAKE_HTML;
    if (bake && existsSync(bake)) {
        await d.navigate(pathToFileURL(bake).href);
        await d.waitFor(`!!window.__bake`, { label: 'baked page ran' });
        const before = await ev(`document.getElementById('open').href`);
        check('baked link carries the defaults', /\?set=a10:141,t10:10,cutoff:30000$/.test(before), before);
        await ev(`(() => {
            for (const [name, v] of [['a10', '175'], ['cutoff', '100']]) {
                const el = [...document.querySelectorAll('#widgets label')].find((l) => l.querySelector('span').textContent === name).querySelector('input');
                el.value = v;
                el.dispatchEvent(new Event('input', { bubbles: true }));
            }
        })()`);
        await d.waitFor(`window.__bake.runs >= 2`, { label: 'baked rerun' });
        const href = await ev(`document.getElementById('open').href`);
        check('baked link follows the sliders', /\?set=a10:175,t10:10,cutoff:100$/.test(href), href);
        tail = href.slice(href.indexOf('?set='));
    } else console.log('  (no BAKE_HTML: the baked half is skipped, the tail is written by hand)');

    // 2, the app
    await d.boot(BASE);
    await d.openPage('hear-link-try');
    const ids = await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const a = __lit.doc.addCard(120, 200, 300, 'widget', 'a10\\nnumber 50..550 = 141');
        const t = __lit.doc.addCard(120, 300, 300, 'widget', 't10\\nnumber 3..30 = 10');
        const k = __lit.doc.addCard(120, 400, 300, 'widget', 'cutoff\\nnumber 100..30000 = 30000');
        __lit.doc.addCard(480, 200, 420, 'code', 'let probe = a10 * 100000 + cutoff');
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        return { a, t, k };
    })()`);
    await d.waitFor(`__lit.liveEnv?.probe === 14130000`, { label: 'defaults compiled' });

    await ev(`location.hash = ${JSON.stringify('#/hear-link-try' + tail)}`);
    await d.waitFor(`__lit.liveEnv?.a10 === 175 && __lit.liveEnv?.cutoff === 100`, { label: 'link values compiled', timeout: 20000 });
    const env = await ev(`__lit.liveEnv`);
    check('the code sees the link values', env.a10 === 175 && env.t10 === 10 && env.cutoff === 100 && env.probe === 17500100, JSON.stringify(env));
    const slider = (id) => ev(`document.querySelector('[data-card-id="${id}"] .wgt input[type=range]')?.value`);
    check('the sliders show the link values', (await slider(ids.a)) === '175' && (await slider(ids.k)) === '100', `${await slider(ids.a)} ${await slider(ids.k)}`);
    const text = (id) => ev(`__lit.cards.find((c) => c.id === '${id}').text`);
    check('the cards keep the author defaults', (await text(ids.a)) === 'a10\nnumber 50..550 = 141' && (await text(ids.k)) === 'cutoff\nnumber 100..30000 = 30000', `${await text(ids.a)} | ${await text(ids.k)}`);

    // 3, the reader's own move
    await ev(`(() => {
        const s = document.querySelector('[data-card-id="${ids.a}"] .wgt input[type=range]');
        s.value = '200';
        s.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    await d.waitFor(`__lit.liveEnv?.a10 === 200`, { label: 'reader move compiled' });
    check('a move writes the card', (await text(ids.a)) === 'a10\nnumber 50..550 = 200', await text(ids.a));
    check('the other link value stays', (await ev(`__lit.liveEnv.cutoff`)) === 100 && (await slider(ids.k)) === '100');

    // 4, a name with no widget
    await ev(`location.hash = '#/hear-link-try?set=nope:3'`);
    await d.waitFor(`/no widget took nope/.test(__lit.status)`, { label: 'status names the miss', timeout: 10000 });
    check('a name no widget holds is named', /no widget took nope/.test(await ev(`__lit.status`)));
} catch (e) {
    check('no exception', false, e.stack ?? String(e));
} finally {
    await d.close();
    await closeVite();
}
await sleep(10);
console.log(ok ? 'PASS' : 'FAIL');
process.exit(ok ? 0 : 1);
