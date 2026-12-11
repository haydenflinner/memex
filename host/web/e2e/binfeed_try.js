/** Bulk feeds in the browser (`src/bulk.ts`, `host/eval/src/bulk.rs`):
 *  bulk data crosses from the eval wasm as bytes, not as text.
 *
 *  (1) A picture's `image` spec holds its pixels as a buffer (`bytes`),
 *  with no base64 `data`, and the picture shows them. (2) A long list of
 *  numbers in a `let` reaches the page as the same plain list; its hover
 *  text is its head; a short list is as it always was. (3) A game that
 *  draws a raster with new pixels every frame shows each frame's pixels.
 *  (4) With the feed switched off the wire is text again and the picture
 *  is the same. `raster_try.js` checks the pixels of the shipped pages.
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/binfeed_try.js
 */
// r[verify page.bulk]
// r[verify page.bulk.opt-in]
// r[verify page.bulk.elem]
// r[verify page.bulk.image]
// r[verify page.bulk.list]
// r[verify page.bulk.value-text]
// r[verify page.bulk.frame]
// r[verify page.bulk.transfer]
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

/** A page with one code card holding `src`. */
async function pad(name, src) {
    await ev(`__lit.agentOp('goto', { page: ${JSON.stringify(name)}, create: true })`);
    await d.waitFor(`__lit.doc?.name() === ${JSON.stringify(name)}`, { timeout: 30000, label: `${name} open` });
    await ev(`(() => { const doc = __lit.doc; for (const c of doc.cards()) doc.deleteCard(c.id); doc.addCard(48, 48, 640, 'code', ${JSON.stringify(src)}); doc.dirty(); __lit.syncCards(); __lit.kick(); return 1; })()`);
}

// 16 by 16, red grows to the right, green grows upward, blue is `B`.
const PAGE = (blue) => `fn ramp(n: int, blue: int) -> [int] {
    let out = []
    for j in 0 .. n {
        for i in 0 .. n {
            out.push(((i * 17) << 16) | ((j * 17) << 8) | blue)
        }
    }
    out
}
let pic = [Img::Raster { x = 0.0px, y = 0.0px, w = 160.0px, h = 160.0px, cols = 16, pixels = ramp(16, ${blue}) }]
let long = [i * 3 for i in 0 .. 2000]
let halves = [i.to_float() / 2.0 for i in 0 .. 1500]
let small = [1, 2, 3]
`;

/** The first image spec of the picture under `let pic`, described. */
const SPEC = `(() => {
    const cp = __lit.cardPins;
    const pins = (cp instanceof Map ? [...cp.values()] : Object.values(cp ?? {})).flat();
    const pin = pins.find((p) => p.name === 'pic') ?? (__lit.vizPinned ?? []).find((p) => p.name === 'pic');
    const s = pin?.specs?.find((x) => x.kind === 'image');
    if (!s) return null;
    const u8 = s.bytes?.u8;
    return {
        bytes: u8 instanceof Uint8Array ? u8.length : null,
        data: typeof s.data === 'string' ? s.data.length : null,
        px: [s.px_w, s.px_h],
        // the top row is first: pixel (15, 15) is the first row's last
        topRight: u8 instanceof Uint8Array ? [...u8.slice(15 * 4, 16 * 4)] : null,
        // a walk over the spec's own properties must not meet the pixels
        walked: Object.keys(s).includes('bytes') ? Object.keys(s.bytes ?? {}).length : null,
        json: JSON.stringify(s).length,
    };
})()`;
/** The picture's canvas pixel at its centre: [r, g, b, a], or null. */
const CENTRE = `(() => {
    const c = document.querySelector('.vizbody[aria-label="pic, a picture"] canvas');
    if (!c || !c.width) return null;
    return [...c.getContext('2d').getImageData(c.width >> 1, c.height >> 1, 1, 1).data];
})()`;

// A raster whose every pixel is one colour that changes each frame and
// does not come round again: red 255, and the frame count in green and
// blue.
const GAME = `use game;
let n = 32
let t = 0
while !game::quitting() {
    let f = [0xff0000 | (t mod 65536)]
    while f.len() < n * n { f = f + f }
    game::draw([Img::Raster { x = 300.0px, y = 200.0px, w = 320.0px, h = 320.0px, cols = n, pixels = f }]);
    t += 1
    game::yield_frame();
}
`;
/** The game canvas pixel at field point (460, 360), the raster's middle. */
const GAME_PX = `(() => {
    const at = __lit.game.g2s(460, 360);
    if (!at) return null;
    for (const c of document.querySelectorAll('canvas')) {
        const r = c.getBoundingClientRect();
        if (!(at[0] >= r.left && at[0] < r.right && at[1] >= r.top && at[1] < r.bottom) || !c.width) continue;
        let g = null;
        try { g = c.getContext('2d'); } catch { g = null; }
        if (!g) continue;
        const q = g.getImageData(Math.floor((at[0] - r.left) * c.width / r.width), Math.floor((at[1] - r.top) * c.height / r.height), 1, 1).data;
        if (q[3] === 255 && q[0] === 255) return [...q];
    }
    return null;
})()`;

try {
    await d.boot(BASE);
    const hasSink = await ev(`__lit.mod('gamehost').then((m) => m.gameHost()).then((h) => typeof h.bulkOpen === 'function')`);
    check('the wasm has the bulk sink', hasSink === true, 'rebuild host/wasm/pkg (npm run wasm:fast)');

    // (1) a picture's pixels are a buffer on its spec
    await pad('zz-binfeed', PAGE(64));
    await d.waitFor(`(() => { const q = ${CENTRE}; return !!q && q[3] === 255 && q[2] === 64; })()`, { timeout: 120000, label: 'the picture draws' }).catch(() => {});
    const spec = await ev(`JSON.stringify(${SPEC})`).then(JSON.parse);
    check('the image spec holds 16 x 16 pixels as a buffer', !!spec && spec.bytes === 16 * 16 * 4 && JSON.stringify(spec.px) === '[16,16]', JSON.stringify(spec));
    check('and no base64 text', !!spec && spec.data === null, JSON.stringify(spec));
    check('the buffer is RGBA, top row first', !!spec && JSON.stringify(spec.topRight) === '[255,255,64,255]', JSON.stringify(spec?.topRight));
    check('a walk over the spec does not meet the pixels', !!spec && spec.walked === 0 && spec.json < 400, JSON.stringify([spec?.walked, spec?.json]));
    const centre = await ev(`JSON.stringify(${CENTRE})`).then(JSON.parse);
    // the centre is the corner of cells (8, 7) and (8, 8): red 136, and
    // green 119 or 136 by which side of the line the device pixel is
    const mid = (q, blue) => !!q && q[0] === 136 && (q[1] === 119 || q[1] === 136) && q[2] === blue && q[3] === 255;
    check('the picture shows the buffer\'s pixels', mid(centre, 64), JSON.stringify(centre));

    // (2) a long list of numbers is the same list at the page
    const env = await ev(`JSON.stringify((() => { const e = __lit.liveEnv ?? {}; const v = __lit.liveVals ?? {};
        const sum = (a) => a.reduce((x, y) => x + y, 0);
        return {
            longIsArray: Array.isArray(e.long), longLen: e.long?.length, longSum: Array.isArray(e.long) ? sum(e.long) : null, long7: e.long?.[7],
            halvesIsArray: Array.isArray(e.halves), halvesLen: e.halves?.length, halves3: e.halves?.[3],
            small: e.small, smallText: v.small, longText: v.long,
            pixelsIsArray: Array.isArray(e.pic?.[0]?.pixels), pixels: e.pic?.[0]?.pixels?.length,
        }; })())`).then(JSON.parse);
    check('a 2,000-item int list arrives as a plain list', env.longIsArray && env.longLen === 2000 && env.long7 === 21 && env.longSum === 3 * (1999 * 2000) / 2, JSON.stringify({ ...env, longText: undefined }));
    check('a 1,500-item float list keeps its fractions', env.halvesIsArray && env.halvesLen === 1500 && env.halves3 === 1.5, JSON.stringify([env.halvesLen, env.halves3]));
    check('a short list is as it was', JSON.stringify(env.small) === '[1,2,3]' && env.smallText === '[1, 2, 3]', JSON.stringify([env.small, env.smallText]));
    check('a raster\'s 256 pixels stay a list in its value', env.pixelsIsArray && env.pixels === 256, JSON.stringify(env.pixels));
    const lt = env.longText ?? '';
    check('the long list\'s hover text is its head, the count left and a digest', lt.startsWith('[0, 3, 6, 9, ') && lt.length < 700 && / more, digest [0-9a-f]{8}\]$/.test(lt), `${lt.length} chars: ${lt.slice(0, 60)} … ${lt.slice(-40)}`);

    // (4) with the feed off the wire is text, and the picture is the same
    await ev(`__lit.mod('bulk').then((m) => { m.bulkFeed.on = false; return 1; })`);
    await ev(`(() => { const c = __lit.cards.find((c) => c.kind === 'code'); const at = c.text.indexOf('ramp(16, 64)') + 9; __lit.doc.spliceCard(c.id, at, 2, '200'); __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); return 1; })()`);
    await d.waitFor(`(() => { const q = ${CENTRE}; return !!q && q[3] === 255 && q[2] === 200; })()`, { timeout: 120000, label: 'the picture follows the edit on the text wire' }).catch(() => {});
    const text = await ev(`JSON.stringify({ spec: ${SPEC}, centre: ${CENTRE}, long: Array.isArray(__lit.liveEnv?.long) ? __lit.liveEnv.long.length : null })`).then(JSON.parse);
    check('feed off: the spec holds base64 text and no buffer', !!text.spec && text.spec.bytes === null && text.spec.data > 0, JSON.stringify(text.spec));
    check('feed off: the picture shows the edited pixels', mid(text.centre, 200), JSON.stringify(text.centre));
    check('feed off: the same pixel as the buffer drew', !!text.centre && !!centre && text.centre[0] === centre[0] && text.centre[1] === centre[1], JSON.stringify([centre, text.centre]));
    check('feed off: the long list is the same list', text.long === 2000, String(text.long));
    await ev(`__lit.mod('bulk').then((m) => { m.bulkFeed.on = true; return 1; })`);
    await ev(`(() => { const c = __lit.cards.find((c) => c.kind === 'code'); const at = c.text.indexOf('ramp(16, 200)') + 9; __lit.doc.spliceCard(c.id, at, 3, '32'); __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); return 1; })()`);
    await d.waitFor(`(() => { const q = ${CENTRE}; return !!q && q[3] === 255 && q[2] === 32; })()`, { timeout: 120000, label: 'the picture follows the edit on the feed' }).catch(() => {});
    const back = await ev(`JSON.stringify({ spec: ${SPEC}, centre: ${CENTRE} })`).then(JSON.parse);
    check('feed on again: a buffer, and the newest pixels', !!back.spec && back.spec.bytes === 1024 && back.spec.data === null && !!back.centre && back.centre[2] === 32, JSON.stringify(back));

    // (3) a game draws a raster with new pixels every frame, and each shows
    await pad('zz-binfeed-game', GAME);
    await sleep(1500);
    await ev(`__lit.game.on() ? true : __lit.cmd.run('game.run')`);
    await d.waitFor(`__lit.game.on() && __lit.game.frames() > 10`, { timeout: 60000, label: 'the game runs' }).catch(() => {});
    const rep = await ev(`JSON.stringify((() => { const s = (__lit.game.rep()?.prims ?? []).find((p) => p.kind === 'image'); const u8 = s?.bytes?.u8; return s ? { bytes: u8 instanceof Uint8Array ? u8.length : null, data: typeof s.data } : null; })())`).then(JSON.parse);
    check('a game frame\'s raster is a buffer on its spec', !!rep && rep.bytes === 32 * 32 * 4 && rep.data === 'undefined', JSON.stringify(rep));
    const seen = new Set();
    let looks = 0;
    for (let i = 0; i < 12; i++) {
        const q = await ev(`JSON.stringify(${GAME_PX})`).then(JSON.parse);
        if (q) { seen.add(q[2]); looks++; }
        await sleep(90);
    }
    check('the canvas shows the raster on every look', looks === 12, `the raster showed in ${looks} of 12 looks`);
    check('and its pixels change from frame to frame', seen.size >= 3, JSON.stringify([...seen]));
    // the same game on the text wire, for the record: there a bitmap is
    // decoded after the frame that drew it, so a raster that is new every
    // frame has no bitmap on its own frame
    await ev(`__lit.mod('bulk').then((m) => { m.bulkFeed.on = false; return 1; })`);
    await sleep(600);
    let shown = 0;
    for (let i = 0; i < 12; i++) {
        if (await ev(`JSON.stringify(${GAME_PX})`).then(JSON.parse)) shown++;
        await sleep(90);
    }
    console.log(`  note: on the text wire the same raster showed in ${shown} of 12 looks`);
    await ev(`__lit.mod('bulk').then((m) => { m.bulkFeed.on = true; return 1; })`);
    await ev(`__lit.game.stop()`);
} catch (e) {
    check('run', false, String(e?.stack ?? e));
} finally {
    await d.close();
    await closeVite?.();
}
console.log(ok ? 'binfeed: all ok' : 'binfeed: FAILED');
process.exit(ok ? 0 : 1);
