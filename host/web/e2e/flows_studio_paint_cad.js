// Studio desk flows, driven the way a person drives them.
//
// 1. Studio opens light under a light system theme, with no WebGPU
//    banner when the browser has WebGL2.
// 2. Brushes: Ink Pen, Pencil and Rough Watercolor (all picked from the
//    brush popover) each lay ink; the eraser takes ink away; Undo and
//    Redo step a stroke back and forth. Every check is a pixel count.
// 3. Fill: a tap inside a closed square floods it with the ink colour.
//    Magic Wand (engine `selectMagicWand`, no control in the UI yet)
//    selects the filled square, and a brush stroke across its edge
//    paints only inside it.
// 4. The Layers drawer: add a layer, hide and show the ink layer, set its
//    opacity with the slider, pick a blend mode, and drag a row to
//    reorder the stack.
// 5. Theme sync: Settings → Dark turns the Studio chrome dark, Light
//    turns it back.
// 6. A CAD card renders its part, a scrub of a dimension rebuilds it, and
//    the step and stl chips export.
//
// Run: LIT_BASE=http://127.0.0.1:PORT/ node e2e/flows_studio_paint_cad.js
import { startApp, ev, sleep, reporter, realErrors, clickDesk, clickMode, shot } from './flows_lib.js';

const R = reporter('flows_studio_paint_cad');
const PAGE = `zz-flows-studio-${Date.now().toString(36)}`;
const app = await startApp({});
const d = app.d;

// Ink in a screen box: pixels that are not the light paper. Returns the
// count and the mean colour of those pixels.
async function inkIn([x, y, w, h]) {
    await d.frames(3);
    const s = await d.send('Page.captureScreenshot', { format: 'png', clip: { x, y, width: w, height: h, scale: 1 } });
    return ev(
        d,
        `(async () => {
            const img = new Image(); img.src = 'data:image/png;base64,${s.data}'; await img.decode();
            const c = document.createElement('canvas'); c.width = img.width; c.height = img.height;
            const g = c.getContext('2d'); g.drawImage(img, 0, 0);
            const p = g.getImageData(0, 0, c.width, c.height).data;
            let n = 0, r = 0, gg = 0, b = 0;
            for (let i = 0; i < p.length; i += 4) {
                const lum = 0.299 * p[i] + 0.587 * p[i + 1] + 0.114 * p[i + 2];
                const sat = Math.max(p[i], p[i + 1], p[i + 2]) - Math.min(p[i], p[i + 1], p[i + 2]);
                if (lum < 232 || sat > 28) { n++; r += p[i]; gg += p[i + 1]; b += p[i + 2]; }
            }
            return { n, rgb: n ? [Math.round(r / n), Math.round(gg / n), Math.round(b / n)] : null };
        })()`,
    );
}

// A zig-zag scribble filling most of a box.
function scribble([x, y, w, h], rows = 4) {
    const pts = [];
    for (let i = 0; i <= rows; i++) {
        const yy = y + 10 + ((h - 20) * i) / rows;
        const xs = i % 2 ? [x + w - 10, x + 10] : [x + 10, x + w - 10];
        for (let k = 0; k <= 12; k++) pts.push([xs[0] + ((xs[1] - xs[0]) * k) / 12, yy]);
    }
    return pts;
}

function squarePath([x, y, w, h]) {
    const c = [[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]];
    const pts = [];
    for (let i = 1; i < c.length; i++) for (let k = 0; k < 12; k++) pts.push([c[i - 1][0] + ((c[i][0] - c[i - 1][0]) * k) / 12, c[i - 1][1] + ((c[i][1] - c[i - 1][1]) * k) / 12]);
    pts.push(c[4]);
    return pts;
}

const strokes = () => ev(d, `__lit.doc.strokes().length`);
async function draw(pts) {
    const n0 = await strokes();
    await d.stroke(pts, { stepMs: 6 });
    await d.waitFor(`__lit.doc.strokes().length > ${n0}`, { timeout: 8000, label: 'stroke stored' });
    await sleep(250);
}

const popoverOpen = () => ev(d, `!!document.querySelector('.st-pop[aria-label="Brush settings"]')`);
async function chooseBrush(name) {
    if (!(await ev(d, `document.querySelector('.st-pill [aria-label=Brush]')?.getAttribute('aria-pressed') === 'true'`)))
        await d.clickQuery(`document.querySelector('.st-pill [aria-label=Brush]')`);
    if (!(await popoverOpen())) await d.clickQuery(`document.querySelector('.st-pill [aria-label=Brush]')`);
    await d.waitFor(`!!document.querySelector('.st-pop[aria-label="Brush settings"]')`, { timeout: 3000, label: 'brush popover' });
    await d.clickQuery(`[...document.querySelectorAll('.st-brush-chip')].find((b) => b.textContent.trim() === ${JSON.stringify(name)})`);
    await d.waitFor(`document.querySelector('.st-pop-head span')?.textContent.trim() === ${JSON.stringify('Brush: ' + name)}`, { timeout: 3000, label: `brush ${name}` });
    await d.clickQuery(`document.querySelector('.st-pop-x')`);
    await d.waitFor(`!document.querySelector('.st-pop[aria-label="Brush settings"]')`, { timeout: 3000, label: 'popover closed' });
}

const layer = (id) => ev(d, `JSON.stringify(__lit.layers.find((l) => l.id === ${JSON.stringify(id)}) ?? null)`).then(JSON.parse);
const rowSel = (id) => `document.querySelector('[data-testid=layers-panel] .lp-main[data-layer-row="${id}"]')`;
const rowAct = (id, label) => `document.querySelector('[data-testid=layers-panel] .lp-main[data-layer-row="${id}"]')?.closest('.lp-card')?.querySelector('[aria-label="${label}"]')`;

try {
    await d.openPage(PAGE, { timeout: 30000 });
    await ev(d, `(() => { for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); })()`);
    await clickMode(d, 'edit');
    await clickDesk(d, 'studio');
    await d.waitFor(`!!document.querySelector('[data-testid=studio-tool-pill]')`, { timeout: 8000, label: 'studio pill' });
    // Close the layers drawer for the brush checks; it opens again below.
    if (await ev(d, `!!document.querySelector('[data-testid=studio-layers-drawer]')`)) await d.clickQuery(`document.querySelector('[data-testid=studio-layers-toggle]')`);
    await sleep(400);

    // ---------------------------------------------------------------
    R.section('light studio');
    const look = await ev(
        d,
        `(() => {
            const pill = document.querySelector('[data-testid=studio-tool-pill]');
            const lum = (c) => { const m = c.match(/\\d+(\\.\\d+)?/g).map(Number); return 0.299 * m[0] + 0.587 * m[1] + 0.114 * m[2]; };
            return { dark: pill.classList.contains('st-dark'), pill: lum(getComputedStyle(pill).backgroundColor), theme: document.documentElement.dataset.theme ?? '', gl2: !!document.createElement('canvas').getContext('webgl2') };
        })()`,
    );
    R.ok('Studio opens light under a light system theme', !look.dark && look.pill > 200, look);
    const banners = await ev(d, `[...document.querySelectorAll('body *')].filter((e) => e.children.length === 0 && /WebGPU/i.test(e.textContent) && e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden').map((e) => e.textContent.trim().slice(0, 80))`);
    R.ok('with WebGL2 present no WebGPU banner shows', look.gl2 && banners.length === 0, { gl2: look.gl2, banners });
    const pillTools = await ev(d, `[...document.querySelectorAll('[data-testid=studio-tool-pill] [aria-label]')].map((b) => b.getAttribute('aria-label'))`);
    for (const t of ['Cursor', 'Brush', 'Eraser', 'Fill', 'Lasso', 'Move', 'Transform', 'Symmetry', 'Ink color']) R.ok(`the tool pill has ${t}`, pillTools.includes(t), pillTools);

    // Boxes on the sheet, clear of the pill (left) and the drawer (right).
    const BOX = { a: [330, 330, 200, 110], b: [580, 330, 200, 110], c: [830, 330, 200, 110], d: [330, 520, 170, 140], wand: [580, 520, 170, 140] };
    for (const [k, b] of Object.entries(BOX)) {
        const i = await inkIn(b);
        if (i.n > 30) R.info(`box ${k} starts with ${i.n} ink px`);
    }

    // ---------------------------------------------------------------
    R.section('brushes');
    await chooseBrush('Ink Pen');
    const blank = (await inkIn(BOX.a)).n;
    await draw(scribble(BOX.a));
    const inkA = (await inkIn(BOX.a)).n;
    R.ok('Ink Pen lays ink', inkA > blank + 400, { blank, inkA });

    // The brush popover lists every group, Wet Media among them.
    await d.clickQuery(`document.querySelector('.st-pill [aria-label=Brush]')`);
    await d.waitFor(`!!document.querySelector('.st-pop[aria-label="Brush settings"]')`, { timeout: 3000, label: 'brush popover' });
    const heads = await ev(d, `[...document.querySelectorAll('.st-brush-head')].map((h) => h.textContent.trim())`);
    R.ok('the brush popover lists every brush group', ['Basic', 'Dry Media', 'Wet Media', 'Dither', 'Effects', 'Misc'].every((g) => heads.includes(g)), heads);
    const clip = await ev(d, `(() => { const r = document.querySelector('.st-pop').getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight && r.left >= 0 && r.right <= innerWidth; })()`);
    R.ok('the brush popover fits in the window', clip);
    await d.clickQuery(`document.querySelector('.st-pop-x')`);

    await chooseBrush('Pencil');
    const b0 = (await inkIn(BOX.b)).n;
    await draw(scribble(BOX.b));
    const inkB = await inkIn(BOX.b);
    R.ok('Pencil lays ink', inkB.n > b0 + 150, { b0, inkB });

    await chooseBrush('Rough Watercolor');
    const c0 = (await inkIn(BOX.c)).n;
    await draw(scribble(BOX.c));
    const inkC = await inkIn(BOX.c);
    R.ok('Rough Watercolor lays ink', inkC.n > c0 + 400, { c0, inkC });
    R.ok('three brushes leave three different marks', new Set([inkA, inkB.n, inkC.n]).size === 3, { inkA, inkB: inkB.n, inkC: inkC.n });

    await d.clickQuery(`document.querySelector('.st-pill [aria-label=Eraser]')`);
    R.ok('Eraser is the pressed tool', await ev(d, `document.querySelector('.st-pill [aria-label=Eraser]').getAttribute('aria-pressed') === 'true'`));
    await draw(scribble(BOX.a, 8));
    const erased = (await inkIn(BOX.a)).n;
    R.ok('the eraser takes ink away', erased < inkA * 0.6, { inkA, erased });

    await d.clickQuery(`document.querySelector('.deskbar [aria-label=Undo]')`);
    await sleep(500);
    const undone = (await inkIn(BOX.a)).n;
    R.ok('Undo brings the erased ink back', undone > inkA * 0.85, { inkA, undone });
    await d.clickQuery(`document.querySelector('.deskbar [aria-label=Redo]')`);
    await sleep(500);
    const redone = (await inkIn(BOX.a)).n;
    R.ok('Redo erases it again', redone < inkA * 0.6, { inkA, redone });

    // ---------------------------------------------------------------
    R.section('fill and magic wand');
    await chooseBrush('Ink Pen');
    await draw(squarePath(BOX.d));
    const inner = [BOX.d[0] + 30, BOX.d[1] + 30, BOX.d[2] - 60, BOX.d[3] - 60];
    const beforeFill = (await inkIn(inner)).n;
    await d.clickQuery(`document.querySelector('.st-pill [aria-label=Fill]')`);
    R.ok('Fill is the pressed tool', await ev(d, `document.querySelector('.st-pill [aria-label=Fill]').getAttribute('aria-pressed') === 'true'`));
    const cx = BOX.d[0] + BOX.d[2] / 2, cy = BOX.d[1] + BOX.d[3] / 2;
    await d.click(cx, cy);
    let filled = null;
    for (let i = 0; i < 30; i++) {
        filled = await inkIn(inner);
        if (filled.n > (inner[2] * inner[3]) * 0.8) break;
        await sleep(200);
    }
    R.ok('a Fill tap floods the closed square', beforeFill < 50 && filled.n > inner[2] * inner[3] * 0.8, { beforeFill, filled, area: inner[2] * inner[3] });
    const outside = (await inkIn([BOX.d[0] + BOX.d[2] + 12, BOX.d[1], 40, BOX.d[3]])).n;
    R.ok('the fill stays inside the square', outside < 30, outside);

    // Magic Wand: select the filled square on the ink layer's engine
    // raster, then a stroke across its right edge paints only inside.
    const wand = await ev(
        d,
        `(async () => {
            const e = __lit.engine, api = e.api;
            const id = __lit.doc.engineLayers.get('canvas');
            const [px, py] = __lit.s2p(${cx}, ${cy});
            api.selectMagicWand({ id, seed_canvas: { x: px, y: py }, tolerance: 24, mode: 'replace' });
            return { id, px, py };
        })()`,
    );
    R.info(`wand on engine layer ${wand.id} at plane ${wand.px.toFixed(0)},${wand.py.toFixed(0)}`);
    await d.clickQuery(`document.querySelector('.st-pill [aria-label=Brush]')`);
    await d.waitFor(`document.querySelector('.st-pill [aria-label=Brush]').getAttribute('aria-pressed') === 'true'`, { timeout: 3000 });
    if (await popoverOpen()) await d.clickQuery(`document.querySelector('.st-pop-x')`);
    const right = [BOX.d[0] + BOX.d[2] + 16, BOX.d[1] + 20, 60, BOX.d[3] - 40];
    const rightBefore = (await inkIn(right)).n;
    await draw([[cx, cy], ...Array.from({ length: 16 }, (_, i) => [cx + ((BOX.d[2] / 2 + 70) * (i + 1)) / 16, cy])]);
    const rightAfter = (await inkIn(right)).n;
    R.ok('with a wand selection a stroke paints only inside it', rightAfter - rightBefore < 30, { rightBefore, rightAfter });
    await ev(d, `__lit.engine.api.clearSelection()`);
    await draw([[right[0] + 5, cy - 20], [right[0] + 40, cy - 20], [right[0] + 40, cy + 20]]);
    const rightFree = (await inkIn(right)).n;
    R.ok('after clearing the selection the brush paints there again', rightFree - rightAfter > 40, { rightAfter, rightFree });

    // ---------------------------------------------------------------
    R.section('layers');
    await d.clickQuery(`document.querySelector('[data-testid=studio-layers-toggle]')`);
    await d.waitFor(`!!document.querySelector('[data-testid=studio-layers-drawer] [data-testid=layers-panel]')`, { timeout: 5000, label: 'layers drawer' });
    const activeRow = () => ev(d, `document.querySelector('[data-testid=layers-panel] .lp-main.active')?.dataset.layerRow ?? null`);
    const inkLayer = (await activeRow()) ?? 'canvas';
    const n0 = await ev(d, `__lit.layers.length`);
    await d.clickQuery(`document.querySelector('[data-testid=layers-panel] [aria-label="Add layer"]')`);
    await d.waitFor(`__lit.layers.length === ${n0 + 1}`, { timeout: 5000, label: 'layer added' });
    R.ok('Add layer adds a layer', true);
    await d.waitFor(`(document.querySelector('[data-testid=layers-panel] .lp-main.active')?.dataset.layerRow ?? null) !== ${JSON.stringify(inkLayer)}`, { timeout: 4000, label: 'new layer active' }).catch(() => {});
    const added = await activeRow();
    R.ok('the new layer becomes the active layer', added && added !== inkLayer, { added, inkLayer });
    R.ok('the new layer has a row in the drawer', await ev(d, `!!${rowSel(added)}`));

    // Hide and show the ink layer.
    const shownInk = (await inkIn(BOX.c)).n;
    await d.clickQuery(rowAct(inkLayer, 'Hide layer'));
    await d.waitFor(`__lit.layers.find((l) => l.id === ${JSON.stringify(inkLayer)})?.visible === false`, { timeout: 4000, label: 'layer hidden' });
    const hiddenInk = (await inkIn(BOX.c)).n;
    R.ok('hiding the ink layer hides its ink', hiddenInk < shownInk * 0.2, { shownInk, hiddenInk });
    await d.clickQuery(rowAct(inkLayer, 'Show layer'));
    await d.waitFor(`__lit.layers.find((l) => l.id === ${JSON.stringify(inkLayer)})?.visible !== false`, { timeout: 4000, label: 'layer shown' });
    const backInk = (await inkIn(BOX.c)).n;
    R.ok('showing it brings the ink back', backInk > shownInk * 0.9, { shownInk, backInk });

    // Opacity: select the ink layer's row, then press the slider at 40%.
    await d.clickQuery(rowSel(inkLayer));
    await d.waitFor(`document.querySelector('[data-testid=layers-panel] .lp-main.active')?.dataset.layerRow === ${JSON.stringify(inkLayer)}`, { timeout: 3000, label: 'ink layer active' });
    const full = await inkIn(BOX.d);
    const sl = await ev(d, `(() => { const r = document.querySelector('[data-testid=layers-panel] [aria-label="Layer opacity"]').getBoundingClientRect(); return [r.left, r.top + r.height / 2, r.width]; })()`);
    await d.click(sl[0] + sl[2] * 0.4, sl[1]);
    await d.waitFor(`(__lit.layers.find((l) => l.id === ${JSON.stringify(inkLayer)})?.opacity ?? 1) < 0.6`, { timeout: 4000, label: 'opacity lowered' });
    const op = (await layer(inkLayer)).opacity;
    const faded = await inkIn(BOX.d);
    const lum = (c) => (c ? 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2] : 0);
    R.ok('the opacity slider sets the layer opacity', op > 0.25 && op < 0.6, op);
    R.ok('a lower opacity paints the ink lighter', lum(faded.rgb) > lum(full.rgb) + 15, { full: full.rgb, faded: faded.rgb });
    await d.click(sl[0] + sl[2] - 1, sl[1]);
    await d.waitFor(`(__lit.layers.find((l) => l.id === ${JSON.stringify(inkLayer)})?.opacity ?? 0) > 0.95`, { timeout: 4000, label: 'opacity restored' });

    // Blend mode: press the select, one type-ahead key, then Enter. In
    // Chrome the press opens the list, and a key there only moves the
    // highlight until Enter picks it, as for a person.
    await d.clickQuery(`document.querySelector('[data-testid=layers-panel] [aria-label="Blend mode"]')`);
    await d.key('m');
    await d.key('Enter');
    await d.waitFor(`__lit.layers.find((l) => l.id === ${JSON.stringify(inkLayer)})?.blend !== 'normal'`, { timeout: 4000, label: 'blend changed' });
    const blend = (await layer(inkLayer)).blend;
    R.ok('the blend select sets the layer blend', /^m/i.test(blend), blend);
    R.ok('the layer row reports the blend', await ev(d, `(${rowSel(inkLayer)})?.textContent.toLowerCase().includes(${JSON.stringify(blend.toLowerCase())})`), await ev(d, `(${rowSel(inkLayer)})?.textContent.trim()`));
    // Chrome joins type-ahead keys less than a second apart into one
    // search ("mn" matches nothing), so the second pick waits it out.
    await sleep(1100);
    await d.clickQuery(`document.querySelector('[data-testid=layers-panel] [aria-label="Blend mode"]')`);
    await d.key('n');
    await d.key('Enter');
    await d.waitFor(`__lit.layers.find((l) => l.id === ${JSON.stringify(inkLayer)})?.blend === 'normal'`, { timeout: 4000, label: 'blend normal' });

    // Reorder from the keyboard: Alt+Down on the new layer's row moves it
    // one step down the stack, Alt+Up moves it back. (A row drag is
    // HTML5 drag and drop, which headless Chrome does not start from
    // CDP mouse input, so the keyboard path is the one under test.)
    const panelOrder = () => ev(d, `[...document.querySelectorAll('[data-testid=layers-panel] .lp-main[data-layer-row]')].map((b) => b.dataset.layerRow)`);
    const order0 = await panelOrder();
    await d.clickQuery(rowSel(added));
    await d.waitFor(`document.activeElement?.dataset?.layerRow === ${JSON.stringify(added)}`, { timeout: 3000, label: 'row focused' });
    await d.key('ArrowDown', { modifiers: 1 /* alt */ });
    await d.waitFor(`JSON.stringify([...document.querySelectorAll('[data-testid=layers-panel] .lp-main[data-layer-row]')].map((b) => b.dataset.layerRow)) !== ${JSON.stringify(JSON.stringify(order0))}`, { timeout: 4000, label: 'stack reordered' }).catch(() => {});
    const order1 = await panelOrder();
    R.ok('Alt+Down on a layer row moves it down the stack', order1.indexOf(added) === order0.indexOf(added) + 1, { order0, order1 });
    await sleep(150);
    R.ok('the moved row keeps keyboard focus', await ev(d, `document.activeElement?.dataset?.layerRow === ${JSON.stringify(added)}`));
    await d.key('ArrowUp', { modifiers: 1 });
    await d.waitFor(`JSON.stringify([...document.querySelectorAll('[data-testid=layers-panel] .lp-main[data-layer-row]')].map((b) => b.dataset.layerRow)) === ${JSON.stringify(JSON.stringify(order0))}`, { timeout: 4000, label: 'stack restored' }).catch(() => {});
    R.ok('Alt+Up moves it back', JSON.stringify(await panelOrder()) === JSON.stringify(order0), await panelOrder());

    // ---------------------------------------------------------------
    R.section('theme sync');
    await d.clickQuery(`document.querySelector('[data-testid=settings-btn]')`);
    await d.waitFor(`!!document.querySelector('[data-testid=settings-drawer]')`, { timeout: 4000, label: 'settings open' });
    await d.clickQuery(`[...document.querySelectorAll('[data-testid=settings-drawer] [role=radiogroup][aria-label=Theme] [role=radio]')].find((b) => b.textContent.trim() === 'Dark')`);
    await d.waitFor(`document.querySelector('[data-testid=studio-tool-pill]')?.classList.contains('st-dark')`, { timeout: 4000, label: 'studio dark' });
    const darkLook = await ev(d, `(() => { const lum = (c) => { const m = c.match(/\\d+(\\.\\d+)?/g).map(Number); return 0.299 * m[0] + 0.587 * m[1] + 0.114 * m[2]; }; return { pill: lum(getComputedStyle(document.querySelector('[data-testid=studio-tool-pill]')).backgroundColor), bar: lum(getComputedStyle(document.querySelector('.deskbar')).backgroundColor), drawer: document.querySelector('[data-testid=studio-layers-drawer]')?.classList.contains('st-dark') }; })()`);
    R.ok('Dark turns the Studio pill and header dark', darkLook.pill < 80 && darkLook.bar < 80, darkLook);
    R.ok('Dark turns the layers drawer dark', darkLook.drawer === true, darkLook);
    await d.clickQuery(`[...document.querySelectorAll('[data-testid=settings-drawer] [role=radiogroup][aria-label=Theme] [role=radio]')].find((b) => b.textContent.trim() === 'Light')`);
    await d.waitFor(`!document.querySelector('[data-testid=studio-tool-pill]')?.classList.contains('st-dark')`, { timeout: 4000, label: 'studio light' });
    R.ok('Light turns it back', true);
    await d.clickQuery(`document.querySelector('[data-testid=settings-drawer] [aria-label="Close settings"]')`);

    // ---------------------------------------------------------------
    R.section('cad card');
    await d.clickQuery(`document.querySelector('[data-testid=studio-layers-toggle]')`);
    const cad = await ev(
        d,
        `(() => {
            const id = __lit.doc.addCard(1200, 200, 360, 'cad', 'bracket\\ncad-name bracket\\ncad-gen cad::rbox(40mm, 30mm, 6mm, 2mm)!\\n');
            __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.();
            __lit.centerOn(1380, 380);
            return id;
        })()`,
    );
    const frame = `document.querySelector('.card[data-card-id="${cad}"] .modelframe')`;
    await d.waitFor(`!!(${frame})?.querySelector('canvas') && !(${frame})?.querySelector('.modelcap')`, { timeout: 90000, label: 'cad part mounted' });
    const litPx = async () => {
        await ev(d, `(() => { window.__pix = null; requestAnimationFrame(() => requestAnimationFrame(() => {
            const cv = (${frame})?.querySelector('canvas'); if (!cv) { window.__pix = -1; return; }
            const gl = cv.getContext('webgl2') || cv.getContext('webgl'); const w = gl.drawingBufferWidth, h = gl.drawingBufferHeight;
            const px = new Uint8Array(96 * 96 * 4); gl.readPixels((w / 2 - 48) | 0, (h / 2 - 48) | 0, 96, 96, gl.RGBA, gl.UNSIGNED_BYTE, px);
            let lit = 0; for (let i = 3; i < px.length; i += 4) if (px[i] > 8) lit++; window.__pix = lit; })); })()`);
        return d.waitFor(`window.__pix !== null && window.__pix`, { timeout: 8000, label: 'cad pixels' }).catch(() => 0);
    };
    const lit0 = await litPx();
    R.ok('the CAD card renders its part', lit0 > 300, lit0);

    // Scrub the 40mm width: open the card's source, press on the
    // number and drag right.
    // Studio is for paint; a card's source is edited in the IDE desk.
    await clickDesk(d, 'ide');
    // The part's face is a turntable that takes the pointer; the IDE
    // outline entry opens the card's text.
    const entry = `[...document.querySelectorAll('[data-testid=ide-outline] .ide-item')].find((b) => /bracket/.test(b.textContent))`;
    await d.waitFor(`!!(${entry})`, { timeout: 6000, label: 'outline entry for the part' });
    await d.clickQuery(entry);
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${cad}"] .cm-content')`, { timeout: 6000, label: 'cad source open' }).catch(() => {});
    const lit40 = await ev(
        d,
        `(() => {
            for (const line of document.querySelectorAll('.card[data-card-id="${cad}"] .cm-line')) {
                const walk = document.createTreeWalker(line, NodeFilter.SHOW_TEXT); let n;
                while ((n = walk.nextNode())) { const i = n.textContent.indexOf('40'); if (i < 0) continue;
                    const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + 2); const b = r.getBoundingClientRect();
                    return [b.left + b.width / 2, b.top + b.height / 2]; }
            }
            return null;
        })()`,
    );
    R.ok('the CAD card source shows its dimensions', !!lit40, lit40);
    if (lit40) {
        await d.mouse('mousePressed', lit40[0], lit40[1]);
        for (let dx = 4; dx <= 60; dx += 4) await d.mouse('mouseMoved', lit40[0] + dx, lit40[1]);
        await d.mouse('mouseReleased', lit40[0] + 60, lit40[1]);
        await sleep(400);
    }
    const scrubbed = await ev(d, `__lit.cards.find((c) => c.id === ${JSON.stringify(cad)})?.text ?? ''`);
    const w1 = Number(/rbox\((\d+(?:\.\d+)?)mm/.exec(scrubbed)?.[1]);
    R.ok('a scrub changes the width', w1 > 40, scrubbed.split('\n')[2]);
    await d.key('Escape');
    await clickDesk(d, 'studio');
    await d.waitFor(`!!(${frame})?.querySelector('canvas') && !(${frame})?.querySelector('.modelcap')`, { timeout: 60000, label: 'cad part rebuilt' });
    const lit1 = await litPx();
    R.ok('the rebuilt part renders', lit1 > 300, lit1);

    for (const fmt of ['step', 'stl']) {
        await d.clickQuery(`(${frame})?.querySelector('.cadstep${fmt === 'stl' ? '.cadstl' : ':not(.cadstl)'}')`);
        await d.waitFor(`/bracket\\.${fmt} downloaded|${fmt.toUpperCase()} export failed/.test(__lit.status ?? '')`, { timeout: 60000, label: `${fmt} export` }).catch(() => {});
        const st = await ev(d, `__lit.status ?? ''`);
        R.ok(`the ${fmt} chip exports bracket.${fmt}`, new RegExp(`bracket\\.${fmt} downloaded`).test(st), st);
    }

    // ---------------------------------------------------------------
    R.section('errors');
    const errs = realErrors(d.consoleErrors);
    R.ok('no console errors', errs.length === 0, errs.slice(0, 5));
    R.ok('no uncaught exceptions', d.uncaughtExceptions.length === 0, d.uncaughtExceptions.map((e) => e.desc.slice(0, 160)));
} catch (e) {
    R.ok('suite ran to the end', false, String(e?.stack ?? e).slice(0, 600));
    R.info(`screenshot: ${await shot(d, 'flows_studio_fail').catch(() => '-')}`);
} finally {
    await app.close();
}
process.exit(R.finish());
