// The `model` card: dropped .dae/.obj/.stl/.glb bytes render as a
// turntable on the page, three.js + the format loader lazily loaded,
// the mesh turning on a contact shadow over the paper.
//
//     node e2e/model_try.js
//     MODEL_DAE=/path/to/file.dae node e2e/model_try.js   (also collada)
//
// r[verify model3d.card]
// r[verify model3d.payload]
// r[verify model3d.selfcontained]
import { Driver } from './drive.js';
import { readFileSync } from 'node:fs';

const BASE = process.env.LIT_PROBE_BASE ?? 'http://localhost:5173/';
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const ok = (cond, name) => { if (cond) { pass++; console.log('  ok', name); } else { fail++; console.log('  FAIL', name); } };

await d.boot(BASE + '?desk');
await d.waitFor(`!!window.__lit && !!__lit.doc`, { timeout: 15000, label: '__lit.doc' });
await sleep(1200);

// A flat-shaded cube. Every face named, normals explicit so nothing
// depends on the fill-in path.
const OBJ = `
v -1 -1 -1
v  1 -1 -1
v  1  1 -1
v -1  1 -1
v -1 -1  1
v  1 -1  1
v  1  1  1
v -1  1  1
vn 0 0 -1
vn 0 0 1
vn -1 0 0
vn 1 0 0
vn 0 -1 0
vn 0 1 0
f 1//1 2//1 3//1 4//1
f 5//2 8//2 7//2 6//2
f 1//3 4//3 8//3 5//3
f 2//4 6//4 7//4 3//4
f 1//5 5//5 6//5 2//5
f 4//6 3//6 7//6 8//6
`;

const mkModel = async (name, fmt, bytes) =>
    d.eval(`(() => {
        const tok = __lit.doc.page.putBlob(new Uint8Array(${bytes}));
        const id = __lit.doc.addCard(200, 200, 360, 'model', ${JSON.stringify(`${name}\nmodel ${fmt} `)} + tok);
        __lit.doc.setCardRect(id, 200, 200, 360, 300);
        __lit.doc.dirty(); __lit.syncCards();
        return id;
    })()`);

const objBytes = `Array.from(new TextEncoder().encode(${JSON.stringify(OBJ)}))`;
const objId = await mkModel('probe-cube', 'obj', objBytes);
ok(!!objId, 'model card created (obj payload)');
await d.eval(`__lit.centerOn(380, 350)`);

// The view mounts only once the lazy modelview chunk + bytes land.
await d.waitFor(
    `!!document.querySelector('.modelframe canvas')`,
    { timeout: 20000, label: 'model canvas mounted' },
).catch(() => ok(false, 'model canvas mounted'));
ok(!!(await d.eval(`document.querySelector('.modelframe canvas')`)), 'model canvas mounted');

// Read the drawing buffer inside rAF, after three's render, before
// present, so preserveDrawingBuffer:false doesn't blank it.
const PIX = `window.__pix = null; requestAnimationFrame(() => requestAnimationFrame(() => {
    const cvs = %SEL%;
    const cv = cvs[cvs.length - 1];
    if (!cv) { window.__pix = { lit: -1, hash: 0 }; return; }
    const gl = cv.getContext('webgl2') || cv.getContext('webgl');
    const w = gl.drawingBufferWidth, h = gl.drawingBufferHeight;
    const px = new Uint8Array(64 * 64 * 4);
    gl.readPixels(w / 2 - 32 | 0, h / 2 - 32 | 0, 64, 64, gl.RGBA, gl.UNSIGNED_BYTE, px);
    let lit = 0, hash = 0;
    for (let i = 3; i < px.length; i += 4) if (px[i] > 8) { lit++; hash = (hash + i * (px[i] + px[i-1] * 3 + px[i-2] * 7 + px[i-3] * 11)) % 1e9; }
    window.__pix = { lit, hash };
})); 'armed'`;
const takePix = async (sel = `[...document.querySelectorAll('.modelframe canvas')]`) => {
    await d.eval(PIX.replace('%SEL%', sel));
    return d.waitFor(`window.__pix`, { timeout: 8000, label: 'pixel sample' });
};
const p1 = await takePix();
if (!(p1?.lit > 200)) {
    console.log('  dbg frame:', await d.eval(`document.querySelector('.modelframe')?.innerHTML?.slice(0, 400)`));
    console.log('  dbg dims:', await d.eval(`(() => { const c = document.querySelector('.modelframe canvas'); const gl = c?.getContext('webgl2') || c?.getContext('webgl'); return c ? [c.clientWidth, c.clientHeight, gl?.drawingBufferWidth, gl?.drawingBufferHeight] : 'no canvas' })()`));
    console.log('  dbg console:', d.consoleErrors);
}
ok(p1?.lit > 200, `cube pixels rendered (lit=${p1?.lit}/4096)`);
await sleep(700);
const p2 = await takePix();
ok(p2?.hash !== p1?.hash, 'turntable spins (frame differs)');

// The payload line is what persists. A peer opening this page gets
// the same blob token.
const text = await d.eval(`__lit.cards.find(c => c.kind === 'model')?.text`);
ok(/model obj blob:[0-9a-f]{16,}/.test(text ?? ''), 'payload line persisted');

// The real path: a file dropped on the canvas mints the card itself
// (onDrop → modelCardFromBlob → storeBytes + `model obj blob:`).
const dropped = await d.eval(`(() => {
    const before = __lit.cards.filter(c => c.kind === 'model').length;
    const dt = new DataTransfer();
    dt.items.add(new File([${objBytes}], 'drop-cube.obj', { type: 'text/plain' }));
    (document.querySelector('.canvas-wrap') ?? document.body).dispatchEvent(
        new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: 500, clientY: 400 }));
    return before;
})()`);
await d.waitFor(
    `__lit.cards.filter(c => c.kind === 'model').length > ${dropped}`,
    { timeout: 8000, label: 'drop minted a model card' },
).catch(() => ok(false, 'drop minted a model card'));
const dropText = await d.eval(`__lit.cards.filter(c => c.kind === 'model').map(c => c.text).find(t => t.startsWith('drop-cube'))`);
ok(!!dropText && /model obj blob:/.test(dropText), 'dropped file → model card + blob payload');

// model-url writeback: a data: URL carries its own bytes (no consent
// gate) and rewrites to `model <fmt> blob:` (fmt sniffed, no ext).
const b64 = Buffer.from(OBJ).toString('base64');
await d.eval(`(() => {
    __lit.doc.addCard(700, 200, 360, 'model', 'data-cube\\nmodel-url data:application/octet-stream;base64,${b64}');
    __lit.doc.dirty(); __lit.syncCards(); return 'ok';
})()`);
await d.waitFor(
    `__lit.cards.some(c => /^data-cube\\n/.test(c.text) && /\\nmodel obj blob:/.test(c.text))`,
    { timeout: 15000, label: 'model-url data: writeback' },
).catch(() => ok(false, 'model-url data: → model blob writeback'));
ok(
    await d.eval(`__lit.cards.some(c => /^data-cube\\n/.test(c.text) && /\\nmodel obj blob:/.test(c.text))`),
    'model-url data: → model blob writeback (sniffed fmt)',
);

// A private-network model-url is held behind the card's "load" click
// like a remote image. The fixture URL uses the *other* loopback name
// (app on localhost, url on 127.0.0.1): privateNetUrl only exempts the
// app's own origin, so this is held, yet the fetch still lands.
const privBase = BASE.includes('localhost')
    ? BASE.replace('localhost', '127.0.0.1')
    : BASE.replace('127.0.0.1', 'localhost');
await d.eval(`(() => {
    __lit.doc.addCard(1150, 200, 360, 'model', 'held-cube\\nmodel-url ${privBase}e2e-fixtures/cube.obj');
    __lit.doc.dirty(); __lit.syncCards(); __lit.centerOn(1330, 350); return 'ok';
})()`);
const held = await d.waitFor(
    `[...document.querySelectorAll('.modelframe')].filter(f => f.querySelector('.imgheld')).length`,
    { timeout: 8000, label: 'held model shows load button' },
).catch(() => 0);
ok(held > 0, `private model-url held behind load button (${held})`);
await d.eval(`[...document.querySelectorAll('.modelframe')]
    .find(f => f.querySelector('.modeltag')?.textContent === 'held-cube')
    ?.querySelector('.imgheld')?.click()`);
await d.waitFor(
    `__lit.cards.some(c => /^held-cube\\n/.test(c.text) && /\\nmodel obj blob:/.test(c.text))`,
    { timeout: 15000, label: 'private model-url writeback' },
).catch(() => ok(false, 'load click → model blob writeback'));
ok(
    await d.eval(`__lit.cards.some(c => /^held-cube\\n/.test(c.text) && /\\nmodel obj blob:/.test(c.text))`),
    'load click → model blob writeback',
);

// r[verify model3d.gen]
// A `model-gen` card: the expr evals against the page's concat on a
// dedicated repl session (mesh-kit splices in automatically). A dict
// mounts as {v,f,c} geometry; `obj(...)` mounts through the obj loader;
// a failing expr surfaces on its own card. Never the page.
await d.eval(`(() => {
    __lit.doc.addCard(200, 580, 360, 'model', 'gen-box\\nmodel-gen box(0.0, 0.0, 0.0, 2.0, 2.0, 2.0, "#7a5c3d")\\n');
    __lit.doc.addCard(700, 580, 360, 'model', 'gen-obj\\nmodel-gen obj("v -1 -1 -1\\\\nv 1 -1 -1\\\\nv 1 1 -1\\\\nf 1 2 3\\\\n")\\n');
    __lit.doc.addCard(1200, 580, 360, 'model', 'gen-bad\\nmodel-gen nope_missing_fn(1)\\n');
    __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); return 'ok';
})()`);
const hasCanvas = (name) =>
    `[...document.querySelectorAll('.modelframe')].some(f => f.querySelector('.modeltag')?.textContent === '${name}' && f.querySelector('canvas'))`;
await d.waitFor(hasCanvas('gen-box'), { timeout: 40000, label: 'model-gen dict canvas' })
    .catch(() => ok(false, 'model-gen dict canvas mounted'));
ok(await d.eval(hasCanvas('gen-box')), 'model-gen dict canvas mounted');
await d.waitFor(hasCanvas('gen-obj'), { timeout: 40000, label: 'model-gen obj canvas' })
    .catch(() => ok(false, 'model-gen obj-string canvas mounted'));
ok(await d.eval(hasCanvas('gen-obj')), 'model-gen obj-string canvas mounted');
await d.waitFor(
    `[...document.querySelectorAll('.modelframe')].some(f => f.querySelector('.modeltag')?.textContent === 'gen-bad' && f.querySelector('.worlderr'))`,
    { timeout: 40000, label: 'model-gen card-local error' },
).catch(() => ok(false, 'model-gen error is card-local'));
ok(
    await d.eval(`[...document.querySelectorAll('.modelframe')].some(f => f.querySelector('.modeltag')?.textContent === 'gen-bad' && f.querySelector('.worlderr'))`),
    'model-gen error is card-local (.worlderr on its own frame)',
);
const pg = await takePix(
    `[...document.querySelectorAll('.modelframe')].filter(f => f.querySelector('.modeltag')?.textContent === 'gen-box').flatMap(f => [...f.querySelectorAll('canvas')])`,
);
ok(pg?.lit > 200, `model-gen pixels rendered (lit=${pg?.lit}/4096)`);

// A real collada file when one is on hand (MODEL_DAE).
if (process.env.MODEL_DAE) {
    const dae = readFileSync(process.env.MODEL_DAE);
    const id = await mkModel('scotty', 'dae', `Array.from(${JSON.stringify([...dae])})`);
    ok(!!id, 'model card created (dae payload)');
    await sleep(2500);
    const n = await d.eval(`document.querySelectorAll('.modelframe canvas').length`);
    ok(n >= 2, `dae view mounted (canvases=${n})`);
    const pd = await takePix();
    ok(pd?.lit > 200, `dae pixels rendered (lit=${pd?.lit}/4096)`);
}

// The seeded `deck` page: `model-gen deck_mesh()` on a game_loop page,
// the replq session pre-sets game::quitting() so the concat's
// game_loop tail exits instead of suspending the replay.
await d.openPage('deck', { listed: true }).catch(() => null);
const onDeck = await d.eval(`__lit.doc?.name?.() === 'deck'`);
ok(onDeck, 'deck page opened');
if (onDeck) {
    const seeded = await d.eval(`__lit.cards.some(c => c.kind === 'model' && /model-gen deck_mesh/.test(c.text))`);
    if (!seeded) {
        // dev worlds minted before the seed line existed add it by hand,
        // fresh mints seed it from lessons.ts.
        await d.eval(`(() => {
            __lit.doc.addCard(1140, 130, 440, 'model', 'this deck\\nmodel-gen deck_mesh()\\n');
            __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); return 'ok';
        })()`);
    }
    await d.waitFor(
        `[...document.querySelectorAll('.modelframe')].some(f => f.querySelector('.modeltag')?.textContent === 'this deck' && f.querySelector('canvas'))`,
        { timeout: 60000, label: 'deck_mesh canvas' },
    ).catch(() => ok(false, 'deck_mesh canvas mounted on game_loop page'));
    ok(
        await d.eval(`[...document.querySelectorAll('.modelframe')].some(f => f.querySelector('.modeltag')?.textContent === 'this deck' && f.querySelector('canvas'))`),
        'deck_mesh canvas mounted on game_loop page',
    );
    const pk = await takePix(
        `[...document.querySelectorAll('.modelframe')].filter(f => f.querySelector('.modeltag')?.textContent === 'this deck').flatMap(f => [...f.querySelectorAll('canvas')])`,
    );
    ok(pk?.lit > 200, `deck_mesh pixels rendered (lit=${pk?.lit}/4096)`);
}

const errs = d.consoleErrors ?? [];
ok(!errs.filter((e) => /model|three|collada|webgl/i.test(e)).length, `no model errors (${errs.length} total)`);
await d.eval(`(() => {
    for (const c of __lit.cards.filter(c => c.kind === 'model' && c.text !== 'this deck\\nmodel-gen deck_mesh()\\n'))
        __lit.doc.deleteCard(c.id);
    __lit.doc.dirty(); __lit.syncCards(); __lit.doc.flush(); return 'ok';
})()`);

console.log(`\n${pass} ok, ${fail} failed`);
await d.close();
process.exit(fail ? 1 : 0);
