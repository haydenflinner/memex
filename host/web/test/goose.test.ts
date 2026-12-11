// node test/goose.test.ts. Goose cards without a browser: the vendored
// wasm compiler on the seeded GPU chapters, the byte layouts the host
// packs (uniform blocks, struct/u8 buffers, run_wgsl.py's rules), and
// the generated `Gpu::` Nina tail through the real Nina wasm: it
// compiles clean, a `show_*` yields a `gpu` prim the runner accepts,
// and readback values reach `Gpu::read`.
// r[verify goose.kernels] r[verify goose.nina-api] r[verify goose.readback]
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { assembleSource } from '../src/assemble.ts';
import { gooseCompilerNode } from '../scripts/goosenode.ts';
import {
    bufBytes,
    checkView,
    decodeBuf,
    encodeInit,
    leaves,
    mergeGoose,
    VEC_STRUCTS,
    physName,
    isHostMouse,
    ninaPrelude,
    packUniforms,
    parseView,
} from '../src/goosegen.ts';
import type { Kernel } from '../src/goosewasm.ts';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
const compile = await gooseCompilerNode();

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

// ---------------------------------------------------- the compiler

const chapter = (f: string) => parseChapter(readFileSync(join(web, 'lessons/gpu', f), 'utf8'));
const mandelCards = chapter('gpu-mandel.memex');
const rdCards = chapter('gpu-rd.memex');
const sdfCards = chapter('gpu-sdf.memex');
// Only the chapters with a goose card: the Shokado pages carry `bento` cards
// (shokado.test.ts, bentoguard.test.ts), and a plain Lina page has no shader.
const gpuChapters = readdirSync(join(web, 'lessons/gpu')).filter((f) => f.endsWith('.memex')).sort();
const allChapters = gpuChapters.filter((f) => chapter(f).some((c) => c.kind === 'goose'));
console.log(`goose chapters: ${allChapters.length}; without a goose card: ${gpuChapters.filter((f) => !allChapters.includes(f)).join(', ')}`);
const gooseOf = (cards: { kind: string; text: string }[]) => cards.filter((c) => c.kind === 'goose').map((c) => compile(c.text));

const mandel = gooseOf(mandelCards);
const rd = gooseOf(rdCards);
const sdf = gooseOf(sdfCards);
for (const [name, rs] of allChapters.map((f) => [f, gooseOf(chapter(f))] as const)) {
    const errs = rs.flatMap((r) => r.diagnostics.filter((d) => d.severity === 'error'));
    check(`${name}: goose compiles clean`, rs.length >= 1 && !errs.length, errs.map((d) => `${d.line}:${d.col} ${d.message}`).join('; '));
    const warns = rs.flatMap((r) => r.diagnostics);
    check(`${name}: no warnings either`, !warns.length, warns.map((d) => d.message).join('; '));
}
const mk = mandel[0].kernels[0];
check('mandel: one buffer, 6 uniforms (a float2 among them), uniform after it', mk?.params.length === 7 && mk.uniform?.binding === 1 && mk.uniform.size === 32 && mk.params.some((p) => p.kind === 'uniform' && p.type === 'vec2<f32>'),
    JSON.stringify(mk?.params));
check('mandel: a pixel kernel on 8×8 tiles, entry and line given', mk?.dispatch === 'pixels' && JSON.stringify(mk.workgroup_xy) === '[8,8]' && mk.entry === 'main' && mk.line === 3,
    JSON.stringify({ d: mk?.dispatch, xy: mk?.workgroup_xy, e: mk?.entry, l: mk?.line }));
check('mandel: WGSL has one @compute entry', (mk?.wgsl.match(/@compute/g) ?? []).length === 1);
const mass = rd[0].kernels.find((k) => k.name === 'rd_mass');
check('rd_mass: a group kernel with 256 bytes of workgroup memory', mass?.dispatch === 'groups' && mass.shared === 256, JSON.stringify({ d: mass?.dispatch, s: mass?.shared }));
const sk = sdf[0].kernels[0];
check('sdf: writes a float4 buffer (vec4<f32>, 16 bytes)', sk?.params[0].kind !== 'uniform' && (sk?.params[0] as { elem: string }).elem === 'vec4<f32>' && sdf[0].structs['vec4<f32>']?.size === 16);
const named = compile('gpu fn k(i: u32, xs: u32[:]) { xs[i] = nope; }', 'mycard');
const dn = named.diagnostics.find((d) => d.severity === 'error');
check('auto-imports keep line 1 columns the card\'s own; the name labels diagnostics', dn?.line === 1 && dn.col === 'gpu fn k(i: u32, xs: u32[:]) { xs[i] = '.length + 1 && /mycard/.test(dn.file ?? ''),
    JSON.stringify(dn));
check('rd: Cell is 8 bytes, a then b', JSON.stringify(rd[0].structs.Cell) === JSON.stringify({ size: 8, fields: [{ name: 'a', type: 'f32', offset: 0 }, { name: 'b', type: 'f32', offset: 4 }] }),
    JSON.stringify(rd[0].structs));

const bad = compile('import std;\ngpu fn k(i: u32, xs: u32[:]) {\n    var n = 4;\n    xs[i] = n as u32;\n}\n');
const d0 = bad.diagnostics.find((d) => d.severity === 'error');
check('a literal-only binder is an error at its line', bad.kernels.length === 0 && d0?.line === 3, JSON.stringify(d0));

// ------------------------------------------------------- layouts

const fake: Kernel = {
    name: 'k',
    workgroup: 64,
    wgsl: '',
    params: [
        { name: 'xs', kind: 'read', elem: 'f32', binding: 0 },
        { name: 'k', kind: 'uniform', type: 'f32', offset: 0 },
        { name: 'count', kind: 'uniform', type: 'u32', offset: 4 },
        { name: 'bias', kind: 'uniform', type: 'i32', offset: 8 },
    ],
    uniform: { binding: 1, size: 16 },
};
const u = packUniforms(fake, { k: 4.5, count: 200, bias: -3 })!;
const dv = new DataView(u.buffer);
check('uniforms: size and per-type packing', u.byteLength === 16 && dv.getFloat32(0, true) === 4.5 && dv.getUint32(4, true) === 200 && dv.getInt32(8, true) === -3);
// struct uniforms: the compiler's own layout for (w, h, tint: float4, m: mouse, k)
const su = compile('gpu fn t(p: uint2, out: float4[:], w: u32, h: u32, tint: float4, m: mouse, k: f32) { if p.x < w && p.y < h { out[p.y * w + p.x] = tint * pow(k, 2.0) + extend(float3 { m.pos.x, m.pos.y, 0.0 }, 1.0); } }');
const sk2 = su.kernels[0];
check('struct uniforms compile (float4, mouse) and pow(f32, 2.0) resolves', !!sk2 && !su.diagnostics.length, JSON.stringify(su.diagnostics.map((d) => d.message)));
if (sk2) {
    const offs = Object.fromEntries(sk2.params.filter((p) => p.kind === 'uniform').map((p) => [p.name, (p as { offset: number }).offset]));
    const ub = packUniforms(sk2, { w: 4, h: 2, tint: [0.25, 0.5, 0.75, 1], m: { pos: [3, 1], click: [2, 1], down: 1, clicked: 0 }, k: 2 }, su.structs)!;
    const uv = new DataView(ub.buffer);
    const f = (o: number) => uv.getFloat32(o, true);
    check('a float4 uniform packs [r, g, b, a] at its offset', [0, 4, 8, 12].map((d) => f(offs.tint + d)).join() === '0.25,0.5,0.75,1', String(offs.tint));
    check('a mouse uniform packs pos, click, down, clicked by field', f(offs.m) === 3 && f(offs.m + 4) === 1 && f(offs.m + 8) === 2 && uv.getUint32(offs.m + 16, true) === 1 && uv.getUint32(offs.m + 20, true) === 0 && f(offs.k) === 2);
    const mp = sk2.params.find((p) => p.name === 'm');
    check('shader\'s mouse is marked for the host', mp?.kind === 'uniform' && (mp as { host?: string }).host === 'mouse' && isHostMouse(mp), JSON.stringify(mp));
    check('…so the Nina wrapper leaves it out', !/\bm: \[float\]/.test(ninaPrelude(mergeGoose([su]))));
    const ub2 = packUniforms(sk2, { tint: { x: 1, y: 2, z: 3, w: 4 } }, su.structs)!;
    check('…by field name too', new DataView(ub2.buffer).getFloat32(offs.tint + 12, true) === 4);
}

const structs = {
    P: { size: 12, fields: [{ name: 'x', type: 'f32', offset: 0 }, { name: 'y', type: 'f32', offset: 4 }, { name: 'id', type: 'u32', offset: 8 }] },
    Q: { size: 20, fields: [{ name: 'a', type: 'u32', offset: 0 }, { name: 'p', type: 'i32[4]', offset: 4 }] },
};
check('leaves: Q is a then four i32', JSON.stringify(leaves('Q', structs)) === JSON.stringify([[0, 'u32'], [4, 'i32'], [8, 'i32'], [12, 'i32'], [16, 'i32']]));
const qData = [7, 1, -2, 3, -4, 8, 5, 6, -7, 8];
const qBytes = encodeInit('Q', 2, qData, structs);
check('struct buffer: 2 × 20 bytes', qBytes.byteLength === 40);
check('struct buffer: round-trips', JSON.stringify(decodeBuf('Q', 2, qBytes, structs)) === JSON.stringify(qData));
const f4 = encodeInit('vec4<f32>', 2, [1, 0.5, 0.25, 1, 0, 0, 1, 1], VEC_STRUCTS);
check('float4 buffer: 16 bytes per element, round-trips', f4.byteLength === 32 && JSON.stringify(decodeBuf('vec4<f32>', 2, f4, VEC_STRUCTS)) === '[1,0.5,0.25,1,0,0,1,1]');
check('float3 is C layout (12 bytes, not std140\'s 16)', bufBytes('vec3<f32>', 3, VEC_STRUCTS) === 36);
const pBytes = encodeInit('P', 1, [0.5, -1.25, 9], structs);
const pv = new DataView(pBytes.buffer);
check('struct buffer: C layout', pv.getFloat32(0, true) === 0.5 && pv.getFloat32(4, true) === -1.25 && pv.getUint32(8, true) === 9);
check('u8 buffer rounds up to a word', bufBytes('u8', 4093, {}) === 4096 && bufBytes('u8', 0, {}) === 4);
const u8 = encodeInit('u8', 5, [1, 2, 3, 255, 256], {});
check('u8 buffer packs bytes, wraps at 8 bits', u8.byteLength === 8 && JSON.stringify([...u8]) === JSON.stringify([1, 2, 3, 255, 0, 0, 0, 0]));
check('u8 readback is one value per byte', JSON.stringify(decodeBuf('u8', 5, u8, {})) === JSON.stringify([1, 2, 3, 255, 0]));
check('readback caps', decodeBuf('f32', 10, new Uint8Array(40), {}, 3).length === 3);

// ----------------------------------------------- the Nina tail

const page = new PageHandle();
function runPage(cards: { kind: string; text: string }[], reads = new Map<string, number[]>()) {
    const merged = mergeGoose(gooseOf(cards));
    const own = cards.filter((c) => c.kind === 'code').map((c) => c.text).join('\n\n');
    const { src } = assembleSource(cards, own, () => null, [], ninaPrelude(merged, reads));
    return { merged, live: JSON.parse(page.liveDrawsSource(src, undefined, undefined, true)) };
}

for (const [name, cards] of allChapters.map((f) => [f.replace('.memex', ''), chapter(f)] as const)) {
    const { merged, live } = runPage(cards);
    check(`${name}: page compiles`, !live.compileError, live.compileError?.split('\n')[0]);
    check(`${name}: no lint warnings from the generated tail`, !(live.compileWarnings ?? []).length,
        (live.compileWarnings ?? []).map((w: { text: string }) => w.text.split('\n')[0]).join('; '));
    // r[verify program.picture.gpu], each `let *_view` pins its GpuView
    const env = (live.envDraw ?? {}) as Record<string, { kind: string; text: string }[]>;
    const scenes = Object.entries(env).filter(([n]) => n.endsWith('_view')).map(([n, prims]) => ({ name: n, prims }));
    const prims = scenes.map((sc) => sc.prims.find((p) => p.kind === 'gpu'));
    const faults = (live.prints ?? []).filter((p: { warn?: boolean }) => p.warn).map((p: { text: string }) => p.text.split('\n')[0]);
    check(`${name}: every *_view let pins a gpu prim`, scenes.length > 0 && prims.every(Boolean) && !faults.length,
        JSON.stringify([scenes.map((sc) => sc.name), faults]));
    if (!prims[0]) continue;
    for (const pr of prims.filter(Boolean)) {
        const problems = checkView(parseView(pr.text), new Map(merged.kernels.map((k) => [k.name, k])));
        check(`${name}: the view checks out against the kernels`, !problems.length, problems.join('; '));
    }
    const spec = parseView(prims[0].text);
    if (name === 'gpu-mandel') {
        check('mandel view: one pixel step on a 640×400 grid, shown at that size, widget value in the uniforms',
            spec.steps.length === 1 && JSON.stringify(spec.steps[0].grid) === '[640,400]' && spec.show === 'mandel' && spec.w === 640 && spec.h === 400 && spec.steps[0].vals.zoom === 16,
            JSON.stringify(spec.steps[0]));
    } else if (name === 'gpu-sdf') {
        check('sdf view: "float4" buffer is vec4<f32>, animated, a float3 uniform as a list, no mouse argument',
            spec.bufs[0]?.elem === 'vec4<f32>' && spec.animate && JSON.stringify(spec.steps[0].vals.sun) === '[0.6,0.8,0.3]' && !('m' in spec.steps[0].vals), JSON.stringify(spec.bufs[0]) + JSON.stringify(spec.steps[0].vals));
    } else if (name === 'gpu-life') {
        check('life view: a feedback pair (prev/next) of u32 boards, animated',
            spec.bufs.some((b) => b.name === 'life@prev') && spec.bufs.some((b) => b.name === 'life@next') && spec.animate && spec.steps[0].bufs.prev === 'life@prev');
    } else if (name === 'gpu-keys') {
        check('keys view: `keys` left for the host, state read back', !spec.steps[0].bufs.keys && spec.reads.join() === 'game@next', JSON.stringify(spec.steps[0].bufs));
    } else if (name === 'gpu-sound') {
        check('sound view: plays a float2 buffer of 4096 samples', spec.sound === 'snd' && spec.bufs[0].elem === 'vec2<f32>' && spec.bufs[0].len === 4096 && spec.steps[0].n === 4096, JSON.stringify(spec.bufs));
        const viz = parseView(prims[1].text);
        check('viz view: `audio` left for the host, float4 shown', !viz.steps[0].bufs.audio && viz.show === 'viz');
    } else if (name === 'gpu-cam') {
        check('cam view: the webcam bound to the texture param, a float4 feedback pair shown',
            spec.steps[0].texs?.cam?.kind === 'webcam' && spec.show === 'cam@next' && spec.bufs.find((b) => b.name === 'cam@next')?.elem === 'vec4<f32>', JSON.stringify(spec.steps[0].texs));
    } else if (name === 'gpu-rd') {
        check('rd view: 16 steps + paint + mass, animated, reads rows, buffers declared once',
            spec.steps.length === 18 && spec.animate && spec.reads.join() === 'rd_rows' && spec.bufs.length === 4,
            `${spec.steps.length} ${spec.animate} ${spec.reads} ${spec.bufs.length}`);
        check('rd view: the group kernel dispatches one workgroup per row', spec.steps[17].kernel === 'rd_mass' && spec.steps[17].n === 256);
    }
}

// readback → Gpu::read → a top-level binding
const rows = Array.from({ length: 256 }, () => 0.25);
const { live: rdLive } = runPage(rdCards, new Map([['rd_rows', rows]]));
check('Gpu::read hands readback values to the page', rdLive.env?.coverage === 25, JSON.stringify(rdLive.env?.coverage));
const { live: rdNone } = runPage(rdCards);
check('…and is null until they land', rdNone.env?.coverage === 0, JSON.stringify(rdNone.env?.coverage));

// a mistyped dispatch is a Nina compile error, not a runtime surprise
const typo = mandelCards.map((c) => (c.kind === 'code' ? { ...c, text: c.text.replace('w = W,', 'w = 1.5,') } : c));
check('typo target found', typo.some((c, i) => c.text !== mandelCards[i].text));
check('a float for a u32 kernel param is a Nina type error', !!runPage(typo).live.compileError);

// checkView catches what types can't
const ks = new Map(mandel[0].kernels.map((k) => [k.name, k]));
const unbound = checkView({ ...parseView('{"steps":[{"kernel":"mandel","n":4,"grid":[2,2],"bufs":{},"vals":{}}]}') }, ks);
check('checkView: unbound buffer', unbound.some((e) => /`out` is not bound/.test(e)), unbound.join());
const wrong = checkView(parseView('{"bufs":[{"name":"img","elem":"f32","len":4,"init":[]}],"steps":[{"kernel":"mandel","n":4,"bufs":{"out":"img"},"vals":{}}]}'), ks);
check('checkView: element type mismatch', wrong.some((e) => /wants u32/.test(e)), wrong.join());
const nogrid = checkView(parseView('{"bufs":[{"name":"img","elem":"u32","len":4,"init":[]}],"steps":[{"kernel":"mandel","n":4,"grid":[0,0],"bufs":{"out":"img"},"vals":{}}]}'), ks);
check('checkView: a pixel kernel needs its grid', nogrid.some((e) => /width and height/.test(e)), nogrid.join());
check('physName: a feedback pair trades places each frame',
    physName('s@next', 0) === physName('s@prev', 1) && physName('s@prev', 0) === physName('s@next', 1) && physName('s@next', 0) !== physName('s@prev', 0) && physName('plain', 3) === 'plain');
check('checkView: an unbound keys/audio is the host\'s', !checkView(parseView('{"bufs":[],"steps":[{"kernel":"k","n":1,"bufs":{},"vals":{}}]}'),
    new Map([['k', { name: 'k', workgroup: 64, wgsl: '', params: [{ name: 'keys', kind: 'read', elem: 'u32', binding: 0 }, { name: 'audio', kind: 'read', elem: 'f32', binding: 1 }] } as Kernel]])).length);
// a card's own `struct mouse` is an ordinary uniform the caller passes
const own = compile('struct mouse { x: f32 }\ngpu fn k(p: uint2, out: float4[:], w: u32, h: u32, m: mouse) { if p.x < w && p.y < h { out[p.y * w + p.x] = splat4(m.x); } }');
const ownM = own.kernels[0]?.params.find((p) => p.name === 'm');
check('a card\'s own struct mouse has no host marker', !!ownM && !isHostMouse(ownM), JSON.stringify({ ownM, d: own.diagnostics.map((d) => d.message) }));
check('…so it stays a list argument in Nina', /fn k\(width: int, height: int, out: GpuBuf\? = null, w = 0, h = 0, m: \[float\]\? = null\)/.test(ninaPrelude(mergeGoose([own]))));
if (own.kernels[0]) {
    const ou = packUniforms(own.kernels[0], { m: [0.5] }, own.structs)!;
    check('…and packs what the caller passes', new DataView(ou.buffer).getFloat32((ownM as { offset: number }).offset, true) === 0.5);
}
const tk = sdf[0] && compile('gpu fn t(p: uint2, img: texture2d, out: float4[:], w: u32, h: u32) { if p.x < w && p.y < h { out[p.y * w + p.x] = sample(img, float2 { 0.5, 0.5 }); } }');
const tkk = tk.kernels[0];
check('a texture param: kind texture, then the sampler, then the uniform', tkk?.params[0].kind === 'texture' && tkk.params[0].binding === 0 && tkk.sampler?.binding === 2 && tkk.uniform?.binding === 3,
    JSON.stringify({ p: tkk?.params, s: tkk?.sampler, u: tkk?.uniform, d: tk.diagnostics.map((d) => d.message) }));
const untex = checkView(parseView('{"bufs":[{"name":"o","elem":"vec4<f32>","len":4,"init":[]}],"steps":[{"kernel":"t","n":4,"grid":[2,2],"bufs":{"out":"o"},"vals":{}}]}'), new Map([['t', tkk]]));
check('checkView: an unbound texture is an error', untex.some((e) => /texture `img` is not bound/.test(e)), untex.join());
check('parseView: inf/nan read as 0', parseView('{"scale":inf,"at":[-inf,nan]}').at[0] === 0);

console.log(failed ? `${failed} failed` : 'all ok');
process.exit(failed ? 1 : 0);
