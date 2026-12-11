// The world (docs/world.md): `#/@lat,lon` opens the fullscreen real-world
// mode, the ground streams in from open tiles, the walker lands on a
// street, a page can be taken in hand and set down as a poster, the spot
// persists on the page's meta, and Esc comes back to the page.
// r[verify spot.world.mode]
// r[verify spot.world.tiles.sources]
// r[verify spot.world.ground.terrain]
// r[verify spot.world.buildings]
// r[verify spot.world.player]
// r[verify spot.world.poster]
// r[verify spot.world.pose]
// r[verify spot.world.pose.handles]
// r[verify spot.fields]
// r[verify spot.world.search]
// r[verify spot.world.edit]
// r[verify spot.world.roads]
// r[verify spot.world.tiles.cache]
// r[verify spot.anchor]
// r[verify spot.world.visit]
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const state = () => ev(`__lit.worldMode && __lit.worldMode.state()`);

// Sayulita, Nayarit. A town with buildings, a beach and the sea in one tile
const LAT = 20.8698, LON = -105.4409;

try {
    await d.boot(BASE);
    const page0 = await ev(`__lit.doc.name()`);

    await ev(`location.hash = '#/@${LAT},${LON}'`);
    // a cold vite transforms three.js + rapier on this first import
    await d.waitFor(`!!(__lit.worldMode)`, { timeout: 150000, label: 'world mounted' });
    check('world root is fullscreen', await ev(`(() => { const r = document.querySelector('.worldmode-root').getBoundingClientRect(); return r.width >= innerWidth - 2 && r.height >= innerHeight - 2; })()`));

    // the ground arrives: 3×3 tiles, the one underfoot with buildings
    check('ground streams in', await eventually(async () => {
        const s = await state();
        return s && s.tiles.filter((t) => t.ground).length >= 9;
    }, { timeout: 90000 }), JSON.stringify((await state())?.tiles));
    const s1 = await state();
    check('no tile failed', s1.tiles.every((t) => !t.failed), JSON.stringify(s1.tiles));
    check('buildings under the town', s1.tiles.some((t) => t.buildings > 100), JSON.stringify(s1.tiles.map((t) => t.buildings)));
    check('walker unfrozen on the ground', await eventually(async () => !(await state()).frozen));
    const s2 = await state();
    check('standing just above the terrain', s2.ground !== null && s2.y > s2.ground && s2.y < s2.ground + 4, `y ${s2.y} ground ${s2.ground}`);
    check('landed on a road, not the bare point', !!s2.spawn?.road, JSON.stringify(s2.spawn));
    check('URL follows the walker', await eventually(async () => /^#\/@-?[\d.]+,-?[\d.]+/.test(await ev(`location.hash`))));
    check('roads are lettered and the woods have trees', s1.tiles.some((t) => t.names > 0) && s1.tiles.some((t) => t.trees > 0), JSON.stringify(s1.tiles.map((t) => [t.names, t.trees])));
    check('tiles went into the byte cache', (await ev(`caches.open('nina-tiles').then((c) => c.keys()).then((k) => k.length)`)) > 9);

    // keys are the world's: `/` opens the finder, esc closes it, focus comes back
    await ev(`document.querySelector('.worldmode').focus()`);
    await d.key('/');
    check('/ opens the finder', await eventually(async () => (await state()).finder && (await ev(`document.activeElement.tagName`)) === 'INPUT'));
    await d.key('Escape');
    check('esc closes the finder and the world keeps focus', await eventually(async () => !(await state()).finder && (await ev(`document.activeElement.className`)) === 'worldmode'));
    check('the world is still open (esc did not leave)', !!(await ev(`__lit.worldMode`)));
    const found = await ev(`__lit.worldMode.search('sayu')`);
    check('the finder knows Sayulita', Array.isArray(found) && found[0]?.name === 'Sayulita', JSON.stringify(found?.slice(0, 2)));

    // the building editor: look at a wall, select, raise, revert
    const bld = await eventually(async () => {
        for (const yaw of [0, 60, 120, 180, 240, 300]) {
            await ev(`__lit.worldMode.look(${yaw}, 4)`);
            await new Promise((r) => setTimeout(r, 120));
            const b = await ev(`__lit.worldMode.building()`);
            if (b) return b;
        }
        return null;
    }, { timeout: 10000 });
    check('a building is under the crosshair somewhere around', !!bld, JSON.stringify(bld));
    if (bld) {
        const sel = await ev(`__lit.worldMode.edit('select')`);
        check('b selects it', sel && sel.key === bld.key, JSON.stringify(sel));
        await ev(`__lit.worldMode.edit('height', ${(bld.h + 10).toFixed(1)})`);
        check('the edit lands and the tile rebuilds', await eventually(async () => {
            const b = await ev(`__lit.worldMode.building()`);
            return b && b.key === bld.key && Math.abs(b.h - (bld.h + 10)) < 0.01 && (await state()).edits === 1;
        }, { timeout: 8000 }), JSON.stringify(await ev(`__lit.worldMode.building()`)));
        check('the edit is remembered', (await ev(`localStorage.getItem('nina:world:edits')`) ?? '').includes(bld.key));
        await ev(`__lit.worldMode.edit('revert'); __lit.worldMode.edit('done')`);
        check('revert forgets it', await eventually(async () => (await state()).edits === 0 && !(await state()).selected));
    }

    // across the continent: the finder takes us to the campus, the frame
    // re-origins, the shipped pages hang there (anchored at mint)
    const campus = await ev(`__lit.worldMode.search('marietta college')`);
    check('the finder knows the campus', campus[0]?.name === 'Marietta College', JSON.stringify(campus?.slice(0, 2)));
    await ev(`__lit.worldMode.goTo(${JSON.stringify(campus[0])})`);
    check('arrived in Marietta on a street', await eventually(async () => {
        const s = await state();
        return !s.frozen && Math.abs(s.lat - 39.4155) < 0.01 && Math.abs(s.lon + 81.4484) < 0.01 && s.spawn?.road;
    }, { timeout: 90000 }), JSON.stringify(await state()));
    check('origin moved with us', Math.abs((await state()).origin.lat - 39.4155) < 0.05);
    // the seed is still minting the bundle (slow on the debug wasm); the
    // spot cache fills behind it from 460+ page handles
    check('the shelf fills with the bundle', await eventually(async () => (await ev(`__lit.pages.length`)) > 400, { timeout: 240000 }), String(await ev(`__lit.pages.length`)));
    check('the campus is hung with the shipped pages', await eventually(async () => (await state()).posters.filter((p) => p.placed).length > 300, { timeout: 150000 }), String((await state()).posters.length));
    // and back to the beach for the walk and the placing
    await ev(`__lit.worldMode.tp(${LAT}, ${LON}, 0, false)`);
    check('back on the beach, on a street', await eventually(async () => { const s = await state(); return !s.frozen && Math.abs(s.lat - LAT) < 0.01; }, { timeout: 90000 }));

    // walk: w for a moment moves north (−z)
    const p0 = await state();
    await ev(`document.querySelector('.worldmode').focus()`);
    await d.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'w', code: 'KeyW', windowsVirtualKeyCode: 87 });
    await new Promise((r) => setTimeout(r, 700));
    await d.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'w', code: 'KeyW', windowsVirtualKeyCode: 87 });
    const p1 = await state();
    const moved = Math.hypot(p1.lat - p0.lat, p1.lon - p0.lon) * 111000;
    check('w walks', moved > 0.8 && moved < 20, `moved ${moved.toFixed(2)} m`);

    // take a page in hand, set it down, commit → meta.spot on the page
    const page = await ev(`__lit.pages[0].name`);
    check('pickUp takes a page in hand', await ev(`__lit.worldMode.pickUp(${JSON.stringify(page)})`));
    check('posing state names the page', (await state()).posing === page);
    await ev(`__lit.worldMode.look(0, -12)`);
    await new Promise((r) => setTimeout(r, 400));

    // handles: pin the poster, drag the up arrow, turn it by its ring,
    // size it by its bar, each a real pointer drag on the handle the
    // controls themselves say is there; the camera must not look while
    // a handle is held
    const mySpot = async () => (await state()).posters.find((q) => q.page === page)?.spot;
    const carried = await mySpot();
    check('the carried poster stands clear of the ground', carried && carried.alt > 0.15, JSON.stringify(carried));
    const yaw0 = (await state()).yaw;
    check('h pins the poster and shows handles', (await ev(`__lit.worldMode.pose('handles')`))?.mode === 'move' && (await state()).handles?.mode === 'move');
    check('h again goes back to carrying', (await d.key('h'), await eventually(async () => (await state()).handles === null && (await state()).posing === page)));
    await d.key('h');
    check('and h pins once more', await eventually(async () => (await state()).handles?.mode === 'move'));
    check('tab cycles to turn', (await d.key('Tab'), (await state()).handles?.mode === 'turn'));
    await ev(`__lit.worldMode.pose('mode', 'move')`);
    await new Promise((r) => setTimeout(r, 300));
    const handle = (axis) => ev(`__lit.worldMode.pose('handle', ${JSON.stringify(axis)})`);
    const onScreen = (h) => h && h.x !== undefined && h.x > 0 && h.y > 0;
    // drag a handle `px` pixels along a screen direction (dx, dy)
    const dragHandle = async (h, dx, dy, px = 80) => {
        const n = Math.hypot(dx, dy) || 1;
        const pts = [0, 0.25, 0.5, 0.75, 1].map((t) => [h.x + (dx / n) * px * t, h.y + (dy / n) * px * t]);
        await d.stroke(pts, { stepMs: 30 });
        await new Promise((r) => setTimeout(r, 300));
    };
    // move: the up arrow lifts
    const hy = await handle('Y');
    check('the up arrow is on screen', onScreen(hy), JSON.stringify(hy));
    const q0 = await mySpot();
    if (onScreen(hy)) await dragHandle(hy, 0, -1);
    const q1 = await mySpot();
    check('dragging the arrow lifts the poster', q0 && q1 && q1.alt > q0.alt + 0.1, `alt ${q0?.alt} → ${q1?.alt}`);
    check('the camera did not look while a handle was held', Math.abs((await state()).yaw - yaw0) < 0.5, `yaw ${yaw0} → ${(await state()).yaw}`);
    // size: the bar, dragged outward from the poster's centre, widens
    check('3 switches to size', (await ev(`__lit.worldMode.pose('mode', 'size')`))?.mode === 'size');
    await new Promise((r) => setTimeout(r, 200));
    const hx = await handle('X');
    const centre = await handle('centre');
    check('the width bar is on screen', onScreen(hx) && onScreen(centre), JSON.stringify([hx, centre]));
    if (onScreen(hx) && onScreen(centre)) await dragHandle(hx, hx.x - centre.x, hx.y - centre.y, 60);
    const q2 = await mySpot();
    check('dragging the bar widens the poster', q2 && q2.w > (q1?.w ?? 1.2) * 1.03, `w ${q1?.w} → ${q2?.w}`);
    // turn: the yaw ring (the poster's own up axis) turns it, and only it
    check('2 switches to turn', (await ev(`__lit.worldMode.pose('mode', 'turn')`))?.mode === 'turn');
    await new Promise((r) => setTimeout(r, 200));
    const hr = await handle('Y');
    check('the yaw ring is on screen', onScreen(hr), JSON.stringify(hr));
    if (onScreen(hr)) await dragHandle(hr, 1, 0);
    const q3 = await mySpot();
    const dyaw = Math.abs((((q3?.yaw ?? 0) - (q2?.yaw ?? 0)) % 360 + 540) % 360 - 180);
    check('dragging the ring turns the poster', q3 && dyaw > 2 && Math.abs(q3.pitch ?? 0) < 1, `yaw ${q2?.yaw} → ${q3?.yaw} (pitch ${q3?.pitch})`);
    // commit from the handles: carrying again would re-aim the poster
    const r = await ev(`__lit.worldMode.commit()`);
    check('commit while pinned clears the handles', (await state()).handles === null && (await state()).posing === null);
    check('commit returns the spot', r && r.page === page && Number.isFinite(r.spot.lat), JSON.stringify(r));
    check('poster stands and bakes', await eventually(async () => {
        const s = await state();
        const p = s.posters.find((q) => q.page === page);
        return p && p.placed && p.baked;
    }, { timeout: 60000 }), JSON.stringify((await state()).posters.filter((q) => q.page === page)));
    // "take me to its spot": the route lands in front of the poster, facing it
    await ev(`__lit.worldMode.tp(${LAT + 0.004}, ${LON}, 0, false)`);
    await ev(`location.hash = '#/@?visit=' + ${JSON.stringify(page)}`);
    check('visit lands in front of the poster', await eventually(async () => {
        const s = await state();
        const k = Math.cos((s.lat * Math.PI) / 180);
        const dist = Math.hypot((s.lat - r.spot.lat) * 111320, (s.lon - r.spot.lon) * 111320 * k);
        return !s.frozen && dist > 1.5 && dist < 4.5 && Math.abs((((s.yaw - (r.spot.yaw + 180)) % 360) + 540) % 360 - 180) < 5;
    }, { timeout: 20000 }), JSON.stringify(await state()).slice(0, 200));
    // esc leaves back to the page; the spot is on the page's meta
    await d.key('Escape');
    check('esc leaves the world', await eventually(async () => !(await ev(`__lit.worldMode`)) && !(await ev(`!!document.querySelector('.worldmode-root')`))));
    check('back on a page URL', !(await ev(`location.hash.startsWith('#/@')`)), await ev(`location.hash`));
    await d.openPage(page);
    const spotJson = await ev(`__lit.doc.page.metaGet('spot')`);
    const spot = (() => { try { return JSON.parse(spotJson); } catch { return null; } })();
    check('meta.spot written on the page, with the handles\' pose', spot && Math.abs(spot.lat - LAT) < 0.01 && Math.abs(spot.lon - LON) < 0.01 && spot.w === r.spot.w && spot.w > 1.2 && spot.alt > 0.3, String(spotJson));
} catch (e) {
    ok = false;
    console.log(`  FAIL threw — ${e?.stack ?? e}`);
} finally {
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
