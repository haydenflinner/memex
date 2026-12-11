// Suite: the legacy voxel card — milestone-1 proof in a real browser.
//
// The page's voxel card boots a chunked first-person world. This script
// clicks through the real input path, holds W with trusted CDP key input,
// harvests and places blocks with mouse/key input, reads honest renderer
// telemetry through `__lit.voxelApi`, and captures the composed 3D+HUD
// frame. Direct api.look/tp calls are only probes where pointer lock
// cannot be relied on in headless Chrome; movement and clicks themselves
// arrive through the browser input path.
//
// Usage: node e2e/voxel_try.js
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch({ args: ['--window-size=1400,1000'] });
let ok = true;
const check = (label, v, detail = '') => {
    console.log(`  ${v ? 'ok' : 'FAIL'} ${label}${v || !detail ? '' : ` — ${detail}`}`);
    if (!v) ok = false;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const state = () => driver.eval(`__lit.voxelApi[0]?.state()`, true);
const centerVoxel = async () => {
    await driver.eval(`(() => {
        const id = document.querySelector('.voxelgame')?.closest('.card')?.dataset.cardId;
        if (id) __lit.centerCard(id);
    })()`, true);
    await driver.frames(8);
};
const keyEvent = async (type, key, code, vk) => driver.send('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, text: type === 'keyUp' ? undefined : key });

try {
    await driver.boot(BASE);
    // games/voxelroyale is a scene:: page now (scene_voxelroyale_try.js);
    // the legacy voxel card is proved on a scratch page that holds one.
    await driver.openPage('voxel-legacy-proof');
    await driver.eval(`__lit.doc.addCard(48, 140, 1100, 'voxel', ${JSON.stringify('voxelroyale v1\nseed 7331\nepoch0 0\nroundsecs 24\n--\n')}); __lit.doc.dirty(); __lit.syncCards()`, true);
    const booted = await driver.waitFor(`!!document.querySelector('.voxelgame canvas') && (__lit.voxelApi?.length ?? 0) > 0`, {
        timeout: 60000,
        label: 'voxel card canvas and api',
    }).catch(() => false);
    if (!booted) console.log(`  errline: ${await driver.eval(`document.querySelector('.voxelgame .worlderr')?.textContent ?? ''`, true)}`);
    check('voxel card boots a WebGL canvas', booted);

    // Make the round epoch deterministic for this run. This is a document
    // setup edit before play begins, not synthetic gameplay input.
    await driver.eval(`(() => {
        const c = __lit.doc.cards().find((c) => c.kind === 'voxel');
        const epoch0 = Math.floor(Date.now() / 1000) - 1;
        const text = c.text.replace(/epoch0 \\d+\\nroundsecs \\d+/, 'epoch0 ' + epoch0 + '\\nroundsecs 24');
        __lit.doc.spliceCard(c.id, 0, c.text.length, text);
        __lit.doc.dirty(); __lit.syncCards();
    })()`, true);
    await driver.frames(4);

    await driver.frames(30);
    await sleep(1500);
    const s0 = await state();
    console.log(`  boot state: ${JSON.stringify({ fps: s0?.fps, triangles: s0?.triangles, calls: s0?.calls, chunks: s0?.chunks, meshCache: s0?.meshCache, pos: s0?.pos })}`);
    check('chunked terrain meshed', (s0?.chunks ?? 0) >= 24 && (s0?.triangles ?? 0) > 3000, JSON.stringify({ chunks: s0?.chunks, triangles: s0?.triangles }));
    check('mesh derivation cache warm', (s0?.meshCache ?? 0) >= 24, `${s0?.meshCache}`);
    check('honest frame rate over 24 fps in headless browser', (s0?.fps ?? 0) > 24, `${s0?.fps}`);

    // Enter through a real click, then hold W through CDP. The player
    // starts yawed slightly, so assert distance in xz, not one axis.
    await centerVoxel();
    await driver.clickQuery(`document.querySelector('.voxelgame canvas')`);
    await sleep(120);
    const p0 = (await state()).pos;
    await keyEvent('keyDown', 'w', 'KeyW', 87);
    await sleep(950);
    await keyEvent('keyUp', 'w', 'KeyW', 87);
    await sleep(120);
    const p1 = (await state()).pos;
    const moved = Math.hypot(p1.x - p0.x, p1.z - p0.z);
    console.log(`  movement: ${moved.toFixed(2)}m in 0.95s`);
    check('WASD input moves the first-person player', moved > 2.0, `${moved}`);

    // Harvest: aim down-forward at the island, then click. The click is
    // real mouse input; the resulting block write is both a game event
    // and a document op.
    await driver.eval(`__lit.voxelApi[0].look(Math.PI * 0.15, -0.42)`, true);
    await driver.frames(2);
    const ops0 = (await state()).opCount;
    await driver.clickQuery(`document.querySelector('.voxelgame canvas')`);
    await sleep(220);
    const sHarvest = await state();
    console.log(`  harvest: ops ${ops0} → ${sHarvest.opCount}, broken ${sHarvest.blocksBroken}`);
    check('mouse fire harvests a voxel', sHarvest.blocksBroken > 0, JSON.stringify({ broken: sHarvest.blocksBroken, ops: sHarvest.opCount }));
    check('the harvest appended a document op', sHarvest.opCount > ops0, `${ops0} → ${sHarvest.opCount}`);

    // Place through the q binding. Aim using the same crosshair/target
    // feedback a player has: shallow first, then lower until terrain is
    // actually in reach. Only the placement keypress is gameplay input.
    let prePlace = null;
    for (const pitch of [-0.24, -0.34, -0.44, -0.56]) {
        await driver.eval(`__lit.voxelApi[0].look(Math.PI * 0.15, ${pitch})`, true);
        await driver.frames(2);
        prePlace = await state();
        if (prePlace.target) break;
    }
    const placed0 = prePlace.blocksPlaced;
    console.log(`  pre-place: ${JSON.stringify({ target: prePlace.target, selected: prePlace.selected, mats: prePlace.mats, active: prePlace.active, pos: prePlace.pos })}`);
    await keyEvent('keyDown', 'q', 'KeyQ', 81);
    await keyEvent('keyUp', 'q', 'KeyQ', 81);
    await sleep(180);
    const sPlace = await state();
    console.log(`  place: count ${placed0} → ${sPlace.blocksPlaced}, ops ${sPlace.opCount}`);
    check('key input places a block', sPlace.blocksPlaced > placed0, `${placed0} → ${sPlace.blocksPlaced}`);

    // Combat: put the player near a living bot, aim exactly enough for
    // the hitscan probe, and fire through real canvas clicks. tp/look are
    // test-probe positioning; the shots themselves are browser clicks.
    const before = await state();
    const bot = before.bots.find((b) => b.alive) ?? before.bots[0];
    const aimAtBot = () => driver.eval(`(() => {
        const api = __lit.voxelApi[0];
        const b = api.state().bots.find((x) => x.name === ${JSON.stringify(bot.name)} && x.alive) ?? api.state().bots.find((x) => x.alive);
        if (!b) return false;
        api.tp(b.pos.x + 4.0, b.pos.y + 0.1, b.pos.z + 2.0);
        const ox = -4.0, oz = -2.0;
        const dy = (b.pos.y + 0.9) - (b.pos.y + 0.1 + 1.62);
        api.look(Math.atan2(-ox, -oz), Math.atan2(dy, Math.hypot(ox, oz)));
        return true;
    })()`, true);
    const shots0 = (await state()).shots;
    for (let i = 0; i < 7; i++) {
        await aimAtBot();
        await driver.clickQuery(`document.querySelector('.voxelgame canvas')`);
        await sleep(95);
    }
    const after = await state();
    console.log(`  combat: shots ${after.shots}, hits ${after.hits}, bot hp ${after.bots.find((b) => b.name === bot.name)?.health}, kills ${after.kills}`);
    check('real clicks fire the hitscan rifle', after.shots > shots0, `${shots0} → ${after.shots}`);
    check('hitscan registers bot damage', after.hits > 0 || after.bots.some((b) => b.health < 100 || !b.alive), JSON.stringify({ hits: after.hits, bots: after.bots.map((b) => [b.name, b.health, b.alive]) }));
    const shrunk = await driver.waitFor(`(__lit.voxelApi[0]?.state()?.zoneRadius ?? 64) < 64`, { timeout: 15000, label: 'storm shrinking' }).catch(() => false);
    const zend = await state();
    check('storm/zone shrinks during the round', shrunk && zend.zoneRadius > 5 && zend.zoneRadius < 64 && zend.zonePhase >= 0, JSON.stringify({ r: zend.zoneRadius, phase: zend.zonePhase, before: after.zoneRadius }));

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/voxelroyale.png', Buffer.from(shot.data, 'base64'));
    writeFileSync('/tmp/voxelroyale-state.json', JSON.stringify({ initial: s0, combat: after, final: zend }, null, 2));
    console.log('  screenshot /tmp/voxelroyale.png');
    console.log(`  final fps ${zend.fps?.toFixed?.(1)} · triangles ${zend.triangles} · calls ${zend.calls} · ops ${zend.opCount}`);

    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|__diff|127\.0\.0\.1:7347|pkg(-lite)? is stale|WrongDocumentError.*pointer lock/i.test(e));
    if (errs.length) console.log(`  console: ${errs.slice(0, 3).join(' | ')}`);
    check('no console errors', errs.length === 0);
} catch (e) {
    console.log(`  FAIL exception — ${e?.stack ?? e}`);
    ok = false;
}
await driver.close();
await closeVite();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
