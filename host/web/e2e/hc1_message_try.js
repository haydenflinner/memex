/** HC1, the message path end to end: a page's `#[on] fn click` handler
 *  runs when a card is clicked in the `run` lens and rewrites another
 *  card through `page::write`. Also checks that the manifest answers
 *  from the compiler in the browser (not the text fallback). */
// r[verify page.on.click]
// r[verify page.on.run]
// r[verify page.manifest.web]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LITERATE_BASE
    ? { base: process.env.LITERATE_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};

const CODE = `#[on]
fn click(me: page::Card, ev: page::PageEv) {
    if me.kind == "button" {
        let t = page::card("count")!;
        let n = t.text.lines()[1].to_int() ?? 0;
        page::write(t.id, f"count\\n{n + 1}");
    }
}`;

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    const name = `hc1-probe-${Date.now() % 100000}`;
    await driver.eval(`__lit.agentOp('goto', { page: ${JSON.stringify(name)}, create: true })`, true);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: 'fresh page' });
    const ids = await driver.eval(`(() => {
        const d = __lit.doc;
        for (const c of d.cards()) d.deleteCard(c.id);
        const code = d.addCard(48, 48, 520, 'code', ${JSON.stringify(CODE)});
        const count = d.addCard(48, 360, 240, 'markdown', 'count\\n0');
        const btn = d.addCard(48, 480, 240, 'button', 'add one');
        d.dirty(); __lit.syncCards(); __lit.kick();
        return JSON.stringify({ code, count, btn });
    })()`).then(JSON.parse);
    await driver.waitFor(`__lit.cards.length === 3`, { timeout: 10000, label: 'three cards' });

    // The manifest answers from the compiled program in the browser.
    const man = await driver.eval(`__lit.msg.manifest().then((m) => JSON.stringify(m))`, true).then(JSON.parse);
    ok(!man.fromText, `manifest from the compiler (fromText=${man.fromText})`);
    ok(man.marks?.some((m) => m.name === 'click' && m.marks.includes('on')), 'manifest lists #[on] click');

    // Enter the run lens: a page with no game stays there.
    await driver.eval(`__lit.msg.lens('run')`);
    await driver.waitFor(`document.querySelector('.lens-run') !== null`, { timeout: 5000, label: 'run lens' });
    await new Promise((r) => setTimeout(r, 800));
    ok(await driver.eval(`!!document.querySelector('.lens-run')`), 'run lens stays on a page with no game');

    // Click the button card, centred in the viewport first.
    await driver.eval(`__lit.centerOn(168, 500)`);
    await new Promise((r) => setTimeout(r, 500));
    const pt = await driver.eval(`(() => {
        const el = document.querySelector('[data-card-id="${ids.btn}"]');
        const r = el.getBoundingClientRect();
        return JSON.stringify({ x: r.left + r.width / 2, y: r.top + r.height / 2 });
    })()`).then(JSON.parse);
    console.log(`click at ${JSON.stringify(pt)}`);
    await driver.click(pt.x, pt.y);
    const text = await driver.settle(
        `(__lit.cards.find((c) => c.id === ${JSON.stringify(ids.count)}) ?? {}).text`,
        (t) => t === 'count\n1',
        { timeout: 20000 },
    );
    ok(text === 'count\n1', `click in run lens rewrites the count card (got ${JSON.stringify(text)})`);
    await driver.click(pt.x, pt.y);
    const text2 = await driver.settle(
        `(__lit.cards.find((c) => c.id === ${JSON.stringify(ids.count)}) ?? {}).text`,
        (t) => t === 'count\n2',
        { timeout: 20000 },
    );
    ok(text2 === 'count\n2', `a second click counts again (got ${JSON.stringify(text2)})`);
    // A faulting handler: the fault shows on the card that holds it
    // (here a card's own script), not only on the status line.
    // r[verify page.on.fault]
    const boom = await driver.eval(`(() => {
        const d = __lit.doc;
        const b = d.addCard(320, 480, 200, 'button', 'boom');
        d.setCardScript(b, '#[on]\\nfn click(me: page::Card) { let xs = [1]; page::write(me.id, xs[5].to_str()); }');
        d.dirty(); __lit.syncCards();
        return b;
    })()`);
    await driver.eval(`__lit.msg.send('click', ${JSON.stringify(boom)}, { kind: 'click' })`, true);
    const fault = await driver.settle(`document.querySelector('[data-card-id="${boom}"] .cardfault')?.textContent ?? ''`, (t) => t.includes('click'), { timeout: 15000 });
    ok(fault.includes('click'), `the fault shows on the card that holds the handler (${JSON.stringify(fault)})`);
    const errs = await driver.eval(`__lit.status`);
    console.log(`status: ${errs}`);
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
} finally {
    await driver.close();
    closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
