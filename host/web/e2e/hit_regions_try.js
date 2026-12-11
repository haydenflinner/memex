// A press lands on the poke region that covers what is drawn, not the
// region's own rect: the `.vizpoke` overlay used to skip specsPaint's
// y-mirror, so every region sat a mirror-flip off its drawing — on a
// symmetric board tapping one drawn pin opened the band on another.
// The probe reads the canvas's own pixels: each pin region must hold a
// drawn dot, then a press on one drawn dot's pixels must open that
// region's pin.
//
//   node e2e/hit_regions_try.js
//
// r[verify program.livelit.poke.hit]
import { readFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);

const d = await Driver.launch();
try {
    const ev = (e) => d.eval(e, true);
    const BOARD = `(__lit.cards.find((c) => c.text.includes('let board')) ?? { text: '' }).text.match(/let board = [^\\n]*/)?.[0] ?? ''`;
    const boardText = () => ev(BOARD, true);
    await d.boot(BASE);
    lap('booted');

    const GEO = readFileSync(new URL('../../../bots/society/georgie/geoboard.lina', import.meta.url), 'utf8');
    await d.openPage('hit-regions');
    await ev(`(() => {
        __lit.doc.addCard(40, 40, 760, 'code', ${JSON.stringify(GEO)});
        __lit.doc.dirty();
        __lit.syncCards();
        return true;
    })()`);
    await d.waitForIdle({ timeout: 60000 }).catch(() => {});
    await d.waitFor(`document.querySelector('.vizpoke[title="p0"]')`, { timeout: 120000, label: 'pins mounted' });
    // Centre the picture, then work in canvas backing px (2x css) so the
    // poke rects and the flood-filled dots share one frame.
    await ev(`(() => { const el = document.querySelector('.vizbody'); const r = el.getBoundingClientRect();
        const cr = document.querySelector('canvas').getBoundingClientRect();
        const p = __lit.s2p(r.x + r.width / 2 - cr.x, r.y + r.height / 2 - cr.y);
        __lit.centerOn(p[0], p[1]); })()`, true);
    await d.frames(2);

    const dump = await ev(`(() => {
        const cnv = document.querySelector('.vizbody canvas');
        const cr = cnv.getBoundingClientRect();
        const k = cr.width / cnv.width; // css px per backing px
        const g = cnv.getContext('2d');
        const { width: W, height: H } = cnv;
        const img = g.getImageData(0, 0, W, H).data;
        const dark = new Uint8Array(W * H);
        for (let i = 0; i < W * H; i++) {
            const o = i * 4;
            if (img[o] < 90 && img[o + 1] < 90 && img[o + 2] < 90 && img[o + 3] > 200) dark[i] = 1;
        }
        const seen = new Uint8Array(W * H);
        const dots = [];
        for (let i = 0; i < W * H; i++) {
            if (!dark[i] || seen[i]) continue;
            const q = [i]; seen[i] = 1;
            let n = 0, sx = 0, sy = 0;
            while (q.length) {
                const p = q.pop();
                const x = p % W, y = (p - x) / W;
                n++; sx += x; sy += y;
                for (const [dx, dy] of [[1,0],[-1,0],[0,1],[0,-1],[1,1],[1,-1],[-1,1],[-1,-1]]) {
                    const nx = x + dx, ny = y + dy;
                    if (nx < 0 || ny < 0 || nx >= W || ny >= H) continue;
                    const j = ny * W + nx;
                    if (dark[j] && !seen[j]) { seen[j] = 1; q.push(j); }
                }
            }
            if (n >= 40 && n <= 900) dots.push([sx / n, sy / n]);
        }
        const pokes = {};
        for (const p of document.querySelectorAll('.vizbody .vizpoke')) {
            if (!/^p\\d+$/.test(p.title)) continue;
            const r = p.getBoundingClientRect();
            pokes[p.title] = [(r.x - cr.x) / k, (r.y - cr.y) / k, r.width / k, r.height / k];
        }
        return JSON.stringify({ k, rect: [cr.x, cr.y], dots, pokes });
    })()`, true);
    const { k, rect, dots, pokes } = JSON.parse(dump ?? '{}');
    const titles = Object.keys(pokes ?? {});
    check('the pin regions mounted', titles.length >= 81, `found ${titles.length}`);
    check('the canvas holds dot-sized ink clusters', (dots ?? []).length >= titles.length, `found ${(dots ?? []).length}`);

    // Every pin region must cover a drawn dot — the mirror puts each
    // region over its own drawing; a flip leaves dots and regions in
    // opposite rows. A dot's centroid lands well inside the 40px pad.
    const inside = (r, [x, y]) => x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3];
    const covering = {};
    let covered = 0;
    for (const t of titles) {
        const hits = dots.filter((dt) => inside(pokes[t], dt));
        if (hits.length) { covered++; covering[t] = hits[0]; }
    }
    check('every pin region covers a drawn dot', covered === titles.length, `${covered}/${titles.length} covered`);

    // Press the drawn dot inside a top-row pin's region: spec space is
    // y-down, so the top drawn row is the one with the smallest y. The tap
    // target is the dot's pixels; find a pin whose own region is what a
    // finger would hit there — a scrim or sibling on top is reported,
    // not silently tapped through.
    const rowOrder = titles.filter((t) => covering[t]).sort((a, b) => covering[a][1] - covering[b][1]);
    const reach = await ev(`(() => {
        const k = ${k}, rx = ${rect[0]}, ry = ${rect[1]};
        const cov = ${JSON.stringify(Object.fromEntries(rowOrder.map((t) => [t, covering[t]])))};
        const order = ${JSON.stringify(rowOrder)};
        const out = [];
        let firstHit = null;
        for (const t of order) {
            const spot = cov[t];
            const x = rx + spot[0] * k, y = ry + spot[1] * k;
            const el = document.elementFromPoint(x, y);
            const on = el ? (el.classList?.contains('vizpoke') ? 'vizpoke:' + el.title : el.tagName + '.' + String(el.className).split(' ')[0]) : 'none';
            if (out.length < 8) out.push([t, on, Math.round(x), Math.round(y)]);
            if (on === 'vizpoke:' + t) { firstHit = [t, on, Math.round(x), Math.round(y)]; break; }
        }
        const scrims = document.querySelectorAll('.scrim').length;
        return JSON.stringify({ reach: out, firstHit, scrims });
    })()`, true);
    const { reach: tops, firstHit, scrims } = JSON.parse(reach ?? '{}');
    const wantT = firstHit?.[0] ?? rowOrder[0];
    const want = wantT?.slice(1);
    const spot = covering[wantT];
    check('a drawn pin sits under its own region', !!firstHit, JSON.stringify({ tops: tops?.slice(0, 6), scrims }));
    if (spot) {
        const css = [rect[0] + spot[0] * k, rect[1] + spot[1] * k];
        await d.mouse('mousePressed', css[0], css[1]);
        await d.mouse('mouseReleased', css[0], css[1]);
        await d.waitFor(`/let board = .*wip\\s*[:=]\\s*\\[\\s*${want}\\b/.test(${BOARD})`, { timeout: 90000, label: `wip opened on drawn pin ${want}` }).catch(() => {});
        // The `up`'s respond is a second round trip behind the `down`'s
        // write: waiting on `wip` alone reads the board mid-gesture.
        await d.waitFor(`/let board = .*live\\s*[:=]\\s*false/.test(${BOARD})`, { timeout: 90000, label: 'pen resolved' }).catch(() => {});
        const g = await boardText();
        const hit = new RegExp(`wip\\s*[:=]\\s*\\[\\s*${want}\\b`).test(g);
        if (!hit) {
            const probe = await ev(`(() => {
                const el = document.elementFromPoint(${css[0]}, ${css[1]});
                const pokes = [...document.querySelectorAll('.vizpoke')].map((p) => {
                    const r = p.getBoundingClientRect();
                    return [p.title, Math.round(r.x), Math.round(r.y), Math.round(r.width), Math.round(r.height)];
                }).filter(([, x, y]) => Math.abs(x - ${css[0]}) < 120 && Math.abs(y - ${css[1]}) < 120);
                return JSON.stringify({ at: el ? [el.tagName, el.className, el.title ?? ''] : null, pokes, tap: ${JSON.stringify(css)} });
            })()`, true);
            console.log(`    probe: ${probe}`);
        }
        check(`the press on the drawn pin opened wip=[${want}]`, hit, g);
        check('the gesture resolved (no dangling pen)', /live\s*[:=]\s*false/.test(g), g);
    }

    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|__diff\/health|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
    lap('done');
} finally {
    await d.close();
    closeVite();
}
process.exit(ok ? 0 : 1);
