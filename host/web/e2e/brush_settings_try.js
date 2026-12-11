// Brush settings E2E: the picker lists every darkly brush; a stroke keeps
// the settings, clone source and jittered colour it was drawn with, and a
// replay applies them; the stroke edit redraws the last stroke with the
// pen as it is now; no point carries a colour of its own.
// r[verify ink.brush-catalog] r[verify ink.brush-settings] r[verify ink.clone-source]
// r[verify ink.jitter] r[verify ink.stroke-edit] r[verify ink.foreground]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const json = async (body) => JSON.parse(await d.eval(`(async () => JSON.stringify(await (async () => { ${body} })()))()`, true));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const near = (a, b, eps = 1e-3) => Array.isArray(a) && a.length >= b.length && b.every((v, i) => Math.abs(a[i] - v) < eps);
const PAGE = 'brush-settings-e2e';
// Spy on the engine calls a replay makes, then replay one layer.
const SPY = `
    const api = __lit.engine.api, log = { set: [], fg: [], clone: [], colored: 0, plain: 0 };
    const keep = { s: api.brushSetExposedPort, f: api.setForegroundColor, c: api.setCloneSource, t: api.strokeTo };
    api.brushSetExposedPort = (r) => (log.set.push(r), keep.s.call(api, r));
    api.setForegroundColor = (r) => (log.fg.push(r.rgba), keep.f.call(api, r));
    api.setCloneSource = (r) => (log.clone.push([r.x, r.y]), keep.c.call(api, r));
    api.strokeTo = (r) => ('cr' in r.op ? log.colored++ : log.plain++, keep.t.call(api, r));
    try { await __lit.doc.replayLayer(__lit.engine, LAYER); } finally { Object.assign(api, { brushSetExposedPort: keep.s, setForegroundColor: keep.f, setCloneSource: keep.c, strokeTo: keep.t }); }
    return log;`;
const replayLog = (layer) => json(SPY.replace('LAYER', JSON.stringify(layer)));
const lastStroke = () => json(`const s = __lit.doc.strokes(); return s[s.length - 1] ?? null`);

try {
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine' });
    await json(`await __lit.openPage(${JSON.stringify(PAGE)}); await new Promise(r => setTimeout(r, 1500)); __lit.tool = "draw"; __lit.pen.reset(); return 1`);
    const at = await json(`const r = document.querySelector(".canvas-wrap canvas").getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]`);
    // rows below the centre: a small window puts the empty page's first card above it
    const line = (row, n = 8, step = 14) => Array.from({ length: n }, (_, i) => [at[0] - 60 + i * step, at[1] + 20 + row * 18]);

    // 1. the catalog: 26 brushes in darkly's groups, Clone among them
    await d.eval(`document.querySelector('button[title^="pen —"]').click()`, true);
    const names = (await d.poll(`[...document.querySelectorAll('.brushlist .brushrow')].map(b => b.title)`, (v) => v?.length > 20, { timeout: 5000 })).value ?? [];
    const groups = await json(`return [...document.querySelectorAll('.brushlist .brushgroup')].map(g => g.textContent)`);
    check('the picker lists all 26 brushes', names.length === 26 && names.includes('Clone') && names.includes('Rainbow'), JSON.stringify(names));
    check('grouped as darkly packs them', groups.length === 6 && groups.includes('Effects'), JSON.stringify(groups));
    const rejects = await json(`const bad = []; for (const name of ${JSON.stringify(names)}) { try { await __lit.engine.api.brushLoad({ name }); } catch { bad.push(name); } } return bad`);
    check('every listed brush loads', rejects.length === 0, JSON.stringify(rejects));
    await d.eval(`document.querySelector('.scrim')?.click()`, true);

    // 2. the panel shows the brush's ports; a Rainbow stroke keeps its settings
    await json(`__lit.pen.set({ brush: "Rainbow" }); return 1`);
    const ports = await json(`return await __lit.pen.openPanel()`);
    const keys = (ports ?? []).map((p) => p.key);
    // darkly names the cycle length's node by its kind
    const CYCLE = (ports ?? []).find((p) => /cycle/i.test(p.label))?.key;
    check('the panel reads Rainbow\'s ports', !!CYCLE && keys.includes('paint.opacity'), JSON.stringify(keys));
    const sliders = await json(`return [...document.querySelectorAll('.brushset input[data-key]')].map(i => i.dataset.key)`);
    check('the panel shows a control per port, size left to its slider', sliders.includes(CYCLE) && !sliders.includes('brush_settings.size'), JSON.stringify(sliders));
    await json(`__lit.pen.set({ settings: { ${JSON.stringify(CYCLE)}: 333, "paint.opacity": 40 } }); return 1`);
    await d.stroke(line(0));
    await new Promise((r) => setTimeout(r, 500));
    const rs = await lastStroke();
    if (!rs) throw new Error('no stroke: ' + JSON.stringify(await json(`const e = document.elementFromPoint(${at[0] - 60}, ${at[1] + 20}); return { status: __lit.status, mode: __lit.mode, tool: __lit.tool, at: e && (e.className || e.tagName) }`)));
    check('the stroke stores its settings', rs.brush === 'Rainbow' && rs.settings?.[CYCLE] === 333 && rs.settings?.['paint.opacity'] === 40, JSON.stringify({ b: rs.brush, s: rs.settings }));
    check('its points carry no colour', rs.points.every((p) => p.length <= 7), JSON.stringify(rs.points[1]));
    const rl = await replayLog(rs.layer);
    const sets = rl.set.filter((s) => `${s.node_id}.${s.port_name}` === CYCLE && s.display_value === 333);
    check('a replay applies the stored settings', sets.length >= 1, JSON.stringify(rl.set.slice(0, 6)));
    check('a replay sets the stroke colour as the foreground, points plain', rl.fg.length >= 1 && rl.plain > 0 && rl.colored === 0, JSON.stringify({ fg: rl.fg.length, plain: rl.plain, colored: rl.colored }));

    // 3. a default stroke stores nothing extra
    await json(`__lit.pen.set({ brush: "Ink Pen" }); return 1`);
    await d.stroke(line(1));
    await new Promise((r) => setTimeout(r, 400));
    const plain = await lastStroke();
    check('a default stroke stores no settings', plain.settings === undefined && plain.clone === undefined, JSON.stringify(plain.settings));

    // 4. jitter: the stroke stores the colour it drew, a reload keeps it
    await json(`__lit.pen.set({ jitter: { hue: 120, sat: 0, val: 0 } }); return 1`);
    const pen0 = plain.color; // the default stroke drew the pen colour unjittered
    await d.stroke(line(2));
    await new Promise((r) => setTimeout(r, 300));
    const j1 = await lastStroke();
    await d.stroke(line(3));
    await new Promise((r) => setTimeout(r, 300));
    const j2 = await lastStroke();
    // darkly jitters from the stroke's seed: the stroke keeps the pen's
    // colour, the amplitudes and its own seed
    check('a jittered stroke keeps the pen colour, the jitter and a seed', near(j1.color, pen0) && near(j1.jitter, [120, 0, 0]) && Number.isInteger(j1.seed), JSON.stringify({ pen0, c: j1.color, j: j1.jitter, s: j1.seed }));
    check('two jittered strokes have their own seeds', j1.seed !== j2.seed, JSON.stringify([j1.seed, j2.seed]));
    await json(`__lit.pen.set({ jitter: { hue: 0, sat: 0, val: 0 } }); return 1`);

    // 5. Clone: Alt-click sets the source, the stroke stores it layer-local
    await json(`__lit.pen.set({ brush: "Clone", cloneSrc: null }); return 1`);
    await d.mouse('mousePressed', at[0] - 80, at[1] + 20, { modifiers: 1 });
    await d.mouse('mouseReleased', at[0] - 80, at[1] + 20, { modifiers: 1 });
    const src = (await json(`return __lit.pen.state()`)).cloneSrc;
    check('Alt-click sets the clone source', Array.isArray(src), JSON.stringify(src));
    await d.stroke(line(4));
    await new Promise((r) => setTimeout(r, 400));
    const cs = await lastStroke();
    const off = await json(`return __lit.doc.layerXf(${JSON.stringify(cs.layer)}).offset`);
    check('the Clone stroke stores its source', near(cs.clone, [src[0] - off[0], src[1] - off[1]]), JSON.stringify({ clone: cs.clone, src, off }));
    const cl = await replayLog(cs.layer);
    check('a replay sets the stored source', cl.clone.some((c) => near(c, src, 0.5)), JSON.stringify(cl.clone));

    // 6. stroke edit: the last stroke takes the pen as it is now
    await json(`__lit.pen.set({ brush: "Ink Pen" }); return 1`);
    await d.stroke(line(5));
    await new Promise((r) => setTimeout(r, 400));
    const before = await lastStroke();
    await json(`__lit.pen.toggleStrokeEdit(); return 1`);
    await json(`__lit.pen.set({ brush: "Charcoal", size: 0.2 }); __lit.inkColor = [0.9, 0.1, 0.1, 1]; await new Promise(r => setTimeout(r, 800)); return 1`);
    const edited = await json(`return __lit.doc.strokes().find(s => s.id === ${JSON.stringify(before.id)})`);
    check('the edit restyles the last stroke in the page', edited.brush === 'Charcoal' && Math.abs(edited.size - 0.2) < 1e-6 && near(edited.color, [0.9, 0.1, 0.1, 1]), JSON.stringify({ b: edited.brush, s: edited.size, c: edited.color }));
    check('and keeps its points', edited.points.length === before.points.length);
    await json(`__lit.pen.toggleStrokeEdit(); __lit.pen.set({ brush: "Ink Pen", size: 0.05 }); return 1`);

    // 7. a reload keeps all of it
    await json(`__lit.doc.flush?.(); await new Promise(r => setTimeout(r, 800)); return 1`);
    await d.send('Page.reload', {});
    await new Promise((r) => setTimeout(r, 3000));
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'reboot' });
    const back = await json(`await __lit.openPage(${JSON.stringify(PAGE)}); await new Promise(r => setTimeout(r, 1500)); return __lit.doc.strokes()`);
    const byId = (id) => back.find((s) => s.id === id);
    check('a reload keeps the settings', byId(rs.id)?.settings?.[CYCLE] === 333, JSON.stringify(byId(rs.id)?.settings));
    check('a reload keeps the jitter and the seed', byId(j1.id)?.seed === j1.seed && near(byId(j1.id)?.jitter, [120, 0, 0], 1e-6), JSON.stringify(byId(j1.id)));
    check('a reload keeps the clone source', near(byId(cs.id)?.clone, cs.clone, 1e-6));
    check('a reload keeps the edit', byId(before.id)?.brush === 'Charcoal');
    const errs = await json(`return (__lit.status || '')`);
    check('no engine error on the status line', !/error|failed/i.test(errs), errs);
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'brush settings: all passed' : 'brush settings: FAILED');
process.exit(ok ? 0 : 1);
