/** C22: a card copies to another page and keeps its kind, text and
 *  size, through the clipboard (copy with no selection, paste on the
 *  canvas) and through the `copy_card` agent op. HC2: the hypercard
 *  `next ▶` button, copied to a fresh stack with a `records` card,
 *  still works there ("copy a button to another stack"). */
// r[verify page.card-copy]
// r[verify page.card.prop-op]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LITERATE_BASE
    ? { base: process.env.LITERATE_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const ok = (cond, label, detail = '') => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}${detail ? ` — ${detail}` : ''}`); }
};

const driver = await Driver.launch();
const ev = (e) => driver.eval(e, true);
try {
    await driver.boot(BASE);
    await driver.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    const stamp = Date.now() % 100000;
    const a = `copy-a-${stamp}`, b = `copy-b-${stamp}`;
    for (const name of [b, a]) {
        await ev(`__lit.agentOp('goto', { page: ${JSON.stringify(name)}, create: true })`);
        await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: name });
    }
    // page a: a kit include and a code card that calls the kit
    await ev(`__lit.agentOp('insert', { page: ${JSON.stringify(a)}, kind: 'code', text: 'use "img";' })`);
    const src = JSON.parse(await ev(`__lit.agentOp('insert', { page: ${JSON.stringify(a)}, kind: 'code', text: 'let w = 3.0px' }).then((r) => JSON.stringify(r))`));
    await ev(`(() => { const c = __lit.cards.find((x) => x.id === ${JSON.stringify(src.id)}); __lit.doc.setCardRect(c.id, c.x, c.y, 333, 77); __lit.doc.dirty(); __lit.syncCards(); })()`);

    // the agent op
    const r = JSON.parse(await ev(`__lit.agentOp('copy_card', { page: ${JSON.stringify(b)}, from: ${JSON.stringify(a)}, card: ${JSON.stringify(src.id)} }).then((x) => JSON.stringify(x), (e) => JSON.stringify({ err: e.message }))`));
    ok(!r.err && r.kind === 'code' && r.from === a, 'copy_card answers with the kind and the source page', JSON.stringify(r));
    ok(JSON.stringify(r.kits) === '["img"]', 'copy_card names the kit page b lacks', JSON.stringify(r));
    const landed = JSON.parse(await ev(`JSON.stringify(__lit.cards.find((x) => x.id === ${JSON.stringify(r.id)}) ?? null)`));
    ok(landed && landed.kind === 'code' && landed.text === 'let w = 3.0px', 'the copy is on page b with the same kind and text', JSON.stringify(landed));
    // a code card's height follows its text in the app (measured), so
    // the width is the size the copy must carry
    ok(landed && landed.w === 333, 'the copy keeps its width', JSON.stringify(landed && [landed.w, landed.h]));

    // the clipboard: copy the open card on page a, paste on page b
    await ev(`__lit.agentOp('goto', { page: ${JSON.stringify(a)} })`);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(a)}`, { timeout: 20000, label: 'back on a' });
    const payload = await ev(`(async () => {
        const { crd } = await __lit.mod('crd');
        crd.editCardId = ${JSON.stringify(src.id)};
        document.activeElement?.blur?.();
        getSelection()?.removeAllRanges();
        const dt = new DataTransfer();
        window.dispatchEvent(new ClipboardEvent('copy', { clipboardData: dt, bubbles: true, cancelable: true }));
        crd.editCardId = null;
        return dt.getData('application/x-nina-card+json');
    })()`);
    ok(/"kind":"code"/.test(payload ?? ''), 'copy with no selection puts the card on the clipboard', String(payload).slice(0, 120));
    await ev(`__lit.agentOp('goto', { page: ${JSON.stringify(b)} })`);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(b)}`, { timeout: 20000, label: 'on b' });
    const before = Number(await ev(`__lit.cards.length`));
    await ev(`(() => {
        const dt = new DataTransfer();
        dt.setData('application/x-nina-card+json', ${JSON.stringify(payload)});
        window.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
    })()`);
    await driver.waitFor(`__lit.cards.length > ${before}`, { timeout: 10000, label: 'pasted card' });
    const pasted = JSON.parse(await ev(`JSON.stringify(__lit.cards.at(-1))`));
    ok(pasted.kind === 'code' && pasted.text === 'let w = 3.0px' && pasted.w === 333, 'paste makes the same card on page b', JSON.stringify(pasted));
    ok(/use "img";/.test(await ev(`String(__lit.status ?? '')`)), 'the status line names the kit to include', await ev(`String(__lit.status ?? '')`));

    // the `card.copy` and `card.paste` commands (H8 registry)
    await ev(`__lit.agentOp('goto', { page: ${JSON.stringify(a)} })`);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(a)}`, { timeout: 20000, label: 'a for the command' });
    ok(await ev(`(async () => { const { crd } = await __lit.mod('crd'); crd.editCardId = ${JSON.stringify(src.id)}; const r = __lit.cmd.run('card.copy'); crd.editCardId = null; return r === 'ran'; })()`), 'card.copy runs by id');
    await ev(`__lit.agentOp('goto', { page: ${JSON.stringify(b)} })`);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(b)}`, { timeout: 20000, label: 'b for the command' });
    const nBefore = Number(await ev(`__lit.cards.length`));
    await ev(`__lit.cmd.run('card.paste')`);
    await driver.waitFor(`__lit.cards.length > ${nBefore}`, { timeout: 10000, label: 'card.paste landed' });
    const viaCmd = JSON.parse(await ev(`JSON.stringify(__lit.cards.at(-1))`));
    ok(viaCmd.kind === 'code' && viaCmd.text === 'let w = 3.0px', 'card.paste lands the copied card on page b', JSON.stringify(viaCmd));

    // HC2: copy the hypercard `next ▶` button to a fresh stack
    await driver.openPage('hypercard', { listed: true });
    const btnSel = `__lit.cards.find((c) => c.kind === 'button' && c.text === 'next ▶')`;
    await driver.waitFor(`!!${btnSel}`, { timeout: 30000, label: 'hypercard next button' });
    const btn = JSON.parse(await ev(`JSON.stringify(${btnSel})`));
    const hyper = await ev(`__lit.doc.name()`);
    // the clipboard carries the script and properties too
    const btnPayload = await ev(`(async () => {
        const { crd } = await __lit.mod('crd');
        crd.editCardId = ${JSON.stringify(btn.id)};
        getSelection()?.removeAllRanges();
        const dt = new DataTransfer();
        window.dispatchEvent(new ClipboardEvent('copy', { clipboardData: dt, bubbles: true, cancelable: true }));
        crd.editCardId = null;
        return dt.getData('application/x-nina-card+json');
    })()`);
    ok(/fn click/.test(JSON.parse(btnPayload || '{}').script ?? ''), 'the clipboard carries the button\'s own script', String(btnPayload).slice(0, 160));
    const stack = `copy-stack-${stamp}`;
    await ev(`__lit.agentOp('goto', { page: ${JSON.stringify(stack)}, create: true })`);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(stack)}`, { timeout: 20000, label: 'fresh stack' });
    const rec = JSON.parse(await ev(`__lit.agentOp('insert', { page: ${JSON.stringify(stack)}, kind: 'md', text: 'Ada | 1 | London\\nGrace | 2 | Arlington' }).then((r) => JSON.stringify(r))`));
    await ev(`__lit.agentOp('prop', { page: ${JSON.stringify(stack)}, card: ${JSON.stringify(rec.id)}, key: 'name', value: 'records' })`);
    const fld = JSON.parse(await ev(`__lit.agentOp('insert', { page: ${JSON.stringify(stack)}, kind: 'field', text: 'Ada' }).then((r) => JSON.stringify(r))`));
    await ev(`__lit.agentOp('prop', { page: ${JSON.stringify(stack)}, card: ${JSON.stringify(fld.id)}, key: 'name', value: 'name' })`);
    const cr = JSON.parse(await ev(`__lit.agentOp('copy_card', { page: ${JSON.stringify(stack)}, from: ${JSON.stringify(hyper)}, card: ${JSON.stringify(btn.id)} }).then((x) => JSON.stringify(x), (e) => JSON.stringify({ err: e.message }))`));
    ok(!cr.err && cr.kind === 'button', 'copy_card copies the button', JSON.stringify(cr));
    const copied = JSON.parse(await ev(`JSON.stringify(__lit.cards.find((c) => c.id === ${JSON.stringify(cr.id)}) ?? null)`));
    ok(copied && /fn click/.test(copied.script ?? ''), 'the copied button carries its own script', JSON.stringify(copied && copied.script).slice(0, 80));
    ok(copied && JSON.stringify(copied.props ?? {}) === JSON.stringify(btn.props ?? {}), 'and its properties', JSON.stringify(copied && copied.props));
    // click it in the run lens
    await ev(`__lit.msg.lens('run')`);
    await driver.waitFor(`document.querySelector('.lens-run') !== null`, { timeout: 5000, label: 'run lens' });
    await ev(`__lit.centerOn(${copied.x + copied.w / 2}, ${copied.y + 24})`);
    await new Promise((r) => setTimeout(r, 500));
    const pt = JSON.parse(await ev(`(() => { const r = document.querySelector('[data-card-id="${cr.id}"]').getBoundingClientRect(); return JSON.stringify({ x: r.left + r.width / 2, y: r.top + r.height / 2 }); })()`));
    await driver.click(pt.x, pt.y);
    const shown = await driver.settle(`__lit.cards.find((c) => c.id === ${JSON.stringify(fld.id)}).text`, (t) => t === 'Grace', { timeout: 20000 });
    ok(shown === 'Grace', `the copied next ▶ works on the new stack (name field: ${JSON.stringify(shown)})`);
    ok((await ev(`__lit.cards.find((c) => c.id === ${JSON.stringify(rec.id)}).props?.at`)) === '1', 'it moved the records card\'s `at` property');
    ok((await ev(`__lit.msg.last()?.region ?? ''`)) === `card-${cr.id}`, 'the copied button\'s own script answered');
} catch (e) {
    fail++;
    console.log(`FAIL threw — ${e?.stack ?? e}`);
} finally {
    await driver.close();
    closeVite();
}
console.log(`\n${pass} ok, ${fail} failed`);
process.exit(fail ? 1 : 0);
