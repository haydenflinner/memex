// `⊕`/`⊻`/`xor` spell xor; `^` joins a name (`x^2` typesets raised);
// the retired `^`/`^=` get a pointed misdirection and recover as xor.
// Exercises the in-browser wasm parser end-to-end via liveProbe.
import { Driver } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let failures = 0;
const check = (label, cond, extra = '') => {
    console.log(`${cond ? ' ok' : 'FAIL'} ${label}${cond ? '' : ` — ${extra}`}`);
    if (!cond) failures++;
};
const probe = async (src) =>
    JSON.parse(
        await ev(`__lit.evalClient.liveProbe(${JSON.stringify(src)}).then(s => s).catch(e => 'ERR ' + e.message)`),
    );
const prints = (rep) => (rep.prints ?? []).map((p) => p.text ?? p);
// live_draws only invokes show_*/live_* fns. Top-level stmts compile
// but never run, so eval probes go in a show fn's body.
const show = (body) => `fn show_a() -> int { ${body} 0 }`;
try {
    await d.navigate(BASE);
    try {
        await d.waitFor('window.__lit && __lit.pages && __lit.pages.length > 10', { timeout: 240000 });
    } catch (e) {
        console.log('boot errors:', JSON.stringify(d.consoleErrors?.slice(0, 6)));
        throw e;
    }

    // The three spellings evaluate identically.
    for (const [label, body] of [
        ['⊕ glyph', 'print(6 ⊕ 3);'],
        ['⊻ glyph', 'print(6 ⊻ 3);'],
        ['xor word', 'print(6 xor 3);'],
    ]) {
        const rep = await probe(show(body));
        check(`eval: ${label}`, !rep.compileError && prints(rep).some((t) => /(^|\D)5(\D|$)/.test(t)),
            JSON.stringify(rep).slice(0, 200));
    }

    // `xor` stays contextual, binds as a plain name.
    {
        const rep = await probe(show('let xor = 7; print(xor);'));
        check('`xor` binds as a name', !rep.compileError && prints(rep).some((t) => /(^|\D)7(\D|$)/.test(t)),
            JSON.stringify(rep).slice(0, 200));
    }

    // `x^2` is one identifier, binds, reads back, no operator involved.
    {
        const rep = await probe(show('let x^2 = 25; print(x^2 + 1);'));
        check('x^2 is one name', !rep.compileError && prints(rep).some((t) => /(^|\D)26(\D|$)/.test(t)),
            JSON.stringify(rep).slice(0, 200));
    }

    // Retired `^`, a diagnostic naming the new spellings, but it still
    // parses (as xor) so old pages don't hard-stop.
    {
        const rep = await probe(show('print(6 ^ 3);'));
        check('spaced `^` diagnoses', !!rep.compileError && /⊕|xor/.test(rep.compileError),
            JSON.stringify(rep).slice(0, 200));
    }
    {
        const rep = await probe(show('let x = 2 ^ 10; print(x);'));
        check('`2 ^ 10` points at .pow', !!rep.compileError && /pow/.test(rep.compileError),
            JSON.stringify(rep).slice(0, 200));
    }
    {
        const rep = await probe(show('let a = 1; a ^= 3; print(a);'));
        check('`^=` points at `⊕=`', !!rep.compileError && /⊕=/.test(rep.compileError),
            JSON.stringify(rep).slice(0, 200));
    }

    // Units keep `^n`, both the literal suffix and the annotation path.
    {
        const rep = await probe(show('let v: m/s^2 = 9.81m/s^2; print(v);'));
        check('m/s^2 still parses', !rep.compileError,
            JSON.stringify(rep).slice(0, 200));
    }

    // Editor display: `xor` typesets as `⊕`, `x^2` raises its tail.
    // Write a card through the doc so a real CM view exists.
    await d.openPage('zz-xor');
    await ev(`(() => {
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        __lit.doc.addCard(100, 100, 700, 'code', 'let a = 6 xor 3;\\nlet x^2 = a;\\nlet y_2 = x^2;');
        __lit.doc.dirty();
        __lit.syncCards();
    })()`);
    await d.waitFor(`(() => {
        const v = __lit.cmView(__lit.cards.find(c => c.kind === 'code')?.id);
        return !!v;
    })()`, { timeout: 15000, label: 'code card mounted' });
    const disp = await ev(`(() => {
        const card = __lit.cards.find(c => c.kind === 'code');
        const view = __lit.cmView(card.id);
        const dom = view.dom;
        const glyphs = [...dom.querySelectorAll('.cm-line *')].map((e) => e.textContent);
        const sup = [...dom.querySelectorAll('.cm-sup')].map((e) => e.textContent);
        const sub = [...dom.querySelectorAll('.cm-sub')].map((e) => e.textContent);
        const line1 = dom.querySelector('.cm-line').textContent;
        const doc = view.state.doc.toString();
        return { sup, sub, line1, doc, hasXorGlyph: glyphs.includes('⊕') || line1.includes('⊕') };
    })()`);
    check('editor: `xor` typesets as ⊕', disp.hasXorGlyph && !disp.line1.includes('xor'),
        `line1=${disp.line1}`);
    check('editor: document keeps the word `xor`', disp.doc.includes('xor'));
    check('editor: `^` tail is superscripted', disp.sup.includes('2'), JSON.stringify(disp.sup));
    check('editor: `_` tail stays subscript', disp.sub.includes('2'), JSON.stringify(disp.sub));
} finally {
    await d.close();
    await close();
}
process.exit(failures ? 1 : 0);
