// Reader web affordances in the reading view: links, text and pictures
// act like the ones on any web page.
//
// - A page link in baked prose and a picker row is a real
//   <a href="#/page">: a long press or right-click offers "open in new
//   tab", and a ⌘-click is left to the browser while a plain click opens
//   the page in place.
// - Baked prose has a text layer: a drag selects the words under it and
//   the selection reads like the page, line by line, with nothing from the
//   screen-reader twins.
// - An image card is an <img> that takes the pointer (right-click or
//   long-press "Save image"), and a press on it still pans the sheet. A
//   canvas picture carries an <img> mirror with its pixels.
// - ✎ Edit takes all of it away: the editing chrome is as it was.
//
//   LIT_BASE=http://127.0.0.1:5199/ node e2e/reader_try.js
//   SHOTS=/some/dir node e2e/reader_try.js   # keep screenshots
//
// r[verify app.reader.links] r[verify app.reader.select] r[verify app.reader.images] r[verify app.reader.edit-unchanged]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync, mkdirSync } from 'node:fs';

const { base, close } = await serve();
const SHOTS = process.env.SHOTS ?? null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};
const shot = async (d, name) => {
    if (!SHOTS) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' }).catch(() => null);
    if (s) writeFileSync(`${SHOTS}/${name}.png`, Buffer.from(s.data, 'base64'));
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const mouse = (d, type, x, y, extra = {}) => d.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1, ...extra });
// A visible text-layer word on screen, below the bar.
const WORD = `(() => { const s = [...document.querySelectorAll('.textlayer span span')].find((s) => { const r = s.getBoundingClientRect();
    return r.width > 20 && r.top > 80 && r.bottom < innerHeight - 40 && /^[A-Za-z]{3,}/.test(s.textContent)
        && document.elementFromPoint(r.x + 3, r.y + r.height / 2) === s; });
    if (!s) return null; const r = s.getBoundingClientRect(); return { t: s.textContent, x: r.x, y: r.y, w: r.width, h: r.height }; })()`;

async function desktop() {
    console.log('desktop, 1280 × 800, the reading view');
    const d = await Driver.launch({ reader: true });
    try {
        await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
        await d.boot(base);
        await d.openPage('htc/htc-pictures', { listed: true, timeout: 60000 });
        await d.waitFor(`document.querySelectorAll('.textlayer span span').length > 50`, { timeout: 30000, label: 'the text layer' });
        await sleep(800);
        await shot(d, 'desktop-read');

        // links
        const links = await d.eval(`[...document.querySelectorAll('a.proselink')].map((a) => a.getAttribute('href')).filter((h) => h.startsWith('#'))`);
        check('prose page links are <a href="#/page">', links.length > 2 && links.every((h) => h.startsWith('#/')), JSON.stringify(links.slice(0, 6)));
        const mod = await d.eval(`(() => { const a = [...document.querySelectorAll('a.proselink')].find((a) => a.getAttribute('href') === '#/htc-functions');
            if (!a) return null; const e = new MouseEvent('click', { bubbles: true, cancelable: true, metaKey: true, button: 0 }); a.dispatchEvent(e); return e.defaultPrevented; })()`);
        await sleep(500);
        check('a ⌘-click on a page link is left to the browser (a new tab)', mod === false && (await d.eval(`__lit.doc.name()`)) === 'nina/htc/htc-pictures', String(mod));
        await d.eval(`document.querySelector('.readbar .pgbtn').click()`);
        await d.waitFor(`!!document.querySelector('.pagemenu .pgrow')`, { timeout: 5000, label: 'picker rows' });
        const rows = await d.eval(`[...document.querySelectorAll('.pagemenu .pgrow:not(.new)')].slice(0, 6).map((r) => [r.tagName, r.getAttribute('href')])`);
        check('picker rows are <a href="#/page">', rows.length > 3 && rows.every(([t, h]) => t === 'A' && h?.startsWith('#/')), JSON.stringify(rows));
        await d.key('Escape');
        await sleep(300);

        // text selection
        // a word in a prose card, and one two lines further down
        const w = await d.eval(`(() => { const ok = (s) => { const r = s.getBoundingClientRect();
                return r.width > 20 && r.top > 80 && r.bottom < innerHeight - 40 && /^[A-Za-z]{3,}/.test(s.textContent) && document.elementFromPoint(r.x + 3, r.y + r.height / 2) === s; };
            for (const layer of document.querySelectorAll('.card .textlayer')) {
                const rows = [...layer.children].filter((e) => e.tagName === 'DIV');
                for (let i = 0; i + 2 < rows.length; i++) {
                    const a = [...rows[i].querySelectorAll('span span')].find(ok), b = [...rows[i + 2].querySelectorAll('span span')].reverse().find(ok);
                    if (a && b) { const ra = a.getBoundingClientRect(), rb = b.getBoundingClientRect();
                        return { t: a.textContent, x: ra.x, y: ra.y + ra.height / 2, ex: rb.x + rb.width - 2, ey: rb.y + rb.height / 2, et: b.textContent }; }
                }
            }
            return null; })()`);
        check('baked prose has a text layer word on screen', !!w, JSON.stringify(w));
        if (w) {
            await mouse(d, 'mouseMoved', w.x + 1, w.y);
            await mouse(d, 'mousePressed', w.x + 1, w.y);
            for (const k of [0.25, 0.5, 0.75, 1]) await mouse(d, 'mouseMoved', w.x + (w.ex - w.x) * k, w.y + (w.ey - w.y) * k, { buttons: 1 });
            await mouse(d, 'mouseReleased', w.ex, w.ey);
            await sleep(200);
            const sel = await d.eval(`getSelection().toString()`);
            await shot(d, 'desktop-select');
            check('a drag selects the words under it', sel.startsWith(w.t.trim()) && sel.trimEnd().endsWith(w.et.trim().replace(/[.,;:!?]+$/, '')), JSON.stringify(sel.slice(0, 200)));
            check('the selection keeps the page’s line breaks', sel.split('\n').length === 3, JSON.stringify(sel.slice(0, 200)));
            check('the selection takes nothing from the screen-reader twins or the chrome', sel.length < 600 && !/only people added|checks ok/.test(sel), JSON.stringify(sel.slice(0, 200)));
            await d.eval(`getSelection().removeAllRanges()`);
        }
        // a link dragged back onto the sheet makes no card
        const before = await d.eval(`__lit.cards.length`);
        const lk = await d.eval(`(() => { const a = [...document.querySelectorAll('a.proselink')].find((a) => { const r = a.getBoundingClientRect(); return r.width > 10 && r.top > 60 && r.bottom < innerHeight; });
            const r = a.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
        await mouse(d, 'mouseMoved', lk.x, lk.y);
        await mouse(d, 'mousePressed', lk.x, lk.y);
        for (const dy of [20, 60, 140, 260]) await mouse(d, 'mouseMoved', lk.x + 10, lk.y + dy, { buttons: 1 });
        await mouse(d, 'mouseReleased', lk.x + 10, lk.y + 260);
        await sleep(800);
        check('a link dragged onto the sheet makes no card', (await d.eval(`__lit.cards.length`)) === before, `${before} → ${await d.eval(`__lit.cards.length`)}`);

        // a canvas picture: an <img> mirror with its pixels
        const mir = await d.eval(`(() => { const m = [...document.querySelectorAll('.canvasmirror')].find((m) => { const r = m.getBoundingClientRect(); return r.width > 10 && r.top > 60 && r.bottom < innerHeight; });
            if (!m) return null; const r = m.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, hit: document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) === m }; })()`);
        check('a canvas picture has an <img> mirror on top', !!mir?.hit, JSON.stringify(mir));
        if (mir) {
            await mouse(d, 'mouseMoved', mir.x, mir.y);
            await sleep(100);
            const src = await d.eval(`(() => { const m = document.elementFromPoint(${mir.x}, ${mir.y}); return m?.tagName === 'IMG' ? m.src.slice(0, 22) : null; })()`);
            check('the mirror holds the picture’s pixels once the pointer is near', src === 'data:image/png;base64,', String(src));
        }

        // an image card: the <img> takes the pointer, a press still pans
        await d.openPage('mel/mel-photo', { listed: true, timeout: 60000 });
        await d.waitFor(`!!document.querySelector('.cardimg')`, { timeout: 20000, label: 'the image card' });
        await sleep(800);
        const im = await d.eval(`(() => { const m = [...document.querySelectorAll('.cardimg')].find((m) => { const r = m.getBoundingClientRect(); return r.width > 40 && r.top > 60 && r.bottom < innerHeight; });
            if (!m) return null; const r = m.getBoundingClientRect(); const x = r.x + r.width / 2, y = r.y + r.height / 2;
            return { x, y, hit: document.elementFromPoint(x, y) === m, pe: getComputedStyle(m).pointerEvents }; })()`);
        check('an image card is an <img> the pointer reaches (right-click "Save image")', !!im?.hit && im.pe === 'auto', JSON.stringify(im));
        if (im) {
            const p0 = await d.eval(`__lit.pan.slice()`);
            await mouse(d, 'mouseMoved', im.x, im.y);
            await mouse(d, 'mousePressed', im.x, im.y);
            for (const dx of [20, 50, 90]) await mouse(d, 'mouseMoved', im.x + dx, im.y, { buttons: 1 });
            await mouse(d, 'mouseReleased', im.x + 90, im.y);
            await sleep(200);
            const p1 = await d.eval(`__lit.pan.slice()`);
            check('a drag that starts on the image still pans the sheet', Math.abs(p1[0] - p0[0]) > 40, `${p0} → ${p1}`);
        }

        // ✎ Edit: the editing chrome is as it was
        await d.eval(`document.querySelector('.readbar .edit').click()`);
        await sleep(800);
        const ed = await d.eval(`(() => { const m = document.querySelector('.cardimg'); return { layers: document.querySelectorAll('.textlayer').length, pe: m && getComputedStyle(m).pointerEvents }; })()`);
        check('the editing chrome has no text layer and a pointer-transparent image', ed.layers === 0 && ed.pe === 'none', JSON.stringify(ed));
    } finally {
        await d.close?.();
    }
}

async function phone() {
    console.log('phone, 390 × 844, touch, the column');
    const d = await Driver.launch({ reader: true });
    try {
        await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
        await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
        await d.boot(base);
        await d.openPage('htc/htc-pictures', { listed: true, timeout: 60000 });
        await d.waitFor(`document.querySelectorAll('.textlayer span span').length > 50`, { timeout: 30000, label: 'the text layer' });
        await sleep(800);
        await shot(d, 'phone-read');
        const w = await d.eval(WORD);
        const hit = w ? await d.eval(`(() => { const e = document.elementFromPoint(${w.x + w.w / 2}, ${w.y + w.h / 2}); return { tag: e?.tagName, us: e && getComputedStyle(e).userSelect, ta: e && getComputedStyle(e).touchAction, inLayer: !!e?.closest('.textlayer') }; })()`) : null;
        check('a word in the column is a selectable span (long press selects)', !!hit?.inLayer && hit.us === 'text', JSON.stringify(hit));
        check('… that leaves a swipe to scroll the column', hit?.ta === 'auto', JSON.stringify(hit));
        const links = await d.eval(`[...document.querySelectorAll('a.proselink')].map((a) => a.getAttribute('href')).filter((h) => h.startsWith('#'))`);
        check('page links in the column are <a href="#/page">', links.length > 2 && links.every((h) => h.startsWith('#/')), JSON.stringify(links.slice(0, 4)));
        const mir = await d.eval(`[...document.querySelectorAll('.canvasmirror')].some((m) => getComputedStyle(m).pointerEvents === 'auto' && getComputedStyle(m).webkitTouchCallout !== 'none')`);
        check('canvas pictures offer a long-press image', mir);
    } finally {
        await d.close?.();
    }
}

try {
    await desktop();
    await phone();
} finally {
    await close?.();
}
console.log(ok ? 'reader: all ok' : 'reader: FAILURES');
process.exit(ok ? 0 : 1);
