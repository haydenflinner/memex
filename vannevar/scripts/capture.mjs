// Capture screenshots and short clips of real Nina pages for the site.
// It drives the app in headless Chrome, so run each batch through the
// build lock, and keep a batch under five minutes:
//
//   ../tools/build-lock node scripts/capture.mjs --survey pong,cards
//   ../tools/build-lock node scripts/capture.mjs --only pong,cards
//   node scripts/capture.mjs --manifest
//
// --survey a,b   open each page and save a plain 1x screenshot and a
//                list of its cards (to plan the shots); nothing is
//                written to the site
// --only a,b     capture these shot slugs (default: all of them)
// --manifest     write src/data/shots.json from SHOTS and the files in
//                public/shots (no browser)
// --contact F    write a contact sheet PNG of the published shots to F
// --clips        also record the clips of the shots that have one
//                (muted MP4 and WebM, and a poster, through ffmpeg)
// --edit         survey in the editing chrome instead of the reading view
// --base URL     the Nina app (default http://127.0.0.1:5197/, or LIT_BASE)
// --raw DIR      where the PNG originals go (default CAPTURE_RAW, else
//                a folder in the system temp dir)
//
// The app must already run. This script starts no server. Every shot
// is the reading view a visitor gets, at 1440x900 (the hero at
// 1920x1080) and device scale 2, in the theme the shot names. The page
// is not edited: a shot only zooms, pans, waits and, for a clip, uses
// the page's own controls with a real mouse.
import { Driver } from '../../host/web/e2e/drive.js';
import { settlePage } from '../../host/web/e2e/corpus_probe.js';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const site = join(here, '..');
const argv = process.argv.slice(2);
const opt = (k, dflt) => {
    const i = argv.indexOf(k);
    return i >= 0 ? argv[i + 1] : dflt;
};
const flag = (k) => argv.includes(k);
const BASE = opt('--base', process.env.LIT_BASE ?? 'http://127.0.0.1:5197/');
const RAW = opt('--raw', process.env.CAPTURE_RAW ?? join(tmpdir(), 'hb-capture'));
const PROFILE = opt('--profile', process.env.CAPTURE_PROFILE ?? join(RAW, 'profile'));
// Seconds of work per batch: the build lock stops a job at five minutes.
const BUDGET = Number(opt('--budget', '210')) * 1000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const log = (...a) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s]`, ...a);

/// One headless Chrome on a kept profile (the second boot skips the
/// bundle mint). `edit` picks the editing chrome over the reading view,
/// set on every document before the app reads it.
async function launch({ edit = flag('--edit') } = {}) {
    mkdirSync(PROFILE, { recursive: true });
    const d = await Driver.launch({ headless: true, profile: PROFILE, reader: true });
    await d.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `try { localStorage.setItem('literate:edit-chrome', '${edit ? 1 : 0}'); localStorage.removeItem('literate:theme') } catch {}`,
    });
    // The shared dev server shows vite's build-error overlay when another
    // checkout's edit fails to rebuild. It is the dev server's message,
    // not part of a page, and the page under it runs the last good build.
    await d.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `addEventListener('DOMContentLoaded', () => { const s = document.createElement('style'); s.textContent = 'vite-error-overlay { display: none !important }'; document.head.append(s); });`,
    });
    return d;
}

/// Run `fn`, but give up after `ms`: a page that wedges the main thread
/// must not eat the whole batch.
const within = (ms, what, fn) =>
    Promise.race([fn(), new Promise((_, rej) => setTimeout(() => rej(new Error(`${what}: no answer in ${ms} ms`)), ms))]);

async function setView(d, { width = 1440, height = 900, scale = 2, theme = 'light' } = {}) {
    await d.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: scale, mobile: false });
    await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: theme }] });
}

/// The open page's cards, for planning crops: kind, plane box, first line.
const CARDS = `(__lit.cards ?? []).filter((c) => !c.hidden).map((c) => ({ id: c.id.slice(0, 8), kind: c.kind, x: Math.round(c.x), y: Math.round(c.y), w: Math.round(c.w ?? 0), h: Math.round(c.h ?? 0), head: String(c.text ?? '').split('\\n').find((l) => l.trim())?.slice(0, 70) ?? '' }))`;

async function survey(names) {
    const out = join(RAW, 'survey');
    mkdirSync(out, { recursive: true });
    const d = await launch();
    try {
        await setView(d, { scale: 1, theme: opt('--theme', 'light') });
        await d.boot(BASE, { bundle: true });
        log('booted');
        for (const name of names) {
            if (Date.now() - t0 > BUDGET) {
                log('budget spent; left:', names.slice(names.indexOf(name)).join(','));
                break;
            }
            try {
                await within(45000, name, async () => {
                    await d.openPage(name, { timeout: 25000 });
                    const { settled } = await settlePage(d, { settleCap: 8000, proseCap: 15000 });
                    await sleep(1500);
                    const s = await d.send('Page.captureScreenshot', { format: 'jpeg', quality: 70 });
                    const file = name.replace(/\W+/g, '_') + (flag('--edit') ? '-edit' : '');
                    writeFileSync(join(out, `${file}.jpg`), Buffer.from(s.data, 'base64'));
                    const info = await d.eval(`({ page: __lit.doc?.name?.(), theme: document.documentElement.dataset.theme, status: document.querySelector('.status')?.textContent?.trim()?.slice(0, 120) ?? null, cards: ${CARDS} })`);
                    writeFileSync(join(out, `${file}.json`), JSON.stringify({ settled, ...info }, null, 1));
                    log(name, settled ? 'settled' : 'NOT settled', info.page, info.theme, info.cards.length, 'cards');
                });
            } catch (e) {
                log(name, 'FAILED', String(e?.message ?? e).split('\n')[0]);
            }
        }
    } finally {
        await d.close();
    }
}


// ── framing ─────────────────────────────────────────────────────────
// A shot names plane boxes (cards on the page) and DOM boxes (the game
// player, a card's picture) and frames them: zoom and pan so the boxes
// fill a part of the window, then cut the window to them.

const union = (...rs) => {
    const ok = rs.filter(Boolean);
    const x = Math.min(...ok.map((r) => r.x)), y = Math.min(...ok.map((r) => r.y));
    return { x, y, w: Math.max(...ok.map((r) => r.x + r.w)) - x, h: Math.max(...ok.map((r) => r.y + r.h)) - y };
};
const pad = (r, p, q = p) => ({ x: r.x - p, y: r.y - q, w: r.w + 2 * p, h: r.h + 2 * q });

function helpers(d) {
    const ev = (e) => d.eval(e, true);
    const h = {
        ev,
        /// Plane box of the cards `test` picks (a JS expression over `c`).
        async cards(test) {
            const r = await ev(`(() => { const cs = (__lit.cards ?? []).filter((c) => !c.hidden && c.kind !== 'eye' && c.kind !== 'paper').filter((c) => (${test}));
                if (!cs.length) return null;
                const x = Math.min(...cs.map((c) => c.x)), y = Math.min(...cs.map((c) => c.y));
                return { x, y, w: Math.max(...cs.map((c) => c.x + (c.w ?? 0))) - x, h: Math.max(...cs.map((c) => c.y + (c.h ?? 0))) - y, n: cs.length }; })()`);
            if (!r) throw new Error(`no card for ${test}`);
            return r;
        },
        /// Client box of a plane box.
        async client(r) {
            return ev(`(() => { const c = document.querySelector('.canvas-wrap > canvas').getBoundingClientRect();
                const a = __lit.p2s(${r.x}, ${r.y}), b = __lit.p2s(${r.x + r.w}, ${r.y + r.h});
                return { x: c.left + Math.min(a[0], b[0]), y: c.top + Math.min(a[1], b[1]), w: Math.abs(b[0] - a[0]), h: Math.abs(b[1] - a[1]) }; })()`);
        },
        /// Client box of the first element `sel` matches (null if none).
        async el(sel, inCard = null) {
            return ev(`(() => { const root = ${inCard ? `document.querySelector('.card[data-card-id="' + ${JSON.stringify(inCard)} + '"]')` : 'document'};
                const e = root?.querySelector(${JSON.stringify(sel)}); if (!e) return null; const r = e.getBoundingClientRect();
                return r.width && r.height ? { x: r.left, y: r.top, w: r.width, h: r.height } : null; })()`);
        },
        /// Zoom and pan so plane box `r` fills client box `t`, centred.
        async frame(r, t) {
            for (let i = 0; i < 3; i++) {
                const c = await h.client(r);
                const k = Math.min(t.w / r.w, t.h / r.h) / (c.w / r.w);
                const [z, [px, py]] = await ev(`[__lit.zoom, __lit.pan]`);
                if (Math.abs(k - 1) > 0.002) await ev(`__lit.setView(${px}, ${py}, ${z * k})`);
                await d.frames(2);
                const c2 = await h.client(r);
                const dx = t.x + (t.w - c2.w) / 2 - c2.x, dy = t.y + (t.h - c2.h) / 2 - c2.y;
                const [dpr, [qx, qy]] = await ev(`[devicePixelRatio, __lit.pan]`);
                await ev(`__lit.setView(${qx + dx * dpr}, ${qy + dy * dpr}, __lit.zoom)`);
                await d.frames(2);
                if (Math.abs(k - 1) < 0.01 && Math.abs(dx) < 1 && Math.abs(dy) < 1) break;
            }
            return h.client(r);
        },
        /// Client box of the card elements `test` picks: a flow page lays
        /// its cards out by the flow, so their DOM boxes are the truth.
        async domBox(test) {
            const r = await ev(`(() => { const ids = new Set((__lit.cards ?? []).filter((c) => !c.hidden && c.kind !== 'eye' && c.kind !== 'paper').filter((c) => (${test})).map((c) => c.id));
                const rs = [...document.querySelectorAll('.card[data-card-id]')].filter((e) => ids.has(e.getAttribute('data-card-id'))).map((e) => e.getBoundingClientRect()).filter((b) => b.width && b.height);
                if (!rs.length) return null;
                const x = Math.min(...rs.map((b) => b.left)), y = Math.min(...rs.map((b) => b.top));
                return { x, y, w: Math.max(...rs.map((b) => b.right)) - x, h: Math.max(...rs.map((b) => b.bottom)) - y, n: rs.length }; })()`);
            if (!r) throw new Error(`no card element for ${test}`);
            return r;
        },
        /// Zoom and pan so the cards `test` picks fill client box `t`.
        async frameDom(test, t, { cap = 0 } = {}) {
            for (let i = 0; i < 4; i++) {
                const c = await h.domBox(test);
                const k = Math.min(t.w / c.w, (cap || t.h) / c.h);
                const [z, [px, py]] = await ev(`[__lit.zoom, __lit.pan]`);
                if (Math.abs(k - 1) > 0.004) await ev(`__lit.setView(${px}, ${py}, ${z * k})`);
                await d.frames(3);
                const c2 = await h.domBox(test);
                const dx = t.x + (t.w - c2.w) / 2 - c2.x, dy = t.y - c2.y;
                const [dpr, [qx, qy]] = await ev(`[devicePixelRatio, __lit.pan]`);
                await ev(`__lit.setView(${qx + dx * dpr}, ${qy + dy * dpr}, __lit.zoom)`);
                await d.frames(3);
                if (Math.abs(k - 1) < 0.01 && Math.abs(dx) < 1 && Math.abs(dy) < 1) break;
            }
            return h.domBox(test);
        },
        /// The plane point under a client point (CSS px).
        async planeAt(x, y) {
            return ev(`(() => { const c = document.querySelector('.canvas-wrap > canvas').getBoundingClientRect(); return __lit.s2p(${x} - c.left, ${y} - c.top); })()`);
        },
        /// Press ▶ on a driver page and allow the host if it asks.
        async start() {
            const play = await ev(`document.querySelector('.bigplay') ? '.bigplay' : document.querySelector('.cardplay') ? '.cardplay' : null`);
            if (!play) return false;
            await d.clickEl(play);
            if ((await d.holds(`!!document.querySelector('.hostaskgo')`, { timeout: 4000 })) && !(await ev(`__lit.game.on()`))) await d.clickEl('.hostaskgo');
            return true;
        },
        /// Let a running game step `n` more frames.
        async steps(n) {
            const f0 = await ev(`__lit.game.frames()`);
            await d.waitFor(`__lit.game.frames() >= ${f0 + n}`, { timeout: 20000, label: `game steps ${n}` });
        },
        /// The page settled again: prose re-typesets at a new zoom.
        async settle(ms = 1200) {
            await settlePage(d, { settleCap: 6000, proseCap: 12000 });
            await sleep(ms);
        },
        /// Client box of the floating game player.
        async player() {
            // A game page starts its game as it opens; give it a moment.
            await d.holds(`(__lit.game.rootRect()?.width ?? 0) > 0`, { timeout: 15000 });
            const r = await ev(`__lit.game.rootRect()`);
            if (!r?.width) throw new Error('no game player on screen');
            return { x: r.x, y: r.y, w: r.width, h: r.height };
        },
        vw: 1440,
        vh: 900,
        bar: 48,
    };
    return h;
}

// ── encoding ────────────────────────────────────────────────────────

const SHOTS_DIR = join(site, 'public', 'shots');
const LIMIT = { shot: 200 * 1024, hero: 300 * 1024 };

/// PNG original → webp (and avif) in public/shots. The width steps down
/// until the webp fits its limit; the quality stays at 82 when it can.
async function encode(png, slug, { hero = false, width = hero ? 2000 : 1600, trim = 0 } = {}) {
    const { default: sharp } = await import('sharp');
    mkdirSync(SHOTS_DIR, { recursive: true });
    if (trim) {
        // Cut the plain paper around the content, then give back an even
        // margin of `trim` px in the paper's own colour.
        const { data } = await sharp(png).raw().toBuffer({ resolveWithObject: true });
        const bg = { r: data[0], g: data[1], b: data[2] };
        png = await sharp(png).trim({ background: bg, threshold: 12 }).extend({ top: trim, bottom: trim, left: trim, right: trim, background: bg }).png().toBuffer();
        writeFileSync(join(RAW, 'raw', `${slug}.png`), png);
    }
    const meta = await sharp(png).metadata();
    const limit = hero ? LIMIT.hero : LIMIT.shot;
    let w = Math.min(width, meta.width), q = 82, buf;
    for (;;) {
        buf = await sharp(png).resize({ width: w }).webp({ quality: q, effort: 6, smartSubsample: true }).toBuffer();
        if (buf.length <= limit) break;
        if (w > 1200) w = Math.round(w * 0.9);
        else if (q > 70) q -= 4;
        else break;
    }
    writeFileSync(join(SHOTS_DIR, `${slug}.webp`), buf);
    const avif = await sharp(png).resize({ width: w }).avif({ quality: 55, effort: 5 }).toBuffer();
    if (avif.length < buf.length) writeFileSync(join(SHOTS_DIR, `${slug}.avif`), avif);
    const out = await sharp(buf).metadata();
    return { w: out.width, h: out.height, q, kb: Math.round(buf.length / 1024), avifKb: Math.round(avif.length / 1024) };
}

/// Record `seconds` of the page as screencast frames while `act` runs,
/// then cut `rect` (CSS px) out of them and encode a muted MP4, a WebM
/// and a poster. Frames come at 1x (the screencast downsamples), so a
/// clip is at most the rect's CSS size wide.
async function record(d, slug, rect, { seconds = 6, act = null, width = 960 } = {}) {
    const { default: sharp } = await import('sharp');
    const { spawnSync } = await import('node:child_process');
    const { rmSync } = await import('node:fs');
    const dir = join(RAW, 'clips', slug);
    rmSync(dir, { recursive: true, force: true });
    mkdirSync(dir, { recursive: true });
    const frames = [];
    const onMsg = (ev) => {
        const m = JSON.parse(ev.data);
        if (m.method === 'Page.screencastFrame') frames.push({ data: m.params.data, t: m.params.metadata.timestamp });
    };
    d.ws.addEventListener('message', onMsg);
    const [vw, vh] = await d.eval(`[innerWidth, innerHeight]`);
    await d.send('Page.startScreencast', { format: 'jpeg', quality: 92, everyNthFrame: 1, maxWidth: vw, maxHeight: vh });
    const t0 = Date.now();
    const acting = act ? act() : null;
    while (Date.now() - t0 < seconds * 1000) await sleep(50);
    await acting;
    await d.send('Page.stopScreencast').catch(() => {});
    d.ws.removeEventListener('message', onMsg);
    if (frames.length < 10) throw new Error(`${slug}: only ${frames.length} frames`);
    // Hold each frame until the next one came: the timestamps keep the pace.
    let list = '';
    frames.forEach((f, i) => {
        const name = `f${String(i).padStart(5, '0')}.jpg`;
        writeFileSync(join(dir, name), Buffer.from(f.data, 'base64'));
        const dt = i + 1 < frames.length ? Math.max(0.001, frames[i + 1].t - f.t) : 1 / 30;
        list += `file '${name}'\nduration ${dt.toFixed(4)}\n`;
    });
    list += `file 'f${String(frames.length - 1).padStart(5, '0')}.jpg'\n`;
    writeFileSync(join(dir, 'list.txt'), list);
    // The frames may come smaller than the window: scale the cut to them.
    const fm = await sharp(Buffer.from(frames[0].data, 'base64')).metadata();
    const k = fm.width / vw;
    const r = { x: Math.round(Math.max(0, rect.x) * k), y: Math.round(Math.max(0, rect.y) * k) };
    r.w = Math.floor(Math.min(rect.w * k, fm.width - r.x) / 2) * 2;
    r.h = Math.floor(Math.min(rect.h * k, fm.height - r.y) / 2) * 2;
    const w = Math.min(width, r.w) & ~1;
    const vf = `crop=${r.w}:${r.h}:${r.x}:${r.y},scale=${w}:-2:flags=lanczos,fps=30,format=yuv420p`;
    const ff = (args) => {
        const p = spawnSync('/opt/local/bin/ffmpeg', ['-hide_banner', '-loglevel', 'error', '-y', '-f', 'concat', '-safe', '0', '-i', join(dir, 'list.txt'), ...args], { encoding: 'utf8' });
        if (p.status !== 0) throw new Error(`ffmpeg: ${p.stderr.slice(0, 400)}`);
    };
    mkdirSync(SHOTS_DIR, { recursive: true });
    const mp4 = join(SHOTS_DIR, `${slug}.mp4`), webm = join(SHOTS_DIR, `${slug}.webm`);
    let crf = 26;
    for (;;) {
        ff(['-vf', vf, '-an', '-c:v', 'libx264', '-preset', 'slow', '-crf', String(crf), '-movflags', '+faststart', '-pix_fmt', 'yuv420p', mp4]);
        if (readFileSync(mp4).length <= 1.5 * 1024 * 1024 || crf >= 34) break;
        crf += 2;
    }
    let vcrf = 38;
    for (;;) {
        ff(['-vf', vf, '-an', '-c:v', 'libvpx-vp9', '-b:v', '0', '-crf', String(vcrf), '-row-mt', '1', '-deadline', 'good', '-cpu-used', '2', webm]);
        if (readFileSync(webm).length <= 1.5 * 1024 * 1024 || vcrf >= 48) break;
        vcrf += 3;
    }
    const first = Buffer.from(frames[0].data, 'base64');
    const poster = await sharp(first).extract({ left: r.x, top: r.y, width: r.w, height: r.h }).resize({ width: w }).webp({ quality: 80 }).toBuffer();
    writeFileSync(join(SHOTS_DIR, `${slug}.poster.webp`), poster);
    const kb = (f) => Math.round(readFileSync(f).length / 1024);
    log(`${slug} clip: ${frames.length} frames over ${(frames.at(-1).t - frames[0].t).toFixed(1)} s, ${w}px wide, mp4 ${kb(mp4)} KB (crf ${crf}), webm ${kb(webm)} KB, poster ${Math.round(poster.length / 1024)} KB`);
    return { frames: frames.length };
}

async function shoot(d, slug, rect) {
    const r = { x: Math.max(0, rect.x), y: Math.max(0, rect.y) };
    r.width = Math.min(rect.x + rect.w, 1e9) - r.x;
    r.height = Math.min(rect.y + rect.h, 1e9) - r.y;
    let s;
    try {
        s = await d.send('Page.captureScreenshot', { format: 'png', clip: { ...r, scale: 1 } });
    } catch (e) {
        log(slug, 'capture failed once:', e.message, JSON.stringify(r));
        await sleep(800);
        s = await d.send('Page.captureScreenshot', { format: 'png', clip: { ...r, scale: 1 } });
    }
    const png = Buffer.from(s.data, 'base64');
    mkdirSync(join(RAW, 'raw'), { recursive: true });
    writeFileSync(join(RAW, 'raw', `${slug}.png`), png);
    return png;
}

// ── the shots ───────────────────────────────────────────────────────
// Each shot opens one real page, does what a person would do on it
// (press ▶, wait for the game), frames a region and saves it. `keys`
// are the ledger rows (pages/ledger/01-data-claims.txt) the picture
// shows; `alt` says what is visible and claims nothing.

/// Frame plane box `r` into the window below the bar, with `m` px of
/// margin, then return the client box to cut (the framed box, padded).
async function fit(h, r, { m = 24, left = 0, right = 0, cut = 16, zoom = 0 } = {}) {
    let t = { x: left + m, y: h.bar + m, w: h.vw - left - right - 2 * m, h: h.vh - h.bar - 2 * m };
    // A fixed scale (CSS px per page unit) instead of filling the window.
    if (zoom) t = { x: t.x + (t.w - r.w * zoom) / 2, y: t.y + Math.max(0, (t.h - r.h * zoom) / 2), w: r.w * zoom, h: r.h * zoom };
    const c = await h.frame(r, t);
    return pad(c, cut);
}
/// Frame the cards `test` picks into the window below the bar (DOM boxes).
async function fitDom(h, test, { m = 24, cut = 16 } = {}) {
    const t = { x: m, y: h.bar + m, w: h.vw - 2 * m, h: h.vh - h.bar - 2 * m };
    return pad(await h.frameDom(test, t), cut);
}
const below = (h, r) => ({ x: Math.max(0, r.x), y: Math.max(h.bar, r.y), w: Math.min(r.w, h.vw - Math.max(0, r.x)), h: Math.min(r.y + r.h, h.vh) - Math.max(h.bar, r.y) });

export const SHOTS = [
    {
        slug: 'pong',
        page: 'pong',
        app: 'games/pong',
        theme: 'light',
        keys: ['game-page'],
        area: 'play',
        alt: 'The Pong page. The game plays in a window at the top right, with the score at the top. The start of the game code runs down the left side and under the game.',
        async frame(d, h) {
            const code = await h.cards(`c.kind === 'code'`);
            const p = await h.player();
            // The site's cards show the top left of a picture, so the cut
            // keeps the whole game and a strip with the start of the code.
            const box = { x: code.x - 8, y: code.y - 8, w: 700, h: 470 };
            await h.frame(box, { x: 16, y: p.y, w: p.x - 40, h: p.h });
            const c = await h.client(box);
            const [dpr, [qx, qy]] = await h.ev(`[devicePixelRatio, __lit.pan]`);
            await h.ev(`__lit.setView(${qx + (p.x - 330 - c.x) * dpr}, ${qy}, __lit.zoom)`);
            await d.frames(3);
            await h.steps(120);
            // Taller than the game, so a narrow card still shows all of it.
            return { x: p.x - 340, y: p.y, w: h.vw - p.x + 340, h: Math.min(h.vh - p.y, p.h + 300) };
        },
        clip: { seconds: 6, width: 960 },
    },
    {
        slug: 'tables',
        page: 'work-tables',
        app: 'atwork/work-tables',
        theme: 'light',
        keys: ['tables', 'units'],
        area: 'data',
        alt: 'A table card from the Nina at Work book. The shop stock has columns in pounds and in dollars per pound. Question lines under the table show their answers, such as sum(qty) = 48 lb.',
        trim: 40,
        async frame(d, h) {
            const data = await h.cards(`c.kind === 'data'`);
            return below(h, await fit(h, { x: data.x - 6, y: data.y - 6, w: 700, h: data.h + 12 }, { zoom: 1.3 }));
        },
    },
    {
        slug: 'sheets',
        page: 'work-sheets',
        app: 'atwork/work-sheets',
        theme: 'light',
        keys: ['sheets'],
        area: 'data',
        alt: 'A page from the Nina at Work book with two sheet cards. An invoice sheet totals rice and oats. A price list sits under a short text about formulas and xlsx files.',
        async frame(d, h) {
            const r = await h.cards(`c.y < 860 && c.kind !== 'container'`);
            return below(h, await fit(h, r));
        },
    },
    {
        slug: 'money',
        page: 'work-money',
        app: 'atwork/work-money',
        theme: 'light',
        keys: ['units', 'checks', 'live'],
        area: 'program',
        alt: 'The Money and checks chapter. Code lines declare decimal prices with units such as usd/lb, and each line shows its value beside it. The check lines carry green ticks.',
        async frame(d, h) {
            const r = await h.cards(`c.y < 620 && c.kind !== 'container'`);
            return below(h, await fit(h, r));
        },
    },
    {
        slug: 'birds',
        page: 'ohio-birds',
        app: 'work/ohio-birds',
        theme: 'light',
        keys: ['livelits'],
        area: 'program',
        alt: 'The Birds of the Ohio River Valley page. A search box and two rows of choices sit above a field guide. The guide lists sixteen birds and shows a painted Northern Cardinal beside its range map.',
        async frame(d, h) {
            log('birds state card:', JSON.stringify(await h.ev(`(__lit.cards.find((c) => c.kind === 'code' && c.text.startsWith('// The guide')) ?? {}).text?.slice(0, 600)`)));
            const w = await h.cards(`c.kind === 'widget' || (c.kind === 'prose' && c.text.startsWith('#fig("guide")'))`);
            return below(h, await fit(h, { x: w.x - 6, y: w.y - 10, w: w.w + 12, h: w.h + 14 }));
        },
    },
    {
        slug: 'cad',
        page: 'cad',
        app: 'make/cad',
        theme: 'light',
        keys: ['cad'],
        area: 'draw',
        alt: 'The cad page. Prose and code are on the left. On the right are two solids that the code builds, a red race car and a blue boat, each with stl and step buttons.',
        async frame(d, h) {
            // The racer and the boat, beside the prose and code that build them.
            const solids = await h.cards(`c.kind === 'cad' && /^(racer|boat)/.test(c.text)`);
            const r = { x: 40, y: solids.y - 8, w: solids.x + solids.w + 8 - 40, h: solids.h + 16 };
            return below(h, await fit(h, r));
        },
    },
    {
        slug: 'wost',
        page: 'wost-guide',
        app: 'wost/wost-guide',
        theme: 'light',
        keys: ['typst'],
        area: 'write',
        alt: 'The top of the Walk on Stars guide, a Memex edition of a SIGGRAPH implementation guide. A centred title and a short abstract in serif type lead to a displayed equation.',
        async frame(d, h) {
            const r = await h.cards(`c.kind === 'prose' && c.y < 600`);
            return below(h, await fit(h, r));
        },
    },
    {
        slug: 'wost-fig',
        page: 'wost-guide',
        app: 'wost/wost-guide',
        theme: 'light',
        keys: ['livelits'],
        area: 'program',
        alt: 'Code from the Walk on Stars guide, above the figure it draws. The figure shows two shaded shapes. In each, a chain of overlapping circles goes from a start point x0 to the edge.',
        async frame(d, h) {
            const r = await h.cards(`c.kind === 'code' && c.y < 1400`);
            return below(h, await fit(h, r));
        },
    },
    {
        slug: 'dsa',
        page: 'dsa-live-list',
        app: 'dsa/dsa-live-list',
        theme: 'light',
        keys: ['diagrams'],
        area: 'program',
        alt: 'The linked list page. Two small drawings sit over the code that builds two lists. Each drawing shows a variable as a dot, with an arrow to a box of its fields.',
        async frame(d, h) {
            const r = await h.cards(`c.kind === 'code'`);
            return below(h, await fit(h, r));
        },
    },
    {
        slug: 'hero',
        page: 'deck',
        app: 'carp/deck',
        theme: 'light',
        hero: true,
        view: { width: 1920, height: 1080 },
        keys: ['modules'],
        area: 'program',
        alt: 'The deck page from the carpentry book. A short description of a deck framing plan sits above the code. A table of named constants and the code run down the left side. A 3D model of the deck stands at the top right.',
        async frame(d, h) {
            return below(h, await fit(h, { x: 40, y: 170, w: 1560, h: 880 }, { m: 8 }));
        },
    },
    {
        slug: 'hero-dark',
        page: 'deck',
        app: 'carp/deck',
        theme: 'dark',
        hero: true,
        view: { width: 1920, height: 1080 },
        keys: ['modules'],
        area: 'program',
        alt: 'The deck page from the carpentry book, in the dark theme. A short description of a deck framing plan sits above the code. A table of named constants and the code run down the left side. A 3D model of the deck stands at the top right.',
        async frame(d, h) {
            return below(h, await fit(h, { x: 40, y: 170, w: 1560, h: 880 }, { m: 8 }));
        },
    },
    {
        slug: 'sdf',
        page: 'sdf-bird',
        app: 'fields/sdf-bird',
        theme: 'dark',
        keys: ['live'],
        area: 'program',
        alt: 'The sdf-bird page in the dark theme. Under the heading One view, one line of code asks for a picture of the model. The picture under it shows a red cardinal on a stand. Prose above and below explains how a ray through each pixel draws it.',
        async frame(d, h) {
            const r = await h.cards(`(c.kind === 'code' || c.kind === 'prose') && c.y > 950 && c.y < 1760`);
            return below(h, await fit(h, r));
        },
    },
    {
        slug: 'shelf',
        page: 'shelf-statics',
        app: 'applied/shelf-statics',
        theme: 'light',
        view: { width: 1440, height: 1400 },
        keys: ['live-prose', 'live', 'units'],
        area: 'write',
        alt: 'The Shelf Statics page. Two sliders set where the posts sit under a pine shelf and how many books it holds. Code under them computes the loads. A sentence restates the computed numbers, and a chart plots the shear and the bending moment along the board.',
        async frame(d, h) {
            const r = await fitDom(h, `c.kind !== 'container' && c.y >= 820 && c.y < 1990`);
            const chart = await h.domBox(`c.kind === 'chart' && c.y < 1990`);
            return below(h, { ...r, h: chart.y + chart.h + 16 - r.y });
        },
    },
    {
        slug: 'shelf-live',
        page: 'shelf-statics',
        app: 'applied/shelf-statics',
        theme: 'light',
        keys: ['live', 'units'],
        area: 'program',
        alt: 'Two sliders on the Shelf Statics page set where the posts sit and how many books the shelf holds. Each line of code under them shows its computed value, such as 0.5 m and 196.2 N/m.',
        // The clip leaves out the sentence under the code: during a drag
        // it keeps its old numbers until the page settles.
        async frame(d, h) {
            return below(h, await fitDom(h, `c.kind !== 'container' && c.y >= 820 && c.y < 1250`));
        },
        clip: {
            seconds: 10,
            width: 960,
            // Slide inset from 25 down toward the ends and back to the
            // quarter points, with a real mouse on the slider, then hold
            // still while the page catches up.
            async act(d, h) {
                const t = await h.ev(`(() => { const card = [...document.querySelectorAll('.card[data-card-id]')].find((e) => (__lit.cards.find((c) => c.id === e.getAttribute('data-card-id'))?.text ?? '').startsWith('inset'));
                    const i = card?.querySelector('input[type=range]'); if (!i) return null; const r = i.getBoundingClientRect();
                    return { x: r.left, y: r.top + r.height / 2, w: r.width, v: +i.value, lo: +i.min, hi: +i.max }; })()`);
                if (!t) throw new Error('no inset slider');
                const at = (v) => t.x + 8 + ((v - t.lo) / (t.hi - t.lo)) * (t.w - 16);
                await sleep(600);
                await d.mouse('mousePressed', at(t.v), t.y, { button: 'left', clickCount: 1 });
                const path = [];
                for (let v = t.v; v >= t.lo + 2; v -= 0.5) path.push(v);
                for (let v = t.lo + 2; v <= t.v + 8; v += 0.5) path.push(v);
                for (let v = t.v + 8; v >= t.v; v -= 0.5) path.push(v);
                for (const v of path) {
                    await d.mouse('mouseMoved', at(v), t.y, { button: 'left' });
                    await sleep(5200 / path.length);
                }
                await d.mouse('mouseReleased', at(t.v), t.y, { button: 'left', clickCount: 1 });
            },
        },
    },
    {
        slug: 'shelf-break',
        page: 'shelf-statics',
        app: 'applied/shelf-statics',
        theme: 'light',
        keys: ['live-prose', 'checks', 'units'],
        area: 'write',
        alt: 'The Will it break section of the Shelf Statics page. Code computes the load that breaks a pine shelf, and a check line carries a green tick. The sentence under it states the computed loads in kilograms per metre.',
        async frame(d, h) {
            return below(h, await fitDom(h, `c.kind !== 'container' && c.y >= 3790 && c.y < 4470`));
        },
    },
    {
        slug: 'shelf-top',
        page: 'shelf-statics',
        app: 'applied/shelf-statics',
        theme: 'light',
        keys: ['typst'],
        area: 'write',
        alt: 'The top of the Shelf Statics page. A centred title asks where the brackets go. Prose and equations follow for the shear and the bending moment along a shelf on two posts.',
        async frame(d, h) {
            return below(h, await fitDom(h, `c.kind === 'prose' && c.y < 830`));
        },
    },
    {
        slug: 'welcome',
        page: 'welcome',
        app: 'welcome',
        theme: 'light',
        keys: ['ink'],
        area: 'draw',
        alt: 'The welcome page. Under the title nina and a one-line tagline, a hand-drawn ink arrow points from the words watch this page get made to a small pedal. The pedal replays the making of the page.',
        async frame(d, h) {
            // The title, the line under it, the ink arrow and the pedal are
            // page text and ink, not cards. The box is in page units,
            // measured from the opening view.
            return below(h, await fit(h, { x: 80, y: 60, w: 860, h: 540 }));
        },
    },
    {
        slug: 'sync-full',
        page: 'sync-dst',
        app: 'man/sync-dst',
        theme: 'light',
        keys: ['dst'],
        area: 'prove',
        alt: 'The sync-dst page with its game shown full screen. A keeper and three bodies run side by side in lanes. Each lane lists the pages and operations that its party holds.',
        async frame(d, h) {
            await h.steps(30);
            await d.key('f');
            await d.waitFor(`__lit.game.fs()`, { timeout: 5000, label: 'fullscreen' });
            await h.steps(90);
            // The lanes start a little way down the full-screen display.
            return { x: 0, y: 110, w: h.vw, h: h.vh - 110 };
        },
    },
    {
        slug: 'ledger',
        page: 'vannevar/ledger',
        app: 'vannevar/ledger',
        theme: 'light',
        keys: ['eject-site'],
        area: 'eject',
        alt: 'The ledger page of the vannevar book, open in Nina. Its claims table has one row for each claim, with columns for the key, the area, the claim, the stamp and the evidence.',
        async frame(d, h) {
            // The prose and the claims table fill the width; the cut runs
            // from the prose down to the bottom of the window.
            await h.frameDom(`c.kind === 'prose' || (c.kind === 'data' && c.text.startsWith('claims'))`, { x: 24, y: h.bar + 24, w: h.vw - 48, h: 4000 });
            const r2 = await h.domBox(`c.kind === 'data' && c.text.startsWith('claims')`);
            const t2 = await h.domBox(`c.kind === 'prose'`);
            return below(h, pad({ x: Math.min(r2.x, t2.x), y: t2.y, w: Math.max(r2.x + r2.w, t2.x + t2.w) - Math.min(r2.x, t2.x), h: h.vh }, 12));
        },
    },
    {
        slug: 'bench',
        page: 'vannevar/bench',
        app: 'vannevar/bench',
        theme: 'light',
        keys: ['touch'],
        area: 'harness',
        alt: 'The bench page of the vannevar book.',
        async frame(d, h) {
            await sleep(2000);
            return { x: 0, y: h.bar, w: h.vw, h: h.vh - h.bar };
        },
    },
    {
        slug: 'agent-birds',
        page: 'ohio-birds',
        app: 'work/ohio-birds',
        theme: 'light',
        keys: ['bridge'],
        area: 'agents',
        alt: 'The top of the Birds of the Ohio River Valley page. Its introduction says that an agent wrote the page in one sitting through Nina\'s agent bridge, as an ordinary page of prose, widgets, data cards and one program.',
        async frame(d, h) {
            return below(h, await fitDom(h, `c.kind === 'prose' && c.text.startsWith('= Birds')`));
        },
    },
    {
        slug: 'spectrogram',
        page: 'spectrogram',
        app: 'music/spectrogram',
        theme: 'light',
        keys: ['spectrogram'],
        area: 'sound',
        alt: 'The spectrogram page. A purple spectrogram card shows bright rising lines. The running page beside it has speed buttons from 0.5x to 2.0x and a key to what the picture means.',
        async frame(d, h) {
            const a = await h.cards(`c.kind === 'audio'`);
            const p = await h.player();
            const id = await h.ev(`__lit.cards.find((c) => c.kind === 'audio')?.id`);
            // The card draws its spectrum once its sound is decoded: wait
            // for a canvas in it that is not blank.
            const painted = await d.holds(`(() => { const card = document.querySelector('.card[data-card-id="${id}"]');
                return [...(card?.querySelectorAll('canvas') ?? [])].some((cv) => { try { const g = cv.getContext('2d'); if (!g || cv.width < 20) return false;
                    const px = g.getImageData(cv.width >> 1, cv.height >> 1, 1, 1).data; return px[3] > 0 && !(px[0] > 240 && px[1] > 240 && px[2] > 240); } catch { return false; } }); })()`, { timeout: 20000 });
            if (!painted) throw new Error('the spectrogram card stayed blank');
            await h.frame({ x: a.x - 8, y: a.y - 8, w: a.w + 70, h: a.h + 16 }, { x: 16, y: p.y, w: p.x - 40, h: p.h });
            await sleep(1500);
            return { x: 0, y: p.y, w: h.vw, h: p.h + 16 };
        },
    },
    {
        slug: 'replay',
        page: 'welcome',
        app: 'welcome',
        theme: 'light',
        hero: true,
        view: { width: 1920, height: 1080 },
        keys: ['replay', 'ink'],
        area: 'prove',
        alt: 'The welcome page replays its own making.',
        // Double-click the pedal: the page replays the tape of its own
        // making. Frames along the way go to the raw folder for review.
        async frame(d, h) {
            const c = await h.domBox(`c.kind === 'prose' && c.text.trimStart().startsWith('// edittape')`);
            const x = c.x + c.w / 2, y = c.y + c.h / 2;
            await d.mouse('mousePressed', x, y, { clickCount: 1 });
            await d.mouse('mouseReleased', x, y, { clickCount: 1 });
            await d.mouse('mousePressed', x, y, { clickCount: 2 });
            await d.mouse('mouseReleased', x, y, { clickCount: 2 });
            await d.waitFor(`!!__lit.stage`, { timeout: 15000, label: 'stage open' });
            for (const t of [10, 25, 40, 55]) {
                await sleep(t === 10 ? 10000 : 15000);
                const st = await h.ev(`({ i: __lit.stage?.i, done: __lit.stage?.done, game: __lit.game.on() })`);
                log('replay', t, 's', JSON.stringify(st));
                await shoot(d, `replay-${t}`, { x: 0, y: 0, w: h.vw, h: h.vh });
            }
            return { x: 0, y: 0, w: h.vw, h: h.vh };
        },
    },
];

// ── the As We May Think trail pages ─────────────────────────────────
// Pictures and films of the eight trail pages of the Nina edition, for
// the notes beside the essay on /as-we-may-think. `mint` shots boot the
// app quiet (`?demo`) and mint only the edition's nine pages, the way
// host/web/e2e/aswe_try.lina does, instead of the whole bundle. Their area
// is `aswe`, which no home-page slot asks for.
const ASWE_FIG = `c.kind === 'widget' || (c.kind === 'prose' && c.text.startsWith('#fig('))`;
/// Drag the slider of the widget card whose text starts with `name`
/// through `path` (values), with a real mouse.
async function dragWidget(d, h, name, path, ms) {
    const t = await h.ev(`(() => { const card = [...document.querySelectorAll('.card[data-card-id]')].find((e) => (__lit.cards.find((c) => c.id === e.getAttribute('data-card-id'))?.text ?? '').startsWith(${JSON.stringify(name)}));
        const i = card?.querySelector('input[type=range]'); if (!i) return null; const r = i.getBoundingClientRect();
        return { x: r.left, y: r.top + r.height / 2, w: r.width, v: +i.value, lo: +i.min, hi: +i.max }; })()`);
    if (!t) throw new Error(`no ${name} slider`);
    const at = (v) => t.x + 8 + ((v - t.lo) / (t.hi - t.lo)) * (t.w - 16);
    await sleep(500);
    await d.mouse('mousePressed', at(path[0]), t.y, { button: 'left', clickCount: 1 });
    const steps = [];
    for (let k = 1; k < path.length; k++) for (let j = 1; j <= 24; j++) steps.push(path[k - 1] + ((path[k] - path[k - 1]) * j) / 24);
    for (const v of steps) {
        await d.mouse('mouseMoved', at(v), t.y, { button: 'left' });
        await sleep(ms / steps.length);
    }
    await d.mouse('mouseReleased', at(path.at(-1)), t.y, { button: 'left', clickCount: 1 });
}
const asweShot = (leaf, more = {}) => ({
    slug: `aswe-${leaf}`,
    page: `reference/${leaf}`,
    app: `reference/${leaf}`,
    mint: true,
    theme: 'light',
    keys: ['aswethink'],
    area: 'aswe',
    trim: 32,
    async frame(d, h) {
        return below(h, await fitDom(h, ASWE_FIG));
    },
    ...more,
});
SHOTS.push(
    asweShot('storage-density', {
        alt: 'The storage page of the As We May Think edition in Vannevar. Three sliders set the disk size, the characters on a page and the pages in a book. A drawing under them compares the books that fit with Bush\'s million volumes.',
        clip: { seconds: 9, width: 800, async act(d, h) { await dragWidget(d, h, 'storage_gb', [512, 64, 2048, 512], 6500); } },
    }),
    asweShot('dry-photography', {
        alt: 'The dry photography page of the edition. A slider sets the number of scan lines. Beside an ideal picture, the scanned copy gets its detail back as the lines go up.',
        clip: { seconds: 8, width: 800, async act(d, h) { await dragWidget(d, h, 'scanlines', [24, 4, 96, 24], 5500); } },
    }),
    asweShot('selection-speed', { alt: 'The selection page of the edition. A query box and a slider for the number of records sit above a drawing that compares the looks a full scan takes with the looks an index takes.' }),
    asweShot('memex-trails', { alt: 'The trails page of the edition. A menu picks a trailhead, and the page draws the trail from it as linked boxes.' }),
    asweShot('symbolic-logic-machines', { alt: 'The logic page of the edition. Two check boxes set the premises p and q, and a drawing colours the conclusions that follow.' }),
    asweShot('speech-to-the-record', { alt: 'The speech page of the edition. Three buttons choose a vowel, and bars show how the vowel splits into channels.' }),
    asweShot('army-of-typewriters', { alt: 'The calculation page of the edition. A slider sets the number of terms, and a drawing plots the running sum of a harmonic series.' }),
);

/// The shots the site shows, in order: the hero first. A slug left out
/// stays in SHOTS (it can still be captured) but is not published.
export const PUBLISH = (opt('--publish', '') || 'hero,hero-dark,birds,tables,tables-dark,sheets,shelf-top,shelf-top-dark,shelf,shelf-live,shelf-break,money,pong,wost-fig,sdf,dsa,cad,cad-dark,welcome,sync-full,sync-full-dark,wost,aswe-storage-density,aswe-dry-photography,aswe-selection-speed,aswe-memex-trails,aswe-symbolic-logic-machines,aswe-speech-to-the-record,aswe-army-of-typewriters').split(',');

/// src/data/shots.json from SHOTS and the encoded files. No browser.
/// `page` is the name the shot opened, the short form the ledger's `see`
/// column uses, so the site's link reaches it in the deployed app and in
/// master alike (`app` keeps the full name for reference).
async function manifest() {
    const { default: sharp } = await import('sharp');
    const dep = join(site, 'src', 'data', 'deployed.json');
    const essayDeployed = existsSync(dep) && JSON.parse(readFileSync(dep, 'utf8')).essay === true;
    // a shot's `deployed` mark was set by hand from the live app: keep it
    const prevFile = join(site, 'src', 'data', 'shots.json');
    const prev = new Map((existsSync(prevFile) ? JSON.parse(readFileSync(prevFile, 'utf8')) : []).map((r) => [r.slug, r]));
    const res = existsSync(join(RAW, 'results.json')) ? JSON.parse(readFileSync(join(RAW, 'results.json'), 'utf8')) : {};
    const out = [];
    for (const slug of PUBLISH) {
        const s = SHOTS.find((x) => x.slug === slug);
        const file = join(SHOTS_DIR, `${slug}.webp`);
        if (!s || !existsSync(file)) throw new Error(`no shot or file for ${slug}`);
        const m = await sharp(file).metadata();
        const row = { slug, file: `/shots/${slug}.webp`, page: s.page, keys: s.keys, area: s.area, alt: s.alt, w: m.width, h: m.height, theme: s.theme };
        if (existsSync(join(SHOTS_DIR, `${slug}.avif`))) row.avif = `/shots/${slug}.avif`;
        if (s.hero) row.hero = true;
        // a shot of an edition page links into the app once the live app ships the edition
        if (s.mint) row.deployed = essayDeployed;
        else if (prev.get(slug)?.deployed !== undefined) row.deployed = prev.get(slug).deployed;
        const clip = ['mp4', 'webm', 'poster'].map((k) => [k, join(SHOTS_DIR, `${slug}.${k === 'poster' ? 'poster.webp' : k}`)]);
        if (clip.every(([, f]) => existsSync(f))) row.clip = Object.fromEntries(clip.map(([k]) => [k, `/shots/${slug}.${k === 'poster' ? 'poster.webp' : k}`]));
        out.push(row);
        if (!res[slug]) log(`note: ${slug} has no capture record in ${RAW}`);
    }
    writeFileSync(join(site, 'src', 'data', 'shots.json'), JSON.stringify(out, null, 2) + '\n');
    log(`wrote src/data/shots.json: ${out.length} shots`);
}

/// One PNG grid of every published shot, with its slug, size and keys
/// under it, for review. No browser.
async function contact(out) {
    const { default: sharp } = await import('sharp');
    const TW = 560, TH = 360, LH = 46, COLS = 4, GAP = 16;
    const tiles = [];
    for (const slug of PUBLISH) {
        const s = SHOTS.find((x) => x.slug === slug);
        const file = join(SHOTS_DIR, `${slug}.webp`);
        if (!existsSync(file)) continue;
        const m = await sharp(file).metadata();
        const kb = Math.round(readFileSync(file).length / 1024);
        const img = await sharp(file).resize({ width: TW, height: TH, fit: 'contain', background: '#e9e6df' }).png().toBuffer();
        const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;');
        const label = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${TW}" height="${LH}"><rect width="100%" height="100%" fill="#ffffff"/>` +
            `<text x="8" y="19" font-family="Helvetica, Arial" font-size="16" font-weight="bold" fill="#222">${esc(slug)}  <tspan font-weight="normal" fill="#666">${m.width}x${m.height} · ${kb} KB · ${esc(s.theme)}</tspan></text>` +
            `<text x="8" y="39" font-family="Helvetica, Arial" font-size="14" fill="#555">${esc(s.page)} · ${esc(s.keys.join(', ') || '(no keys)')}</text></svg>`);
        tiles.push({ img, label });
    }
    const rows = Math.ceil(tiles.length / COLS);
    const W = COLS * TW + (COLS + 1) * GAP, H = rows * (TH + LH) + (rows + 1) * GAP;
    const comp = [];
    tiles.forEach((t, i) => {
        const x = GAP + (i % COLS) * (TW + GAP), y = GAP + Math.floor(i / COLS) * (TH + LH + GAP);
        comp.push({ input: t.img, left: x, top: y }, { input: t.label, left: x, top: y + TH });
    });
    await sharp({ create: { width: W, height: H, channels: 3, background: '#cfcac0' } }).composite(comp).png().toFile(out);
    log(`wrote ${out}: ${tiles.length} shots`);
}

/// The dark-theme twin of a shot: the same page and frame in the app's
/// dark theme. The site shows each theme its own picture.
const darkOf = (slug) => {
    const s = SHOTS.find((x) => x.slug === slug);
    return { ...s, slug: `${slug}-dark`, theme: 'dark', alt: `${s.alt} The app is in its dark theme.` };
};
// birds keeps its own light theme, and in the dark the pong player docks
// in another corner, so neither has a twin.
for (const slug of ['tables', 'shelf-top', 'cad', 'sync-full']) SHOTS.push(darkOf(slug));

async function runShots(list) {
    const results = [];
    const groups = [list.filter((s) => !s.edit && !s.mint), list.filter((s) => s.edit), list.filter((s) => s.mint)].filter((g) => g.length);
    for (const group of groups) {
        const d = await launch({ edit: !!group[0].edit });
        const h = helpers(d);
        try {
            await setView(d, { theme: group[0].theme ?? 'light' });
            if (group[0].mint) {
                // quiet boot, then mint only the pages these shots open
                await d.boot(`${BASE}?demo`);
                await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ${JSON.stringify(group.map((s) => s.app))} })`, true, 180000);
            } else await d.boot(BASE, { bundle: true });
            log('booted', group[0].edit ? '(editing chrome)' : group[0].mint ? '(reading view, minted only its pages)' : '(reading view)');
            for (const s of group) {
                if (Date.now() - t0 > BUDGET) {
                    log('budget spent; left:', group.slice(group.indexOf(s)).map((x) => x.slug).join(','));
                    break;
                }
                try {
                    await within(flag('--clips') ? 150000 : 90000, s.slug, async () => {
                        h.vw = s.view?.width ?? 1440;
                        h.vh = s.view?.height ?? 900;
                        await setView(d, { width: h.vw, height: h.vh, theme: s.theme, scale: s.scale ?? 2 });
                        await d.openPage(s.page, { timeout: 25000 });
                        await d.waitFor(`document.documentElement.dataset.theme === ${JSON.stringify(s.theme)}`, { timeout: 5000, label: `theme ${s.theme}` });
                        await h.settle(800);
                        const rect = await s.frame(d, h);
                        await h.settle(s.wait ?? 1500);
                        if (s.before) await s.before(d, h);
                        const png = await shoot(d, s.slug, rect);
                        const overlay = await d.eval(`!!document.querySelector('vite-error-overlay')`);
                        if (overlay) log(s.slug, 'note: the dev server shows a build-error overlay (hidden)');
                        const enc = await encode(png, s.slug, { hero: !!s.hero, trim: s.trim ?? 0 });
                        results.push({ slug: s.slug, theme: s.theme, ...enc });
                        if (s.clip && flag('--clips')) await record(d, s.slug, s.clip.rect ? await s.clip.rect(d, h, rect) : rect, { seconds: s.clip.seconds ?? 6, act: s.clip.act ? () => s.clip.act(d, h) : null, width: s.clip.width ?? 960 });
                        log(s.slug, `${enc.w}x${enc.h}`, `${enc.kb} KB webp q${enc.q}`, `(avif ${enc.avifKb} KB)`);
                    });
                } catch (e) {
                    log(s.slug, 'FAILED', String(e?.message ?? e).split('\n')[0]);
                }
            }
        } finally {
            await d.close();
        }
    }
    const resFile = join(RAW, 'results.json');
    const old = existsSync(resFile) ? JSON.parse(readFileSync(resFile, 'utf8')) : {};
    for (const r of results) old[r.slug] = { ...r, at: new Date().toISOString() };
    writeFileSync(resFile, JSON.stringify(old, null, 1));
}

process.on('unhandledRejection', (e) => log('unhandled:', String(e?.stack ?? e).slice(0, 400)));
if (flag('--survey')) {
    await survey(opt('--survey').split(','));
    process.exit(0);
}
if (flag('--manifest')) {
    await manifest();
    process.exit(0);
} else if (flag('--contact')) {
    await contact(opt('--contact'));
    process.exit(0);
} else {
    const only = opt('--only', '').split(',').filter(Boolean);
    const list = only.length ? SHOTS.filter((s) => only.includes(s.slug)) : SHOTS;
    if (only.length && list.length !== only.length) throw new Error(`unknown slug in --only: ${only.filter((o) => !SHOTS.some((s) => s.slug === o)).join(', ')}`);
    await runShots(list);
    process.exit(0);
}
