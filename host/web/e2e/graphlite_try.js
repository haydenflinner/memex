// The graphene facade seam, end to end: JS builds a flat vector-prim
// description → darkly's `set_vector_scene { id, doc }` → the facade
// (compiled into darkly's wasm) renders Graphic → render_to_vello → a
// gradient fill lands on the canvas, pixel-read through pickColor.
//   node e2e/graphlite_try.js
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

const DOC = {
    paths: [
        {
            d: 'M40 40 H460 V300 H40 Z',
            fill: {
                linear: {
                    from: [40, 40],
                    to: [460, 300],
                    stops: [
                        [0, 255, 0, 0, 255],
                        [1, 0, 0, 255, 255],
                    ],
                },
            },
        },
        {
            d: 'M150 100 L350 100 L250 280 Z',
            fill: { solid: [0, 200, 0, 255] },
            stroke: { color: [0, 0, 0, 255], width: 4 },
        },
    ],
};

try {
    await d.boot(BASE);
    await d.waitFor(`window.__lit && __lit.doc && __lit.engine`, { timeout: 120000, label: 'engine up' });

    // a real doc vector layer: seed one with a spline, clear its objects
    const layer = await json(`
        const r = await __lit.engine.api.addSpline({ knots: [[10, 10], [20, 10]], closed: false, color: [0,0,0,255], stroke_w: 1, anchor: -1 });
        if (!r) return { err: 'addSpline returned null' };
        await __lit.engine.api.setVectorObjects({ id: r.id, objects: [] });
        return { id: r.id };`);
    check('vector layer exists in the doc', typeof layer.id === 'number', JSON.stringify(layer));
    const id = layer.id;

    // prims → set_vector_scene { id, doc } → the in-wasm facade
    const pushed = await json(`
        const { pushVectorScene, vectorSceneStats } = await __lit.mod('graphlite');
        console.info('[graphlite-try] stats:', await vectorSceneStats(__lit.engine, ${JSON.stringify(JSON.stringify(DOC))}));
        const r = await pushVectorScene(__lit.engine, ${id}, ${JSON.stringify(JSON.stringify(DOC))});
        return r;`);
    check('set_vector_scene accepted the prim doc', pushed.ok === true, JSON.stringify(pushed));

    // pixels: gradient ramps red→blue left→right; triangle greens mid-shape
    const px = await json(`
        const { pickColor } = await __lit.mod('paintops');
        const at = async (x, y) => [...(await pickColor(__lit.engine, x, y, ${id}) ?? [])];
        return { left: await at(80, 170), right: await at(420, 170), green: await at(250, 190), off: await at(30, 30) };`);
    // Stops interpolate in premultiplied space, so edge-adjacent samples are
    // dominant-hue, not pure-stop colors.
    const [rl, , bl] = px.left ?? [];
    const [rr, , br] = px.right ?? [];
    check('gradient is red-dominant on the left', rl > 150 && rl - bl > 80, JSON.stringify(px.left));
    check('gradient is blue-dominant on the right', br > 150 && br - rr > 80, JSON.stringify(px.right));
    check('the stroked triangle is green inside', px.green && px.green[1] > 150 && px.green[0] < 80, JSON.stringify(px.green));
    check('outside the shape stays paper-clear', !px.off || px.off[3] === 0, JSON.stringify(px.off));

    // Known-benign noise: the relay health probe (127.0.0.1:7347) and the
    // stale-pkg notice when a sibling agent rebuilt the wasm mid-run.
    const errs = (d.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|swiftshader|127\.0\.0\.1:7347|is stale:/i.test(e));
    check('no console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} finally {
    d.close();
    close();
}
process.exitCode = ok ? 0 : 1;
