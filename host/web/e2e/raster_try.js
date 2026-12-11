/** `Img::Raster` in the browser, on the pages that ship it. The pixels
 *  are computed in Nina (`fields/raster`: two colour ramps, a disc with
 *  clear corners, a slice of a solid's distance field; `fields/sdf`: the
 *  sphere-traced relief), and this reads them back off the picture's
 *  canvas.
 *
 *  (1) The lesson compiles and its checks pass. (2) Row 0 is the bottom
 *  row and a pixel shows the colour its int names. (3) The theme does not
 *  recolour the pixels. (4) A raster's pixels are squares, and `smooth`
 *  blends them. (5) A clear pixel leaves the page showing. (6) An edit to
 *  the code that makes the pixels redraws the picture, with no reload.
 *  (7) The sdf lesson's relief is one bitmap. (8) The phone column
 *  draws the same picture inside the screen.
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/raster_try.js
 */
// r[verify page.scene.raster]
// r[verify page.scene.raster.rows]
// r[verify page.scene.raster.pixel]
// r[verify page.scene.raster.over]
// r[verify page.scene.raster.sampling]
// r[verify page.scene.raster.theme]
// r[verify page.scene.raster.live]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

/** In-page: the canvas of the picture under `let name` and the map from
 *  spec space (y down) to its pixels. A document's picture is a card pin:
 *  its frame is `(vx, vy, w, h)`, the content's bounds plus a margin. */
const PIN = `(name) => {
    const cp = __lit.cardPins;
    const pin = (cp instanceof Map ? [...cp.values()] : Object.values(cp ?? {})).flat().find((p) => p.name === name);
    const cnv = document.querySelector('.vizbody[aria-label="' + name + ', a picture"] canvas');
    if (!pin || !cnv) return null;
    const k = cnv.width / pin.w;
    return { pin, cnv, k, at: (x, y) => [Math.floor((x - pin.vx) * k), Math.floor((y - pin.vy) * k)] };
}`;

/** The pixel of pinned picture `name` at spec point (x, y), y down, as
 *  [r, g, b, a]; null while the pin is not on the page. */
const pinPixel = (name, x, y) =>
    ev(`JSON.stringify((() => {
        const p = (${PIN})(${JSON.stringify(name)});
        if (!p) return null;
        const [px, py] = p.at(${x}, ${y});
        return [...p.cnv.getContext('2d').getImageData(px, py, 1, 1).data];
    })())`).then(JSON.parse);

/** The distinct pixels on the canvas row through spec height `y`, as
 *  "r,g,b,a" strings. */
const pinRow = (name, y) =>
    ev(`JSON.stringify((() => {
        const p = (${PIN})(${JSON.stringify(name)});
        if (!p) return null;
        const py = p.at(0, ${y})[1];
        const row = p.cnv.getContext('2d').getImageData(0, py, p.cnv.width, 1).data;
        const seen = new Set();
        for (let i = 0; i < row.length; i += 4) seen.add(row[i] + ',' + row[i + 1] + ',' + row[i + 2] + ',' + row[i + 3]);
        return [...seen];
    })())`).then(JSON.parse);

const same = (got, want, tol = 0) => !!got && want.every((v, i) => Math.abs(got[i] - v) <= tol);

/** Open `page`, run its checks, and answer the report. */
async function openAndCheck(page, minChecks) {
    await ev(`window.__rasterPrev = __lit.report ?? null`);
    await d.openPage(page, { listed: true, timeout: 60000 });
    await ev(`__lit.runChecks()`);
    await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__rasterPrev && ((r.results ?? []).length >= ${minChecks} || !!r.compileError); })()`, { timeout: 240000, label: `${page} checks` });
    const rep = await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, passed: rs.filter((x) => x.ok).length, compileError: r.compileError ?? null, fails: rs.filter((x) => !x.ok) }; })()))`);
    check(`${page} compiles`, rep.compileError == null, rep.compileError);
    check(`${page} runs ${minChecks}+ checks, all pass`, rep.count >= minChecks && rep.passed === rep.count, JSON.stringify(rep));
}

const pinned = (names) => d.waitFor(`${JSON.stringify(names)}.every((n) => (${PIN})(n))`, { timeout: 120000, label: `pinned: ${names.join(', ')}` });

try {
    await d.boot(BASE);

    // (1) the lesson
    await openAndCheck('fields/raster', 8);
    await pinned(['ramps', 'crisp', 'soft', 'plane']);
    await sleep(800);

    // (2) a raster's rows count up from the bottom; a pixel is its int's
    // colour. 32 cells over 192 px, and picture y grows down: cell (i, j)
    // has its centre at (6i + 3, 189 − 6j).
    const corners = [
        ['lower left, pixels[0]', 3, 189, [0, 0, 64, 255]],
        ['lower right, pixels[31]', 189, 189, [255, 0, 64, 255]],
        ['upper left, the last row', 3, 3, [0, 255, 64, 255]],
        ['upper right, the last pixel', 189, 3, [255, 255, 64, 255]],
    ];
    // (3) the same colours in both themes
    for (const theme of ['dark', 'light']) {
        await ev(`__lit.theme = ${JSON.stringify(theme)}; 1`);
        await sleep(600);
        for (const [what, x, y, want] of corners) {
            const got = await pinPixel('ramps', x, y);
            check(`${theme}: ${what} is rgb(${want.slice(0, 3)})`, same(got, want), JSON.stringify(got));
        }
        const orange = await pinPixel('crisp', 48, 48);
        check(`${theme}: 0xf59e0b draws as (245, 158, 11)`, same(orange, [245, 158, 11, 255]), JSON.stringify(orange));
    }

    // (4) squares unless smooth: across the disc's middle, a crisp raster
    // has the one orange and the clear pixel and nothing between them
    const crispRow = await pinRow('crisp', 44);
    check('crisp: every pixel on a row is the orange or clear', !!crispRow && crispRow.length === 2 && crispRow.includes('245,158,11,255') && crispRow.some((p) => p.endsWith(',0')), JSON.stringify(crispRow));
    const softRow = await pinRow('soft', 44);
    const partial = (softRow ?? []).filter((p) => { const a = Number(p.split(',')[3]); return a > 8 && a < 247; });
    check('smooth: the edge blends through partial pixels', partial.length >= 3, JSON.stringify(softRow));

    // (5) a clear pixel leaves what is under it showing
    const corner = await pinPixel('crisp', 4, 4);
    check('the -1 pixel in the corner is clear', !!corner && corner[3] === 0, JSON.stringify(corner));

    // the slice of the solid: blue inside, orange outside
    const inside = await pinPixel('plane', 120, 120);
    const outside = await pinPixel('plane', 6, 234);
    check('the slice is blue inside the solid', !!inside && inside[2] === 200 && inside[3] === 255, JSON.stringify(inside));
    check('the slice is orange outside it', !!outside && outside[0] === 230 && outside[3] === 255, JSON.stringify(outside));

    // (6) the picture follows its code: 32 cells become 8, in place
    await ev(`window.__rasterMark = 1`);
    const before = await pinPixel('ramps', 20, 189);
    check('before the edit, x = 20 is cell 3 of 32', same(before, [24, 0, 64, 255]), JSON.stringify(before));
    await ev(`(() => {
        const c = __lit.cards.find((c) => c.kind === 'code' && c.text.includes('let cells = 32'));
        const at = c.text.indexOf('let cells = 32') + 'let cells = '.length;
        __lit.doc.spliceCard(c.id, at, 2, '8');
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
    })()`);
    await d.waitFor(`(() => { const p = (${PIN})('ramps'); if (!p) return false; const [px, py] = p.at(20, 189); const q = p.cnv.getContext('2d').getImageData(px, py, 1, 1).data; return q[0] === 0 && q[2] === 64 && q[3] === 255; })()`, { timeout: 120000, label: 'ramps redrawn at 8 cells' }).catch(() => {});
    const after = await pinPixel('ramps', 20, 189);
    check('after the edit, x = 20 is cell 0 of 8', same(after, [0, 0, 64, 255]), JSON.stringify(after));
    const far = await pinPixel('ramps', 189, 3);
    check('the last pixel is still the yellow corner', same(far, [255, 255, 64, 255]), JSON.stringify(far));
    const size = await ev(`JSON.stringify((({ specs }) => [specs[0].w, specs[0].h, specs[0].px_w, specs[0].px_h])((${PIN})('ramps').pin))`).then(JSON.parse);
    check('the picture kept its 192 px rect, now 8 pixels a side', JSON.stringify(size) === '[192,192,8,8]', JSON.stringify(size));
    const scale = await ev(`(${PIN})('ramps').k`);
    check('the pin draws at a whole number of device pixels a px', scale === 2, String(scale));
    check('the page did not reload', (await ev(`window.__rasterMark`)) === 1);

    // (7) the sdf lesson's relief: one bitmap, light where the ball is
    // high, clear where a column missed the solid
    await openAndCheck('fields/sdf', 2);
    await pinned(['view']);
    await sleep(800);
    const top = await pinPixel('view', 120, 120);
    check('the relief is grey at the ball\'s top', !!top && top[3] === 255 && top[0] === top[1] && top[1] === top[2] && top[0] > 150, JSON.stringify(top));
    const miss = await pinPixel('view', 9, 231);
    check('a column that missed is clear', !!miss && miss[3] === 0, JSON.stringify(miss));
    const reliefRow = await pinRow('view', 120);
    const blended = (reliefRow ?? []).filter((p) => { const [r, g, b, a] = p.split(',').map(Number); return a !== 0 && a !== 255 || r !== g || g !== b; });
    // the frame's grey stroke may antialias at the two ends of the row
    check('the relief\'s cells are flat greys', !!reliefRow && blended.length <= 4, JSON.stringify(blended));

    // (8) the phone column: the same picture, inside the screen
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await d.navigate('about:blank');
    await d.boot(BASE, { bundle: true });
    await d.openPage('fields/raster', { listed: true, timeout: 60000 });
    const PHONE = `(() => {
        const c = document.querySelector('.vizbody[aria-label="ramps, a picture"] canvas');
        if (!c || !c.width) return null;
        const img = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
        let x0 = c.width, y0 = c.height, x1 = -1, y1 = -1;
        for (let y = 0; y < c.height; y++) for (let x = 0; x < c.width; x++) if (img[(y * c.width + x) * 4 + 3]) { x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y); }
        if (x1 < 0) return null;
        const at = (fx, fy) => { const x = Math.floor(x0 + (x1 - x0) * fx), y = Math.floor(y0 + (y1 - y0) * fy); return [...img.slice((y * c.width + x) * 4, (y * c.width + x) * 4 + 4)]; };
        const r = c.getBoundingClientRect();
        return { left: r.left, right: r.right, screen: innerWidth, lowerLeft: at(1 / 64, 63 / 64), upperRight: at(63 / 64, 1 / 64) };
    })()`;
    await d.waitFor(PHONE, { timeout: 120000, label: 'phone: ramps painted' }).catch(() => {});
    const ph = await ev(`JSON.stringify(${PHONE})`).then(JSON.parse);
    check('phone: the picture draws', !!ph, 'no painted ramps canvas');
    if (ph) {
        check('phone: the picture is inside the screen', ph.left >= 0 && ph.right <= ph.screen, JSON.stringify(ph));
        check('phone: the dark corner is at the lower left', same(ph.lowerLeft, [0, 0, 64, 255]), JSON.stringify(ph.lowerLeft));
        check('phone: the yellow corner is at the upper right', same(ph.upperRight, [255, 255, 64, 255]), JSON.stringify(ph.upperRight));
    }
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close();
    await closeVite?.();
}
console.log(ok ? 'raster: all ok' : 'raster: FAILED');
process.exit(ok ? 0 : 1);
