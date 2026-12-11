// The theme and layout papercuts of the field guide run
// (docs/devlog/themepolish-2026-12-01.md), in a real app:
//   1. Paint keeps its colours: in the dark theme a picture that paints
//      its own ground shows as drawn, and a picture of bare ink still
//      turns its lightness over (pixels read from the figure canvases).
//   2. The page's own theme: the agent's `theme` op reads and sets it,
//      the `page.theme.*` commands set it, and the display follows.
//   3. A `move` whose card lands on another reports where the flow put
//      it (`asked`, the settled `y`), not where it was asked to go.
//   4. The baked field guide opens where its file says, and a reload
//      moves no card (each open used to push the column down).
//   5. The field guide in the dark theme: its plate keeps its paper.
//
//     node e2e/themepolish_try.js
//
// r[verify app.theme.paint]
// r[verify app.theme.page]
// r[verify page.flow.heights]
// r[verify page.flow.root]
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import init, { PageHandle } from '../../wasm/pkg-lite/literate_wasm.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const GUIDE = 'work/ohio-birds';
const PROBE = 'themepolish-probe';
const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e, t = 60000) => d.eval(e, true, t);
const op = (name, args) => ev(`__lit.agentOp(${JSON.stringify(name)}, ${JSON.stringify(args)})`);

/// The colour at fraction (fx, fy) of a `#fig` figure's canvas.
const px = (scene, fx, fy) =>
    ev(`(() => { const c = document.querySelector('.figpin[data-scene="${scene}"] canvas'); if (!c) return null;
        const p = c.getContext('2d').getImageData(Math.floor(c.width * ${fx}), Math.floor(c.height * ${fy}), 1, 1).data;
        return [p[0], p[1], p[2]]; })()`);
const light = (c) => !!c && c[0] > 200 && c[1] > 200 && c[2] > 200;
const dark = (c) => !!c && c[0] < 60 && c[1] < 60 && c[2] < 60;
const shown = () => ev(`document.documentElement.dataset.theme`);
/// Every card's top, by id, rounded to the pixel.
const tops = () => ev(`Object.fromEntries(__lit.doc.cards().map((c) => [c.id, Math.round(c.y)]))`);

/// Open the guide and wait until its figures are mounted and its prose
/// has typeset (a quiet second after the last height change).
async function openGuide() {
    await d.waitForBundle({ names: [GUIDE] });
    await ev(`__lit.openPage(${JSON.stringify(GUIDE)})`, 180000);
    await d.waitForPage(GUIDE, { timeout: 120000 });
    await d.waitFor(`document.querySelectorAll('.figpin .vizpoke').length >= 17`, { timeout: 120000, label: 'guide figure pokes' });
    let last = '';
    for (let quiet = 0, i = 0; quiet < 6 && i < 120; i++) {
        await sleep(500);
        const now = JSON.stringify(await ev(`__lit.doc.cards().map((c) => [Math.round(c.y), Math.round(c.h)])`));
        quiet = now === last ? quiet + 1 : 0;
        last = now;
    }
}

try {
    await d.boot(BASE);

    // 1. paint and ink, on a page of two figures
    await op('goto', { name: PROBE, create: true });
    const code = [
        'struct Ink { n: int }',
        'impl Draw for Ink {',
        '    fn draw(self) -> [Img] {',
        '        [Img::Rect { x = 0.0px, y = 0.0px, w = 40.0px, h = 40.0px, fill = "#141414", stroke = "", stroke_w = 0.0px },',
        '         Img::Rect { x = 60.0px, y = 0.0px, w = 40.0px, h = 40.0px, fill = "#c81e28", stroke = "", stroke_w = 0.0px }]',
        '    }',
        '}',
        'struct Plate { n: int }',
        'impl Draw for Plate {',
        '    fn draw(self) -> [Img] {',
        '        [Img::Rect { x = 0.0px, y = 0.0px, w = 100.0px, h = 40.0px, fill = "#fbf8f0", stroke = "", stroke_w = 0.0px },',
        '         Img::Rect { x = 10.0px, y = 10.0px, w = 20.0px, h = 20.0px, fill = "#141414", stroke = "", stroke_w = 0.0px }]',
        '    }',
        '}',
        'let ink = Ink { n = 0 }',
        'let plate = Plate { n = 0 }',
        '',
    ].join('\n');
    await op('insert', { page: PROBE, kind: 'code', x: 48, y: 700, text: code });
    await op('insert', { page: PROBE, kind: 'prose', x: 48, y: 60, text: '#fig("ink")\n\n#fig("plate")' });
    await d.waitFor(`document.querySelectorAll('.figpin canvas').length >= 2`, { timeout: 60000, label: 'probe figures' });

    // 2. the page theme through the agent: read, set, and the display follows
    const r0 = await op('theme', {});
    check('a new page follows the reader', r0.theme === 'reader', JSON.stringify(r0));
    const r1 = await op('theme', { page: PROBE, theme: 'dark' });
    await sleep(800);
    check('the theme op sets the page theme', r1.theme === 'dark' && r1.changed === true, JSON.stringify(r1));
    check('the page theme is saved in the settings meta', (await ev(`__lit.doc.page.metaGet('settings')`)) === '{"theme":"dark"}');
    check('the display follows the page theme', (await shown()) === 'dark');
    const inkD = await px('ink', 0.2, 0.5);
    const groundD = await px('plate', 0.9, 0.5);
    const paintD = await px('plate', 0.2, 0.5);
    check('dark theme: bare ink turns light', light(inkD), JSON.stringify(inkD));
    check('dark theme: a picture with its own ground keeps its paper', light(groundD), JSON.stringify(groundD));
    check('dark theme: and keeps its black paint black', dark(paintD), JSON.stringify(paintD));
    let bad = null;
    try {
        await op('theme', { page: PROBE, theme: 'purple' });
    } catch (e) {
        bad = String(e.message ?? e);
    }
    check('a bad theme is refused with the choices', !!bad && bad.includes('light | dark | reader'), bad ?? 'accepted');

    // the commands, the UI's way to set it
    await op('command', { id: 'page.theme.light' });
    await sleep(800);
    check('page.theme.light sets light', (await ev(`__lit.doc.page.metaGet('settings')`)) === '{"theme":"light"}' && (await shown()) === 'light');
    const inkL = await px('ink', 0.2, 0.5);
    check('light theme: ink shows as drawn', dark(inkL), JSON.stringify(inkL));
    await op('command', { id: 'page.theme.reader' });
    check('page.theme.reader clears it', (await ev(`__lit.doc.page.metaGet('settings') ?? ''`)) === '' && (await op('theme', {})).theme === 'reader');

    // 3. a move onto another card reports the settled rect
    const a = await op('insert', { page: PROBE, kind: 'prose', x: 900, y: 100, text: 'card a' });
    const b = await op('insert', { page: PROBE, kind: 'prose', x: 900, y: 600, text: 'card b' });
    await sleep(1500);
    const ay = await ev(`(() => { const c = __lit.doc.cards().find((c) => c.id === ${JSON.stringify(a.id)}); return [c.y, c.h]; })()`);
    const mv = await op('move', { page: PROBE, card: b.id, x: 900, y: ay[0] + 2 });
    check('a move onto another card says it was moved', mv.asked?.y === ay[0] + 2 && mv.y > ay[0] + ay[1], JSON.stringify(mv));
    const real = await ev(`__lit.doc.cards().find((c) => c.id === ${JSON.stringify(b.id)}).y`);
    check("the receipt's y is the card's y", Math.abs(real - mv.y) < 0.5, `${real} vs ${mv.y}`);
    const clear = await op('move', { page: PROBE, card: b.id, x: 900, y: mv.y + 200 });
    check('a move to clear space answers plainly', !clear.asked && clear.y === mv.y + 200, JSON.stringify(clear));

    // 4. the baked guide opens where its file says, and a reload moves nothing
    await init({ module_or_path: readFileSync(join(web, '../wasm/pkg-lite/literate_wasm_bg.wasm')) });
    const asset = JSON.parse(PageHandle.load(new Uint8Array(readFileSync(join(web, 'src/assets/ohio-birds.loro')))).cardsJson());
    const want = Object.fromEntries(asset.map((c) => [c.id, Math.round(c.y)]));
    await openGuide();
    const t1 = await tops();
    const moved1 = Object.keys(want).filter((id) => t1[id] !== want[id]).map((id) => `${id.slice(0, 8)} ${want[id]}→${t1[id]}`);
    check('the guide opens with every card where the file has it', moved1.length === 0, moved1.join(', '));
    await d.send('Page.reload', {});
    await d.waitForApp();
    await openGuide();
    const t2 = await tops();
    const moved2 = Object.keys(t1).filter((id) => t2[id] !== t1[id]).map((id) => `${id.slice(0, 8)} ${t1[id]}→${t2[id]}`);
    check('a reload moves no card', moved2.length === 0, moved2.join(', '));

    // 5. the guide in the dark theme: the plate keeps its paper
    await op('theme', { page: GUIDE, theme: 'dark' });
    await sleep(1000);
    const plate = await px('guide', 0.01, 0.01);
    check('the dark guide keeps its paper ground', light(plate), JSON.stringify(plate));
    await op('theme', { page: GUIDE, theme: 'light' });
} catch (e) {
    check('run', false, e?.stack ?? String(e));
} finally {
    await d.close();
    closeVite();
}
console.log(ok ? 'themepolish: all ok' : 'themepolish: FAILED');
process.exit(ok ? 0 : 1);
