// The agent-authoring loop through the real MCP bridge (the Rust
// `literate-agent-mcp`) and a live app tab: the fieldguide lane's
// papercuts 6, 7, 8 and 11 (docs/devlog/fieldguide-2026-12-01.md).
//
// - `memex_see snapshot` paints the page's value pictures: a pin beside
//   its `let` and a `#fig` figure in prose, on the open page and on a
//   page that is not open, and the receipt names them.
// - an insert receipt for prose that reads `#m` checks it against the
//   page's live values, and says so when `m` is not bound yet.
// - `memex_export` returns the page's Loro document.
// - `memex_run` takes `op`, and still takes `what`.
//
//     node e2e/agent_surface_try.js
// r[verify app.agent-see.pictures]
// r[verify app.prose.write-check.live]
// r[verify app.agent-mcp.export]
// r[verify app.agent-args]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { mcpBridge } from './mcpclient.js';

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${detail ? ` — ${detail}` : ''}`);
    if (!cond) fails++;
};
const clip = (v) => String(JSON.stringify(v)).slice(0, 300);

const { base: BASE, close: closeVite } = await serve();
const mcp = mcpBridge(0);
const PORT = await mcp.ready;
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,900'] });

// A blue 120×60 picture with a white middle (fig_try.js's), a value
// prose can read, and no `Draw` on the bird: only `fig1` is a picture
// by its own impl.
const CODE = `struct Bird { name: str, latin: str }
struct Fig { taps: int }
impl Draw for Fig {
    fn draw(self) -> [Img] {
        [Img::Rect { x: 0px, y: 0px, w: 120px, h: 60px, fill: "#336699", stroke: "", stroke_w: 0px },
         Img::Rect { x: 40px, y: 10px, w: 40px, h: 40px, fill: "#ffffff", stroke: "", stroke_w: 0px }]
    }
}
let fig1 = Fig { taps = 0 }
let species = [Bird { name = "Northern Cardinal", latin = "Cardinalis cardinalis" }]`;
const FIG_PROSE = `= Field guide

#fig("fig1")

The plate above is live.`;
const SPECIES_PROSE = `= #m.species.at(0).name

_#(m.species.at(0).latin)_`;
// A real Typst error beside the live read: `latin_` is one identifier, so
// the emphasis never closes. The live env must not hide it.
const UNCLOSED_PROSE = `= #m.species.at(0).name

_#m.species.at(0).latin_`;

/// Count the "blue" pixels of a snapshot inside plane rect `r`: the
/// picture's #336699 ground (through the theme's display transform, the
/// same one the pins paint with) against ink, paper and the white middle.
const blueIn = (img, box, r) =>
    d.eval(`(async () => {
        const bmp = await createImageBitmap(await (await fetch('data:image/png;base64,' + ${JSON.stringify(img)})).blob());
        const c = new OffscreenCanvas(bmp.width, bmp.height);
        const g = c.getContext('2d');
        g.drawImage(bmp, 0, 0);
        const box = ${JSON.stringify(box)}, r = ${JSON.stringify(r)};
        const sx = bmp.width / (box.x1 - box.x0), sy = bmp.height / (box.y1 - box.y0);
        const x0 = Math.max(0, Math.floor((r.x - box.x0) * sx)), y0 = Math.max(0, Math.floor((r.y - box.y0) * sy));
        const x1 = Math.min(bmp.width, Math.ceil((r.x + r.w - box.x0) * sx)), y1 = Math.min(bmp.height, Math.ceil((r.y + r.h - box.y0) * sy));
        if (x1 <= x0 || y1 <= y0) return 0;
        const px = g.getImageData(x0, y0, x1 - x0, y1 - y0).data;
        let n = 0;
        for (let i = 0; i < px.length; i += 4) if (px[i + 2] > px[i] + 40 && px[i + 3] > 200) n++;
        return n;
    })()`, true);

try {
    const init = await mcp.rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'agent-surface-e2e', version: '0' } });
    check('the Rust bridge speaks MCP', !!init.result?.protocolVersion, clip(init));
    await d.boot(`${BASE}?agent=${PORT}`);
    await d.waitFor(`__lit && __lit.doc`, { timeout: 90000, label: 'app up' });
    await d.waitFor('__lit.agent === "connecting" || __lit.agent === "live"', { timeout: 20000, label: 'agent channel dialing' });
    const st = await mcp.call('memex_status');
    check('the app is attached', st.connected === true, clip(st));

    const PAGE = `agent-surface-${Date.now() % 100000}`;
    const nav = await mcp.call('memex_nav', { op: 'goto', name: PAGE, create: true });
    check('goto a fresh page', !nav.error, clip(nav));
    await d.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(PAGE)}`, { timeout: 20000, label: 'fresh page open' });

    // ---- the receipt before the page's values exist -------------------
    // The code does not compile yet, so no live pass binds `m`.
    const broken = await mcp.call('memex_edit', { op: 'insert', page: PAGE, kind: 'code', text: 'let species = [', x: 700, y: 48 });
    check('a broken code card lands', !!broken.id, clip(broken));
    const early = await mcp.call('memex_edit', { op: 'insert', page: PAGE, kind: 'prose', text: SPECIES_PROSE, x: 48, y: 700 });
    const el = early.live;
    check(
        'with no values bound the receipt says so',
        !!el && (el.bound === false ? /not bound yet/.test(el.note) : (el.missing ?? []).includes('species') && !!el.note),
        clip(early),
    );
    console.log(`    (live: ${el?.bound === false ? 'not bound yet' : `bound, missing ${clip(el?.missing)}`})`);

    // ---- the receipt with the page's values live ----------------------
    const fixed = await mcp.call('memex_edit', { op: 'write', page: PAGE, card: broken.id, text: CODE });
    check('the code card compiles in', fixed.ok === true, clip(fixed));
    await d.waitFor(`!!(__lit.liveEnv && __lit.liveEnv.species && __lit.liveEnv.fig1)`, { timeout: 60000, label: 'live env binds species and fig1' });
    // fieldguide papercut 7: this card errored at insert ("cannot access
    // fields on type string") and rendered fine a moment later
    const ins = await mcp.call('memex_edit', { op: 'insert', page: PAGE, kind: 'prose', text: SPECIES_PROSE, x: 48, y: 900 });
    check('the species card inserts with no typeset error', !ins.typeset, clip(ins.typeset));
    check('its receipt says `m` is bound and reads species', ins.live?.bound === true && (ins.live.reads ?? []).includes('species') && !ins.live.missing, clip(ins.live));
    const bad = await mcp.call('memex_edit', { op: 'insert', page: PAGE, kind: 'prose', text: UNCLOSED_PROSE, x: 48, y: 1300 });
    check('a real Typst error still lands in `typeset`', (bad.typeset?.errors ?? []).some((e) => /unclosed/.test(e.message)) && bad.live?.bound === true, clip({ typeset: bad.typeset?.errors, live: bad.live }));
    const typo = await mcp.call('memex_edit', { op: 'insert', page: PAGE, kind: 'prose', text: '#m.specis.at(0).name', x: 48, y: 1100 });
    check('a name the page does not bind is named', (typo.live?.missing ?? []).includes('specis') && /species/.test(typo.live?.note ?? ''), clip(typo.live));
    for (const id of [early.id, typo.id, bad.id]) await mcp.call('memex_edit', { op: 'delete', page: PAGE, card: id });

    // ---- memex_see: pinned pictures and #fig figures --------------------
    const fig = await mcp.call('memex_edit', { op: 'insert', page: PAGE, kind: 'prose', text: FIG_PROSE, x: 48, y: 48 });
    check('the #fig card lands', !!fig.id, clip(fig));
    await d.waitFor(`(__lit.vizPinned ?? []).some((p) => p.name === 'fig1')`, { timeout: 60000, label: 'fig1 pinned beside its let' });
    await d.waitFor(`(__lit.figPins ?? new Map()).has(${JSON.stringify(fig.id)} + ':fig1')`, { timeout: 60000, label: 'fig1 mounted in the prose' });
    const pin = await d.eval(`(() => { const p = __lit.vizPinned.find((p) => p.name === 'fig1'); return { x: p.x, y: p.y, w: p.w, h: p.h }; })()`);
    const cardRect = (id) => d.eval(`(() => { const c = __lit.cards.find((c) => c.id === ${JSON.stringify(id)}); return { x: c.x, y: c.y, w: c.w, h: c.h || 200 }; })()`);
    const figRect = await cardRect(fig.id);

    const see = await mcp.call('memex_see', { op: 'snapshot', target: 'page' });
    const img = see.content?.find((x) => x.type === 'image')?.data;
    check('the snapshot is an image', !!img, clip(see.meta ?? see));
    check('the receipt names the pinned picture', (see.meta?.pictures?.pins ?? []).includes('fig1'), clip(see.meta?.pictures));
    check('the receipt names the #fig figure', (see.meta?.pictures?.figs ?? []).includes('fig1'), clip(see.meta?.pictures));
    const box = see.meta?.box;
    const pinBlue = img ? await blueIn(img, box, pin) : 0;
    check('the pin is painted beside its let', pinBlue > 20, `blue px ${pinBlue} in ${clip(pin)}`);
    const figBlue = img ? await blueIn(img, box, figRect) : 0;
    check('the figure is painted in its prose card', figBlue > 20, `blue px ${figBlue} in ${clip(figRect)}`);

    // the same page from elsewhere: `see {page}` runs its own live pass
    const codeRect = await cardRect(broken.id);
    await mcp.call('memex_nav', { op: 'goto', name: `${PAGE}-elsewhere`, create: true });
    await d.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(`${PAGE}-elsewhere`)}`, { timeout: 20000, label: 'moved away' });
    const far = await mcp.call('memex_see', { op: 'snapshot', target: 'page', page: PAGE });
    const fimg = far.content?.find((x) => x.type === 'image')?.data;
    check('a page that is not open names its pictures too', (far.meta?.pictures?.pins ?? []).includes('fig1') && (far.meta?.pictures?.figs ?? []).includes('fig1'), clip(far.meta?.pictures));
    const fbox = far.meta?.box;
    const besideCode = { x: codeRect.x + codeRect.w, y: codeRect.y, w: 400, h: 400 };
    const farPin = fimg ? await blueIn(fimg, fbox, besideCode) : 0;
    check('…and paints the pin beside the code', farPin > 20, `blue px ${farPin} right of the code card`);
    const farFig = fimg ? await blueIn(fimg, fbox, figRect) : 0;
    check('…and the figure in its prose', farFig > 20, `blue px ${farFig}`);

    // ---- memex_export ---------------------------------------------------
    const ex = await mcp.call('memex_export', { page: PAGE });
    const bytes = ex.loro ? Buffer.from(ex.loro, 'base64') : Buffer.alloc(0);
    check('memex_export returns the Loro document', ex.page === PAGE.toLowerCase() && bytes.length > 0 && bytes.length === ex.bytes, clip({ page: ex.page, bytes: ex.bytes, decoded: bytes.length, error: ex.error }));
    check('…with the page source beside it', typeof ex.own === 'string', clip(ex.own));
    const exOpen = await mcp.call('memex_export', {});
    check('no page: the open page', exOpen.page === `${PAGE}-elsewhere`.toLowerCase() && !!exOpen.loro, clip({ page: exOpen.page, error: exOpen.error }));
    const legacy = await mcp.call('export', { page: PAGE });
    check('the legacy name `export` answers too', legacy.bytes === ex.bytes || legacy.bytes > 0, clip({ bytes: legacy.bytes, error: legacy.error }));

    // ---- memex_run takes `op` -------------------------------------------
    await mcp.call('memex_nav', { op: 'goto', name: PAGE });
    await d.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(PAGE)}`, { timeout: 20000, label: 'back on the page' });
    const env = await mcp.call('memex_run', { op: 'env' });
    check('memex_run {op: "env"} runs env', !!env.species && !!env.fig1, clip(env));
    const envOld = await mcp.call('memex_run', { what: 'env' });
    check('memex_run {what: "env"} still runs it', !!envOld.species, clip(envOld));
    const bogus = await mcp.call('memex_run', { op: 'bogus' });
    check('a bad op names the choices under `op`', /memex_run op: check\|/.test(bogus.error ?? ''), clip(bogus));
    const ran = await mcp.call('memex_run', { op: 'check' });
    check('memex_run {op: "check"} compiles the page', ran.compileError == null && !ran.error, clip(ran));
} catch (e) {
    console.log('  FAIL threw', e);
    fails++;
}

console.log(fails ? `FAIL ${fails}` : 'all ok');
await d.close().catch(() => {});
mcp.kill();
await closeVite();
process.exit(fails ? 1 : 0);
