// Code-card fx: typing sheds sparks, an error squiggle drips red, and
// a live pass flies a green comet over the lines it touched. All land
// on the per-editor `.cm-fx` canvas. The probe reads its pixels.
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

// painted-pixel census of a card's fx canvas: count + red/green split
const px = (card) => `(() => {
    const cv = document.querySelector('[data-card-id="${card}"] .cm-fx');
    if (!cv) return null;
    const g = cv.getContext('2d');
    const d = g.getImageData(0, 0, cv.width, cv.height).data;
    let n = 0, red = 0, green = 0;
    for (let i = 0; i < d.length; i += 4) {
        if (d[i + 3] < 40) continue;
        n++;
        if (d[i] > 180 && d[i + 1] < 120) red++;
        if (d[i + 1] > 150 && d[i] < 130) green++;
    }
    return { n, red, green };
})()`;

const hasFx = (card) => `!!document.querySelector('[data-card-id="${card}"] .cm-fx')`;

try {
    await d.boot(BASE);
    await d.openPage('zz-fx');
    // pages persist, clear leftovers from an earlier run
    await ev(`(() => { for (const c of __lit.cards) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); })()`);
    await d.waitFor(`__lit.cards.length === 0`, { timeout: 5000, label: 'page cleared' });

    const good = await ev(`(() => {
        const id = __lit.doc.addCard(80, 1200, 420, 'code',
            'let speed = 42\\nprint(speed)\\nlet hero = "zelda"\\nprint(hero)');
        __lit.doc.dirty();
        __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${good}')`, { timeout: 10000 });
    check('fx canvas is mounted', await d.holds(hasFx(good), { timeout: 5000 }));

    // --- green comet: the pass touched the two `print` lines + decls.
    // The comet is a transient animation and the mount's own live pass
    // may already have flown it, start sampling, then kick a fresh pass.
    const greenWatch = d.poll(px(good), (p) => p?.green > 0, { timeout: 5000, interval: 20 });
    await ev(`__lit.kick()`);
    const sawGreen = (await greenWatch).value?.green ?? 0;
    check('exec comet paints green on the ran lines', sawGreen > 0, JSON.stringify(sawGreen));

    // --- typing sparks ---
    // insert inside the "zelda" string, typing must not break the
    // compile or the error mark lands on THIS card, not the bad one
    await ev(`(() => {
        const v = __lit.cmView('${good}');
        v.focus();
        v.dispatch({ selection: { anchor: v.state.doc.toString().indexOf('zelda') + 2 } });
    })()`);
    // type a char then sample the canvas immediately (sparks fade fast)
    await d.type('x');
    const sawSparks = (await d.poll(px(good), (p) => p?.n > 0, { timeout: 1000, interval: 10 })).value?.n ?? 0;
    check('typing sheds sparks', sawSparks > 0, `painted px: ${sawSparks}`);

    // --- error drips: break the card, the squiggle bleeds ---
    const bad = await ev(`(() => {
        const id = __lit.doc.addCard(80, 1500, 420, 'code',
            'let ok = 1\\nthis is not mimas at all\\nlet under = "drip lands here"\\nlet under2 = 5');
        __lit.doc.dirty();
        __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${bad}')`, { timeout: 10000 });
    await ev(`__lit.kick()`);
    // wait for the squiggle mark, then watch for red pixels below it
    await d.waitFor(
        `!!document.querySelector('[data-card-id="${bad}"] .cm-errmark')`,
        { timeout: 15000 },
    ).catch(() => console.log('  (no .cm-errmark seen)'));
    const sawRed = (await d.poll(px(bad), (p) => p?.red > 0, { timeout: 4000, interval: 20 })).value?.red ?? 0;
    check('error squiggle drips red', sawRed > 0, `red px: ${sawRed}`);
} finally {
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
