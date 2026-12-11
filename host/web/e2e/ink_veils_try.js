// The rest of darkly's effects as filter layers. An animated veil keeps
// the engine asking for frames while it shows and stops asking when it
// holds still, the sharp zoom view leaves the screen to the live canvas
// while a veil shows, and a print takes one frame. Pixel sizes are page
// units: a pixelate print renders at a power-of-two scale with its blocks
// the size they have on screen, and each engine gets painting's brush and
// the aberration's offsets scaled. The curve editor is the S9 spline: a
// knot added and dragged in the panel is stored, and the curve the print
// applies is the curve the editor solved.
// r[verify ink.layer.veil] r[verify ink.layer.units] r[verify ink.layer.curves]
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
const SHOWN = `[...document.querySelectorAll(".inkdetail canvas")].filter(c => c.style.display === "block").length`;
// how often the engine asked for another frame over `ms`
const MORE = `const more = async (ms) => { const e = __lit.engine; const g = e.render.bind(e); let n = 0, m = 0; e.render = (t) => { const st = g(t); n++; if (st?.needsMore) m++; return st; }; await new Promise(r => setTimeout(r, ms)); e.render = g; return { n, m }; };`;
const CLEAR = `const doc = __lit.doc; for (const l of doc.layers()) if (l.kind === "filter") await __lit.inkLook.remove(l.id);`;
try {
    // a desktop window: the layer panel opens as a pop beside the stack
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await json(`
        await __lit.openPage("ink-veils-e2e"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        ${CLEAR}
        const layer = doc.layers().find((l) => l.id === "canvas")?.id ?? doc.layers()[0].id;
        __lit.activeLayer = layer;
        if (!doc.strokes().length) {
            // a black bar, and a mid-grey bar for the curve
            for (const [y, g] of [[400, 0], [800, 0.3]]) {
                const id = doc.page.beginStroke(layer, g, g, g, 1, 0.3, "Ink Pen", false);
                for (let i = 0; i <= 40; i++) doc.page.pushPoint(id, 200 + i * 25, y, 1, i * 16);
                doc.page.endStroke(id);
            }
        }
        doc.dirty(); __lit.syncCards(); __lit.pokeRemote();
        await new Promise(r => setTimeout(r, 1500));
        return 1;`);
    // -- an animated veil --
    const v = await json(`
        ${MORE}
        const before = await more(600);
        await __lit.inkLook.addFilter("rainy_glass");
        await new Promise(r => setTimeout(r, 400));
        const moving = await more(800);
        const fx = __lit.doc.layers().find((l) => l.kind === "filter");
        __lit.inkLook.look(fx.id, { params: { speed: 0 } });
        await new Promise(r => setTimeout(r, 400));
        const still = await more(800);
        __lit.inkLook.look(fx.id, { params: {} });
        return { before, moving, still, fx: fx.id };`);
    check('the engine asks for frames while a veil moves', v.moving.n > 10 && v.moving.m >= v.moving.n - 2, JSON.stringify(v));
    check('and stops asking when it holds still', v.still.m <= 2 && v.before.m <= 2, JSON.stringify(v));
    await json(`__lit.tool = "cursor"; __lit.setView(0, 0, 3); __lit.centerOn(500, 400); return 1`);
    await new Promise((r) => setTimeout(r, 1500));
    check('the sharp zoom view stays off while a veil shows', (await json(`return ${SHOWN}`)) === 0);
    const pr = await json(`const s = await __lit.printSheets(); return s.length && s[0].width;`);
    check('a page with a veil prints (one frame)', pr > 0, String(pr));
    await json(`${CLEAR} return 1`);
    check('without it the sharp view comes back', (await d.poll(SHOWN, (n) => n === 1, { timeout: 15000 })).ok);
    await json(`__lit.setView(0, 0, 0.6); __lit.centerOn(800, 600); return 1`);
    // -- sizes in page units --
    const u = await json(`
        const windowFilterParams = __lit.inkLook.fit;
        const win = { w: 1654, h: 2339 };
        const P = (pipe, p, k) => windowFilterParams(pipe, p, win, k, 1654, 2339);
        return {
            paint15: P("painting", { kernel_size: 4 }, 1.5),
            paint3: P("painting", { kernel_size: 4 }, 3),
            pix2: P("pixelate", { scale: 3 }, 2),
            pix3: P("pixelate", { scale: 3 }, 3),
            ab: P("chromatic_aberration", { aberrations: [{ offset: [4, 2], scale: 1, color: [1, 0, 0], blur: 1 }] }, 2),
        };`);
    check('painting\'s brush scales into the engine', u.paint15.params.kernel_size === 6 && u.paint15.exact && !u.paint3.exact, JSON.stringify(u));
    check('pixelate keeps its block at a power of two, not between', u.pix2.params.scale === 4 && u.pix2.exact && !u.pix3.exact, JSON.stringify(u));
    check('the aberration\'s offsets and blur scale', JSON.stringify(u.ab.params.aberrations[0].offset) === '[8,4]' && u.ab.params.aberrations[0].blur === 2, JSON.stringify(u.ab));
    const px = await json(`
        await __lit.inkLook.addFilter("pixelate");
        const fx = __lit.doc.layers().find((l) => l.filter === "pixelate");
        __lit.inkLook.look(fx.id, { params: { scale: 3 } });
        await new Promise(r => setTimeout(r, 300));
        const [s] = await __lit.printSheets();
        // 300 dpi is 1.5 px a unit, a pixelate print goes to 2: 8-unit blocks are 16 px
        const g = s.getContext("2d"), k = s.width / 1654;
        const bx = Math.floor((700 * k) / 16) * 16, by = Math.floor((400 * k) / 16) * 16;
        let flat = true;
        for (let b = 0; b < 6; b++) {
            const d0 = g.getImageData(bx + b * 16, by, 16, 16).data;
            for (let i = 0; i < d0.length; i += 4) if (Math.abs(d0[i] - d0[0]) > 3) flat = false;
        }
        return { k, flat };`);
    check('a pixelate print renders at a power-of-two scale', px.k === 2, JSON.stringify(px));
    check('its blocks are the size they are on screen', px.flat, JSON.stringify(px));
    await json(`${CLEAR} return 1`);
    // -- the curve editor --
    const c = await json(`
        await __lit.inkLook.addFilter("curves");
        await new Promise(r => setTimeout(r, 300));
        // the layer panel's own editor, open on screen (a closed pop keeps a hidden copy)
        const vis = () => [...document.querySelectorAll(".look .curve")].find((s) => s.getBoundingClientRect().width > 0);
        if (!vis()) document.querySelector('button[title^="layers —"]')?.click();
        for (let i = 0; i < 40 && !vis(); i++) await new Promise(r => setTimeout(r, 100));
        // let the pop finish opening before measuring it
        await new Promise(r => setTimeout(r, 700));
        const svg = vis();
        if (!svg) return { svg: false };
        const r = svg.getBoundingClientRect();
        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return { svg: true, x: r.left, y: r.top, w: r.width, hit: !!hit && svg.contains(hit), over: hit?.tagName };`);
    check('the curve editor shows for a curves layer', c.svg && c.hit, JSON.stringify(c));
    if (c.svg) {
        // double-click the middle of the diagonal to add a knot, then drag it down
        const PAD = 8,
            S = c.w;
        const at = (x, y) => [c.x + PAD + x * (S - 2 * PAD), c.y + S - PAD - y * (S - 2 * PAD)];
        const [mx, my] = at(0.5, 0.5);
        await d.mouse('mousePressed', mx, my, { clickCount: 1 });
        await d.mouse('mouseReleased', mx, my, { clickCount: 1 });
        await d.mouse('mousePressed', mx, my, { clickCount: 2 });
        await d.mouse('mouseReleased', mx, my, { clickCount: 2 });
        await new Promise((r) => setTimeout(r, 400));
        const [tx, ty] = at(0.5, 0.2);
        await d.mouse('mousePressed', mx, my);
        for (let i = 1; i <= 6; i++) {
            await d.mouse('mouseMoved', mx, my + ((ty - my) * i) / 6);
            await d.frames(1);
        }
        await d.mouse('mouseReleased', tx, ty);
        await new Promise((r) => setTimeout(r, 600));
        const k = await json(`
            const valueAt = __lit.inkLook.valueAt;
            const fx = __lit.doc.layers().find((l) => l.filter === "curves");
            const p = JSON.parse(fx.params);
            const knots = p.knots?.rgb;
            if (!knots) return { knots: null, params: fx.params, c: ${JSON.stringify(c)} };
            const s = await __lit.engine.api.splineSolve({ knots, closed: false });
            const want = valueAt(s.samples, 0.3);
            const [sheet] = await __lit.printSheets();
            const k = sheet.width / 1654;
            const got = sheet.getContext("2d").getImageData(Math.round(700 * k), Math.round(800 * k), 1, 1).data[0] / 255;
            const paper = sheet.getContext("2d").getImageData(Math.round(700 * k), Math.round(1200 * k), 1, 1).data[0] / 255;
            return { knots, curve: p.rgb?.length, want, got, paper };`);
        check('the added, dragged knot is stored in the layer', Array.isArray(k.knots) && k.knots.length === 3 && Math.abs(k.knots[1][1] - 0.2) < 0.05, JSON.stringify(k));
        check('darkly gets the curve sampled from the solve', k.curve === 33, JSON.stringify(k));
        check('the print applies the curve the editor shows', Math.abs(k.got - k.want) < 0.04 && k.paper > 0.97, JSON.stringify(k));
    }
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'ink veils: all passed' : 'ink veils: FAILED');
process.exit(ok ? 0 : 1);
