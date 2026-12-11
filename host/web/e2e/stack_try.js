/**
 * Layer-stack ordering probe.
 *
 * Boots the shared vite (serve.js; LIT_BASE reuses a running one),
 * opens a scratch page, and verifies the doc's
 * `layer_order` list drives the compositor and the card DOM:
 *
 *   1. fresh page seeds layer_order = ["canvas"]. One ink layer
 *   2. panel rows show the ink layer *and* every card
 *   3. a synthetic drag reorder persists `card:` keys to the doc
 *   4. the engine's layerTree reflects the new order
 *   5. order + hidden flags survive a page reload
 *
 *   node e2e/stack_try.js
 */
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const posOf = (flat, id) => flat.indexOf(id);
const driver = await Driver.launch({ headless: true });
try {
    await driver.navigate(BASE);
    const gpu = await driver.eval(
        `navigator.gpu ? navigator.gpu.requestAdapter().then(a => a ? 'yes' : 'null') : 'none'`,
        true,
    );
    if (gpu !== 'yes') {
        console.log(`SKIP — headless WebGPU unavailable (adapter: ${gpu})`);
        process.exit(2);
    }
    await driver.waitForApp({ timeout: 120000 });
    // the dev mint's closing status write lands mid-test otherwise
    await driver.waitForBundle();
    const L = (expr) => driver.eval(`(() => { const { doc, engine } = window.__lit; return (${expr}); })()`, true);

    // -- scratch page -------------------------------------------------------
    const NAME = `stackprobe-${Date.now() % 100000}`;
    await driver.openPage(NAME);

    // Materialize the canvas engine layer (mount does this, but force it
    // so the flat tree definitely has an entry).
    await L(`Promise.all(doc.layers().map(l => doc.ensureEngineLayer(engine, l.id)))`);

    const order0 = await L(`doc.layerOrder()`);
    check('fresh page seeds layer_order [canvas]',
        JSON.stringify(order0) === JSON.stringify(['canvas']),
        JSON.stringify(order0));

    const flat0 = await L(`engine.api.layerTree().then(t => t.layers.map(l => l.id))`);
    const canvasId = await L(`doc.engineLayers.get('canvas')`);
    check('engine has the canvas layer', typeof canvasId === 'number', JSON.stringify(canvasId));
    check('canvas sits in the stack', flat0.includes(canvasId), `flat=${JSON.stringify(flat0)}`);

    // -- card rows ride the panel ---------------------------------------------
    // Fresh pages carry one scaffold code card, the panel must show it
    // alongside the canvas row, and the card id keys as `card:<id>`.
    const scaffold = await L(`doc.cards().map(c => c.id)[0]`);
    const rows0 = await driver.eval(
        `[...document.querySelectorAll('.layerli .layerrow code')].map(c => c.textContent)`,
    );
    check('panel lists canvas + the card row',
        rows0.includes('canvas') && rows0.length >= 2,
        JSON.stringify(rows0));

    // A second card joins the stack at the top (newest wins).
    const card2 = await L(`doc.addCard(300, 900, 420, 'code', 'fn marker() -> int { 7 }')`);
    await L(`doc.dirty()`);
    await driver.eval(`window.__lit.syncCards()`);
    await driver.waitFor(`[...document.querySelectorAll('.layerli')].some(li => li.textContent.includes('marker'))`, { timeout: 10000, label: 'marker row in the panel' });

    // drag the scaffold's row onto the marker's → scaffold sinks below it
    await driver.eval(`(() => {
        const liOf = (t) => [...document.querySelectorAll('.layerli')]
            .find(li => li.textContent.includes(t));
        liOf('marker').dispatchEvent(new DragEvent('dragstart', { bubbles: true }));
        liOf('canvas').dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true }));
        liOf('marker').dispatchEvent(new DragEvent('dragend', { bubbles: true }));
        return true;
    })()`);

    const order1 = await settled(() => L(`doc.layerOrder()`), (o) => o.some((k) => k === `card:${card2}`) && o.includes('canvas'));
    check('drag persisted card: keys to layer_order',
        order1.some((k) => k === `card:${card2}`) && order1.includes('canvas'),
        JSON.stringify(order1));

    // -- a plate joins the stack as a card row ---------------------------------
    // 1×1 PNG, inline base64, same payload shape as a dropped file.
    const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
    // stored as a blob, as a dropped file is: image payloads are blob
    // references, inline base64 no longer reads
    const plateCard = await L(
        `doc.addCard(300, 300, 120, 'image', 'pic\\nimage image/png ' + doc.page.putBlob(Uint8Array.from(atob('${PNG}'), (c) => c.charCodeAt(0))))`,
    );
    // explicit h, addCard leaves h=0 (the drop flow sizes to the
    // bitmap); a zero-height plate has nothing to stamp
    await L(`doc.setCardRect(${JSON.stringify(plateCard)}, 300, 300, 120, 120)`);
    await L(`doc.setCardKind(${JSON.stringify(plateCard)}, 'plate')`);
    await L(`doc.dirty()`);
    await driver.eval(`window.__lit.syncCards()`);
    await driver.waitFor(
        `window.__lit.doc.engineLayers.has('plate:${plateCard}')`,
        { timeout: 15000, label: 'plate stamped' },
    );
    await driver.holds(`[...document.querySelectorAll('.layerli .layerrow code')].some(c => c.textContent.includes('pic'))`, { timeout: 5000 });

    const rows1 = await driver.eval(
        `[...document.querySelectorAll('.layerli .layerrow code')].map(c => c.textContent)`,
    );
    const plateKey = `card:${plateCard}`;
    check('plate row appears in the stack', rows1.some((r) => r.includes('pic')),
        JSON.stringify(rows1));

    // drag the plate row onto the topmost row → its engine layer
    // covers every ink layer in the block
    await driver.eval(`(() => {
        const rows = [...document.querySelectorAll('.layerli')];
        const liOf = (t) => rows.find(li => li.textContent.includes(t));
        liOf('pic').dispatchEvent(new DragEvent('dragstart', { bubbles: true }));
        rows[0].dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true }));
        liOf('pic').dispatchEvent(new DragEvent('dragend', { bubbles: true }));
        return true;
    })()`);

    const orderP = await settled(() => L(`doc.layerOrder()`), (o) => o[0] === plateKey);
    check('plate drag persisted on top',
        orderP[0] === plateKey,
        JSON.stringify(orderP));
    const plateEng = await L(`doc.engineLayers.get(${JSON.stringify(`plate:${plateCard}`)})`);
    const flatP = await L(`engine.api.layerTree().then(t => t.layers.map(l => l.id))`);
    check('compositor: plate above the ink block, under chrome',
        posOf(flatP, plateEng) < posOf(flatP, canvasId) &&
            posOf(flatP, plateEng) > posOf(flatP, flatP[0]),
        `flat=${JSON.stringify(flatP)}`);

    // -- hidden cards drop out of the display list -------------------------------
    await driver.eval(`(() => {
        const li = [...document.querySelectorAll('.layerli')]
            .find((el) => el.textContent.includes('marker'));
        li.querySelector('.barbtn').click();
        return true;
    })()`);
    const hidden = await settled(() => L(`doc.cards().find(c => c.id === ${JSON.stringify(card2)})?.hidden`), (h) => h === true);
    const visible = await L(`doc.cards().find(c => c.id === ${JSON.stringify(scaffold)})?.hidden ?? false`);
    check('eyeball hides the card in the doc', hidden === true && visible === false,
        `hidden=${hidden}`);
    const gone = await driver.eval(
        `!window.__lit.cards.some(c => c.id === ${JSON.stringify(card2)}) || ` +
        `![...document.querySelectorAll('.card')].some(el => el.dataset?.id === ${JSON.stringify(card2)})`,
    );
    check('hidden card leaves the display list', gone === true);

    // -- reload → order + hidden survive ----------------------------------------
    await driver.waitForIdle(); // order + hidden flags reached IndexedDB
    await driver.eval(`location.reload()`);
    await driver.waitFor(`!window.__lit`, { timeout: 10000, label: 'page unloaded' }).catch(() => {});
    await driver.waitForApp({ timeout: 120000 });
    await driver.waitFor(
        `window.__lit.pages.some(p => p.name === ${JSON.stringify(NAME)})`,
        { timeout: 30000, label: 'manifest' },
    );
    await driver.openPage(NAME);
    const order2 = await settled(async () => await L(`doc.layerOrder()`), (order2) => order2[0] === plateKey && order2.includes('canvas'));
    check('order survives reload',
        order2[0] === plateKey && order2.includes('canvas'),
        JSON.stringify(order2));
    const hidden2 = await L(`doc.cards().find(c => c.id === ${JSON.stringify(card2)})?.hidden`);
    check('hidden flag survives reload', hidden2 === true, `hidden=${hidden2}`);
} finally {
    await driver.close();
    closeVite();
}
console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
