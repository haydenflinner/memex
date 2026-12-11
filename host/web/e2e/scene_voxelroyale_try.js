/** scene:: and phys:: in a real browser, with real input.
 *
 *  (1) games/scene-phys-probe: the page's checks pass, its game card
 *  draws a WebGL canvas (pixels that are not all one color), the ball
 *  bounces, `s` snapshots the Rapier world and `r` restores it.
 *  (2) games/voxelroyale, the island: the page's checks pass (terrain,
 *  meshing, picking, op log), the game card draws the island, the HUD
 *  is live, held W walks the player, and a click and an `e` press
 *  append `op|…|set|…` lines to the island card's text.
 *  Both runs end with zero console errors. A screenshot of the island
 *  goes to SCENE_SHOT (default /tmp/scene-voxelroyale.png).
 *
 *    LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/scene_voxelroyale_try.js
 */
// r[verify scene.host] r[verify scene.retained] r[verify page.card.append] r[verify game.input.pointer-lock]
import { writeFileSync } from 'node:fs';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const SHOT = process.env.SCENE_SHOT ?? '/tmp/scene-voxelroyale.png';
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const TEXTS = `((__lit.game.rep() || {}).prims || []).filter((p) => p.text).map((p) => p.text)`;
const hud = (re) => ev(`${TEXTS}.find((t) => ${re}.test(t)) ?? ''`);
const ticks = async (n) => {
    const f0 = await ev('__lit.game.frames()');
    await d.waitFor(`__lit.game.frames() >= ${f0 + n}`, { timeout: 30000, label: `${n} game frames` });
};
// Hold a key with real CDP key input until the game shows its effect:
// keyDown, wait for `until`, keyUp. A slow box renders few frames a
// second and the game caps each frame's dt, so a timed hold moves less.
const holdUntil = async (key, code, vk, until, label) => {
    await d.send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
    try {
        await d.waitFor(until, { timeout: 30000, label });
    } finally {
        await d.send('Input.dispatchKeyEvent', { type: 'keyUp', key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
    }
};
// The 3D canvas: how many distinct colors a coarse grid of its pixels holds.
const PIXELS = `(() => {
    const c = document.querySelector('canvas.scene3d');
    if (!c || !c.width) return { w: 0, colors: 0 };
    const t = document.createElement('canvas');
    t.width = 64; t.height = 48;
    const g = t.getContext('2d');
    g.drawImage(c, 0, 0, 64, 48);
    const px = g.getImageData(0, 0, 64, 48).data;
    const seen = new Set();
    for (let i = 0; i < px.length; i += 4) seen.add((px[i] >> 3) + ',' + (px[i + 1] >> 3) + ',' + (px[i + 2] >> 3));
    return { w: c.width, h: c.height, colors: seen.size };
})()`;
const runChecks = async (name) => {
    await ev(`window.__prevReport = __lit.report ?? null`);
    await ev(`__lit.runChecks()`);
    await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__prevReport && ((r.results ?? []).length >= 3 || !!r.compileError); })()`, { timeout: 240000, label: `${name} checks` });
    const rep = await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, passed: rs.filter((x) => x.ok).length, failed: rs.filter((x) => !x.ok).map((x) => x.src ?? x.line ?? x).slice(0, 5), compileError: r.compileError ?? null }; })()))`);
    check(`${name} compiles`, rep.compileError == null, rep.compileError);
    check(`${name}: ${rep.passed}/${rep.count} checks pass`, rep.count >= 3 && rep.passed === rep.count, JSON.stringify(rep.failed));
};
const startGame = async (name) => {
    await ev('__lit.game.on() || __lit.game.start()');
    await d.waitFor('__lit.game.frames() > 2', { timeout: 90000, label: `${name} game runs` });
    await ev('__lit.game.fs() || __lit.game.fullscreen()');
    await elapse(900, 'the fullscreen layout settles');
    await d.waitFor(`!!document.querySelector('canvas.scene3d')?.sceneStats`, { timeout: 60000, label: `${name} scene canvas` });
};

try {
    // Mint only the pages this suite opens and the kits they include.
    await d.boot(BASE, { bundle: ['games/scene-phys-probe', 'games/voxelroyale', 'parts/voxel-kit', 'parts/game-kit'], timeout: Number(process.env.SCENE_BOOT_MS ?? 300000) });

    console.log('(1) games/scene-phys-probe');
    await d.openPage('games/scene-phys-probe', { listed: true, timeout: 90000 });
    await runChecks('games/scene-phys-probe');
    await startGame('probe');
    await d.waitFor(`${TEXTS}.some((t) => /bounces [1-9]/.test(t))`, { timeout: 30000, label: 'the ball bounces' });
    check('the ball bounces off the slab', true);
    const probePx = await ev(PIXELS);
    check('the probe canvas is not blank', probePx.w > 0 && probePx.colors >= 6, JSON.stringify(probePx));
    await d.key('s');
    await d.waitFor(`${TEXTS}.some((t) => /snapshot at frame \\d+/.test(t))`, { timeout: 10000, label: 's snapshots' });
    const snapLine = await hud('/snapshot at frame/');
    const snapY = Number(/y (-?[\d.]+)/.exec(snapLine)?.[1]);
    check('s snapshots the world', Number.isFinite(snapY), snapLine);
    await ticks(40);
    await d.key('r');
    await d.waitFor(`${TEXTS}.some((t) => /restores 1/.test(t))`, { timeout: 10000, label: 'r restores' });
    const yLine = await hud('/^ball y/');
    const y = Number(/ball y (-?[\d.]+)/.exec(yLine)?.[1]);
    check('r puts the ball back near its snapshot height', Math.abs(y - snapY) < 0.8, `${yLine} vs ${snapLine}`);
    await ev('__lit.game.stop()');

    console.log('(2) games/voxelroyale');
    await d.openPage('games/voxelroyale', { listed: true, timeout: 90000 });
    await runChecks('games/voxelroyale');
    const island = `(__lit.doc.cards().find((c) => c.kind === 'text' && c.text.startsWith('island'))?.text ?? '')`;
    const ops0 = await ev(`${island}.split('\\n').filter((l) => l.startsWith('op|')).length`);
    check('the island card is on the page', (await ev(`${island}.includes('seed 7331')`)) === true);
    await startGame('island');
    await d.waitFor(`${TEXTS}.some((t) => /chunks 256\\/256/.test(t))`, { timeout: 60000, label: 'every chunk meshed' });
    const stats = await ev(`JSON.parse(JSON.stringify(document.querySelector('canvas.scene3d').sceneStats()))`);
    check('the island is meshed into the 3D scene', stats.objects >= 256 && stats.triangles > 5000, JSON.stringify(stats));
    const px = await ev(PIXELS);
    check('the island canvas is not blank', px.w > 0 && px.colors >= 12, JSON.stringify(px));
    check('the HUD is live', /VOXEL ROYALE · round \d+ · \d+s/.test(await hud('/VOXEL ROYALE/')), await hud('/VOXEL ROYALE/'));

    const STAT = `(${TEXTS}.find((t) => /placed \\d+/.test(t)) ?? '')`;
    const AT = `(/at (-?[\\d.]+) (-?[\\d.]+)/.exec(${STAT}) ?? [0, NaN, NaN]).slice(1).map(Number)`;
    const p0 = await ev(AT);
    await holdUntil('w', 'KeyW', 87, `(() => { const p = ${AT}; return Math.hypot(p[0] - ${p0[0]}, p[1] - ${p0[1]}) > 1.5; })()`, 'W walks the player');
    const p1 = await ev(AT);
    check('held W walks the player', Math.hypot(p1[0] - p0[0], p1[1] - p0[1]) > 1.5, `${p0} → ${p1}`);

    // Look down at the ground a metre or two ahead, then break and place.
    const LOOK = `Number((/look (-?[\\d.]+)/.exec(${STAT}) ?? [0, NaN])[1])`;
    await holdUntil('ArrowDown', 'ArrowDown', 40, `${LOOK} <= -0.8`, 'arrow down tilts the view');
    await ticks(2);
    await d.clickQuery(`document.querySelector('canvas.scene3d')?.parentElement?.querySelector('canvas:not(.scene3d)') ?? document.querySelector('canvas.scene3d')`, { through: true });
    await d.waitFor(`${island}.split('\\n').filter((l) => l.startsWith('op|')).length > ${ops0}`, { timeout: 15000, label: 'a click appends an op line' });
    check('a click breaks a block: an op line lands in the card text', true);
    await d.key('e');
    await d.waitFor(`${island}.split('\\n').filter((l) => /^op\\|\\d+\\|[^|]+\\|\\d+\\|set\\|/.test(l)).length >= ${ops0 + 2}`, { timeout: 15000, label: 'e appends a second op line' });
    const lines = await ev(`${island}.split('\\n').filter((l) => l.startsWith('op|'))`);
    check('e places a block: a second set op', lines.length >= ops0 + 2, JSON.stringify(lines));
    check('the HUD counts the edits', /broken [1-9]/.test(await hud('/placed \\d+/')) && /placed [1-9]/.test(await hud('/placed \\d+/')), await hud('/placed \\d+/'));
    const locked = await ev(`!!document.pointerLockElement`);
    console.log(`  pointer lock after the click: ${locked ? 'held' : 'not granted (headless)'}`);

    await ticks(6);
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(SHOT, Buffer.from(shot.data, 'base64'));
    console.log(`  screenshot ${SHOT}`);
    await ev('__lit.game.stop()');

    const errs = [...(d.consoleErrors ?? []), ...(d.uncaughtExceptions ?? [])].map(String)
        // the opt-in ink reader (127.0.0.1:7347) and the diffusion companion's
        // health probe answer only where those companions run; books_try and
        // alphabet_try skip them the same way
        .filter((e) => !/pointer lock refused|127\.0\.0\.1:7347|__diff\/health/.test(e));
    check('zero console errors', errs.length === 0, errs.slice(0, 5).join(' | '));
} catch (e) {
    console.log(`  FAIL ${e.message}`);
    for (const err of [...(d.consoleErrors ?? []), ...(d.uncaughtExceptions ?? [])].slice(0, 8)) console.log(`    console: ${String(err).slice(0, 300)}`);
    ok = false;
} finally {
    await d.close();
    await closeVite?.();
}
console.log(ok ? 'PASS scene_voxelroyale' : 'FAIL scene_voxelroyale');
process.exit(ok ? 0 : 1);
