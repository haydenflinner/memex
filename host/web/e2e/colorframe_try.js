// Sees-in-color essay showcase: the framing instrument boots as a real
// Nina figure, its presets rewrite the Mimas struct, colour mode toggles,
// and a real mouse drag moves a crop edge through DragSpec::Vary.
// r[verify app.internal.bundles]
process.env.LIT_DEVNET_HUB ??= 'off';
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1400,1000'] });
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (body) => d.eval(body, true);
const shot = async (path) => writeFileSync(path, Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
const elRect = (sel) =>
    ev(`(() => { const r = document.querySelector(${JSON.stringify(sel)})?.getBoundingClientRect(); return r ? [r.x, r.y, r.width, r.height] : null; })()`);
const centerEl = async (sel) => {
    const plane = await ev(`(() => { const el = document.querySelector(${JSON.stringify(sel)});
        if (!el) return null;
        const r = el.getBoundingClientRect();
        const cr = document.querySelector('canvas').getBoundingClientRect();
        return __lit.s2p(r.x + r.width / 2 - cr.x, r.y + r.height / 2 - cr.y); })()`);
    if (!plane) return null;
    await ev(`__lit.centerOn(${plane[0]}, ${plane[1]})`, true);
    await d.frames(2);
    return elRect(sel);
};
const clickPoke = async (title) => {
    const sel = `.figpin[data-scene=framing] .vizpoke[title=${title}]`;
    const rect = await centerEl(sel);
    if (!rect) throw new Error(`no viewport rect for ${sel}`);
    await d.clickEl(sel);
    await d.frames(2);
};

try {
    await d.boot(BASE, { bundle: true });
    await d.openPage('sees-in-color', { listed: true, timeout: 120000 });

    await d.waitFor(`__lit.liveEnv?.framing?.left === 315 && __lit.liveEnv?.framing?.right === 640`, {
        timeout: 60000,
        label: 'framing live env',
    });
    await d.waitFor(`!!document.querySelector('.figpin[data-scene=framing]')`, {
        timeout: 60000,
        label: 'framing figure mounted',
    });
    const initial = JSON.parse(await ev(`JSON.stringify({
        framing: __lit.liveEnv.framing,
        state: __lit.liveEnv.framing_state,
        slackLo: __lit.liveEnv.slack?.lo,
        slackHi: __lit.liveEnv.slack?.hi,
        prose: __lit.cards.filter((c) => c.kind === 'prose').length,
        pokes: [...document.querySelectorAll('.figpin[data-scene=framing] .vizpoke')].map((e) => e.title),
    })`));
    check('essay opens with the black-and-white water crop',
        initial.framing.left === 315 && initial.framing.right === 640 && initial.framing.color === false,
        JSON.stringify(initial.framing));
    check('framing readout reaches prose state',
        initial.state.includes('gun framed out') && initial.state.includes('water in frame'),
        initial.state);
    check('interval proof reaches the live environment',
        initial.slackLo < 0 && initial.slackHi > 0,
        `${initial.slackLo} .. ${initial.slackHi}`);
    check('essay carries its prose argument', initial.prose >= 7, `prose=${initial.prose}`);
    check('all six figure controls mount',
        ['left-edge', 'right-edge', 'preset-threat', 'preset-full', 'preset-water', 'toggle-color']
            .every((n) => initial.pokes.includes(n)),
        initial.pokes.join(','));
    await new Promise((r) => setTimeout(r, 600));
    await shot('/tmp/colorframe-initial.png');

    // Drag the left edge with real mouse input. The hit region is the
    // vertical yellow handle; dragging it left widens the crop.
    // r[verify program.livelit.drag]
    const edgeSel = '.figpin[data-scene=framing] .vizpoke[title=left-edge]';
    const edgeRect = await centerEl(edgeSel);
    check('left crop handle can be centred in the viewport', !!edgeRect, JSON.stringify(edgeRect));
    const p0 = { x: edgeRect[0] + edgeRect[2] / 2, y: edgeRect[1] + edgeRect[3] / 2 };
    const hit = await ev(`(() => document.elementFromPoint(${p0.x}, ${p0.y}) === document.querySelector(${JSON.stringify(edgeSel)}))()`);
    check('left crop handle is the real hit target', hit === true, JSON.stringify({ p0, edgeRect }));
    await d.mouse('mousePressed', p0.x, p0.y);
    await d.mouse('mouseMoved', p0.x - 45, p0.y);
    await d.mouse('mouseMoved', p0.x - 90, p0.y);
    await d.mouse('mouseReleased', p0.x - 90, p0.y);
    await d.waitFor(`__lit.liveEnv?.framing?.left < 250`, {
        timeout: 30000,
        label: 'crop drag rewrote left edge',
    });
    const dragged = await ev(`__lit.liveEnv.framing.left`);
    check('a real drag widens the crop', dragged < 250, `left=${dragged}`);

    await clickPoke('preset-threat');
    await d.waitFor(`__lit.liveEnv?.framing?.right === 345`, { timeout: 15000, label: 'threat preset' });
    const threat = JSON.parse(await ev(`JSON.stringify(__lit.liveEnv.framing)`));
    check('threat preset keeps the gun and excludes the canteen',
        threat.left === 0 && threat.right === 345, JSON.stringify(threat));

    await clickPoke('preset-water');
    await d.waitFor(`__lit.liveEnv?.framing?.left === 315 && __lit.liveEnv?.framing?.right === 640`, {
        timeout: 15000,
        label: 'water preset',
    });
    check('water preset restores the charitable crop', true);

    await clickPoke('toggle-color');
    await d.waitFor(`__lit.liveEnv?.framing?.color === true`, { timeout: 15000, label: 'color toggle' });
    check('colour toggle rewrites the figure state', true);
    await new Promise((r) => setTimeout(r, 500));
    await shot('/tmp/colorframe-color-live.png');

    const errors = (d.consoleErrors ?? []).filter((e) =>
        !e.includes('ERR_CONNECTION_REFUSED') &&
        !e.includes('__diff/health') &&
        !e.includes('pkg-lite is stale'));
    check('no browser console errors across the essay walk', errors.length === 0, errors.join('\n'));
} finally {
    await d.close().catch(() => {});
    await closeVite();
}

console.log(ok ? 'colorframe e2e: ok' : 'colorframe e2e: failed');
process.exit(ok ? 0 : 1);
