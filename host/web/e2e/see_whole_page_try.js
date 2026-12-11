// 👁/see-the-whole-page: `see target:page` fits the whole content box
// into the bake instead of clipping to the top-left 2048, a
// `view:{x0,y0,x1,y1}` arg bakes just that rect at scale 1, and the
// receipt names the rect and the scale.
//
//     node e2e/see_whole_page_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });
const ev = (e) => d.eval(e, true);

const issue = (op, args) =>
    ev(`__lit.agentOp(${JSON.stringify(op)}, ${JSON.stringify(args)})
        .then((r) => ({ ok: true, ...(r ?? {}) }))
        .catch((e) => ({ ok: false, error: String(e?.message ?? e) }))`);

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${detail ? ` — ${detail}` : ''}`);
    if (!cond) fails++;
};

// decode the receipt's PNG and count dark pixels around (fx,fy) —
// fractions of the image, the world point (box.x0+fx*w, box.y0+fy*h).
const darkAt = (see, fx, fy) =>
    ev(`(async () => {
        const r = ${JSON.stringify(see.__image.data)};
        const bmp = await createImageBitmap(await (await fetch('data:image/png;base64,' + r)).blob());
        const c = new OffscreenCanvas(bmp.width, bmp.height);
        const g = c.getContext('2d');
        g.drawImage(bmp, 0, 0);
        const cx = Math.round(${fx} * bmp.width), cy = Math.round(${fy} * bmp.height);
        const px = g.getImageData(Math.max(0, cx - 8), Math.max(0, cy - 8), 17, 17).data;
        let dark = 0;
        for (let i = 0; i < px.length; i += 4) if (px[i] + px[i + 1] + px[i + 2] < 384) dark++;
        return dark;
    })()`);

try {
    await d.boot(BASE);
    await d.waitFor(`__lit && __lit.doc`, { timeout: 60000, label: 'app up' });
    const mk = await issue('goto', { name: 'see-probe', create: true });
    check('goto a fresh page', mk.ok === true, JSON.stringify(mk).slice(0, 200));

    // a mark near the far corner of a >2048px page: 6000×5000 of
    // content, the old bake only ever reached (x0+2048, y0+2048).
    const dr = await issue('draw', {
        page: 'see-probe',
        strokes: [
            [
                [5600, 4700],
                [6000, 5100],
            ],
            [
                [6000, 4700],
                [5600, 5100],
            ],
        ],
        color: '#222222',
        size: 30,
    });
    check('ink lands at (5600..6000, 4700..5100)', dr.ok === true, JSON.stringify(dr).slice(0, 200));

    const see = await issue('see', { target: 'page' });
    check('default bake answers', see.ok === true && !!see.__image, JSON.stringify(see).slice(0, 200));
    const box = see.box;
    check(
        'receipt names the rect that covers the mark',
        box && box.x0 <= 5600 && box.x1 >= 6000 && box.y0 <= 4700 && box.y1 >= 5100,
        JSON.stringify(box),
    );
    check('receipt names a fit scale under 1', typeof see.scale === 'number' && see.scale < 1, `scale=${see.scale}`);
    const fx = (5800 - box.x0) / (box.x1 - box.x0);
    const fy = (4900 - box.y0) / (box.y1 - box.y0);
    check('the far-corner mark shows in the default bake', (await darkAt(see, fx, fy)) > 5);

    const v = await issue('see', { target: 'page', view: { x0: 5400, y0: 4500, x1: 6200, y1: 5300 } });
    check('view bake answers', v.ok === true && !!v.__image, JSON.stringify(v).slice(0, 200));
    check(
        'view receipt carries the asked rect',
        v.box && v.box.x0 === 5400 && v.box.y0 === 4500 && v.box.x1 === 6200 && v.box.y1 === 5300,
        JSON.stringify(v.box),
    );
    check('view receipt reports full scale', v.scale === 1, `scale=${v.scale}`);
    const vfx = (5800 - 5400) / 800;
    const vfy = (4900 - 4500) / 800;
    check('the mark shows in the view bake at detail', (await darkAt(v, vfx, vfy)) > 5);

    const bad = await issue('see', { target: 'page', view: { x0: 1 } });
    check('a malformed view falls back to the whole page', bad.ok === true && bad.scale < 1, JSON.stringify(bad).slice(0, 200));
} catch (e) {
    console.log('  FAIL threw', e);
    fails++;
}

console.log(fails ? `FAIL ${fails}` : 'all ok');
await d.close().catch(() => {});
await closeVite();
process.exit(fails ? 1 : 0);
