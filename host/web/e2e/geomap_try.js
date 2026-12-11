// Geographic ink anchoring end to end: the cadastral fixture's note and
// survey ink are stored as longitude/latitude properties, real input draws
// another stroke, and pan, zoom and reload all repaint that geography at
// the Web-Mercator position the stored coordinates predict.
//
//   LITERATE_E2E_SHELL=1 LIT_WASM_REBUILD=0 node e2e/geomap_try.js
import { Driver } from './drive.js';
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

const sampleExpr = `JSON.stringify((() => {
    const project = (lon, lat, zoom) => {
        const scale = 256 * 2 ** zoom;
        const x = ((lon + 180) / 360) * scale;
        const s = Math.sin((Math.max(-85.05112878, Math.min(85.05112878, lat)) * Math.PI) / 180);
        const y = (0.5 - Math.log((1 + s) / (1 - s)) / (4 * Math.PI)) * scale;
        return [x, y];
    };
    const viewProject = (cam, lon, lat, w, h) => {
        const [cx, cy] = project(cam.lon, cam.lat, cam.zoom);
        const [x, y] = project(lon, lat, cam.zoom);
        return [x - cx + w / 2, y - cy + h / 2];
    };
    const el = document.querySelector('.geomap');
    const card = __lit.cards.find((c) => c.kind === 'geomap');
    if (!el || !card) return { missing: true };
    const rect = el.getBoundingClientRect();
    const w = el.clientWidth || rect.width, h = el.clientHeight || rect.height;
    const cam = JSON.parse(card.props?.geocam ?? 'null');
    const inks = Object.entries(card.props ?? {})
        .filter(([k]) => k.startsWith('geoink.'))
        .map(([k, v]) => {
            const s = JSON.parse(v);
            const first = s.points?.[0] ?? null;
            return {
                k,
                n: s.points?.length ?? 0,
                first,
                screen: first && cam ? viewProject(cam, first[0], first[1], w, h) : null,
            };
        });
    const notes = Object.entries(card.props ?? {})
        .filter(([k]) => k.startsWith('geonote.'))
        .map(([k, v]) => {
            const n = JSON.parse(v);
            const eln = document.querySelector('[data-geonote="' + k + '"]');
            const expected = cam ? viewProject(cam, n.lon, n.lat, w, h) : null;
            const actual = eln ? [parseFloat(eln.style.left), parseFloat(eln.style.top)] : null;
            return {
                k,
                text: n.text,
                expected,
                actual,
                diff: expected && actual ? Math.hypot(expected[0] - actual[0], expected[1] - actual[1]) : null,
            };
        });
    const inkdom = inks.map((ink) => {
        const p = document.querySelector('[data-geoink="' + ink.k + '"]');
        const m = p?.getAttribute('d')?.match(/^M(-?\\d+(?:\\.\\d+)?),(-?\\d+(?:\\.\\d+)?)/);
        const actual = m ? [Number(m[1]), Number(m[2])] : null;
        return {
            k: ink.k,
            actual,
            expected: ink.screen,
            diff: ink.screen && actual ? Math.hypot(ink.screen[0] - actual[0], ink.screen[1] - actual[1]) : null,
        };
    });
    return {
        missing: false,
        cam,
        rect: { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom, width: rect.width, height: rect.height },
        layout: { w, h, scaleX: rect.width / w, scaleY: rect.height / h },
        viewport: { w: innerWidth, h: innerHeight },
        features: Number(document.querySelector('[data-feature-count]')?.dataset.featureCount ?? 0),
        inks,
        notes,
        inkdom,
        camProp: card.props?.geocam ?? '',
    };
})())`;

const { base, close: closeVite } = await serve();
let d;
try {
    d = await Driver.launch({ headless: process.env.HEADED !== '1', args: ['--window-size=1280,900'] });
    await d.boot(`${base}?home`);
    await d.openPage('env/cadastral', { listed: true, timeout: 60000 });
    await d.waitForEl('.geomap .geoink', { timeout: 20000, visible: true });
    await d.eval(`__lit.centerCard(__lit.cards.find((c) => c.kind === 'geomap')?.id ?? '')`);
    await d.frames(3);
    const sample = async () => JSON.parse(await d.eval(sampleExpr));
    const initial = await sample();
    const survey0 = initial.inkdom.find((x) => x.k === 'geoink.survey-note');
    const note0 = initial.notes.find((x) => x.k === 'geonote.P-102');
    check('the cadastral fixture mounts its map, parcels, ink and note', !initial.missing && initial.features === 4 && !!survey0 && !!note0, JSON.stringify({ missing: initial.missing, features: initial.features, survey: !!survey0, note: !!note0 }));
    check('the seeded survey ink starts on its stored geography', !!survey0 && survey0.diff !== null && survey0.diff < 1.5, JSON.stringify(survey0));
    check('the seeded parcel note starts on its stored geography', !!note0 && note0.diff !== null && note0.diff < 1.5, JSON.stringify(note0));

    const visiblePoint = (s, fx = 0.5, fy = 0.5) => {
        const x0 = Math.max(s.rect.left, 8), x1 = Math.min(s.rect.right, s.viewport.w - 8);
        const y0 = Math.max(s.rect.top, 8), y1 = Math.min(s.rect.bottom, s.viewport.h - 8);
        return {
            x: x0 + (x1 - x0) * fx,
            y: y0 + (y1 - y0) * fy,
            localX: (x0 + (x1 - x0) * fx - s.rect.left) / s.layout.scaleX,
            localY: (y0 + (y1 - y0) * fy - s.rect.top) / s.layout.scaleY,
        };
    };

    await d.eval(`__lit.tool = 'draw'`);
    const beforeDraw = await sample();
    const dp = visiblePoint(beforeDraw, 0.47, 0.45);
    const inkKeys0 = new Set(beforeDraw.inks.map((x) => x.k));
    const drawHit = await d.eval(`(() => { const e = document.elementFromPoint(${dp.x}, ${dp.y}); const g = document.querySelector('.geomap'); const cardEl = g?.closest('.card'); const chain = []; for (let n = e; n && chain.length < 7; n = n.parentElement) chain.push((n.tagName ?? '?').toLowerCase() + (n.className && typeof n.className === 'string' ? '.' + n.className.split(/\s+/).filter(Boolean).slice(0, 3).join('.') : '')); return { x: ${dp.x}, y: ${dp.y}, hit: chain.join(' < '), geomapPE: g ? getComputedStyle(g).pointerEvents : null, cardPE: cardEl ? getComputedStyle(cardEl).pointerEvents : null, cardsPE: getComputedStyle(document.querySelector('.cards')).pointerEvents, canvasPE: getComputedStyle(document.querySelector('canvas')).pointerEvents }; })()`);
    console.log(`[geomap] draw hit ${JSON.stringify(drawHit)}`);
    await d.stroke([[dp.x, dp.y], [dp.x + 28, dp.y + 12], [dp.x + 55, dp.y + 30]]);
    await d.waitFor(`(() => { const c = __lit.cards.find((c) => c.kind === 'geomap'); return Object.keys(c?.props ?? {}).filter((k) => k.startsWith('geoink.')).length > ${inkKeys0.size}; })()`, { timeout: 10000, label: 'drawn geographic ink committed' });
    await d.eval(`__lit.tool = 'cursor'`);
    const afterDraw = await sample();
    const drawn = afterDraw.inks.find((x) => !inkKeys0.has(x.k));
    const drawErr = drawn?.screen ? Math.hypot(drawn.screen[0] - dp.localX, drawn.screen[1] - dp.localY) : null;
    check('a real pointer stroke becomes longitude/latitude page data', !!drawn && drawn.n >= 2 && Number.isFinite(drawn.first?.[0]) && Number.isFinite(drawn.first?.[1]), JSON.stringify(drawn));
    check('the drawn stroke round-trips to its input screen position', drawErr !== null && drawErr < 2.5, JSON.stringify({ drawErr, local: [dp.localX, dp.localY], screen: drawn?.screen }));
    const drawnKey = drawn?.k ?? '';

    const beforePan = await sample();
    const panCam0 = beforePan.camProp;
    const pp = visiblePoint(beforePan, 0.5, 0.5);
    await d.stroke([[pp.x, pp.y], [pp.x + 82, pp.y + 4], [pp.x + 132, pp.y + 38]]);
    await d.waitFor(`(() => { const c = __lit.cards.find((c) => c.kind === 'geomap'); return (c?.props?.geocam ?? '') !== ${JSON.stringify(panCam0)}; })()`, { timeout: 10000, label: 'pan camera persisted' });
    const afterPan = await sample();
    const panInk = afterPan.inkdom.find((x) => x.k === drawnKey);
    const panNote = afterPan.notes.find((x) => x.k === 'geonote.P-102');
    const beforeInk = beforePan.inkdom.find((x) => x.k === drawnKey);
    const moved = beforeInk?.actual && panInk?.actual ? Math.hypot(panInk.actual[0] - beforeInk.actual[0], panInk.actual[1] - beforeInk.actual[1]) : 0;
    check('panning moves the ink across the screen', moved > 30, JSON.stringify({ moved, before: beforeInk?.actual, after: panInk?.actual }));
    check('panned ink still paints at its stored longitude/latitude', !!panInk && panInk.diff !== null && panInk.diff < 1.5, JSON.stringify(panInk));
    check('the parcel note follows the same land through the pan', !!panNote && panNote.diff !== null && panNote.diff < 1.5, JSON.stringify(panNote));

    const beforeZoom = await sample();
    const zp = visiblePoint(beforeZoom, 0.5, 0.5);
    await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: Math.round(zp.x), y: Math.round(zp.y), deltaX: 0, deltaY: 240 });
    await d.waitFor(`(() => { const c = __lit.cards.find((c) => c.kind === 'geomap'); const cam = JSON.parse(c?.props?.geocam ?? 'null'); return cam && cam.zoom < ${beforeZoom.cam?.zoom ?? 99}; })()`, { timeout: 10000, label: 'wheel zoom persisted' });
    const afterZoom = await sample();
    const zoomInk = afterZoom.inkdom.find((x) => x.k === drawnKey);
    const zoomNote = afterZoom.notes.find((x) => x.k === 'geonote.P-102');
    check('wheel zoom changes the stored camera', !!afterZoom.cam && afterZoom.cam.zoom < beforeZoom.cam.zoom, JSON.stringify({ before: beforeZoom.cam, after: afterZoom.cam }));
    check('zoomed ink still paints at its stored longitude/latitude', !!zoomInk && zoomInk.diff !== null && zoomInk.diff < 1.5, JSON.stringify(zoomInk));
    check('the parcel note follows the same land through the zoom', !!zoomNote && zoomNote.diff !== null && zoomNote.diff < 1.5, JSON.stringify(zoomNote));

    await d.eval(`(async () => { __lit.doc.flush(); await __lit.saveWs(); })()`, true);
    await d.waitForIdle();
    const wantKeys = afterZoom.inks.map((x) => x.k).sort();
    await d.send('Page.reload', {});
    await d.waitForApp();
    await d.waitForPage('cadastral', { timeout: 60000 });
    await d.waitForEl('.geomap .geoink', { timeout: 20000, visible: true });
    const back = await sample();
    const backKeys = back.inks.map((x) => x.k).sort();
    const backInk = back.inkdom.find((x) => x.k === drawnKey);
    const backNote = back.notes.find((x) => x.k === 'geonote.P-102');
    check('the reload preserves the drawn geographic ink', JSON.stringify(backKeys) === JSON.stringify(wantKeys), JSON.stringify({ before: wantKeys, after: backKeys }));
    check('reloaded ink still paints at its stored longitude/latitude', !!backInk && backInk.diff !== null && backInk.diff < 1.5, JSON.stringify(backInk));
    check('the reloaded parcel note still marks the same land', !!backNote && backNote.diff !== null && backNote.diff < 1.5, JSON.stringify(backNote));
    const appErrors = d.consoleErrors.filter((x) => !x.includes('tile.openstreetmap.org') && !x.includes('net::ERR_INTERNET_DISCONNECTED') && !x.includes('net::ERR_CONNECTION') && !x.includes('/__diff/health'));
    check('the browser console stays clean outside raster-tile network noise', appErrors.length === 0, appErrors.slice(-3).join(' | '));
} catch (e) {
    check('the geomap browser proof ran to completion', false, e?.stack ?? String(e));
} finally {
    await d?.close().catch(() => {});
    await closeVite();
}
console.log(`\ngeomap: ${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
