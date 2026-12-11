// Driver-placed portals (`host::portal`): a `use host` script mounts a
// bake of a named page over the chrome, `screen` anchors a fixed
// viewport rect in CSS px, `canvas` rides the sheet's pan/zoom;
// `interactive` keeps the bake's [[link]] hit regions live (a click
// navigates, a real host action the driver reads off `host::page()`),
// `readonly` is an inert raster. Portals are per-frame fx: stop
// emitting and they retract; session end clears all.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

const PLACER = `use game;
use host;
while !game::quitting() {
    host::portal_screen("tour-menu", 60.0spx, 60.0spx, 700.0spx, 440.0spx, "interactive");
    host::portal_canvas("help", 0.0spx, 0.0spx, 420.0spx, 300.0spx, "readonly");
    game::yield_frame();
}
`;

// Emits for ~0.5s, then keeps ticking with nothing placed. The
// per-frame lease must retract the portal while the driver still runs.
const FLICKER = `use game;
use host;
let t = 0.0;
while !game::quitting() && t < 0.5 {
    host::portal_screen("help", 200.0spx, 200.0spx, 300.0spx, 200.0spx, "interactive");
    t += game::input().dt;
    game::yield_frame();
}
while !game::quitting() {
    game::yield_frame();
}
`;

try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(1000);

    // ---- two placements, one per anchor+mode combo -----------------
    await ev(`__lit.tour.start(${JSON.stringify(PLACER)})`);
    await d.waitFor(`__lit.tour.on()`, { timeout: 15000, label: 'driver up' });
    await d.waitFor(`__lit.tour.portals().length === 2`, { timeout: 8000, label: 'portals emitted' });
    const ps = await ev(`__lit.tour.portals()`);
    const scr = ps.find((p) => p.name === 'tour-menu');
    const cnv = ps.find((p) => p.name === 'help');
    check('screen-anchored rect through', !!scr && scr.x === 60 && scr.w === 700 && scr.mode === 'interactive', JSON.stringify(scr));
    check('canvas-anchored rect through', !!cnv && cnv.anchor === 'canvas' && cnv.mode === 'readonly', JSON.stringify(cnv));

    await d.waitFor(`document.querySelector('.driverportal[data-driver-portal="tour-menu"]')`, {
        timeout: 8000,
        label: 'menu portal mounted',
    });
    const rect = await ev(`(() => {
        const el = document.querySelector('.driverportal[data-driver-portal="tour-menu"]');
        const r = el.getBoundingClientRect();
        return { x: r.x, y: r.y, w: r.width, h: r.height, pe: getComputedStyle(el).pointerEvents };
    })()`);
    check('portal sits at the emitted rect',
        Math.abs(rect.x - 60) < 3 && Math.abs(rect.y - 60) < 3 && Math.abs(rect.w - 700) < 4 && Math.abs(rect.h - 440) < 4,
        JSON.stringify(rect));
    check('interactive portal takes events', rect.pe === 'auto', rect.pe);

    const ro = await ev(`(() => {
        const el = document.querySelector('.driverportal[data-driver-portal="help"]');
        return el ? { ro: el.classList.contains('ro'), pe: getComputedStyle(el).pointerEvents } : null;
    })()`);
    check('readonly portal is inert', !!ro && ro.ro && ro.pe === 'none', JSON.stringify(ro));

    // ---- the bake: real content + live link hit regions ------------
    await d.waitFor(`document.querySelectorAll('.driverportal[data-driver-portal="tour-menu"] .dportlink').length >= 4`, {
        timeout: 15000,
        label: 'link regions baked',
    });
    const titles = await ev(`[...document.querySelectorAll('.driverportal[data-driver-portal="tour-menu"] .dportlink')].map(a => a.title)`);
    check('menu links are the three paths (+ the games backlink)',
        titles.includes('help') && titles.includes('keys') && titles.includes('meridian-games'),
        JSON.stringify(titles));
    check('bake painted', !!(await ev(`document.querySelector('.driverportal[data-driver-portal="tour-menu"] canvas.dportimg')`)));

    // ---- a link click is a host action: it navigates ---------------
    await ev(`document.querySelector('.driverportal[data-driver-portal="tour-menu"] .dportlink[title="help"]').click()`);
    await d.waitFor(`__lit.doc.name() === 'help'`, { timeout: 10000, label: 'link walked' });
    check('interactive link click walks the page', true);

    // ---- session end clears every portal ---------------------------
    await ev(`__lit.tour.stop()`);
    await sleep(400);
    check('stopTour drops the portals', (await ev(`__lit.tour.portals().length`)) === 0);
    check('portal DOM gone', (await ev(`document.querySelectorAll('.driverportal').length`)) === 0);

    // ---- the per-frame lease: stop emitting and it retracts --------
    await ev(`__lit.tour.start(${JSON.stringify(FLICKER)})`);
    await d.waitFor(`document.querySelector('.driverportal[data-driver-portal="help"]')`, {
        timeout: 8000,
        label: 'flicker portal up',
    });
    await d.waitFor(`!document.querySelector('.driverportal[data-driver-portal="help"]') && __lit.tour.on()`, {
        timeout: 8000,
        label: 'lease expired while driver still runs',
    });
    check('un-emitted portal retracts, driver still on', true);
    await ev(`__lit.tour.stop()`);
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
