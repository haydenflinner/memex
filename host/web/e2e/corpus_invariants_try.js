// Corpus invariants: open every shipped page at a desktop size and at a
// phone size, and check global invariants that hold for every page. It
// turns "click around and notice what is broken" into a test.
//
// Method: enumeration over every page of `bundleSpecs()` × two
// viewports. Oracle: the invariants below, each with a name and a
// threshold. A page that breaks one is a violation, keyed
// `invariant viewport page`.
//
//   overlap         no two visible cards overlap by more than 8 page
//                   units in both axes (desktop) or 4 CSS px (phone
//                   column). The page's own flow (spec `page.flow.root`)
//                   promises this for cards outside every container.
//                   The deliberate cases are the ones that flow leaves
//                   out: a container and a card inside its frame (the
//                   app's own membership rule, `cardInside`), and page
//                   chrome (`eye`, `paper`, which never render).
//   errors          no error shown once the page settles: a prose card
//                   that failed to typeset, a compile error, a failing
//                   check, an error chip, a failure on the status line
//                   (`live: ×`). The exercise pages whose red checks are
//                   their subject are allowed (INTENT in corpus_probe.js).
//   console         no uncaught exception or console error while the page
//                   opened, other than the machine noise in CONSOLE_ENV.
//   load            the page settles within 10 s of the open.
//   phone.text      phone column only: Typst body text at least 9 CSS px
//                   on screen, and no visible HTML text under 9 px.
//   phone.targets   phone column only: no tappable control under 24x24
//                   CSS px (WCAG 2.5.8).
//   phone.overflow  phone column only: nothing wider than the screen.
//   phone.chrome    phone column only: the page title overlaps neither the
//                   status chip nor the sheet toggle at the top.
//   picker.once     the page picker lists each page once, for a few
//                   queries. Checked once per full run, not per page.
//   contrast.light  the page reads in the light theme: no DOM text under
//   contrast.dark   3:1 contrast against its ground, and no canvas raster
//                   whose ink nearly matches its dominant color (the
//                   "prose baked in the other theme's ink" signature).
//                   Checked at both viewports — dark gets caught on the
//                   phone column too.
//
// One line per page and viewport goes to the results file, so a batch
// that stops early (the lock's 5 minutes, earlyoom) resumes where it left
// off. A batch boots one headless Chrome against a running dev server
// and opens pages until its budget runs out:
//
//   cd host/web
//   LIT_BASE=http://127.0.0.1:5191/ ../../tools/build-lock node e2e/corpus_invariants_try.js --shard 3/12
//   node e2e/corpus_invariants_try.js --report
//
// `tools/corpus-invariants.sh` runs every shard until done, then the
// report. Flags:
//
//   --shard i/n     take the i-th of n equal slices of the corpus (1-based)
//   --filter RE     only pages whose name matches RE
//   --names a,b     an explicit page list
//   --viewport V    desktop, phone or both (default both)
//   --budget S      seconds of page opening per batch (default 180)
//   --out FILE      results (default .devnet/corpus-invariants.jsonl)
//   --shots DIR     save a screenshot of each page with a new violation
//   --shots-all     with --shots: a screenshot of every page (before/after views)
//   --fresh         empty the results file first
//   --redo-before T sweep again the pages whose line is older than T (ISO)
//   --picker        run the picker check even if this run has one
//   --selftest      check the overlap probe sees a card moved onto another
//   --no-contrast   skip the light/dark readability pass
//   --scheme S      the OS colour scheme the browser reports, light or
//                   dark (default light). The app's System theme follows
//                   it, so `--scheme dark` sweeps in the dark theme.
//   --report        print the summary and write the JSON report; exit 1
//                   while a violation is not in the known list
//   --write-known   with --report: rewrite the known list from the results
//
// This sweep covers the shipped bundle. Published pages live on the
// keeper: `tools/checkpage.mjs --sweep --prose-only` reports their Typst
// errors.
//
// A batch exits 0 when its slice is done, 3 when pages are left, 1 when
// it threw.
//
// Known failures: `corpus_invariants_known.txt` beside this script, one
// `invariant viewport page` per line. The report counts those apart and
// fails only on new ones. An entry that no longer fails is printed as
// stale, so the list only shrinks; one whose note says it flaps (`flaps`,
// `flaky`, `order-dependent`) is only counted when it passes.
//
// r[verify app.sweep.invariants]
// r[verify app.sweep.overlap]
// r[verify app.sweep.errors]
// r[verify app.sweep.console]
// r[verify app.sweep.load]
// r[verify app.sweep.phone.text]
// r[verify app.phone.flow.chrome]
// r[verify app.phone.flow.native]
// r[verify app.sweep.phone.targets]
// r[verify app.sweep.phone.overflow]
// r[verify app.sweep.phone.chrome]
// r[verify app.phone.status-chip]
// r[verify app.sweep.picker]
// r[verify app.sweep.known]
import { appendFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { CONSOLE_ENV, intent, settlePage, snapKinds } from './corpus_probe.js';
import { CHROME_PROBE, PHONE_PROBE } from './phone_probe.js';

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');
const argv = process.argv.slice(2);
const opt = (k, dflt) => {
    const i = argv.indexOf(k);
    return i >= 0 ? argv[i + 1] : dflt;
};
const flag = (k) => argv.includes(k);
const OUT = opt('--out', process.env.CORPUS_INV_OUT ?? join(web, '.devnet', 'corpus-invariants.jsonl'));
const KNOWN = join(here, 'corpus_invariants_known.txt');
const BUDGET = Number(opt('--budget', '180')) * 1000;
const SHOTS = opt('--shots', process.env.CORPUS_INV_SHOTS ?? '');
const VIEWPORTS = { desktop: { width: 1280, height: 800, mobile: false }, phone: { width: 390, height: 844, mobile: true } };
const VPS = opt('--viewport', 'both') === 'both' ? ['desktop', 'phone'] : [opt('--viewport')];

/// The invariants and their thresholds. The spec names each one
/// `app.sweep.<id>`.
const LIMITS = {
    overlapDesk: 8, // page units, both axes
    overlapPhone: 4, // CSS px, both axes
    loadMs: 10000,
    textPx: 9,
    targetPx: 24,
    overflowPx: 0, // the probe already forgives 1 px of rounding
    contrast: 3.0, // WCAG ratio under which text is broken, not dim
};
const INVARIANTS = ['overlap', 'errors', 'console', 'load', 'phone.text', 'phone.targets', 'phone.overflow', 'phone.chrome', 'picker.once', 'contrast.light', 'contrast.dark'];
const PICKER_QUERIES = ['sort', 'pong', 'lesson'];

const key = (inv, vp, name) => `${inv} ${vp} ${name}`;

function readResults() {
    const by = new Map();
    let picker = null;
    if (!existsSync(OUT)) return { by, picker };
    for (const line of readFileSync(OUT, 'utf8').split('\n')) {
        if (!line.trim()) continue;
        try {
            const r = JSON.parse(line);
            if (r.kind === 'picker') picker = r;
            else by.set(`${r.vp} ${r.name}`, r); // a later line for the same page wins
        } catch {}
    }
    return { by, picker };
}

function readKnown() {
    const known = new Map();
    if (!existsSync(KNOWN)) return known;
    for (const raw of readFileSync(KNOWN, 'utf8').split('\n')) {
        const line = raw.replace(/#.*$/, '').trim();
        if (!line) continue;
        const [inv, vp, name] = line.split(/\s+/);
        known.set(key(inv, vp, name), raw);
    }
    return known;
}

// ── report ──────────────────────────────────────────────────────────

function report() {
    const { by, picker } = readResults();
    const known = readKnown();
    const viol = [];
    // Console lines are re-read against today's allowlist, so a pattern
    // added after a batch ran applies to its records too.
    // The same for the exercise pages in INTENT.
    const consoleLeft = (v) => v.inv !== 'console' || (v.detail ?? []).some((l) => !CONSOLE_ENV.some((re) => re.test(l)));
    const errorLeft = (v, name) => v.inv !== 'errors' || !intent({ name, kinds: String(v.why ?? '').split(', ') });
    for (const r of by.values()) for (const v of r.violations) if (consoleLeft(v) && errorLeft(v, r.name)) viol.push({ ...v, vp: r.vp, name: r.name });
    if (picker) for (const v of picker.violations) viol.push({ ...v, vp: 'desktop', name: v.query ? `q:${v.query}` : '*' });
    const seen = new Set(viol.map((v) => key(v.inv, v.vp, v.name)));
    const fresh = viol.filter((v) => !known.has(key(v.inv, v.vp, v.name)));
    // A known entry is stale only when its page was swept at that viewport.
    // An entry whose note says it flaps (`flaps`, `flaky`, `order-dependent`)
    // passes some runs by nature, so passing once does not make it stale.
    const flaky = (k) => /#.*\b(flaps|flaky|order-dependent)\b/.test(known.get(k));
    const stale = [...known.keys()].filter((k) => {
        if (flaky(k)) return false;
        const [inv, vp, name] = k.split(' ');
        const swept = inv === 'picker.once' ? !!picker : by.has(`${vp} ${name}`);
        return swept && !seen.has(k);
    });
    const pages = new Set([...by.values()].map((r) => r.name));
    const perVp = Object.fromEntries(VPS.map((vp) => [vp, [...by.values()].filter((r) => r.vp === vp).length]));
    console.log(`swept ${pages.size} pages (${Object.entries(perVp).map(([k, n]) => `${k} ${n}`).join(', ')}), picker ${picker ? 'checked' : 'not checked'}`);
    const rows = INVARIANTS.map((inv) => {
        const of = (vp) => viol.filter((v) => v.inv === inv && v.vp === vp);
        const all = viol.filter((v) => v.inv === inv);
        const nNew = all.filter((v) => !known.has(key(v.inv, v.vp, v.name))).length;
        return { inv, desktop: of('desktop').length, phone: of('phone').length, known: all.length - nNew, new: nNew };
    });
    const pad = (s, n) => String(s).padEnd(n);
    console.log(`\n${pad('invariant', 16)}${pad('desktop', 9)}${pad('phone', 7)}${pad('known', 7)}new`);
    for (const r of rows) console.log(`${pad(r.inv, 16)}${pad(r.desktop, 9)}${pad(r.phone, 7)}${pad(r.known, 7)}${r.new}`);
    const tot = rows.reduce((a, r) => ({ known: a.known + r.known, new: a.new + r.new }), { known: 0, new: 0 });
    console.log(`${pad('total', 32)}${pad(tot.known, 7)}${tot.new}`);
    const slow = [...by.values()].filter((r) => r.ms > LIMITS.loadMs).sort((a, b) => b.ms - a.ms);
    if (slow.length) console.log(`\nslowest: ${slow.slice(0, 10).map((r) => `${r.name} (${r.vp}) ${(r.ms / 1000).toFixed(1)}s`).join(', ')}`);
    if (fresh.length) {
        console.log(`\nNEW violations (${fresh.length}):`);
        for (const v of fresh.slice(0, 200)) console.log(`  ${key(v.inv, v.vp, v.name)}  ${v.why ?? ''}`);
    }
    const quiet = [...known.keys()].filter((k) => flaky(k) && !seen.has(k)).length;
    if (quiet) console.log(`\nflaky known entries that passed this run: ${quiet}`);
    if (stale.length) {
        console.log(`\nstale known entries, now passing (${stale.length}); drop them from ${KNOWN}:`);
        for (const k of stale) console.log(`  ${k}`);
    }
    const json = opt('--json', join(dirname(OUT), 'corpus-invariants-report.json'));
    writeFileSync(json, JSON.stringify({ at: new Date().toISOString(), limits: LIMITS, pages: pages.size, perVp, rows, fresh, stale, slow: slow.map((r) => ({ name: r.name, vp: r.vp, ms: r.ms })), violations: viol }, null, 1));
    console.log(`\nreport: ${json}`);
    if (flag('--write-known')) {
        const lines = [
            '# Known corpus invariant violations: one `invariant viewport page` per line.',
            '# corpus_invariants_try.js --report fails only on violations not listed here.',
            '# Each line is a bug to fix, not noise to accept; see',
            '# docs/devlog/corpus-invariants-2026-11-22.md for the causes.',
        ];
        for (const inv of INVARIANTS) {
            const ks = [...new Set(viol.filter((v) => v.inv === inv).map((v) => key(v.inv, v.vp, v.name)))].sort();
            if (!ks.length) continue;
            lines.push('', `# ${inv} (${ks.length})`);
            for (const k of ks) {
                const note = known.get(k)?.match(/#.*$/)?.[0];
                lines.push(note ? `${k}  ${note}` : k);
            }
        }
        writeFileSync(KNOWN, lines.join('\n') + '\n');
        console.log(`wrote ${KNOWN}`);
        return 0;
    }
    return fresh.length ? 1 : 0;
}

if (flag('--report')) process.exit(report());

// ── sweep ───────────────────────────────────────────────────────────

// Never rebuild the wasm packages from here: a rebuild restarts the
// dev server under every other session using it.
process.env.LIT_WASM_REBUILD ??= '0';
const { Driver } = await import('./drive.js');
const { serve } = await import('./serve.js');

mkdirSync(dirname(OUT), { recursive: true });
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
if (flag('--fresh')) writeFileSync(OUT, '');

/// Every visible card's box and the pairs that overlap by more than
/// `tol` in both axes, leaving out a container and a card inside its
/// frame. Desktop boxes are layout boxes in page units (offsetLeft and
/// friends, before any card rotation); in the phone column they are
/// screen rects, since the column places cards by flex order.
const OVERLAP = (tol) => `(() => {
    const L = window.__lit;
    const byId = new Map((L.cards ?? []).map((c) => [c.id, c]));
    const flow = !!document.querySelector('.cards.phoneflow');
    const els = [...document.querySelectorAll('.cards > .card[data-card-id]')].filter((e) => {
        const cs = getComputedStyle(e);
        return cs.display !== 'none' && cs.visibility !== 'hidden' && parseFloat(cs.opacity) > 0 && e.offsetWidth > 0 && e.offsetHeight > 0;
    });
    const boxes = els.map((e) => {
        const id = e.getAttribute('data-card-id');
        const c = byId.get(id) ?? {};
        if (flow) {
            const r = e.getBoundingClientRect();
            return { id, c, x: r.left, y: r.top, w: r.width, h: r.height };
        }
        return { id, c, x: e.offsetLeft, y: e.offsetTop, w: e.offsetWidth, h: e.offsetHeight };
    });
    // the app's membership rule (containers.ts cardInside): a card whose
    // top-centre lands in a container's frame is its child
    const inside = (k, ct) => {
        const cx = k.x + k.w / 2, cy = k.y + Math.min(k.h || 40, 40) / 2;
        return cx > ct.x && cx < ct.x + ct.w && cy > ct.y && cy < ct.y + ct.h;
    };
    const pairs = [];
    let n = 0;
    for (let i = 0; i < boxes.length; i++)
        for (let j = i + 1; j < boxes.length; j++) {
            const a = boxes[i], b = boxes[j];
            const ow = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
            const oh = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
            if (ow <= ${tol} || oh <= ${tol}) continue;
            const ct = a.c.kind === 'container' ? [a, b] : b.c.kind === 'container' ? [b, a] : null;
            if (ct && inside(ct[1].c, ct[0].c)) continue;
            n++;
            if (pairs.length < 6)
                pairs.push({ a: a.id, ak: a.c.kind, b: b.id, bk: b.c.kind, ow: Math.round(ow), oh: Math.round(oh),
                    turned: !!(a.c.rot || a.c.m || b.c.rot || b.c.m), at: [Math.round(Math.max(a.x, b.x)), Math.round(Math.max(a.y, b.y))] });
        }
    const spots = new Map();
    for (const b of boxes) { const k = Math.round(b.x) + ',' + Math.round(b.y); spots.set(k, (spots.get(k) ?? 0) + 1); }
    const pile = Math.max(0, ...spots.values());
    return { flow, cards: boxes.length, n, pairs, pile };
})()`;

/// The contrast probe, run once per theme (r[verify app.sweep.contrast]):
///
///   dom     visible text whose color reads under 3:1 against its
///           effective background (the nearest opaque ancestor, then
///           --paper): WCAG AA asks 4.5, under 3 is broken, not dim.
///   canvas  every card 2d canvas, scanned for a minority color
///           cluster that sits within ~1.3:1 of the canvas's dominant
///           color — ink baked into a raster that never themed, the
///           "can't read the notes in dark mode" signature. A cluster
///           counts only if it is mostly edge and leaves gaps in its
///           fullest row (glyph strokes, not a panel or a rule); a
///           solid dark panel is a panel, not lost text.
const CONTRAST = `(() => {
    const lum = (r, g, b) => {
        const f = (v) => { const s = v / 255; return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4; };
        return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const ratio = (a, b) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    const rgbOf = (s) => { const m = /rgba?\\(([^)]+)\\)/.exec(s ?? ''); if (!m) return null; const p = m[1].split(',').map((x) => parseFloat(x)); return p.length >= 3 ? p : null; };
    const vis = (e) => {
        const r = e.getBoundingClientRect();
        if (!(r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight)) return false;
        if (e.checkVisibility) return e.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true });
        const cs = getComputedStyle(e);
        return cs.visibility !== 'hidden' && cs.display !== 'none' && parseFloat(cs.opacity) > 0;
    };
    const paper = rgbOf(getComputedStyle(document.documentElement).getPropertyValue('--paper')) ?? [255, 255, 255];
    // The ground a color sits on: start at paper, blend each ancestor's
    // background over it out to in, so a translucent dark pill reads as
    // the dark it paints, not the paper behind it.
    const bgOf = (e) => {
        const chain = [];
        for (let n = e; n; n = n.parentElement) {
            const b = rgbOf(getComputedStyle(n).backgroundColor);
            if (b) chain.push(b);
        }
        let bg = paper;
        for (let i = chain.length - 1; i >= 0; i--) {
            const a = chain[i].length > 3 ? chain[i][3] : 1;
            bg = [0, 1, 2].map((k) => a * chain[i][k] + (1 - a) * bg[k]);
        }
        return bg;
    };
    const kinds = new Map((window.__lit?.cards ?? []).map((c) => [c.id, c.kind]));
    const where = (e) => {
        const card = e.closest('[data-card-id]');
        return { card: card?.getAttribute('data-card-id')?.slice(0, 8) ?? null, kind: kinds.get(card?.getAttribute('data-card-id')) ?? null };
    };
    const dom = [];
    for (const e of document.querySelectorAll('body *')) {
        if (!vis(e) || e.closest('.sronly, [aria-hidden=true]') || ![...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue;
        const text = e.textContent.trim();
        // An emoji-only node paints as a color bitmap and ignores the
        // text color: its "contrast" measures nothing the reader sees.
        if (!/[\\p{L}\\p{N}]/u.test(text)) continue;
        const fg = rgbOf(getComputedStyle(e).color);
        if (!fg) continue;
        const bg = bgOf(e);
        // a translucent text color composites over the background
        const a = fg.length > 3 ? fg[3] : 1;
        const c = [0, 1, 2].map((i) => Math.round(a * fg[i] + (1 - a) * bg[i]));
        const r = ratio(lum(...c), lum(...bg));
        if (r < ${LIMITS.contrast}) dom.push({ ratio: Math.round(r * 100) / 100, text: text.slice(0, 40), color: getComputedStyle(e).color, bg: 'rgb(' + bg.slice(0, 3).join(',') + ')', ...where(e) });
    }
    dom.sort((x, y) => x.ratio - y.ratio);
    const canvas = [];
    // Card rasters only: the desk's own canvases (paper grain, link
    // lines) are texture, and their dots sit near the dominant color by
    // design. Lost text is ink baked into a card's raster.
    for (const cnv of document.querySelectorAll('[data-card-id] canvas')) {
        if (canvas.length >= 12) break;
        // A card off-screen still carries its baked raster, and lost ink
        // is lost at any scroll position, so the canvas check only asks
        // the element be CSS-visible, not in view.
        if (cnv.width < 40 || cnv.height < 40) continue;
        if (cnv.checkVisibility && !cnv.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) continue;
        const ctx = cnv.getContext('2d');
        if (!ctx) continue; // webgl: unreadable post-frame, not checkable
        let img;
        try { img = ctx.getImageData(0, 0, cnv.width, cnv.height); } catch { continue; }
        const px = img.data, stride = 4;
        const gw = Math.ceil(cnv.width / stride), gh = Math.ceil(cnv.height / stride);
        const grid = new Uint16Array(gw * gh).fill(0xffff);
        const bins = new Map(); // qkey -> {n, edge, minX, maxX, minY, maxY}
        let opaque = 0, total = 0;
        for (let gy = 0; gy < gh; gy++) {
            const y = Math.min(gy * stride, cnv.height - 1);
            for (let gx = 0; gx < gw; gx++) {
                const x = Math.min(gx * stride, cnv.width - 1);
                const i = (y * cnv.width + x) * 4;
                total++;
                if (px[i + 3] < 200) continue;
                opaque++;
                const k = (px[i] >> 4) << 8 | (px[i + 1] >> 4) << 4 | (px[i + 2] >> 4);
                grid[gy * gw + gx] = k;
                let b = bins.get(k);
                if (!b) bins.set(k, (b = { n: 0, edge: 0, minX: x, maxX: x, minY: y, maxY: y }));
                b.n++;
                if (x < b.minX) b.minX = x; if (x > b.maxX) b.maxX = x;
                if (y < b.minY) b.minY = y; if (y > b.maxY) b.maxY = y;
            }
        }
        if (opaque < total * 0.5 || !bins.size) continue; // empty or mostly-transparent raster
        // Edge count: an ink pixel is an edge where a 4-neighbour is a
        // different color. Glyph strokes are mostly edge; a solid panel
        // is mostly interior, so the banding a canvas decorates itself
        // with can't read as lost text.
        for (let gy = 0; gy < gh; gy++) for (let gx = 0; gx < gw; gx++) {
            const k = grid[gy * gw + gx];
            if (k === 0xffff) continue;
            const b = bins.get(k);
            if (gx > 0 && grid[gy * gw + gx - 1] !== k) b.edge++;
            else if (gx < gw - 1 && grid[gy * gw + gx + 1] !== k) b.edge++;
            else if (gy > 0 && grid[(gy - 1) * gw + gx] !== k) b.edge++;
            else if (gy < gh - 1 && grid[(gy + 1) * gw + gx] !== k) b.edge++;
        }
        // A thin band or a rule is also all edge — what a row of text
        // has that a stripe does not is gaps between glyphs, so the
        // fullest row of a text cluster never fills its own span.
        const rowFill = (k) => {
            let best = 0;
            for (let gy = 0; gy < gh; gy++) {
                let n = 0, lo = -1, hi = -1;
                for (let gx = 0; gx < gw; gx++) {
                    if (grid[gy * gw + gx] !== k) continue;
                    n++;
                    if (lo < 0) lo = gx;
                    hi = gx;
                }
                if (n) best = Math.max(best, n / (hi - lo + 1));
            }
            return best;
        };
        let dom0 = null;
        for (const [k, b] of bins) if (!dom0 || b.n > dom0.n) dom0 = { k, ...b };
        const dc = [(dom0.k >> 8 & 15) * 16 + 8, (dom0.k >> 4 & 15) * 16 + 8, (dom0.k & 15) * 16 + 8];
        const dl = lum(...dc);
        for (const [k, b] of bins) {
            if (k === dom0.k || b.n < 60 || b.n > opaque * 0.3) continue;
            const qc = [(k >> 8 & 15) * 16 + 8, (k >> 4 & 15) * 16 + 8, (k & 15) * 16 + 8];
            const r = ratio(lum(...qc), dl);
            if (r < 1.3 && b.edge / b.n > 0.35 && rowFill(k) < 0.9)
                canvas.push({ ratio: Math.round(r * 100) / 100, ink: '#' + qc.map((v) => v.toString(16).padStart(2, '0')).join(''), bg: '#' + dc.map((v) => v.toString(16).padStart(2, '0')).join(''), n: b.n * stride * stride, ...where(cnv) });
        }
    }
    canvas.sort((x, y) => x.ratio - y.ratio);
    return { dom: dom.slice(0, 8), canvas: canvas.slice(0, 4) };
})()`;

const { base: BASE, close: closeVite } = await serve();
const PROFILE = opt('--profile', join(dirname(OUT), 'corpus-invariants-chrome'));
if (flag('--fresh-profile')) rmSync(PROFILE, { recursive: true, force: true });
mkdirSync(PROFILE, { recursive: true });
// A batch stopped hard can leave its Chrome on the profile.
spawnSync('pkill', ['-f', `--user-data-dir=${PROFILE}`]);
for (const f of ['SingletonLock', 'SingletonSocket', 'SingletonCookie']) rmSync(join(PROFILE, f), { force: true });
const d = await Driver.launch({ profile: PROFILE });
// The OS colour scheme; the app's System theme follows it.
const SCHEME = opt('--scheme', 'light');
await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: SCHEME === 'dark' ? 'dark' : 'light' }] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const safe = (s) => s.replace(/[^a-z0-9-]+/gi, '_');

async function setViewport(vp) {
    const v = VIEWPORTS[vp];
    await d.send('Emulation.setDeviceMetricsOverride', { width: v.width, height: v.height, deviceScaleFactor: 1, mobile: v.mobile });
    if (v.mobile) await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    // phone-audit's iPhone; a batch only ever goes desktop → phone
    if (v.mobile)
        await d.send('Emulation.setUserAgentOverride', {
            userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1',
        });
}

async function shot(vp, name) {
    if (!SHOTS) return null;
    try {
        const s = await d.send('Page.captureScreenshot', { format: 'jpeg', quality: 60 });
        const p = join(SHOTS, `${vp}-${safe(name)}.jpg`);
        writeFileSync(p, Buffer.from(s.data, 'base64'));
        return p;
    } catch {
        return null;
    }
}

async function sweepOne(name, vp, known) {
    const c0 = d.consoleErrors.length;
    const tOpen = Date.now();
    await d.eval(`window.__swRep = window.__lit?.report ?? null; 0`, false, 10000).catch(() => {});
    let openErr = null;
    try {
        await d.openPage(name, { timeout: 30000 });
    } catch (e) {
        openErr = String(e?.message ?? e).split('\n')[0].slice(0, 300);
    }
    const tSettle = Date.now();
    const { snap, settled, quietAt } = await settlePage(d);
    // Load time: from the open until the page last changed.
    const ms = tSettle - tOpen + quietAt;
    const v = [];
    const allKinds = snapKinds(snap);
    // a kit's lint on the status line is noted, never a violation
    const lint = allKinds.includes('lint') ? snap.status.text : null;
    const kinds = allKinds.filter((k) => k !== 'lint');
    if (openErr) kinds.unshift('open');
    if (kinds.length && !intent({ name, kinds })) v.push({ inv: 'errors', why: kinds.join(', '), detail: { compile: snap?.compileError?.slice(0, 300) ?? null, prose: snap?.proseFail?.slice(0, 3), fails: snap?.report?.fails?.slice(0, 3), status: snap?.status, dom: Object.fromEntries(Object.entries(snap?.dom ?? {}).filter(([, x]) => (Array.isArray(x) ? x.length : x)).map(([k, x]) => [k, Array.isArray(x) ? x.slice(0, 2) : x])), openErr } });
    const consoleErrs = d.consoleErrors.slice(c0).map((s) => String(s).slice(0, 400)).filter((l) => !CONSOLE_ENV.some((re) => re.test(l)));
    if (consoleErrs.length) v.push({ inv: 'console', why: consoleErrs[0].slice(0, 160), detail: consoleErrs.slice(0, 6) });
    if (ms > LIMITS.loadMs) v.push({ inv: 'load', why: `${(ms / 1000).toFixed(1)}s${settled ? '' : ', never settled'}` });
    let ov = null;
    try {
        ov = await d.eval(OVERLAP(vp === 'phone' ? LIMITS.overlapPhone : LIMITS.overlapDesk), false, 10000);
    } catch {}
    if (ov?.n) v.push({ inv: 'overlap', why: `${ov.n} pairs, ${ov.pile} cards on one spot`, detail: ov });
    let ph = null;
    if (vp === 'phone') {
        try {
            ph = JSON.parse(await d.eval(PHONE_PROBE, false, 10000));
        } catch {}
        if (ph) {
            if ((ph.proseBodyPx !== null && ph.proseBodyPx < LIMITS.textPx) || ph.tinyText)
                v.push({ inv: 'phone.text', why: `prose ${ph.proseBodyPx ?? '-'}px, ${ph.tinyText} html under ${LIMITS.textPx}px`, detail: ph.tinySample });
            if (ph.targets) v.push({ inv: 'phone.targets', why: `${ph.targets} under ${LIMITS.targetPx}px`, detail: ph.targetSample });
            if (ph.overflow > LIMITS.overflowPx) v.push({ inv: 'phone.overflow', why: `${ph.overflow}px wider than the screen`, detail: ph.overflowSample });
        }
        let ch = null;
        try {
            ch = await d.eval(CHROME_PROBE, false, 10000);
        } catch {}
        if (ch?.hits?.length) v.push({ inv: 'phone.chrome', why: ch.hits.map((h) => `title under the ${h.with} (${h.ow}x${h.oh}px)`).join(', '), detail: ch.hits });
    }
    // Readability in both themes (r[verify app.sweep.contrast]): flip
    // the app, wait out the rebake, probe, restore light so the shot
    // and the next page see the base theme.
    if (!flag('--no-contrast')) {
        const prevTheme = await d.eval(`__lit.theme`, false, 5000).catch(() => 'light');
        // The device's choice (System, Light or Dark) comes back after,
        // so a sweep leaves no stored theme behind.
        const prevPref = await d.eval(`__lit.themePref ?? __lit.theme`, false, 5000).catch(() => 'system');
        for (const t of ['light', 'dark']) {
            try {
                await d.eval(`__lit.theme = '${t}'; 0`, false, 5000);
                await settlePage(d, { settleCap: 6000, proseCap: 6000 }).catch(() => {});
                const cc = await d.eval(CONTRAST, false, 15000);
                const hits = [...(cc?.dom ?? []), ...(cc?.canvas ?? [])];
                if (hits.length)
                    v.push({
                        inv: `contrast.${t}`,
                        why: hits.slice(0, 2).map((h) => (h.ink ? `ink ${h.ink} on ${h.bg} (${h.n}px)` : `"${h.text}" ${h.ratio}:1`)).join('; ') + (hits.length > 2 ? `, +${hits.length - 2}` : ''),
                        detail: cc,
                    });
            } catch {}
        }
        await d.eval(`__lit.theme = ${JSON.stringify(['system', 'light', 'dark'].includes(prevPref) ? prevPref : 'system')}; 0`, false, 5000).catch(() => {});
        if (prevTheme === 'dark') await settlePage(d, { settleCap: 6000, proseCap: 6000 }).catch(() => {});
        else await sleep(300); // the rebake back to light need not settle before the shot
    }
    const fresh = v.filter((x) => !known.has(key(x.inv, vp, name)));
    // On the phone the shot is one screen: bring the first card a phone
    // sample names into it, so the picture shows what was measured.
    const focusCard = vp === 'phone' && ph ? [...(ph.tinySample ?? []), ...(ph.targetSample ?? []), ...(ph.overflowSample ?? [])].find((x) => x.card)?.card : null;
    if (SHOTS && focusCard) await d.eval(`document.querySelector('[data-card-id="${focusCard}"]')?.scrollIntoView({ block: 'start' }); 0`, false, 5000).catch(() => {});
    const shotPath = fresh.length || flag('--shots-all') ? await shot(vp, name) : null;
    const rec = {
        name,
        vp,
        at: new Date().toISOString(),
        ms,
        settled,
        cards: snap?.cards ?? 0,
        shown: ov?.cards ?? null,
        flow: ph?.flow ?? ov?.flow ?? null,
        violations: v,
        lint,
        shot: shotPath,
    };
    return rec;
}

/// Reloads the harness did not ask for so far (see `mainNavs` in drive.js).
const reloads = () => d.mainNavs + d.viteLost;

/// The dev server serves a ready bundle again after a restart. A vite
/// restarts on a `vite.config.ts` change (a rebase pulls one in) and
/// after a wasm package lands (the wasm-restart plugin); the page under
/// the sweep reloads with it, and what the sweep read there is the
/// restart, not the page.
async function waitServing() {
    const t = Date.now();
    while (Date.now() - t < 120000) {
        const h = await globalThis.__litBuildHealth?.().catch(() => null);
        // no endpoint (h null): a fetch of the base answering is enough
        if (h ? h.ready : await fetch(BASE).then((r) => r.ok).catch(() => false)) return true;
        await sleep(500);
    }
    return false;
}

/// The page picker lists each page once. Opens the switcher, types a
/// query, waits for the rows to stop changing (the full-text index
/// answers after the name matches), and looks for a repeated page id or
/// name among the rows.
async function pickerCheck() {
    const qs = [];
    const violations = [];
    for (const q of PICKER_QUERIES) {
        await d.eval(`__lit.openMenu(); 0`);
        await d.waitForEl('.pagemenu .pgq', { timeout: 5000 });
        await d.eval(`(() => { const i = document.querySelector('.pagemenu .pgq'); __lit.query(''); i.focus(); return 0; })()`);
        await d.type(q);
        const ROWS = `JSON.stringify({ ids: (__lit.filtered ?? []).map((p) => p.id), names: (__lit.filtered ?? []).map((p) => p.name), rows: [...document.querySelectorAll('.pagemenu .pgrow:not(.new)')].map((b) => b.textContent.replace(/\\s+/g, ' ').trim()) })`;
        let last = null;
        let since = Date.now();
        const t0 = Date.now();
        let cur = null;
        while (Date.now() - t0 < 8000) {
            cur = await d.eval(ROWS);
            if (cur !== last) {
                last = cur;
                since = Date.now();
            } else if (Date.now() - since > 1500) break;
            await sleep(150);
        }
        const r = JSON.parse(cur);
        const dup = (xs) => [...new Set(xs.filter((x, i) => xs.indexOf(x) !== i))];
        const dupIds = dup(r.ids);
        const dupNames = dup(r.names);
        const dupRows = dup(r.rows);
        qs.push({ q, rows: r.rows.length, dupIds, dupNames, dupRows: dupRows.slice(0, 10) });
        if (dupIds.length || dupNames.length || dupRows.length)
            violations.push({ inv: 'picker.once', query: q, why: `${dupIds.length} repeated ids, ${dupNames.length} names, ${dupRows.length} rows`, detail: { dupIds, dupNames, dupRows } });
        await d.key('Escape');
        await d.eval(`__lit.query(''); 0`);
        await d.waitForGone('.pagemenu', { timeout: 3000 }).catch(() => {});
    }
    const rec = { kind: 'picker', at: new Date().toISOString(), queries: qs, violations };
    appendFileSync(OUT, JSON.stringify(rec) + '\n');
    console.log(`  picker: ${qs.map((x) => `${x.q} ${x.rows} rows${x.dupIds.length + x.dupNames.length + x.dupRows.length ? ' REPEATS' : ''}`).join(', ')}`);
}

/// The overlap oracle sees an overlap: on a page with cards side by
/// side, move one card's box onto another in the DOM and probe. Proves a
/// clean sweep is clean because nothing overlaps, not because the probe
/// is blind.
async function selfTest() {
    await d.openPage(opt('--names', 'htc/htc-pictures'), { timeout: 30000 });
    await settlePage(d);
    const before = await d.eval(OVERLAP(LIMITS.overlapDesk), false, 10000);
    const moved = await d.eval(`(() => {
        const els = [...document.querySelectorAll('.cards > .card[data-card-id]')].filter((e) => e.offsetWidth > 40 && e.offsetHeight > 40 && !e.classList.contains('container'));
        if (els.length < 2) return false;
        els[1].style.left = els[0].style.left;
        els[1].style.top = els[0].style.top;
        return true;
    })()`);
    const after = await d.eval(OVERLAP(LIMITS.overlapDesk), false, 10000);
    const ok = before.n === 0 && moved && after.n >= 1;
    console.log(`selftest: ${before.cards} cards, ${before.n} overlaps before, ${after.n} after moving one onto another — ${ok ? 'ok' : 'FAIL'}`);
    return ok && (await contrastSelfTest());
}

/// The contrast oracle sees lost ink: give the page one DOM text nearly
/// its background's color and one card canvas painted dark-on-dark with
/// a line of text. Proves a clean sweep is clean because ink reads, not
/// because the probe is blind.
async function contrastSelfTest() {
    const base = await d.eval(CONTRAST, false, 15000);
    const planted = await d.eval(`(() => {
        const card = document.querySelector('.cards > .card[data-card-id]');
        if (!card) return false;
        const e = document.createElement('div');
        e.id = 'zz-contrast-selftest';
        e.textContent = 'selftest ink';
        e.style.cssText = 'position:fixed;left:20px;top:20px;z-index:99999;color:#dcd8d0;background:none;font-size:14px';
        document.body.appendChild(e);
        const c = document.createElement('canvas');
        c.width = 400; c.height = 200;
        c.id = 'zz-contrast-canvas';
        c.style.cssText = 'position:absolute;left:0;top:0;z-index:99999';
        card.appendChild(c);
        const ctx = c.getContext('2d');
        ctx.fillStyle = '#141824';
        ctx.fillRect(0, 0, 400, 200);
        ctx.fillStyle = '#1b1b1b';
        ctx.font = '14px sans-serif';
        for (let i = 0; i < 6; i++) ctx.fillText('baked note text baked note text', 12, 24 + i * 28);
        return true;
    })()`, false, 10000);
    if (!planted) return false;
    const during = await d.eval(CONTRAST, false, 15000);
    await d.eval(`(() => { document.getElementById('zz-contrast-selftest')?.remove(); document.getElementById('zz-contrast-canvas')?.remove(); return 0; })()`, false, 10000);
    const domHit = (during?.dom ?? []).some((h) => h.text === 'selftest ink');
    const cnvHit = (during?.canvas ?? []).some((h) => h.n > 1000);
    const after = await d.eval(CONTRAST, false, 15000);
    const settled = (after?.dom?.length ?? 0) === (base?.dom?.length ?? 0) && (after?.canvas?.length ?? 0) === (base?.canvas?.length ?? 0);
    const ok = domHit && cnvHit && settled;
    console.log(`selftest contrast: dom hit ${domHit}, canvas hit ${cnvHit}, baseline restored ${settled} — ${ok ? 'ok' : 'FAIL'}`);
    return ok;
}

async function responsive() {
    for (let i = 0; i < 4; i++) {
        try {
            await d.eval('1', false, 5000);
            return true;
        } catch {}
    }
    return false;
}

let exitCode = 0;
const t0 = Date.now();
try {
    const known = readKnown();
    let booted = null;
    const explicitNames = opt('--names')?.split(',') ?? null;
    const boot = async (vp) => {
        await setViewport(vp);
        await d.navigate('about:blank');
        // A selective sweep still uses the real publisher, but quiet boot
        // plus `only` keeps it from paying the whole corpus mint just to
        // measure the named pages. Full sweeps keep the original path.
        if (explicitNames) {
            await d.boot(`${BASE}?demo`);
            await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ${JSON.stringify(explicitNames)} })`, true, 240000);
        } else await d.boot(BASE, { bundle: true });
        booted = vp;
        d.consoleErrors.length = 0; // boot noise is no page's error
    };
    await boot(VPS[0]);
    if (flag('--selftest')) {
        exitCode = (await selfTest()) ? 0 : 1;
        throw null;
    }
    const all = await d.eval(`(async () => (await __lit.mod('bundle')).bundleSpecs().map((s) => s.name))()`, true, 60000);
    let slice = all;
    if (opt('--names')) slice = opt('--names').split(',');
    if (opt('--shard')) {
        const [i, n] = opt('--shard').split('/').map(Number);
        slice = slice.slice(Math.floor(((i - 1) * slice.length) / n), Math.floor((i * slice.length) / n));
    }
    if (opt('--filter')) {
        const re = new RegExp(opt('--filter'));
        slice = slice.filter((s) => re.test(s));
    }
    console.log(`corpus ${all.length} pages; slice ${slice.length}; boot ${((Date.now() - t0) / 1000).toFixed(1)}s`);
    const tStart = Date.now();
    let { by, picker } = readResults();
    if (VPS.includes('desktop') && (!picker || flag('--picker'))) {
        if (booted !== 'desktop') await boot('desktop');
        await pickerCheck().catch((e) => console.log(`  picker check threw: ${e.message}`));
    }
    let left = 0;
    let stopped = false;
    for (const vp of VPS) {
        // `--redo-before T` sweeps again every page whose line is older
        // than T, and still resumes: a page redone by an earlier batch is
        // newer than T.
        const redo = opt('--redo-before');
        const todo = slice.filter((n) => !by.has(`${vp} ${n}`) || (redo && by.get(`${vp} ${n}`).at < redo));
        if (!todo.length) continue;
        if (stopped || Date.now() - tStart > BUDGET) {
            left += todo.length;
            continue;
        }
        if (booted !== vp) await boot(vp);
        let n = 0;
        let prev = null;
        for (const name of todo) {
            if (stopped || Date.now() - tStart > BUDGET) {
                left++;
                continue;
            }
            // A page that keeps the main thread busy after it settled
            // stalls every page after it: charge it and end the batch.
            if (!(await responsive())) {
                if (prev) {
                    const hung = { ...prev, at: new Date().toISOString(), violations: [...prev.violations, { inv: 'load', why: 'kept the app busy 20 s after it opened' }] };
                    appendFileSync(OUT, JSON.stringify(hung) + '\n');
                    console.log(`  HANG ${prev.name} (${vp})`);
                }
                stopped = true;
                left++;
                continue;
            }
            // A sweep that saw the page reload under it measured the
            // dev server's restart: wait until it serves, boot again and
            // sweep the page again. Three restarts in a row end the batch
            // (the next batch resumes here).
            let r = null;
            for (let tries = 0; tries < 3 && !r; tries++) {
                const n0 = reloads();
                const got = await sweepOne(name, vp, known);
                if (reloads() === n0) r = got;
                else {
                    console.log(`  RESTART the dev server restarted under ${name} (${vp}); sweeping it again once it serves`);
                    if (!(await waitServing())) break;
                    await boot(vp);
                }
            }
            if (!r) {
                stopped = true;
                left++;
                continue;
            }
            appendFileSync(OUT, JSON.stringify(r) + '\n');
            prev = r;
            n++;
            const vs = r.violations.map((x) => `${known.has(key(x.inv, vp, name)) ? '' : '!'}${x.inv}`);
            console.log(`  ${vs.length ? 'BAD' : 'ok '} ${vp.padEnd(7)} ${(r.ms / 1000).toFixed(1).padStart(5)}s ${name}${vs.length ? ` — ${vs.join(', ')}` : ''}`);
        }
        console.log(`${vp}: ${n} pages`);
    }
    console.log(`batch ${((Date.now() - t0) / 1000).toFixed(0)}s; left ${left}`);
    exitCode = left ? 3 : 0;
} catch (e) {
    if (e !== null) {
        exitCode = 1;
        console.log('  FAIL threw —', e?.stack ?? e);
    }
} finally {
    await d.close();
    await closeVite();
}
process.exit(exitCode);
