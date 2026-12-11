// The `cad` card: `cad-gen <expr>` evaluates a `use cad` Mimas expr to
// a `Cad` shape on the dedicated gen session, the turntable mounts its
// `.mesh()` dict like a `model` card, and the `step` chip downloads
// `.step()`'s AP214 export. A part stands on its feet: the kernel and
// STL files are z up, the turntable y up.
//
//     node e2e/cad_try.js
//
// r[verify cad.card]
// r[verify cad.step]
// r[verify cad.stl]
// r[verify model3d.card]
import { Driver } from './drive.js';

const BASE = process.env.LIT_PROBE_BASE ?? 'http://localhost:5173/';
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const ok = (cond, name) => { if (cond) { pass++; console.log('  ok', name); } else { fail++; console.log('  FAIL', name); } };

await d.boot(BASE + '?desk');
await d.waitFor(`!!window.__lit && !!__lit.doc`, { timeout: 15000, label: '__lit.doc' });
await sleep(1200);

// A rounded-box part, painted; `cad-name` names the STEP download.
// `paint` returns `Cad!`, so the expr ends `!` — `(expr).mesh()` needs
// a plain `Cad`.
await d.eval(`(() => {
    __lit.doc.addCard(200, 200, 360, 'cad',
        'bracket\\ncad-name bracket\\ncad-gen cad::rbox(40mm, 30mm, 6mm, 2mm)!.paint("#7a5c3d")!\\n');
    __lit.doc.addCard(700, 200, 360, 'cad',
        'bad\\ncad-name bad\\ncad-gen cad::nope_missing(1mm)\\n');
    __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); return 'ok';
})()`);
await d.eval(`__lit.centerOn(380, 350)`);

const hasCanvas = (name) =>
    `[...document.querySelectorAll('.modelframe')].some(f => f.querySelector('.modeltag')?.textContent === '${name}' && f.querySelector('canvas'))`;
await d.waitFor(hasCanvas('bracket'), { timeout: 60000, label: 'cad-gen canvas' })
    .catch(() => ok(false, 'cad-gen canvas mounted'));
ok(await d.eval(hasCanvas('bracket')), 'cad-gen canvas mounted (.mesh() → turntable)');

// Same pixel probe the model card uses: read the drawing buffer inside
// rAF after three's render, before present clears it.
await d.eval(`window.__pix = null; requestAnimationFrame(() => requestAnimationFrame(() => {
    const cv = [...document.querySelectorAll('.modelframe')]
        .find(f => f.querySelector('.modeltag')?.textContent === 'bracket')
        ?.querySelector('canvas');
    if (!cv) { window.__pix = { lit: -1 }; return; }
    const gl = cv.getContext('webgl2') || cv.getContext('webgl');
    const w = gl.drawingBufferWidth, h = gl.drawingBufferHeight;
    const px = new Uint8Array(64 * 64 * 4);
    gl.readPixels(w / 2 - 32 | 0, h / 2 - 32 | 0, 64, 64, gl.RGBA, gl.UNSIGNED_BYTE, px);
    let lit = 0;
    for (let i = 3; i < px.length; i += 4) if (px[i] > 8) lit++;
    window.__pix = { lit };
})); 'armed'`);
const pix = await d.waitFor(`window.__pix`, { timeout: 8000, label: 'pixel sample' })
    .catch(() => null);
ok(pix?.lit > 200, `cad mesh pixels rendered (lit=${pix?.lit}/4096)`);

// The box the opaque pixels of a named card's turntable fill, in drawing
// buffer px (the contact shadow stays under alpha 90 and is left out).
const litBox = async (name) => {
    await d.eval(`window.__box = null; requestAnimationFrame(() => requestAnimationFrame(() => {
        const cv = [...document.querySelectorAll('.modelframe')]
            .find(f => f.querySelector('.modeltag')?.textContent === ${JSON.stringify(name)})
            ?.querySelector('canvas');
        if (!cv) { window.__box = { none: true }; return; }
        const gl = cv.getContext('webgl2') || cv.getContext('webgl');
        const w = gl.drawingBufferWidth, h = gl.drawingBufferHeight;
        const px = new Uint8Array(w * h * 4);
        gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, px);
        let x0 = w, y0 = h, x1 = -1, y1 = -1;
        for (let y = 0; y < h; y++) for (let x = 0; x < w; x++)
            if (px[(y * w + x) * 4 + 3] > 200) { x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y); }
        window.__box = { w: x1 - x0 + 1, h: y1 - y0 + 1, top: h - 1 - y1, bottom: y0 };
    })); 'armed'`);
    return d.waitFor(`window.__box`, { timeout: 8000, label: `lit box ${name}` }).catch(() => null);
};

// A 60 mm post on a 10 mm base, built z up like every kernel part. On
// its feet it draws tall and thin at every turn of the turntable; lying
// down (the cad page's house, racer and boat until 2026-12-03) it drew
// a bar at least as wide as tall.
await d.eval(`(() => {
    __lit.doc.addCard(1200, 200, 360, 'cad', 'post\\ncad-name post\\ncad-gen cad::box(10mm, 10mm, 60mm)!\\n');
    __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); return 'ok';
})()`);
await d.waitFor(hasCanvas('post'), { timeout: 60000, label: 'post canvas' })
    .catch(() => ok(false, 'post canvas mounted'));
const post = await litBox('post');
ok(post?.h > 2 * post?.w, `a z-up cad part stands upright (lit ${post?.w}×${post?.h})`);
ok(post?.top > 0, `the standing part keeps its top in the card (top gap ${post?.top}px)`);

// A bad expr fails its own card, never the page (same contract as
// model-gen).
await d.waitFor(
    `[...document.querySelectorAll('.modelframe')].some(f => f.querySelector('.modeltag')?.textContent === 'bad' && (f.querySelector('.worlderr') || f.querySelector('.modelcap')?.textContent === 'cad failed'))`,
    { timeout: 60000, label: 'cad-gen error is card-local' },
).catch(() => ok(false, 'cad-gen error is card-local'));
ok(
    await d.eval(`[...document.querySelectorAll('.modelframe')].some(f => f.querySelector('.modeltag')?.textContent === 'bad' && (f.querySelector('.worlderr') || f.querySelector('.modelcap')?.textContent === 'cad failed'))`),
    'cad-gen error is card-local',
);

// The step chip: clicking it evals `(expr).step()` in the same session
// and downloads AP214 text; the status bar reports the file.
ok(
    await d.eval(`!![...document.querySelectorAll('.modelframe')]
        .find(f => f.querySelector('.modeltag')?.textContent === 'bracket')?.querySelector('.cadstep')`),
    'step chip present',
);
await d.eval(`[...document.querySelectorAll('.modelframe')]
    .find(f => f.querySelector('.modeltag')?.textContent === 'bracket')?.querySelector('.cadstep')?.click(); 'clicked'`);
await d.waitFor(`/bracket\\.step downloaded|STEP export failed/.test(__lit.status ?? '')`,
    { timeout: 30000, label: 'step export ran' }).catch(() => ok(false, 'step chip exports AP214'));
ok(
    /bracket\.step downloaded/.test(await d.eval(`__lit.status`) ?? ''),
    'step chip downloads bracket.step',
);

// `cad-file <name>`: a `model` card's STL blob becomes an exact B-Rep —
// the tetra's four facets import through `cad::read_stl`, the `stl`
// chip downloads ASCII STL back out.
const STL = `solid tet
 facet normal 0 0 -1
  outer loop
   vertex 0 0 0
   vertex 0 10 0
   vertex 10 0 0
  endloop
 endfacet
 facet normal -1 0 0
  outer loop
   vertex 0 0 0
   vertex 0 0 10
   vertex 0 10 0
  endloop
 endfacet
 facet normal 0 -1 0
  outer loop
   vertex 0 0 0
   vertex 10 0 0
   vertex 0 0 10
  endloop
 endfacet
 facet normal 1 1 1
  outer loop
   vertex 10 0 0
   vertex 0 10 0
   vertex 0 0 10
  endloop
 endfacet
endsolid tet`;
await d.eval(`(() => {
    const tok = __lit.doc.page.putBlob(new Uint8Array(Array.from(new TextEncoder().encode(${JSON.stringify(STL)}))));
    __lit.doc.addCard(200, 600, 360, 'model', 'tetra\\nmodel stl ' + tok + '\\n');
    __lit.doc.addCard(700, 600, 360, 'cad', 'tetimport\\ncad-name tetcad\\ncad-file tetra\\n');
    __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); return 'ok';
})()`);
await d.waitFor(hasCanvas('tetcad'), { timeout: 60000, label: 'cad-file canvas' })
    .catch(() => ok(false, 'cad-file canvas mounted'));
ok(await d.eval(hasCanvas('tetcad')), 'cad-file imports the model card STL');

// An STL is z up too: a tetra 60 tall in z stands in its model card and
// in the cad card that imports it, the same way up in both.
const TOWER = STL.replaceAll('vertex 0 0 10', 'vertex 0 0 60').replace('solid tet', 'solid tower');
await d.eval(`(() => {
    const tok = __lit.doc.page.putBlob(new Uint8Array(Array.from(new TextEncoder().encode(${JSON.stringify(TOWER)}))));
    __lit.doc.addCard(1200, 600, 360, 'model', 'tower\\nmodel stl ' + tok + '\\n');
    __lit.doc.addCard(1700, 600, 360, 'cad', 'towerimport\\ncad-name towercad\\ncad-file tower\\n');
    __lit.doc.dirty(); __lit.syncCards(); __lit.kick?.(); return 'ok';
})()`);
await d.waitFor(`${hasCanvas('tower')} && ${hasCanvas('towercad')}`, { timeout: 60000, label: 'tower canvases' })
    .catch(() => ok(false, 'tower canvases mounted'));
for (const name of ['tower', 'towercad']) {
    const b = await litBox(name);
    ok(b?.h > 2 * b?.w, `a z-up STL stands upright in '${name}' (lit ${b?.w}×${b?.h})`);
}

await d.eval(`[...document.querySelectorAll('.modelframe')]
    .find(f => f.querySelector('.modeltag')?.textContent === 'tetcad')?.querySelector('.cadstl')?.click(); 'clicked'`);
await d.waitFor(`/tetcad\\.stl downloaded|STL export failed/.test(__lit.status ?? '')`,
    { timeout: 30000, label: 'stl export ran' }).catch(() => ok(false, 'stl chip exports ASCII STL'));
ok(
    /tetcad\.stl downloaded/.test(await d.eval(`__lit.status`) ?? ''),
    'stl chip downloads tetcad.stl',
);

const errs = d.consoleErrors ?? [];
ok(!errs.filter((e) => /cad|step|three|webgl/i.test(e)).length, `no cad errors (${errs.length} total)`);
await d.eval(`(() => {
    for (const c of __lit.cards.filter(c => c.kind === 'cad' || c.kind === 'model')) __lit.doc.deleteCard(c.id);
    __lit.doc.dirty(); __lit.syncCards(); __lit.doc.flush(); return 'ok';
})()`);

console.log(`\n${pass} ok, ${fail} failed`);
await d.close();
process.exit(fail ? 1 : 0);
