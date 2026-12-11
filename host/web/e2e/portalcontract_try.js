/**
 * Portal input contract e2e. Real CDP input only:
 * still maps do not walk through on content clicks, the target tag does,
 * declared link insets follow their own links, and live+play portals
 * keep pointer/key/wheel input in place under a visible focus lease.
 *
 *   node e2e/portalcontract_try.js
 */
import { Driver, eventually, elapse } from './drive.js';
import { serve } from './serve.js';

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true });

const gameSrc = `use game;

let clicks = 0;
let keys = 0;
let wheels = 0;
while !game::quitting() {
    for ev in game::events() {
        match ev {
            Ev::MouseDown { x = _x, y = _y, button = _b } => { clicks += 1; },
            Ev::KeyDown { key = _k } => { keys += 1; },
            Ev::Wheel { x = _x, y = _y, dx = _dx, dy = _dy } => { wheels += 1; },
            _ => {}
        }
    }
    game::rect(80.0px, 80.0px, 180.0px, 100.0px, if clicks > 0 { "#dd3344" } else { "#2244cc" }, "", 0.0px);
    game::rect(300.0px, 80.0px, 100.0px, 100.0px, if keys > 0 { "#22aa55" } else { "#333333" }, "", 0.0px);
    game::rect(440.0px, 80.0px, 100.0px, 100.0px, if wheels > 0 { "#ddaa22" } else { "#333333" }, "", 0.0px);
    game::text(80.0px, 220.0px, f"c{clicks} k{keys} w{wheels}", 24.0px, "#111111");
    game::yield_frame();
}
`;

async function pixelInPortal(sel, fx = 0.24, fy = 0.76) {
    return d.eval(`(() => {
        const cnv = document.querySelector(${JSON.stringify(sel)});
        if (!cnv) return null;
        const g = cnv.getContext('2d');
        const x = Math.floor(cnv.width * ${fx}), y = Math.floor(cnv.height * ${fy});
        return [...g.getImageData(x, y, 1, 1).data];
    })()`);
}

async function clickPointIn(sel, fx, fy) {
    const p = await d.eval(`(() => {
        const el = document.querySelector(${JSON.stringify(sel)});
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width * ${fx}, y: r.top + r.height * ${fy}, w: r.width, h: r.height };
    })()`);
    if (!p) throw new Error(`no element ${sel}`);
    await d.click(p.x, p.y);
    return p;
}

try {
    await d.boot(BASE);
    await d.waitFor('__lit.doc && __lit.doc.name()', { timeout: 15000 });

    // Target and destinations. Canvas and prose links point at different
    // pages so the test proves the destination is the link's own.
    await d.openPage('zzpc-target');
    await d.eval(`(() => {
        const doc = __lit.doc;
        doc.page.upsertText('', '[[zzpc-dest]]', 90, 90, 34, 0.1, 0.3, 0.9, 1);
        doc.addCard(80, 190, 430, 'prose', 'A prose link to [[zzpc-prose|the prose destination]] inside a portal.\\n');
        doc.dirty(); doc.flush();
    })()`);
    await d.waitForIdle();
    await d.openPage('zzpc-dest');
    await d.eval(`__lit.doc.addCard(40, 40, 300, 'prose', 'canvas destination\\n'); __lit.doc.dirty(); __lit.doc.flush()`);
    await d.waitForIdle();
    await d.openPage('zzpc-prose');
    await d.eval(`__lit.doc.addCard(40, 40, 300, 'prose', 'prose destination\\n'); __lit.doc.dirty(); __lit.doc.flush()`);
    await d.waitForIdle();

    // Game target, then the host page with one inert map, one links map,
    // and one declared play inset.
    await d.openPage('zzpc-game');
    await d.eval(`(() => {
        __lit.doc.addCard(40, 40, 760, 'code', ${JSON.stringify(gameSrc)});
        __lit.doc.dirty(); __lit.doc.flush();
    })()`);
    await d.waitForIdle();

    await d.openPage('zzpc-home');
    const ids = await d.eval(`(() => {
        const doc = __lit.doc;
        const still = doc.addCard(40, 40, 360, 'portal', 'zzpc-target\\n');
        doc.setCardRect(still, 40, 40, 360, 270);
        const linked = doc.addCard(440, 40, 360, 'portal', 'zzpc-target\\nlinks\\n');
        doc.setCardRect(linked, 440, 40, 360, 270);
        const play = doc.addCard(840, 40, 420, 'portal', 'zzpc-game\\nlive\\nplay\\n');
        doc.setCardRect(play, 840, 40, 420, 315);
        const playdup = doc.addCard(1160, 620, 80, 'portal', 'zzpc-game\\nlive\\nplay\\n');
        doc.setCardRect(playdup, 1160, 620, 80, 60);
        const watch = doc.addCard(1040, 620, 80, 'portal', 'zzpc-game\\nlive\\n');
        doc.setCardRect(watch, 1040, 620, 80, 60);
        const watch2 = doc.addCard(920, 620, 80, 'portal', 'zzpc-game\\nlive\\n');
        doc.setCardRect(watch2, 920, 620, 80, 60);
        doc.dirty(); __lit.syncCards();
        return { still, linked, play, playdup, watch, watch2 };
    })()`);
    check('contract probe portals created', !!ids.still && !!ids.linked && !!ids.play);
    await d.waitFor(`__lit.portalBmp['${ids.still}'] instanceof ImageBitmap`, { timeout: 20000, label: 'still bake' });
    await d.waitFor(`__lit.portalBmp['${ids.linked}'] instanceof ImageBitmap`, { timeout: 20000, label: 'links bake' });
    await d.waitFor(`__lit.livePortals.some(p => p.id === '${ids.play}' && p.slot !== null && p.frames > 2)`, {
        timeout: 20000,
        label: 'play portal running',
    });
    await d.waitFor(`['${ids.watch}', '${ids.watch2}', '${ids.playdup}'].every(id => __lit.livePortals.some(p => p.id === id && p.slot !== null))`, {
        timeout: 20000,
        label: 'sharing probe portals running',
    });
    const slots = await d.eval(`Object.fromEntries(__lit.livePortals.map(p => [p.id, p.slot]))`);
    check(
        'two non-play live portals share one session',
        slots[ids.watch] === slots[ids.watch2],
        JSON.stringify(slots),
    );
    check(
        'two play portals do not share a session',
        slots[ids.play] !== slots[ids.playdup],
        JSON.stringify(slots),
    );

    // Row 1: content in an undeclared still map is inert. The explicit
    // target tag is the walk-through control.
    const before = await d.eval(`__lit.doc.name()`);
    await clickPointIn(`.card[data-card-id="${ids.still}"] .portalframe`, 0.55, 0.55);
    await elapse(150, 'a navigation would begin synchronously after the real click');
    check('plain click inside still map stays on host', (await d.eval(`__lit.doc.name()`)) === before, `${before} → ${await d.eval(`__lit.doc.name()`)}`);
    await d.clickEl(`.card[data-card-id="${ids.still}"] .portaltag`);
    await d.waitForPage('zzpc-target', { timeout: 10000 });
    check('target tag walks through', true);

    // Row 2: declared links hit their own destinations. Canvas first,
    // then back home for the prose link.
    await d.openPage('zzpc-home');
    await d.waitFor(`document.querySelectorAll('.card[data-card-id="${ids.linked}"] .portallink').length >= 2`, {
        timeout: 15000,
        label: 'portal link hit regions',
    });
    const titles = await d.eval(`[...document.querySelectorAll('.card[data-card-id="${ids.linked}"] .portallink')].map(a => a.title)`);
    check('canvas and prose links both mounted', titles.includes('zzpc-dest') && titles.includes('zzpc-prose'), JSON.stringify(titles));
    await d.clickEl(`.card[data-card-id="${ids.linked}"] .portallink[title="zzpc-dest"]`);
    await d.waitForPage('zzpc-dest', { timeout: 10000 });
    check('canvas link inside declared map opens its destination', true);
    await d.openPage('zzpc-home');
    await d.waitFor(`document.querySelectorAll('.card[data-card-id="${ids.linked}"] .portallink').length >= 2`, { timeout: 15000, label: 'portal links rebaked after return' });
    await d.clickEl(`.card[data-card-id="${ids.linked}"] .portallink[title="zzpc-prose"]`);
    await d.waitForPage('zzpc-prose', { timeout: 10000 });
    check('prose link inside declared map opens its destination', true);

    // Row 3/4: play in place. Before focus a key is page input, not game
    // input. The first click focuses the inset and reaches the game.
    await d.openPage('zzpc-home');
    await d.waitFor(`__lit.livePortals.some(p => p.id === '${ids.play}' && p.frames > 2)`, { timeout: 15000, label: 'play portal running again' });
    const base = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.12, 0.82);
    await d.key('x');
    await elapse(180, 'two or more 60 Hz frames after the unfocused key');
    const keyBase = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.30, 0.82);
    const afterUnfocusedKey = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.30, 0.82);
    check('key before focus does not reach play portal', JSON.stringify(afterUnfocusedKey) === JSON.stringify(keyBase), `${keyBase} → ${afterUnfocusedKey}`);

    await clickPointIn(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.35, 0.45);
    await d.waitFor(`document.activeElement === document.querySelector('.card[data-card-id="${ids.play}"] canvas.portalimg')`, {
        timeout: 5000,
        label: 'play canvas focused',
    });
    check('play portal stays on host and takes focus', (await d.eval(`__lit.doc.name()`)) === 'zzpc-home');
    await d.waitFor(`(() => { const p = __lit.livePortals.find(p => p.id === '${ids.play}'); return p && p.frames > 4; })()`, { timeout: 5000 });
    const afterClick = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.12, 0.82);
    check('play click reaches game in place', JSON.stringify(afterClick) !== JSON.stringify(base), `${base} → ${afterClick}`);

    await d.key('x');
    await eventually(async () => {
        const px = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.30, 0.82);
        return JSON.stringify(px) !== JSON.stringify(keyBase);
    }, { timeout: 3000 });
    const afterKey = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.30, 0.82);
    check('key after click-to-enter reaches game', JSON.stringify(afterKey) !== JSON.stringify(keyBase), `${keyBase} → ${afterKey}`);

    // Focused wheel is game input; it must not pan the outer sheet.
    const pan0 = await d.eval(`document.querySelector(".cards")?.style.transform ?? ""`);
    await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: Math.round((await d.eval(`document.querySelector('.card[data-card-id="${ids.play}"] canvas.portalimg').getBoundingClientRect().left`)) + 80), y: Math.round((await d.eval(`document.querySelector('.card[data-card-id="${ids.play}"] canvas.portalimg').getBoundingClientRect().top`)) + 80), deltaX: 0, deltaY: 240 });
    await eventually(async () => {
        const px = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.42, 0.82);
        return JSON.stringify(px) !== JSON.stringify(base);
    }, { timeout: 3000 });
    const afterWheel = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.42, 0.82);
    check('focused wheel reaches game', JSON.stringify(afterWheel) !== JSON.stringify(base), `${base} → ${afterWheel}`);
    check('focused wheel does not pan outer sheet', (await d.eval(`document.querySelector(".cards")?.style.transform ?? ""`)) === pan0, `${pan0} → ${await d.eval(`document.querySelector(".cards")?.style.transform ?? ""`)}`);

    // Escape releases the lease. The next key is outside the game again.
    await d.key('Escape');
    await d.waitFor(`document.activeElement !== document.querySelector('.card[data-card-id="${ids.play}"] canvas.portalimg')`, { timeout: 5000, label: 'escape released focus' });
    check('Escape releases the input lease', true);
    await d.key('z');
    await elapse(180, 'two or more 60 Hz frames after the post-release key');
    const afterReleasedKey = await pixelInPortal(`.card[data-card-id="${ids.play}"] canvas.portalimg`, 0.30, 0.82);
    check('key after Escape does not reach game', JSON.stringify(afterReleasedKey) === JSON.stringify(afterKey), `${afterKey} → ${afterReleasedKey}`);

    // Unfocused wheel belongs to the outer sheet again.
    const pan1 = await d.eval(`document.querySelector(".cards")?.style.transform ?? ""`);
    const wheelPt = await d.eval(`(() => { const r = document.querySelector('.card[data-card-id="${ids.play}"] canvas.portalimg').getBoundingClientRect(); return { x: Math.round(r.left + 80), y: Math.round(r.top + 80) }; })()`);
    await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: wheelPt.x, y: wheelPt.y, deltaX: 0, deltaY: -240 });
    await eventually(async () => (await d.eval(`document.querySelector(".cards")?.style.transform ?? ""`)) !== pan1, { timeout: 2000 });
    check('unfocused wheel pans outer sheet', (await d.eval(`document.querySelector(".cards")?.style.transform ?? ""`)) !== pan1, `${pan1} → ${await d.eval(`document.querySelector(".cards")?.style.transform ?? ""`)}`);

    const live = await d.eval(`__lit.livePortals`);
    check('play portal stayed alive', live.some(p => p.id === ids.play && !p.dead), JSON.stringify(live));
} catch (e) {
    failed++;
    console.log(`  FAIL ${e.message}`);
} finally {
    await d.close();
    closeVite();
}

console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
