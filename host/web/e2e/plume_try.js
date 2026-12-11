/** The geography primitive and the small CAMEO-style plume page
 *  (`fields/geo`, `fields/plume`) in the browser.
 *
 *  (1) The geo kit's checks pass: known city distances/bearings, Web
 *      Mercator's fixed points, a fitted Houston round trip, and the
 *      embedded Natural Earth city positions within tolerance.
 *  (2) The plume chapter compiles and its Gaussian-plume checks pass.
 *  (3) The page is a hazmat tool a reader can operate: widget cards for
 *      the release scenario, a map, a raster plume, labels and legend.
 *  (4) A real slider edit rewrites the scenario and the raster changes.
 *
 *    ../../tools/build-lock node e2e/plume_try.js
 */
// r[verify geo.values]
// r[verify geo.measure]
// r[verify geo.projection]
// r[verify geo.geojson]
// r[verify geo.offline]
// r[verify geo.scene]
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const NOISE = /WebGPU|webgpu|favicon|7347|__diff\/health|pkg-lite is stale|ERR_CONNECTION_REFUSED|serviceWorker/i;

async function openAndCheck(page, minChecks) {
    await ev(`window.__plumePrev = __lit.report ?? null`);
    await d.openPage(page, { listed: true, timeout: 90000 });
    await ev(`__lit.runChecks()`);
    await d.waitFor(`(() => { const r = __lit.report; return !!r && r !== window.__plumePrev && ((r.results ?? []).length >= ${minChecks} || !!r.compileError); })()`, { timeout: 240000, label: `${page} checks` });
    const rep = await ev(`JSON.parse(JSON.stringify((() => { const r = __lit.report; const rs = r.results ?? []; return { count: rs.length, passed: rs.filter((x) => x.ok).length, compileError: r.compileError ?? null, fails: rs.filter((x) => !x.ok).slice(0, 5) }; })()))`);
    check(`${page} compiles`, rep.compileError == null, rep.compileError);
    check(`${page} runs ${minChecks}+ checks, all pass`, rep.count >= minChecks && rep.passed === rep.count, JSON.stringify(rep).slice(0, 1200));
    return rep;
}

const PRIMS = '((__lit.game.rep() || {}).prims || [])';
const rasterSig = () => ev(`JSON.stringify((() => {
    const p = ${PRIMS}.find((p) => p.kind === 'image' && p.px_w === 48 && p.px_h === 32);
    if (!p) return null;
    let u8 = p.bytes?.u8;
    if (!u8 && typeof p.data === 'string') u8 = Uint8Array.from(atob(p.data), (c) => c.charCodeAt(0));
    let sum = 0, opaque = 0;
    if (u8) { for (let i = 0; i < u8.length; i += 4) { sum = (sum + u8[i] * 3 + u8[i+1] * 5 + u8[i+2] * 7 + u8[i+3]) % 1000003; if (u8[i+3] > 0) opaque++; } }
    return { w: p.px_w, h: p.px_h, sum, opaque, bytes: !!u8 };
})())`).then(JSON.parse);

try {
    await d.boot(BASE);

    // (1) the primitive's measurable coordinate oracle, in the browser.
    await openAndCheck('fields/geo', 20);

    // (2) the hazmat page and its own checks.
    await openAndCheck('fields/plume', 4);
    await d.waitFor(`document.querySelectorAll('.wgt').length >= 7`, { timeout: 60000, label: 'scenario widgets' });
    const env = await ev(`JSON.parse(JSON.stringify((() => { const e = __lit.liveEnv ?? {}; return { chemical: e.chemical, q: e.q_release, u: e.u_wind, c1: e.center1k, c5: e.center5k, reach: e.reach1 }; })()))`);
    check('scenario bindings reach the page', env.chemical === 'chlorine' && env.q === 2 && env.u === 4, JSON.stringify(env));
    check('centreline concentrations are positive and disperse downwind', env.c1 > 0 && env.c5 > 0 && env.c1 > env.c5, JSON.stringify(env));

    // (3) the map raster and vector geography are really drawn.
    await ev('__lit.game.on() || __lit.game.start()');
    await d.waitFor('__lit.game.frames() > 1', { timeout: 120000, label: 'the plume game runs' });
    await d.waitFor(`(() => { const p = ${PRIMS}.find((p) => p.kind === 'image' && p.px_w === 48 && p.px_h === 32); return !!p; })()`, { timeout: 120000, label: 'plume raster prim' });
    await d.waitFor(`(() => { const ps = ${PRIMS}; return ps.filter((p) => p.kind === 'path').length > 20 && ps.filter((p) => p.kind === 'text').length >= 6; })()`, { timeout: 60000, label: 'map vector prims' });
    const sig0 = await rasterSig();
    check('plume raster has the authored grid and painted footprint', sig0 && sig0.w === 48 && sig0.h === 32 && sig0.opaque > 20, JSON.stringify(sig0));

    // (4) use real input on the wind-speed slider. End moves it to 20;
    // the widget rewrites its own source, the env rebakes, and the raster
    // changes because the Gaussian denominator depends on wind speed.
    const wid = await ev(`(__lit.cards.find((c) => c.kind === 'widget' && c.text.startsWith('wind_speed\\n')) ?? {}).id`);
    check('wind-speed widget is on the page', !!wid, String(wid));
    await ev(`(() => { const c = __lit.cards.find((c) => c.id === '${wid}'); __lit.centerOn(c.x + 220, c.y + 120); })()`);
    await elapse(500, 'the widget centres');
    await d.clickEl(`[data-card-id="${wid}"] .wgt input[type=range]`);
    await d.key('End');
    await d.waitFor(`(__lit.cards.find((c) => c.id === '${wid}')?.text ?? '').includes('= 20')`, { timeout: 30000, label: 'wind slider rewrite' });
    await d.waitFor(`__lit.liveEnv?.u_wind === 20`, { timeout: 90000, label: 'wind rebake' });
    await d.waitFor(`(() => { const p = ${PRIMS}.find((p) => p.kind === 'image' && p.px_w === 48 && p.px_h === 32); return !!p; })()`, { timeout: 90000, label: 'plume raster after edit' });
    await elapse(1000, 'the restarted game paints');
    const sig1 = await rasterSig();
    check('the plume raster answers the edited wind', sig1 && sig0 && sig1.sum !== sig0.sum, `${sig0?.sum} → ${sig1?.sum}`);

    const errs = d.consoleErrors.filter((e) => !NOISE.test(e));
    check('no console errors', errs.length === 0, errs.join(' | ').slice(0, 500));
} finally {
    for (const e of d.consoleErrors) if (!NOISE.test(e)) console.log('console.error:', e);
    await d.close();
    await closeVite();
}
console.log(ok ? 'plume ok' : 'PLUME FAILED');
process.exit(ok ? 0 : 1);
