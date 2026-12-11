// Library card: double-tap space toggles creative fly. Space rises,
// shift sinks, gravity comes back when you land. `e` on a card opens
// its card for editing; `api.enter()` (same as `e` on the library card)
// mounts a library inside the library and Esc peels it.
import { Driver, elapse, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

const space = { windowsVirtualKeyCode: 32, key: ' ', code: 'Space' };
const shift = { windowsVirtualKeyCode: 16, key: 'Shift', code: 'ShiftLeft' };
const down = (k) => d.send('Input.dispatchKeyEvent', { type: 'keyDown', ...k });
const up = (k) => d.send('Input.dispatchKeyEvent', { type: 'keyUp', ...k });
const state = () => ev(`__lit.worldApi[0].state()`);
const worldCount = () => ev(`document.querySelectorAll('.world3d').length`);
// a double-tap is a timed gesture: the taps must land on separate sim
// frames (≈5 frames apart, well inside the double-tap window)
const doubleSpace = async () => {
    await d.key(' ');
    await elapse(80, 'double-tap gesture: second tap on a later sim frame');
    await d.key(' ');
};

try {
    await d.boot(BASE);
    await d.openPage('zz-worldfly');

    // a code card low enough on the wall to be aimable + the world card
    const ids = await ev(`(() => {
        const code = __lit.doc.addCard(617, 1950, 420, 'code', 'let speed = 42');
        const library = __lit.doc.addCard(617, 600, 420, 'world', ''); // the card kind is 'world' (the 3D library card)
        __lit.doc.dirty();
        __lit.syncCards();
        return { code, library };
    })()`);
    await d.waitFor(`__lit.worldApi.length === 1`, { timeout: 20000 });
    await ev(`document.querySelector('.world3d').focus()`);
    await d.waitFor(`document.activeElement === document.querySelector('.world3d') && !!__lit.worldApi[0].state()`, { label: 'world focused + live' });

    const s0 = await state();
    check('library is up, not flying', s0 && s0.fly === false, JSON.stringify(s0));

    // --- creative fly: double-tap space ---
    await doubleSpace();
    check('2×space toggles fly', await eventually(async () => (await state()).fly === true));

    // hold space, rise
    const y0 = (await state()).pos.y;
    await down(space);
    await elapse(600, 'a held key: the rise is proportional to hold time');
    await up(space);
    const y1 = (await state()).pos.y;
    check('space rises while flying', y1 > y0 + 0.5, `y ${y0} → ${y1}`);

    // hold shift, sink
    await down(shift);
    await elapse(600, 'a held key: the sink is proportional to hold time');
    await up(shift);
    const y2 = (await state()).pos.y;
    check('shift sinks while flying', y2 < y1 - 0.5, `y ${y1} → ${y2}`);

    // double-tap off → gravity takes you down
    await doubleSpace();
    check('2×space lands', await eventually(async () => (await state()).fly === false));
    const y3 = (await state()).pos.y;
    let y4 = y3;
    await eventually(async () => (y4 = (await state()).pos.y) < y3, { timeout: 3000 });
    check('gravity resumes after landing', y4 < y3, `y ${y3} → ${y4}`);

    // --- e on a card opens the card for editing ---
    // aim at the code card: card center (827, 1974) → wall (≈0, ≈2.2)
    const pos = (await state()).pos;
    const eye = { x: pos.x, y: pos.y + 0.85, z: pos.z };
    const card = { x: 0, y: 13.76 - 1974 / 170, z: 0.12 };
    const dx = card.x - eye.x, dy = card.y - eye.y, dz = card.z - eye.z;
    const len = Math.hypot(dx, dy, dz);
    const pitch = Math.asin(dy / len);
    const yaw = Math.atan2(-dx, -dz);
    await ev(`__lit.worldApi[0].look(${yaw}, ${pitch})`);
    await d.frames(2); // the aim ray is cast on the next sim frame
    await d.key('e');
    check('e on a card opens its card for edit', await eventually(async () => (await ev(`__lit.mode`)) === 'edit'), await ev('__lit.mode'));
    check('the card card got the focus',
        await eventually(async () => (await ev(`__lit.cmView('${ids.code}')?.hasFocus ?? false`)) === true));

    // --- library inside the library ---
    await ev(`document.querySelector('.world3d').focus()`);
    await ev(`__lit.worldApi[0].enter()`);
    await d.waitFor(`document.querySelectorAll('.world3d').length === 2`, { timeout: 20000 });
    check('nested library mounted', (await worldCount()) === 2);
    check('parent reports depth 1', await eventually(async () => (await state()).depth === 1));

    // Esc peels the inner library, parent takes the keys back
    await d.key('Escape');
    check('esc peels the nested library', await eventually(async () => (await worldCount()) === 1));
    check('depth back to 0', (await state()).depth === 0);
    check('parent wrap focused again',
        (await ev(`document.activeElement === document.querySelector('.world3d')`)) === true);

    // root Esc bubbles to the page, draw mode
    await ev(`__lit.worldApi[0].enter()`);
    await d.waitFor(`document.querySelectorAll('.world3d').length === 2`, { timeout: 20000 });
    await d.key('Escape');
    await d.waitFor(`document.querySelectorAll('.world3d').length === 1`, { timeout: 5000, label: 'first esc peeled the nested library' });
    await d.key('Escape');
    check('esc at the root bubbles to the page', await eventually(async () => (await ev(`__lit.mode`)) === 'draw'), await ev('__lit.mode'));
} finally {
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
