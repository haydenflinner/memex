// 🎨/gpu-commons-oom: what still allocates at commons load. Opens the
// page in a headed Driver, waits for the engine resync, then dumps the
// canvas extent and every layer's pixel extent so the remaining VRAM
// floor can be computed by hand.
//   node e2e/gpu_commons_census.mjs
import { Driver } from './drive.js';

const BASE = (process.env.LIT_BASE ?? 'http://127.0.0.1:5173').replace(/\/?$/, '/');
const WAIT_MS = Number(process.env.WAIT_MS ?? 60000);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const d = await Driver.launch({ headless: false, args: ['--window-size=1400,900'] });
try {
    await d.navigate(`${BASE}#/@devon/commons`);
    await sleep(WAIT_MS);
    const cheap = await d.eval(`(() => {
        const lit = window.__lit ?? {};
        const r = { paperW: lit.paperW, paperH: lit.paperH, gpuReduced: lit.gpuReduced };
        try {
            const doc = lit.doc;
            r.strokes = doc.strokes?.().length;
            r.cards = doc.cards?.().length;
            r.layers = doc.layers?.();
            r.engineLayers = [...(doc.engineLayers?.keys() ?? [])];
        } catch (e) { r.docErr = String(e); }
        return r;
    })()`, false, 60000);
    console.log('CHEAP', JSON.stringify(cheap, null, 1));
    const tree = await d.eval(`(async () => {
        const t = await window.__lit.engine.api.layerTree();
        const ls = t.layers ?? t ?? [];
        return ls.map(l => ({ id: l.id, name: l.name, kind: l.type ?? l.kind,
            x: l.bounds?.origin?.x, y: l.bounds?.origin?.y,
            w: l.bounds?.width, h: l.bounds?.height,
            mb: l.bounds ? +(l.bounds.width * l.bounds.height * 4 / 1e6).toFixed(1) : null,
            visible: l.visible }));
    })()`, true, 120000);
    console.log('TREE', JSON.stringify(tree, null, 1));
} finally {
    await d.close().catch(() => {});
}
