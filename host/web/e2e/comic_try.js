// The comic medium's first artifact: balloons typeset real editable
// text, the screen-reader twin and selection layer still read it, a
// real click+typing edit rebakes the lettering, and the print bitmap
// carries balloon and lettering onto the paper.
//
//   node e2e/comic_try.js [--shots <dir>]
//
// r[verify comic.lettering]
// r[verify comic.lettering.text]
// r[verify comic.lettering.fonts]
// r[verify comic.lettering.shapes]
// r[verify comic.lettering.print]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';

const shotsAt = process.argv.indexOf('--shots');
const SHOTS = shotsAt > 0 ? process.argv[shotsAt + 1] : null;
const { mkdirSync, writeFileSync } = await import('node:fs');
const { base, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,1000'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
async function shot(name) {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    const r = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${SHOTS}/${name}`, Buffer.from(r.data, 'base64'));
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

try {
    const minted = ['reference/surprise-flowers', 'reference/agent-cautionary-comics'];
    await d.boot(`${base}?demo`);
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ${JSON.stringify(minted)} })`, true, 180000);
    await d.openPage('reference/surprise-flowers', { timeout: 180000 });
    await d.waitFor(`__lit.doc.cards().filter((c) => ['speech','thought','caption','shout'].includes(c.kind)).length === 14`, {
        timeout: 30000,
        label: 'the fourteen comic lettering cards',
    });
    await d.waitFor(`document.querySelectorAll('.card.speech .comicshape, .card.thought .comicshape, .card.caption .comicshape, .card.shout .comicshape').length === 14`, {
        timeout: 30000,
        label: 'balloon shapes mounted',
    });
    await d.waitFor(`Object.keys(__lit.proseBmp).length >= 14`, { timeout: 90000, label: 'comic lettering typeset' });
    await ev(`__lit.setView(0, 0, 0.48); __lit.centerOn(827, 650); 1`);
    await d.frames(5);
    await shot('flowers-page.png');

    const stats = await ev(`(() => {
        const cs = __lit.doc.cards();
        const comics = cs.filter((c) => ['speech','thought','caption','shout'].includes(c.kind));
        const sr = [...document.querySelectorAll('.card .sronly')].map((e) => e.textContent).join(' ');
        const svgText = [...document.querySelectorAll('.card svg')].some((s) => s.querySelector('text'));
        const panels = __lit.doc.page.metaKeys().filter((k) => k.startsWith('panel:')).length;
        return {
            comics: comics.length,
            speech: comics.filter((c) => c.kind === 'speech').length,
            thought: comics.filter((c) => c.kind === 'thought').length,
            caption: comics.filter((c) => c.kind === 'caption').length,
            shout: comics.filter((c) => c.kind === 'shout').length,
            bakes: comics.filter((c) => __lit.proseBmp[c.id]?.svg).length,
            panels,
            strokes: __lit.doc.strokes().length,
            srSecret: sr.includes('No spoiler ads'),
            srPrivacy: sr.includes('Privacy is not hiding'),
            srTypst: /#set |#let |#link\\(/.test(sr),
            svgText,
            shapes: document.querySelectorAll('.comicshape').length,
            clips: [...document.querySelectorAll('.card.speech,.card.thought,.card.caption,.card.shout')].filter((e) => getComputedStyle(e).clipPath.startsWith('polygon')).length,
        };
    })()`);
    check('the artifact has four panels, ink, and all fourteen lettering cards', stats.panels === 4 && stats.strokes > 80 && stats.comics === 14, JSON.stringify(stats));
    check('speech, thought, caption and shout cards are present', stats.speech === 5 && stats.thought === 3 && stats.caption === 5 && stats.shout === 1, JSON.stringify(stats));
    check('every balloon typesets as SVG', stats.bakes === 14, JSON.stringify(stats));
    check('the lettering is not SVG text or a raster picture', !stats.svgText, String(stats.svgText));
    check('screen-reader twins carry the comic words', stats.srSecret && stats.srPrivacy && !stats.srTypst, JSON.stringify(stats));
    check('the cards clip to their panels', stats.clips === 14, `${stats.clips}/14`);

    // The reading view builds transparent selectable spans over the glyph
    // outlines. This is the reader-side accessibility probe, not merely a
    // DOM source assertion.
    await d.clickQuery(`document.querySelector('.readbtn')`);
    await d.waitFor(`document.querySelectorAll('.card.speech .textlayer span span').length > 0`, { timeout: 20000, label: 'comic text selection layer' });
    const layerText = await ev(`[...document.querySelectorAll('.card.speech .textlayer span span')].map((e) => e.textContent).join('')`);
    check('read-mode selection layer exposes comic words', /Nina, order the flowers locally/.test(layerText), layerText.slice(0, 180));
    const { nodes } = await d.send('Accessibility.getFullAXTree');
    const axText = nodes.map((n) => n.name?.value ?? '').join(' ');
    check('the browser accessibility tree carries the lettering', axText.includes('No spoiler ads') || axText.includes('Privacy is not hiding'), axText.slice(0, 160));
    await shot('flowers-read.png');

    // Edit one speech card through real input: enter page editing, click
    // the balloon, select the source, type a replacement, and wait for
    // its bake to change. No synthetic DOM click or dispatched DOM event.
    const target = await ev(`__lit.doc.cards().find((c) => c.kind === 'speech' && c.text.includes('Nina, order'))?.id`);
    check('found the first speech card', !!target, String(target));
    await d.clickQuery(`document.querySelector('.rb.edit')`);
    await d.waitFor(`!!document.querySelector('.editmode')`, { timeout: 10000, label: 'editing chrome returns' });
    await d.clickQuery(`document.querySelector('.editmode')`);
    await sleep(400);
    await ev(`(() => { const el = document.querySelector('[data-card-id="${target}"]'); const r = el.getBoundingClientRect(); const cr = document.querySelector('canvas').getBoundingClientRect(); const [x, y] = __lit.s2p(r.left + r.width/2 - cr.left, r.top + r.height/2 - cr.top); __lit.centerOn(x, y); return true; })()`);
    await d.frames(3);
    await d.clickQuery(`document.querySelector('[data-card-id="${target}"]')`);
    await d.waitFor(`!!document.querySelector('[data-card-id="${target}"] .cm-content')`, { timeout: 10000, label: 'the comic source editor opens' });
    await d.clickQuery(`document.querySelector('[data-card-id="${target}"] .cm-content')`);
    await d.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'a', code: 'KeyA', modifiers: 4, windowsVirtualKeyCode: 65 });
    await d.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'a', code: 'KeyA', modifiers: 4, windowsVirtualKeyCode: 65 });
    await d.type('The flowers stayed secret.');
    await d.waitFor(`__lit.doc.cards().find((c) => c.id === '${target}')?.text ?.includes('The flowers stayed secret.')`, { timeout: 20000, label: 'card source changed' });
    await d.waitFor(`(__lit.proseBmp['${target}']?.sr ?? '').includes('The flowers stayed secret')`, { timeout: 30000, label: 'edited comic lettering rebaked' });
    check('real-input editing rebakes the lettering as text', true);
    await shot('flowers-edited.png');

    // Print projection: the canvas export is a bitmap, so probe its ink
    // and fills rather than trusting DOM visibility. The caption's yellow
    // paper and dark lettering must both land inside panel four.
    const pr = await ev(`(async () => {
        const [s] = await __lit.printSheets();
        const k = s.width / __lit.paperW;
        const g = s.getContext('2d');
        const px = (x, y) => [...g.getImageData(Math.round(x*k), Math.round(y*k), 1, 1).data.slice(0,3)];
        let dark = 0, yellow = 0;
        for (let x = 1058; x < 1450; x += 8) for (let y = 990; y < 1075; y += 8) {
            const [r, gg, b] = px(x, y);
            if (r + gg + b < 180) dark++;
            if (r > 220 && gg > 190 && b < 190) yellow++;
        }
        return { dark, yellow, caption: px(1060, 990), w: s.width, h: s.height };
    })()`);
    check('print carries caption paper and comic lettering', pr.yellow > 20 && pr.dark > 4, JSON.stringify(pr));

    for (const e of d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(String(e))))) {
        console.log('console.error:', e);
        check('no console errors', false, e);
    }
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'comic ok' : 'COMIC FAILED');
process.exit(ok ? 0 : 1);
