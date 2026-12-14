// Whole-page handwriting OCR through the real agent bridge: a foilboard
// sketch and its dimension labels are written inline as real pen input,
// then `memex_see read_ink` reads the page with no handwriting card and the
// agent recovers the five dimensions from positioned text.
//
//     node e2e/handwriting_page_try.js
// r[verify app.agent-ink-ocr]
import { mkdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { serve } from './serve.js';
import { Driver } from './drive.js';
import { mcpBridge } from './mcpclient.js';
import { foilStrokes, handText, sleep } from '../../../film/foil/strokes.mjs';
import { performHumanStrokes } from '../../../film/lib/humanink.mjs';

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};
const clip = (v) => JSON.stringify(v)?.slice(0, 500);

const PORT = Number(process.env.LIT_HWR_PORT ?? 5818);
const PROFILE = process.env.LIT_HWR_PROFILE ?? join(homedir(), '.cache', 'literate-hwr-e2e-profile');
mkdirSync(PROFILE, { recursive: true });
const { base: BASE, close: closeVite } = await serve({ port: PORT });
// Under the production CSP (LIT_CSP=1) `connect-src` allows loopback HTTP
// on one port only (7347 today), and the page dials the bridge over HTTP.
// A CSP run puts the bridge there: LIT_HWR_MCP_PORT=7347.
const mcp = mcpBridge(Number(process.env.LIT_HWR_MCP_PORT ?? 0));
const MCP_PORT = await mcp.ready;
const d = await Driver.launch({ headless: true, profile: PROFILE, args: ['--window-size=1600,1100', '--enable-unsafe-webgpu'] });

const planeToScreen = async () => {
    const m = await d.eval(`(()=>{const c=document.querySelector('.canvas-wrap canvas'); if(!c)return null; const r=c.getBoundingClientRect(); const a=__lit.p2s(0,0), b=__lit.p2s(100,100); return {x:r.left,y:r.top,ax:a[0],ay:a[1],sx:(b[0]-a[0])/100,sy:(b[1]-a[1])/100}})()`);
    if (!m) throw new Error('no canvas-wrap canvas');
    return ([x, y]) => [m.x + m.ax + x * m.sx, m.y + m.ay + y * m.sy];
};
const focusPlane = async (x, y, z = 0.95, ms = 650) => {
    await d.eval(`(async()=>{ const [ax,ay]=__lit.pan,az=__lit.zoom; __lit.setView(ax,ay,${z}); __lit.centerOn(${x},${y}); const [bx,by]=__lit.pan; __lit.setView(ax,ay,az); const t0=performance.now(); await new Promise(res=>{const step=n=>{const k=Math.min(1,(n-t0)/${ms}),e=1-Math.pow(1-k,3);__lit.setView(ax+(bx-ax)*e,ay+(by-ay)*e,az+(${z}-az)*e);k<1?requestAnimationFrame(step):res()};requestAnimationFrame(step)}) })()`, true);
};
const ensureEdit = async () => {
    if (await d.eval(`__lit.mode`) === 'edit') return;
    const btn = `document.querySelector('.editmode')`;
    if (await d.eval(`!!${btn}`)) await d.clickQuery(btn, { label: 'Edit button' });
    else await d.key('Tab');
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 8000, label: 'edit mode for page ink' });
    await sleep(250);
};
const pen = async (size) => d.eval(`__lit.tool = "draw"; __lit.pen.set({ brush: 'Ink Pen', size: ${size} }); 1`, true);
const numbersIn = (s) => [...String(s ?? '').matchAll(/[0-9]+(?:\.[0-9]+)?/g)].map((m) => Number(m[0]));
const squash = (s) => String(s ?? '').toUpperCase().replace(/[^A-Z0-9]+/g, '');

try {
    await mcp.rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'hwr-page-e2e', version: '0' } });
    await d.boot(`${BASE}?agent=${MCP_PORT}`);
    await d.waitFor(`__lit && __lit.doc`, { timeout: 90000, label: 'app up' });
    const status = await mcp.call('memex_status');
    check('the agent bridge attaches', status.connected === true, clip(status));

    const PAGE = `hwr-page-${Date.now() % 1000000}`;
    const nav = await mcp.call('memex_nav', { op: 'goto', name: PAGE, create: true });
    check('a fresh foil page opens', !nav.error, clip(nav));
    await d.eval(`(()=>{ for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id); __lit.doc.dirty(); __lit.syncCards(); return 1 })()`, true);
    // `__lit` appears before the wasm view matrices do. Until then p2s
    // answers [0,0], and even trusted pen input lands as a useless smudge
    // at the canvas origin (the first draft of this proof hit exactly that).
    await d.waitFor(`(()=>{const a=__lit.p2s(0,0),b=__lit.p2s(100,100); return Math.hypot(b[0]-a[0],b[1]-a[1]) > 1})()`, { timeout: 30000, label: 'plane projection ready' });
    await ensureEdit();
    await focusPlane(650, 430);

    // Start the 300 MB model fetch while the pen choreography runs. The
    // read itself still goes through read_ink; preloading only keeps this
    // proof inside the machine-wide e2e time budget.
    await d.eval(`window.__hwrPreload = __lit.mod('hwr').then((m) => m.hwrStart()); 1`);

    // The sketch: real trusted pen input, humanized pressure/tilt/timing.
    await pen(0.01);
    console.log('ink input state', await d.eval(`JSON.stringify({mode:__lit.mode,tool:__lit.tool,pan:__lit.pan,zoom:__lit.zoom,strokes:__lit.doc.strokes().length})`));
    for (const part of ['plan', 'profile', 'wing', 'dimensions']) {
        const map = await planeToScreen();
        await performHumanStrokes(d, foilStrokes(part), map, { seed: 100 + part.length, speed: 620, wander: 0.42, tremor: 0.07, pauseMs: 55 });
        console.log(`  after ${part}: ${await d.eval(`__lit.doc.strokes().length`)} strokes`);
    }
    check('the foilboard drawing lands as ink', (await d.eval(`__lit.doc.strokes().length`)) > 25, String(await d.eval(`__lit.doc.strokes().length`)));

    // Inline labels, not cards. Two large lines are the size the foil demo
    // found SmolVLM reads honestly. The long pen-up gaps make each label a
    // separate writing burst, the same signal a reader uses on a real page.
    const labels = [
        ['board', 'BOARD\n152 CM', 500, 260],
        ['wing', 'WING\n950 CM2', 820, 170],
        ['span', 'SPAN\n98 CM', 1000, 330],
        ['load', 'LOAD\n85 KG', 620, 480],
        ['mast', 'MAST\n75 CM', 620, 610],
    ];
    await pen(0.014);
    await sleep(1550);
    for (const [, text, x, y] of labels) {
        const map = await planeToScreen();
        await performHumanStrokes(d, handText(text, x, y, 3.0), map, { seed: 500 + x + y, sampleStep: 2.6, speed: 430, wander: 0.2, tremor: 0.04, pressure: 0.43, tiltWander: 4, pauseMs: 65 });
        await sleep(1550);
    }
    const strokes = await d.eval(`__lit.doc.strokes().length`);
    // 39 drawing strokes plus 58 glyph strokes are sent; the browser can
    // drop a few tiny arrowhead strokes at the edge of its input pipeline.
    // Ninety landed strokes means the drawing and every label mass are
    // present, while a broad input failure still stops here.
    check('the drawing and label ink mass is on the page', strokes >= 90, String(strokes));
    const cards = await mcp.call('memex_read', {});
    check('no handwriting card is involved', Array.isArray(cards.cards) && !cards.cards.some((c) => c.kind === 'handwriting'), clip(cards.cards?.map((c) => c.kind) ?? cards));

    // r[verify app.agent-ink-ocr.settled]
    // The first read is also the race proof: wait until the model is
    // actively generating, then put one more real pen stroke on the page.
    // The op must refuse rather than hand the agent
    // text gathered from a different ink state. The OCR cache then makes
    // the proving read below cheap even though the first read refused.
    const raceT = Date.now();
    const racing = mcp.call('memex_see', { op: 'read_ink', page: PAGE, limit: 8 }, 300000);
    await d.waitFor(`__lit.mod('hwr').then((m) => m.hwr.active > 0)`, { timeout: 120000, label: 'handwriting model occupied' });
    const raceMap = await planeToScreen();
    const [rx, ry] = raceMap([1160, 680]);
    await d.penStroke([{ x: rx, y: ry }, { x: rx + 22, y: ry + 8 }], { stepMs: 8 });
    const raced = await racing;
    console.log(`  racing read settled in ${((Date.now() - raceT) / 1000).toFixed(1)}s`);
    check('a read refuses ink moving under the model', /ink changed while reading/.test(String(raced.error ?? raced ?? '')), clip(raced));

    console.log('reading the whole page through memex_see read_ink…');
    const readT = Date.now();
    const read = await mcp.call('memex_see', { op: 'read_ink', page: PAGE, limit: 8 }, 300000);
    console.log(`  proving read answered in ${((Date.now() - readT) / 1000).toFixed(1)}s: reads=${read.reads} cached=${read.cached} device=${read.device}`);
    check('read_ink answers', !read.error && read.ok === true, clip(read));
    const rows = read.clusters ?? [];
    console.log(`  clusters: ${rows.map((r) => `[${Math.round(r.bbox[0])},${Math.round(r.bbox[1])}] ${JSON.stringify(r.text)}`).join(' | ')}`);
    check('the page yields at least the five label clusters', rows.length >= 5, `${rows.length}`);

    const nearRow = (x, y) => {
        let best = null, bd = Infinity;
        for (const r of rows) {
            const cx = (r.bbox[0] + r.bbox[2]) / 2, cy = (r.bbox[1] + r.bbox[3]) / 2;
            const dist = Math.hypot(cx - x, cy - y);
            if (dist < bd) { bd = dist; best = r; }
        }
        return bd < 180 ? best : null;
    };
    const spots = { board: [595, 308], wing: [935, 218], span: [1080, 378], load: [700, 528], mast: [700, 658] };
    const dims = {};
    const fragments = { board: 'BO', wing: 'WIN', span: 'SP', load: 'LO', mast: 'MA' };
    for (const [key, [x, y]] of Object.entries(spots)) {
        const row = nearRow(x, y);
        const nums = row ? numbersIn(row.text) : [];
        const want = { board: 152, wing: 950, span: 98, load: 85, mast: 75 }[key];
        dims[key] = row && nums.includes(want) ? want : nums[0];
        check(`${key} OCR names its label`, !!row && squash(row.text).includes(fragments[key]), row ? row.text : 'no row');
    }
    check('the agent derives board length', dims.board === 152, String(dims.board));
    check('the agent derives wing area', dims.wing === 950, String(dims.wing));
    check('the agent derives span', dims.span === 98, String(dims.span));
    check('the agent derives load', dims.load === 85, String(dims.load));
    check('the agent derives mast length', dims.mast === 75, String(dims.mast));
    check('the receipt keeps positions and stroke ids', rows.every((r) => Array.isArray(r.bbox) && Array.isArray(r.ids) && r.ids.length > 0), clip(rows[0]));

    // A scoped read is part of the primitive: the board label's rect reads
    // that label and does not make the agent pay for the rest of the page.
    const scoped = await mcp.call('memex_see', { op: 'read_ink', page: PAGE, view: { x0: 470, y0: 230, x1: 730, y1: 380 } }, 120000);
    check('a view rect scopes the read', !scoped.error && (scoped.clusters ?? []).length >= 1 && squash((scoped.clusters ?? []).map((r) => r.text).join(' ')).includes('BO'), clip(scoped));
} catch (e) {
    check('run', false, String(e?.stack ?? e).slice(0, 800));
}

mcp.kill();
await d.close().catch(() => {});
try { await closeVite(); } catch {}
process.exit(fails ? 1 : 0);
