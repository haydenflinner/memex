/**
 * prod_audit. The "behaves simply and intuitively" pass over the live
 * library welcome page. One headless visitor drives the real UI end to
 * end and asserts what a newcomer actually experiences:
 *
 *   join     the library handshake lands (conn + mounted doc) and the
 *            .bootveil drops when the page mounts, not at the 12s belt.
 *   paint    the arrival page frames its own content (no author-camera
 *            blank), texts bake, and [[link]] anchors materialize.
 *   links    a real click on each canvas-text proselink navigates, and
 *            the destination page puts content on screen.
 *   hash     a mid-session `#/name` change (back button, pasted URL)
 *            resolves library pages through the library-aware router.
 *   pedal    a real click on the tape pedal opens the creation stage
 *            with `front` cleared. The replay's code cards are visible,
 *            not filtered by the reader face.
 *   errors   zero console/Log-domain errors across the whole run.
 *
 *   node e2e/prod_audit.js (audits nina.family
 *   LIT_TARGET=http://localhost:59270/?library=…) audits a dev join
 *
 * Nothing here writes to the shared library: clicks only follow links and
 * open the stage's scratch doc. (A dblclick-plants-a-card check would
 * need a write cap and cleanup, deliberately out of scope.)
 */
import { Driver } from '../drive.js';

const TARGET = process.env.LIT_TARGET ?? 'https://nina.family/';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let failures = 0;
const check = (name, ok, detail = '') => {
    console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? '  — ' + detail : ''}`);
    if (!ok) failures++;
};

const d = await Driver.launch({ headless: true, args: ['--window-size=1600x1200'] });
const ev = (expr) => d.eval(`(() => { ${expr} })()`);
const lit = (expr) => ev(`const l = window.__lit; if (!l) return null; ${expr}`);

/** Content items (cards + texts) whose plane rect intersects the view. */
const itemsInView = () =>
    lit(`
        const el = document.querySelector('.cards');
        const m = getComputedStyle(el).transform;
        const p = m === 'none' ? [1,0,0,1,0,0] : m.match(/matrix\\(([^)]+)\\)/)[1].split(',').map(Number);
        const inv = (px, py) => {
            const det = p[0]*p[3] - p[1]*p[2];
            return det === 0 ? {x:0,y:0} : {
                x: ( p[3]*(px - p[4] - 0) - p[2]*(py - p[5])) / det,
                y: (-p[1]*(px - p[4]) + p[0]*(py - p[5])) / det,
            };
        };
        const tl = inv(0, 0), br = inv(innerWidth, innerHeight);
        const items = [
            ...l.cards.map(c => ({ x0: c.x, y0: c.y, x1: c.x + (c.w || 300), y1: c.y + (c.h || 120) })),
            ...(l.doc?.texts?.() ?? []).map(t => ({ x0: t.x, y0: t.y - (t.size || 20), x1: t.x + (t.content||'').length * (t.size||20) * .6, y1: t.y })),
        ];
        const vis = items.filter(i => i.x1 >= tl.x && i.x0 <= br.x && i.y1 >= tl.y && i.y0 <= br.y);
        return { vis: vis.length, total: items.length };
    `);

const docId = () => lit(`return l.doc?.id ?? null`);

/** Wait for the mounted library doc to change away from `prev`. */
async function waitNav(prev, ms = 20000) {
    const t0 = Date.now();
    for (;;) {
        const id = await docId();
        if (id && id !== prev) return id;
        if (Date.now() - t0 > ms) return null;
        await sleep(300);
    }
}

/** After a nav: settle, then assert the page put content on screen. */
async function checkLanded(name, prev) {
    const id = await waitNav(prev);
    check(`${name}: navigates`, !!id, id ? `doc ${id.slice(0, 40)}…` : 'doc never changed');
    if (!id) return null;
    await sleep(5000); // replica streams, bakes land
    const v = await itemsInView();
    check(`${name}: content in view`, !!v && v.vis > 0, v && `${v.vis}/${v.total} items`);
    return id;
}

try {
    console.log(`auditing ${TARGET}`);
    await d.navigate(TARGET);

    // ── join ──────────────────────────────────────────────────────
    const t0 = Date.now();
    let joined = null;
    for (let i = 0; i < 240 && !joined; i++) {
        joined = await lit(`return { conn: l.library?.().connected ?? false, doc: !!l.doc, veil: !!document.querySelector('.bootveil') }`).catch(() => null);
        if (joined?.conn && joined?.doc) break;
        joined = null;
        await sleep(500);
    }
    check('join: library connected', !!joined?.conn, joined ? `${((Date.now() - t0) / 1000).toFixed(1)}s` : '120s timeout');
    check('join: doc mounted', !!joined?.doc);
    if (!joined) throw new Error('join never completed — remaining checks skipped');

    // The veil may persist a beat past conn, it must drop with mount,
    // not ride the 12s fallback. Give it 4s of grace.
    let veilDown = joined.veil === false;
    for (let i = 0; i < 8 && !veilDown; i++) {
        await sleep(500);
        veilDown = (await ev(`return !document.querySelector('.bootveil')`)) === true;
    }
    check('join: veil dropped at mount', veilDown);

    // ── paint ─────────────────────────────────────────────────────
    // The arrival view inherits the author's parked camera; the refit
    // fires only once the replica streams real content, poll for the
    // landing like the anchor wait below, not a fixed nap.
    let wv = null;
    for (let i = 0; i < 60 && !(wv?.vis > 0); i++) {
        wv = await itemsInView();
        if (!(wv?.vis > 0)) await sleep(750);
    }
    check('paint: welcome content in view', !!wv && wv.vis > 0, wv && `${wv.vis}/${wv.total} items`);

    // [[link]] anchors arrive with the typst bakes, poll for them.
    let links = [];
    for (let i = 0; i < 40 && !links.length; i++) {
        links = await ev(`return [...document.querySelectorAll('a.proselink')].map(a => a.getAttribute('href')).filter(h => h && h.startsWith('#'))`) ?? [];
        if (!links.length) await sleep(750);
    }
    check('paint: [[link]] anchors baked', links.length > 0, `${links.length} anchors: ${links.join(' ')}`);

    // ── links ─────────────────────────────────────────────────────
    const welcomeId = await docId();
    for (const href of links.slice(0, 4)) {
        const name = href.slice(1);
        const ok = await ev(`
            const a = [...document.querySelectorAll('a.proselink')].find(a => a.getAttribute('href') === ${JSON.stringify(href)});
            if (!a) return false;
            a.scrollIntoView({ block: 'nearest', inline: 'nearest' });
            const r = a.getBoundingClientRect();
            window.__auditClick = { x: r.left + r.width/2, y: r.top + r.height/2 };
            return true;
        `);
        if (!ok) { check(`link ${name}: navigates`, false, 'anchor vanished'); continue; }
        const pt = await ev(`return window.__auditClick`);
        const prev = await docId();
        await d.click(pt.x, pt.y);
        await checkLanded(`link ${name}`, prev);
        // back to welcome for the next link
        await ev(`location.hash = '#/welcome'; return 1`);
        await waitNav(await docId());
        await sleep(2500);
    }

    // ── hash nav ──────────────────────────────────────────────────
    if (!links.includes('#help')) {
        const prev = await docId();
        await ev(`location.hash = '#/help'; return 1`);
        await checkLanded('hash #help', prev);
        await ev(`location.hash = '#/welcome'; return 1`);
        await waitNav(await docId());
        await sleep(2500);
    } // else help was already click-verified above

    // ── pedal → stage shows the code face ─────────────────────────
    const tape = await lit(`
        const c = l.cards.find(c => c.kind === 'prose' && (c.text || '').trimStart().startsWith('// edittape'));
        if (!c) return null;
        // The pedal's own DOM rect, the hit band (x .. x+TAPE_DITTY_W,
        // y .. y+proseH) is bake-dependent, so click what a user sees.
        const r = document.querySelector('[data-card-id="' + c.id + '"]')?.getBoundingClientRect();
        return r ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null;
    `);
    check('pedal: tape card present', !!tape);
    if (tape) {
        const pt = tape;
        await d.click(pt.x, pt.y);
        await sleep(2500);
        const st = await lit(`
            return { stage: l.stage ? { i: l.stage.i, n: l.stage.n, playing: l.stage.playing } : null, front: l.front, doc: l.doc?.id };
        `);
        check('pedal: stage opens', !!st?.stage, st?.stage ? `${st.stage.i}/${st.stage.n}` : 'no stage state');
        check('pedal: reader face off during replay', st?.front === false, `front=${st?.front}`);
        if (st?.stage) {
            // The tape types code cards, give it a few beats and look
            // for a code card with growing content.
            let codeLen = 0;
            for (let i = 0; i < 20; i++) {
                codeLen = await lit(`return Math.max(0, ...l.cards.filter(c => c.kind === 'code').map(c => (c.text || '').length))`) ?? 0;
                if (codeLen > 100) break;
                await sleep(700);
            }
            check('pedal: replay types visible code', codeLen > 100, `longest code card ${codeLen} chars`);
            await d.key('Escape'); // leave the stage
            await sleep(1000);
        }
    }

    // ── errors ────────────────────────────────────────────────────
    const errs = d.consoleErrors.filter((e) => !/ERR_CONNECTION_REFUSED.*127\.0\.0\.1:7347/.test(e));
    check('errors: no console/Log errors', errs.length === 0, errs.slice(0, 3).join(' | '));

    console.log(failures ? `\n${failures} check(s) failed` : '\nall checks passed');
} finally {
    await d.close().catch(() => {});
}
process.exit(failures ? 1 : 0);
