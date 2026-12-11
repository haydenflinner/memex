// Suite: the legacy voxel card metabolism — EAT/SHIT/LIVE/DIE as page data.
// Hunger and digestion are fast local simulation; the causal operations
// are trusted-input document writes. `harm` is a test probe for the death
// boundary, while eat/shit/live themselves arrive through real key input.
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
const keyEvent = async (type, key, code, vk) => driver.send('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, text: type === 'keyUp' ? undefined : key });
const press = async (key, code, vk) => {
    await keyEvent('keyDown', key, code, vk);
    await keyEvent('keyUp', key, code, vk);
};
const voxelText = () => driver.eval(`__lit.doc.cards().find((c) => c.kind === 'voxel')?.text ?? ''`, true);

try {
    await driver.boot(BASE);
    // games/voxelroyale is a scene:: page now (scene_voxelroyale_try.js);
    // the legacy voxel card is proved on a scratch page that holds one.
    await driver.openPage('voxel-metabolism-proof');
    await driver.eval(`__lit.doc.addCard(48, 140, 1100, 'voxel', ${JSON.stringify('voxelroyale v1\nseed 7331\nepoch0 0\nroundsecs 90\n--\n')}); __lit.doc.dirty(); __lit.syncCards()`, true);
    const booted = await driver.waitFor(`!!document.querySelector('.voxelgame canvas') && (__lit.voxelApi?.length ?? 0) > 0`, {
        timeout: 60000,
        label: 'voxel metabolism canvas',
    }).catch(() => false);
    check('voxel card boots for metabolism', booted);

    // Keep the round boundary out of the measurement. This is setup of the
    // page clock before play, not gameplay input.
    await driver.eval(`(() => {
        const c = __lit.doc.cards().find((c) => c.kind === 'voxel');
        const epoch0 = Math.floor(Date.now() / 1000) - 1;
        const text = c.text.replace(/epoch0 \\d+\\nroundsecs \\d+/, 'epoch0 ' + epoch0 + '\\nroundsecs 90');
        __lit.doc.spliceCard(c.id, 0, c.text.length, text);
        __lit.doc.dirty(); __lit.syncCards();
    })()`, true);
    await driver.frames(6);
    await driver.eval(`(() => {
        const id = document.querySelector('.voxelgame')?.closest('.card')?.dataset.cardId;
        if (id) __lit.centerCard(id);
    })()`, true);
    await driver.frames(8);
    await driver.clickQuery(`document.querySelector('.voxelgame canvas')`);
    await sleep(160);
    // Metabolism needs a twenty-second observation window. Bots attacking
    // the idle body would make the probe measure combat rather than
    // digestion, so calm them as explicit harness setup; the lifecycle
    // inputs below remain real browser input.
    await driver.eval(`__lit.voxelApi[0].calmBots()`, true);

    const s0 = await state();
    console.log(`  initial metabolism: ${JSON.stringify({ health: s0.health, hunger: s0.hunger, fruit: s0.mats[8], gut: s0.gut, waste: s0.waste })}`);
    check('starts alive with hunger and fruit', s0.health === 100 && s0.hunger > 99 && (s0.mats[8] ?? 0) >= 3, JSON.stringify(s0.mats));

    await sleep(2200);
    const hungry = await state();
    console.log(`  hunger tick: ${s0.hunger.toFixed(2)} → ${hungry.hunger.toFixed(2)}`);
    check('hunger ticks down as a live stat', hungry.hunger < s0.hunger - 0.5, `${s0.hunger} → ${hungry.hunger}`);

    const fruit0 = hungry.mats[8] ?? 0;
    await press('f', 'KeyF', 70);
    await sleep(350);
    const ate = await state();
    const textAte = await voxelText();
    console.log(`  eat: hunger ${hungry.hunger.toFixed(1)} → ${ate.hunger.toFixed(1)}, fruit ${fruit0} → ${ate.mats[8]}, gut ${ate.gut}`);
    check('F eats real food through trusted input', (ate.mats[8] ?? 0) === fruit0 - 1 && ate.gut === 1, JSON.stringify({ fruit0, fruit: ate.mats[8], gut: ate.gut }));
    check('eating raises hunger', ate.hunger > hungry.hunger + 0.4, `${hungry.hunger} → ${ate.hunger}`);
    check('EAT is document text', /\|eat\|8\|34/.test(textAte), textAte.split('\n').filter((l) => l.includes('|eat|')).join(';'));

    await sleep(8600);
    const digested = await state();
    console.log(`  digestion: gut ${digested.gut}, waste ${digested.waste}, hunger ${digested.hunger.toFixed(1)}`);
    check('food becomes returnable waste instead of vanishing', digested.gut === 0 && digested.waste === 1, JSON.stringify({ gut: digested.gut, waste: digested.waste }));

    await press('g', 'KeyG', 71);
    await sleep(450);
    const shat = await state();
    const textShit = await voxelText();
    const sm = /\|shit\|(\d+)\|(\d+)\|(\d+)\|9/.exec(textShit);
    const humusThere = sm ? await driver.eval(`__lit.voxelApi[0].blockAt(${sm[1]}, ${sm[2]}, ${sm[3]})`, true) : 0;
    console.log(`  shit: waste ${digested.waste} → ${shat.waste}, humus at ${sm?.slice(1, 4)?.join(',')} type ${humusThere}`);
    check('G returns digested matter through trusted input', shat.waste === 0 && shat.lifeOps.shit >= 1, JSON.stringify({ waste: shat.waste, ops: shat.lifeOps }));
    check('SHIT becomes a real humus voxel in the world', sm && humusThere === 9, `${humusThere}`);

    // Death itself is a state boundary, not a mouse gesture; use the harm
    // probe to cross it deterministically after the input-driven loop above.
    await driver.eval(`__lit.voxelApi[0].harm(200)`, true);
    await sleep(650);
    const dead = await state();
    const deadText = await voxelText();
    const dm = /\|die\|(\d+)\|(\d+)\|(\d+)\|(\d+)/.exec(deadText);
    const humusNear = dm
        ? await driver.eval(`(() => {
            const api = __lit.voxelApi[0];
            let n = 0;
            for (let dx = -2; dx <= 2; dx++) for (let dy = 0; dy <= 2; dy++) for (let dz = -2; dz <= 2; dz++)
                if (api.blockAt(${dm[1]} + dx, ${dm[2]} + dy, ${dm[3]} + dz) === 9) n++;
            return n;
        })()`, true)
        : 0;
    console.log(`  death: dead ${dead.dead.toFixed?.(2)}, mass op ${dm?.[4]}, humus near ${humusNear}, mats ${JSON.stringify(dead.mats)}`);
    check('DIE is a first-class document state', dead.dead > 0 && dead.lifeOps.die === 1 && dm, JSON.stringify(dead.lifeOps));
    check('death drops carried matter as humus rather than deleting it', humusNear >= 2, `${humusNear}`);
    check('death strips the living inventory', Object.values(dead.mats).every((n) => !n), JSON.stringify(dead.mats));

    const waitLive = Math.max(0, 5.15 - dead.dead) * 1000;
    await sleep(waitLive);
    await press('r', 'KeyR', 82);
    await sleep(450);
    const alive = await state();
    const liveText = await voxelText();
    console.log(`  live: dead ${alive.dead}, health ${alive.health}, hunger ${alive.hunger.toFixed(1)}, live ops ${alive.lifeOps.live}`);
    check('R writes LIVE after the death pause', alive.dead === 0 && alive.health === 100 && alive.lifeOps.live === 1 && /\|live\|/.test(liveText), JSON.stringify(alive.lifeOps));
    check('living again starts light but sustained', alive.hunger > 64 && alive.hunger <= 65 && Object.values(alive.mats).every((n) => !n), JSON.stringify({ hunger: alive.hunger, mats: alive.mats }));

    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/voxel-metabolism.png', Buffer.from(shot.data, 'base64'));
    writeFileSync('/tmp/voxel-metabolism-state.json', JSON.stringify({ initial: s0, ate, digested, shat, dead, alive }, null, 2));
    console.log('  screenshot /tmp/voxel-metabolism.png');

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
