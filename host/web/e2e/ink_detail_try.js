// Ink at screen resolution: zoomed in on a 2x screen, a second darkly
// engine redraws the visible sheet at the screen's pixels and covers the
// live canvas there. The redraw lines up one pixel per screen pixel, its
// ink edges are sharper than the live canvas's stretched pixels, and it
// stays up while a pen draws: the stroke shows in it as it is drawn, and
// after the lift it keeps the stroke without a redraw. A view that
// doesn't magnify turns it off.
// r[verify ink.zoom.sharp]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const SHOWN = `[...document.querySelectorAll(".inkdetail canvas")].filter(c => c.style.display === "block")`;
const shown = () => json(`return ${SHOWN}.length`);
const waitShown = async (n) => (await d.poll(`${SHOWN}.length`, (v) => v === n, { timeout: 15000, interval: 50 })).ok;
// a plane point in viewport CSS px (the canvas sits under the toolbar)
const at = (x, y) => json(`const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); const p = __lit.p2s(${x}, ${y}); return [r.left + p[0], r.top + p[1]]`);
// the stroke's top edge in a screenshot of `clip`: per column, the first
// row past half ink. A stretched texel climbs a diagonal in steps as tall
// as the zoom, a redraw at screen pixels climbs one row at a time. `ink`
// counts the inked pixels.
async function edge(clip) {
    const shot = await d.send('Page.captureScreenshot', { format: 'png', clip: { ...clip, scale: 1 } });
    if (process.env.INK_DETAIL_SHOTS) (await import('node:fs')).writeFileSync(`${process.env.INK_DETAIL_SHOTS}/${Date.now()}.png`, Buffer.from(shot.data, 'base64'));
    return json(`
        const img = new Image(); img.src = "data:image/png;base64,${shot.data}"; await img.decode();
        const c = document.createElement("canvas"); c.width = img.width; c.height = img.height;
        const g = c.getContext("2d"); g.drawImage(img, 0, 0);
        const px = g.getImageData(0, 0, c.width, c.height).data;
        let ink = 0, step = 0, prev = -1;
        for (let i = 0; i < px.length; i += 4) if (px[i] < 128) ink++;
        for (let x = 0; x < c.width; x++) {
            let y = 0;
            while (y < c.height && px[(y * c.width + x) * 4] >= 128) y++;
            if (y > 0 && y < c.height && prev > 0) step = Math.max(step, Math.abs(y - prev));
            prev = y > 0 && y < c.height ? y : -1;
        }
        return { ink, step };`);
}
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1000, height: 800, deviceScaleFactor: 2, mobile: false });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await json(`
        await __lit.openPage("ink-detail-e2e"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        const doc = __lit.doc, layer = doc.layers()[0]?.id ?? "ink";
        if (!doc.strokes().length) {
            const id = doc.page.beginStroke(layer, 0.1, 0.1, 0.12, 1, 0.04, "Ink Pen", false);
            for (let i = 0; i <= 20; i++) doc.page.pushPoint(id, 300 + i * 20, 300 + i * 9, 0.6, i * 16);
            doc.page.endStroke(id);
        }
        doc.dirty(); __lit.syncCards(); __lit.pokeRemote();
        await new Promise(r => setTimeout(r, 1500));
        __lit.tool = "cursor";
        __lit.setView(0, 0, 3); __lit.centerOn(500, 390);
        return 1;`);
    // shown, and drawn at this view (not an older one riding the zoom)
    const fresh = `(() => { const c = ${SHOWN}[0]; return !!c && Math.abs(c.width - parseFloat(c.style.width) * __lit.zoom) < 1; })()`;
    check('zoomed in, the redraw shows', (await d.poll(fresh, Boolean, { timeout: 15000 })).ok);
    const geo = await json(`
        const c = ${SHOWN}[0];
        return { w: c.width, h: c.height, cssW: parseFloat(c.style.width), cssH: parseFloat(c.style.height), zoom: __lit.zoom };`);
    check('one redraw pixel per screen pixel', Math.abs(geo.w - geo.cssW * geo.zoom) < 1 && Math.abs(geo.h - geo.cssH * geo.zoom) < 1, JSON.stringify(geo));
    // let any settle still drawing finish: the same canvas, unchanged, for
    // half a second (a pen going down mid-redraw stands the overlay down)
    const sig = `JSON.stringify([...document.querySelectorAll(".inkdetail canvas")].map(c => [c.style.display, c.style.left, c.width]))`;
    for (let i = 0, last = ''; i < 40; i++) {
        const now = await d.eval(sig, true);
        if (now === last && now.includes('block')) break;
        last = now;
        await new Promise((r) => setTimeout(r, 500));
    }
    // the stroke's middle, in CSS px
    const mid = await at(500, 390);
    const clip = { x: mid[0] - 120, y: mid[1] - 70, width: 240, height: 140 };
    const sharp = await edge(clip);
    await ev(`document.querySelector(".inkdetail").style.visibility = "hidden"`);
    await d.frames(3);
    const soft = await edge(clip);
    await ev(`document.querySelector(".inkdetail").style.visibility = ""`);
    check('the redraw covers the same ink', sharp.ink > 2000 && Math.abs(sharp.ink - soft.ink) < 0.15 * soft.ink, JSON.stringify({ sharp, soft }));
    check('its edges climb in single pixels, the live canvas in steps', sharp.step <= 2 && soft.step >= 3, JSON.stringify({ sharp, soft }));
    // the redraw stays while the pen draws, and the stroke shows in it
    const inkAt = (x, y) => json(`
        const c = ${SHOWN}[0]; if (!c) return null;
        const k = __lit.zoom, cx = parseFloat(c.style.left), cy = parseFloat(c.style.top);
        const px = c.getContext("2d").getImageData(Math.round((${x} - cx) * k), Math.round((${y} - cy) * k), 1, 1).data;
        return px[0] < 80;`);
    const up = await waitShown(1);
    const before = await json(`return ${SHOWN}[0]?.style.left ?? null`);
    if (!up) console.log('  (no redraw shown before the pen)', JSON.stringify(await json(`return [...document.querySelectorAll(".inkdetail canvas")].map(c => [c.style.display, c.width, c.height])`)));
    await json(`__lit.tool = "draw"; return 1`);
    const p0 = await at(380, 520);
    await d.mouse('mousePressed', p0[0], p0[1]);
    check('a pen going down leaves the redraw up', (await shown()) === 1);
    for (let i = 1; i <= 8; i++) {
        await d.mouse('mouseMoved', p0[0] + i * 20, p0[1]);
        await d.frames(1);
    }
    await d.frames(3);
    check('the stroke shows in it while the pen moves', (await inkAt(420, 520)) === true);
    await d.mouse('mouseReleased', p0[0] + 160, p0[1]);
    await new Promise((r) => setTimeout(r, 600));
    check('after the lift it keeps the stroke, still up', (await shown()) === 1 && (await inkAt(420, 520)) === true);
    check('without a redraw', (await json(`return ${SHOWN}[0]?.style.left ?? null`)) === before);
    await json(`__lit.tool = "cursor"; __lit.setView(0, 0, 0.5); return 1`);
    check('a view that does not magnify turns it off', await waitShown(0));
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'ink detail: all passed' : 'ink detail: FAILED');
process.exit(ok ? 0 : 1);
