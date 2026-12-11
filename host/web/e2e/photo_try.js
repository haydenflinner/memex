// Photo/image import: the picker button + palette entry place a file,
// big camera rasters bake down to a page-sized webp on the way in,
// the edit-mode corner grip keeps the picture's aspect (⇧ frees it),
// and a delayed video read cannot follow a page switch.
// The picker itself is a native dialog. The test drives the shared
// `imageCardFromBlob` path via a synthetic drop, and the grip via
// synthetic pointer events (CDP drags lose capture on overlay nodes).
//
//     node e2e/photo_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';

const results = [];
const ok = (name, cond, detail = '') => {
    const line = `${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`;
    results.push(line);
    console.log(line);
};
async function poll(d, expr, ms = 15000) {
    return (await d.poll(expr, Boolean, { timeout: ms })).value || null;
}

const { base: BASE, close: closeVite } = await serve();
const A = await Driver.launch({ args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] });
let fails = 0;
try {
    await A.boot(BASE);
    await A.openPage('photo-e2e');

    // The affordance: the photo tool opens a webcam card (df863a3) whose
    // `file…` label holds the image picker, no bare toolbar input now.
    const openPhoto = () => A.eval(`document.querySelector('button[title^="photo"]')?.click()`, true);
    const picker = `document.querySelector('.campanel input[type=file][accept="image/*,video/*"]')`;
    await openPhoto();
    ok(
        'photo card offers a picker for images and clips',
        await A.holds(`!!${picker}`, { timeout: 5000 }),
    );
    await A.eval(`document.querySelector('.campanel button[title="close"]')?.click()`, true);
    await A.waitForGone('.campanel', { timeout: 5000 });

    // A dropped 3200×1600 PNG, big enough to trip the downscale.
    await A.eval(
        `(async () => {
            const cv = new OffscreenCanvas(3200, 1600);
            cv.getContext('2d').fillRect(0, 0, 3200, 1600);
            const blob = await cv.convertToBlob({ type: 'image/png' });
            const dt = new DataTransfer();
            dt.items.add(new File([blob], 'photo.png', { type: 'image/png' }));
            document.querySelector('.canvas-wrap').dispatchEvent(
                new DragEvent('drop', { dataTransfer: dt, bubbles: true, clientX: 500, clientY: 350 }));
        })()`,
        true,
    );
    // the bake-down is async: wait for the image card's blob payload
    await A.holds(`__lit.cards.some(c => c.kind === 'image' && /blob:[0-9a-f]+/.test(c.text))`, { timeout: 15000 });
    const dropped = await A.eval(
        `(async () => {
            const c = __lit.cards.find(c => c.kind === 'image');
            if (!c) return null;
            const m = /blob:([0-9a-f]+)/.exec(c.text);
            const bytes = m ? await __lit.doc.page.blob(m[1]) : null;
            const bmp = bytes ? await createImageBitmap(new Blob([bytes], { type: 'image/webp' })).catch(() => null) : null;
            return {
                mime: /image (\\S+)/.exec(c.text)?.[1],
                w: c.w, h: c.h,
                bmp: bmp ? [bmp.width, bmp.height] : null,
            };
        })()`,
        true,
    );
    ok('dropped photo → image card', !!dropped, JSON.stringify(dropped));
    ok('big raster baked to webp', dropped?.mime === 'image/webp', dropped?.mime);
    ok('stored at ≤1600px edge', dropped?.bmp?.[0] === 1600 && dropped?.bmp?.[1] === 800, JSON.stringify(dropped?.bmp));
    ok('placed 480-wide, aspect kept', dropped?.w === 480 && dropped?.h === 240, `${dropped?.w}×${dropped?.h}`);

    // Edit mode exposes the grip; a synthetic pointer drag exercises the
    // real spriteGrip* handlers (native capture is stubbed, a synthetic
    // pointerId can't capture).
    await A.eval(`__lit.mode = 'edit'`);
    await A.holds(`!!document.querySelector('.card .imagegrip')`, { timeout: 5000 });
    const gripR = await A.eval(
        `(async () => {
            const c = __lit.cards.find(c => c.kind === 'image');
            const g = document.querySelector(\`.card[data-card-id="\${c.id}"] .imagegrip\`);
            if (!g) return null;
            const r = g.getBoundingClientRect();
            return [r.x + r.width / 2, r.y + r.height / 2];
        })()`,
        true,
    );
    ok('edit mode shows the grip', !!gripR);

    const gripDrag = async (dx, dy, shift) =>
        A.eval(
            `(async () => {
                const orig = Element.prototype.setPointerCapture;
                Element.prototype.setPointerCapture = function () {};
                const c = __lit.cards.find(c => c.kind === 'image');
                const g = document.querySelector(\`.card[data-card-id="\${c.id}"] .imagegrip\`);
                const r = g.getBoundingClientRect();
                const gx = r.x + r.width / 2, gy = r.y + r.height / 2;
                g.dispatchEvent(new PointerEvent('pointerdown', { clientX: gx, clientY: gy, pointerId: 9, button: 0, buttons: 1, bubbles: true }));
                g.dispatchEvent(new PointerEvent('pointermove', { clientX: gx + ${dx}, clientY: gy + ${dy}, pointerId: 9, buttons: 1, shiftKey: ${shift}, bubbles: true }));
                g.dispatchEvent(new PointerEvent('pointerup', { clientX: gx + ${dx}, clientY: gy + ${dy}, pointerId: 9, bubbles: true }));
                Element.prototype.setPointerCapture = orig;
            })()`,
            true,
        ).then(async () => {
            // synthetic pointer handlers run synchronously; the rect
            // write lands with the next paint
            await A.frames(2);
            return A.eval(`(() => { const cc = __lit.cards.find(c => c.kind === 'image'); return { w: cc.w, h: cc.h, ratio: +(cc.h / cc.w).toFixed(3) }; })()`);
        });

    const grown = await gripDrag(150, 5, false);
    const z = await A.eval(`__lit.zoom`);
    const dw = Math.round(150 / z);
    ok('grip drag grows the card', grown.w === 480 + dw, `w=${grown.w} want≈${480 + dw}`);
    ok('aspect ratio preserved', Math.abs(grown.ratio - 0.5) < 0.02, `ratio=${grown.ratio}`);

    const freed = await gripDrag(60, -80, true);
    ok('⇧-drag is free-form', Math.abs(freed.ratio - 0.5) > 0.05, `ratio=${freed.ratio}`);

    const chooseVideo = async () => {
        await openPhoto();
        await A.waitFor(`!!${picker}`, { label: 'video picker' });
        await A.eval(`(() => {
            const input = ${picker};
            const bytes = Uint8Array.of(4, 8, 15, 16, 23, 42);
            const clip = new File([bytes], 'fixture-clip.mp4', { type: 'video/mp4' });
            Object.defineProperty(clip, 'arrayBuffer', { value: () => new Promise((resolve) => {
                window.finishFixtureVideo = () => resolve(bytes.buffer);
            }) });
            Object.defineProperty(input, 'files', { value: [clip] });
            input.dispatchEvent(new Event('change', { bubbles: true }));
        })()`, true);
    };
    const finishVideo = () => A.eval(`window.finishFixtureVideo()`, true);
    const clipReceipt = () => A.eval(`(() => ({
        card: __lit.doc.cards().some(c => c.kind === 'video' && c.text.startsWith('fixture-clip.mp4\\n')),
        bytes: [...(__lit.doc.page.blob('3b36b22e3edfbbec6af7af35d4fe91ad693ab910b66247d086689eef48cffb4c') ?? [])],
    }))()`);

    await chooseVideo();
    await A.openPage('photo-e2e-other');
    await finishVideo();
    const other = await clipReceipt();
    ok('changing pages during a clip read leaves the other page untouched', !other.card && other.bytes.length === 0, JSON.stringify(other));
    await A.openPage('photo-e2e');
    const original = await clipReceipt();
    ok('a canceled clip leaves the original page untouched', !original.card && original.bytes.length === 0, JSON.stringify(original));

    await chooseVideo();
    await finishVideo();
    const imported = await clipReceipt();
    ok('staying on the chosen page imports the video card and its bytes', imported.card && imported.bytes.join(',') === '4,8,15,16,23,42', JSON.stringify(imported));
} finally {
    A.close();
    closeVite();
}
for (const r of results) if (r.startsWith('FAIL')) fails++;
process.exitCode = fails ? 1 : 0;
if (!fails) console.log('all green');
