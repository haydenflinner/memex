// Suite: voxelroyale proposal epochs — the centerpiece edit loop.
// A custom page uses an 8-second round whose next epoch lands a few
// seconds after boot. Real input enters edit mode (C) and proposes a
// wall (Q). The wall must be a ghost/pending document line before the
// boundary and real terrain after it; battle-round ops from the old
// round must drop out of the derived world while remaining in history.
//
// Usage: node e2e/voxel_proposal_try.js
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
const key = async (k, code, vk) => {
    await driver.send('Input.dispatchKeyEvent', { type: 'keyDown', key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, text: k });
    await driver.send('Input.dispatchKeyEvent', { type: 'keyUp', key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
};

try {
    await driver.boot(BASE);
    await driver.openPage('voxel-proposal-proof');
    const epoch0 = Math.floor(Date.now() / 1000) - 3;
    const text = `voxelroyale v1\nseed 7331\nepoch0 ${epoch0}\nroundsecs 8\n--\n`;
    await driver.eval(`__lit.doc.addCard(48, 140, 1100, 'voxel', ${JSON.stringify(text)}); __lit.doc.dirty(); __lit.syncCards()`, true);
    await driver.waitFor(`(__lit.voxelApi?.length ?? 0) > 0 && !!document.querySelector('.voxelgame canvas')`, { timeout: 60000, label: 'voxel api' });
    await driver.frames(10);
    await centerVoxel();
    await driver.clickQuery(`document.querySelector('.voxelgame canvas')`);
    await sleep(100);
    // The proposal proof is not a bot-combat measurement. Calm bot fire
    // so a lucky hit cannot race the exact epoch health assertion; world
    // edits and round state still run normally.
    await driver.eval(`__lit.voxelApi[0]?.calmBots?.()`, true);

    // Enter edit mode through real input and fly a little upward/forward
    // with the creative camera. Then aim down-forward and press Q.
    await key('c', 'KeyC', 67);
    await sleep(120);
    const em = await state();
    check('C enters creative edit mode', em.editMode === true && em.camera.mode === 'free', JSON.stringify({ editMode: em.editMode, camera: em.camera }));
    await driver.eval(`__lit.voxelApi[0].look(Math.PI * 0.15, -0.35)`, true);
    await driver.frames(2);
    const r0 = await state();
    await key('q', 'KeyQ', 81);
    await sleep(300);
    const proposed = await state();
    console.log(`  proposal state: round ${r0.round} pending ${proposed.pendingProposals}, ops ${proposed.opCount}`);
    check('Q writes a shared wall proposal', proposed.pendingProposals === 1, JSON.stringify({ pending: proposed.pendingProposals, proposals: proposed.proposals }));
    check('proposal is document text', await driver.eval(`!!__lit.cards.find((c) => c.kind === 'voxel')?.text?.includes('\\npr|')`, true));
    const pr = proposed.proposals?.[0];
    const beforeType = pr ? await driver.eval(`__lit.voxelApi[0].blockAt(${pr.x}, ${pr.y}, ${pr.z})`, true) : -1;
    check('proposal does not affect the current round', beforeType === 0, `blockAt=${beforeType}`);

    const shotGhost = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/voxel-proposal-ghost.png', Buffer.from(shotGhost.data, 'base64'));

    // Leave edit mode, harvest one battle block, then cross the wall-clock
    // epoch. The wall commits; the battle scar drops out because battle ops
    // are round-scoped state, while both stay in the document as history.
    await key('c', 'KeyC', 67);
    await driver.eval(`__lit.voxelApi[0].look(Math.PI * 0.15, -0.45)`, true);
    await driver.clickQuery(`document.querySelector('.voxelgame canvas')`);
    await sleep(160);
    const scar = await state();
    check('combat harvest writes round-scoped state', scar.blocksBroken > 0 && scar.opCount > 0, JSON.stringify({ broken: scar.blocksBroken, ops: scar.opCount }));
    const round0 = scar.round;
    const crossed = await driver.waitFor(`__lit.voxelApi[0].state().round > ${round0}`, { timeout: 12000, label: 'round epoch boundary' }).catch(() => false);
    check('round epoch boundary crosses', crossed === true);
    await sleep(350);
    const after = await state();
    const wallType = pr ? await driver.eval(`__lit.voxelApi[0].blockAt(${pr.x}, ${pr.y}, ${pr.z})`, true) : -1;
    console.log(`  epoch: round ${round0} → ${after.round}, wall type ${wallType}, pending ${after.pendingProposals}`);
    check('proposal becomes terrain after the epoch', wallType === pr.type, `blockAt=${wallType}, want ${pr?.type}`);
    check('accepted proposal leaves the pending ghost list', after.pendingProposals === 0, `${after.pendingProposals}`);
    check('round reset restores health and keeps battle history', after.health === 100 && after.opCount >= scar.opCount, JSON.stringify({ health: after.health, ops: [scar.opCount, after.opCount] }));

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/voxel-proposal-applied.png', Buffer.from(shot.data, 'base64'));
    console.log('  screenshots /tmp/voxel-proposal-ghost.png /tmp/voxel-proposal-applied.png');
    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|__diff|127\.0\.0\.1:7347|pkg(-lite)? is stale/i.test(e));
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
