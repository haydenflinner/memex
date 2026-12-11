// Direction tags. The solver's axis maps ghost-write `↔`, `↕`,
// `@snorm` right after each expr that carries one — `f(v.x, v.y)`
// reads the way the canonical `px↔`/`px↕` spelling would when the
// source only names the values. The tags are display only: they are
// not part of the text, and a broken compile clears them rather than
// leaving stale ghosts.
// r[verify app.dimhints]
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
const tags = () =>
    ev(`JSON.stringify([...document.querySelectorAll('.cm-dimtag')].map(s => s.textContent))`).then(
        JSON.parse,
    );
try {
    await d.boot(BASE, { bundle: true });
    await ev(`__lit.openPage('dimhints-try')`);
    await d.waitFor(`__lit.doc?.name?.() === 'dimhints-try'`, { timeout: 60000, label: 'page open' });
    await ev(
        `(() => { for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); })()`,
    );

    // One code card, axes only on the params — the tags are what the
    // solver adds on display.
    const src = 'fn f(x: px↔, y: px↕) -> px↔ {\n    x\n}\nlet v = f(3.0px, 4.0px)\n';
    await ev(`__lit.doc.addCard(200, 160, 800, 'code', ${JSON.stringify(src)})`);
    await ev(`__lit.doc.dirty(); __lit.syncCards(); __lit.kick()`);
    await d.waitFor(`document.querySelectorAll('.cm-dimtag').length >= 2`, {
        timeout: 30000,
        label: 'dim tags land',
    });

    const t1 = await tags();
    // The body's `x` tags too when unfolded — the two arg tags are the
    // invariant (a folded body hides its tag, by design).
    check('arg tags land', t1.length >= 2 && t1.slice(-2).join(',') === '↔,↕', t1.join(','));

    // The widget sits inside the rendered line — textContent reads the
    // canonical spelling inline.
    const rendered = await ev(
        `(() => { const c = document.querySelector('.card-editor .cm-content'); return c ? c.textContent : ''; })()`,
    );
    check('reads as the canonical spelling', rendered.includes('4.0px↕'), rendered.slice(-80));

    const title = await ev(`document.querySelector('.cm-dimtag')?.getAttribute('title')`);
    check('hover names the dim', title === 'px↔', String(title));

    // A norm-typed card tags `@snorm`; axes are solver facts, not
    // source spelling.
    const src2 = 'fn g(v: snorm) -> snorm { v }\nlet s = g(0.5)\n';
    await ev(`__lit.doc.addCard(200, 560, 800, 'code', ${JSON.stringify(src2)})`);
    await ev(`__lit.doc.dirty(); __lit.syncCards(); __lit.kick()`);
    await d.waitFor(
        `[...document.querySelectorAll('.cm-dimtag')].some(s => s.textContent === '@snorm')`,
        { timeout: 30000, label: 'snorm tag lands' },
    );
    const t2 = await tags();
    check('snorm tags', t2.filter((t) => t === '@snorm').length === 2, t2.join(','));

    // Break the card — a page that doesn't compile has no resolutions,
    // so every card's tags clear, none are left stale.
    const card = await ev(`JSON.stringify(__lit.doc.cards()[0].id)`).then(JSON.parse);
    await ev(
        `(() => { const len = __lit.doc.cards().find(c => c.id === ${JSON.stringify(card)}).text.length; __lit.doc.spliceCard(${JSON.stringify(card)}, 0, len, 'let = '); __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); })()`,
    );
    await d.waitFor(`document.querySelectorAll('.cm-dimtag').length === 0`, {
        timeout: 30000,
        label: 'tags clear on broken compile',
    });
    const t3 = await tags();
    check('broken page clears all tags', t3.length === 0, t3.join(','));
} finally {
    await closeVite();
    await d.close();
}
process.exit(ok ? 0 : 1);
