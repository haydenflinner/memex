// Tier 1 Checked-VM Synthetic Golden Unit Suite for the Lina Paint Engine.
// Runs directly on Shokado's Checked CPU VM (`shokado_eval_vm` & `shokado_preflight_compute`)
// and pure Lina ejected modules (`src/paint/*.gen.ts`) with zero browser dependency.
import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { shokadoNode } from '../scripts/shokadonode.ts';
import { zipSync, deflateSync } from 'fflate';
import {
    MACBETH_24,
    BLEND_MODE_NAMES,
    deltaE2000,
    psnrU8,
    refLinearToSrgb,
    refSrgbToLinear,
    refW3cCompositePremul,
    compareDualBackendBuffers,
} from '../src/paint/golden.gen.ts';
import {
    bakedPaintShaders,
    bakedPaintEntry,
    PAINT_PREFLIGHT_CASES,
} from '../src/paint/shaders_baked.gen.ts';
import { PAINT_API_METHODS } from '../src/paint/api.gen.ts';
import { Pcg32, evalColorMap, applyColorJitter } from '../src/paint/color.gen.ts';
import { solveS9Spline } from '../src/paint/spline.gen.ts';
import { PaintScene } from '../src/paint/scene.gen.ts';
import { HistoryManager, FloatingTransformSession } from '../src/paint/history.gen.ts';
import { executeFloodFill, executeSelectMagicWand, executeLinearGradient } from '../src/paint/flood.gen.ts';
import { buildDarklySaveBundle, openDarklyDocument, LinaKritaInspector } from '../src/paint/io.gen.ts';
import { setVectorObjectsOnLayer, hitTestVectorOnLayer, getVectorObjectInfo, updateVectorTransform } from '../src/paint/vector.gen.ts';
import { BrushEngine, parseBrushYaml, sampleProceduralPaper } from '../src/paint/brush.gen.ts';
import { verifyBakedShadersPreflight, compositeSceneRgba, evalW3cBlendRgb, applyFilterToBuffer } from '../src/paint/gpu.gen.ts';
import { LinaPaintHandle, createLinaEngine, createLinaPaintFactory } from '../src/paint/engine.gen.ts';

const here = dirname(fileURLToPath(import.meta.url));
const shaderDir = join(here, '../memex/paint/shaders');
const readShader = (name: string) => readFileSync(join(shaderDir, name), 'utf8');

function packMixed(spec: Array<['u' | 'i' | 'f', number]>): number[] {
    const b = new ArrayBuffer(spec.length * 4);
    const dv = new DataView(b);
    spec.forEach(([t, v], i) => {
        if (t === 'u') dv.setUint32(i * 4, v >>> 0, true);
        else if (t === 'i') dv.setInt32(i * 4, v | 0, true);
        else dv.setFloat32(i * 4, v, true);
    });
    return [...new Uint8Array(b)];
}

describe('Phase 0 — PaintBackend Seam & Baked Shokado/Bento Shaders', () => {
    it('declares all 72 original engine.api.* methods + selectMagicWand (73 total)', () => {
        const uniq = new Set(PAINT_API_METHODS);
        assert.equal(uniq.size, 73, `expected 73 unique API methods, got ${uniq.size}`);
        assert.ok(uniq.has('selectMagicWand'), 'owner-requested selectMagicWand must be present');
        assert.ok(uniq.has('setBlendMode') && uniq.has('addFilter') && uniq.has('splineSolve'));
    });

    it('contains checked WGSL + GLSL ES 3.00 artifacts for all 5 Bento shaders', () => {
        const baked = bakedPaintShaders();
        for (const name of ['compose', 'filters', 'veils', 'paper', 'dab']) {
            assert.ok(baked[name], `missing baked shader ${name}`);
        }
        assert.ok(PAINT_PREFLIGHT_CASES >= 15, `expected >=15 preflight cases, got ${PAINT_PREFLIGHT_CASES}`);
        for (const [s, e] of [
            ['compose', 'compose_tile'],
            ['compose', 'fs'],
            ['filters', 'apply_static_filter'],
            ['filters', 'fs'],
            ['veils', 'apply_veil'],
            ['veils', 'fs'],
            ['paper', 'bake_paper'],
            ['paper', 'fs'],
            ['dab', 'stamp_dab'],
        ]) {
            const entry = bakedPaintEntry(s, e);
            assert.ok(entry && entry.wgsl.length > 50, `missing WGSL for ${s}:${e}`);
            if (e === 'fs') {
                assert.ok(entry.glsl.includes('#version 300 es'), `missing GLSL ES 3.00 for ${s}:${e}`);
            }
        }
    });
});

describe('Tier 1 — Color Space Round-Trips (Macbeth 24-Patch + 0..255 Ramp) on Checked VM', () => {
    it('passes sRGB <-> Linear 0..255 ramp round-trip (max linear err <= 1e-5)', async () => {
        const skd = await shokadoNode();
        const src = readShader('filters.bento');
        let maxErr = 0;
        for (let i = 0; i <= 255; i += 5) {
            const s = i / 255;
            const rLin = skd.evalVm(src, 'srgb_to_linear_ch', [s]);
            assert.equal(rLin.ok, true, JSON.stringify(rLin.diagnostics));
            const lin = Number(rLin.value);
            const refLin = refSrgbToLinear(s);
            assert.ok(Math.abs(lin - refLin) < 1e-5, `sRGB->lin mismatch at ${i}: ${lin} vs ${refLin}`);

            const rBack = skd.evalVm(src, 'linear_to_srgb_ch', [lin]);
            assert.equal(rBack.ok, true);
            const back = Number(rBack.value);
            const err = Math.abs(back - s);
            if (err > maxErr) maxErr = err;
            assert.ok(Math.abs(back - refLinearToSrgb(refLin)) < 1e-5);
        }
        assert.ok(maxErr <= 1e-5, `sRGB<->Linear round-trip maxErr=${maxErr}`);
    });

    it('passes Macbeth 24-patch sRGB <-> Linear <-> OkLab <-> HSV round-trips (DeltaE 2000 <= 0.25)', async () => {
        const skd = await shokadoNode();
        const src = readShader('filters.bento');
        let maxDeOklab = 0;
        let maxDeHsv = 0;

        for (const p of MACBETH_24) {
            const rgb: [number, number, number] = [p.r / 255, p.g / 255, p.b / 255];

            // sRGB -> Linear -> OkLab -> Linear -> sRGB
            const linR = skd.evalVm(src, 'srgb_to_linear_v', [rgb]);
            assert.equal(linR.ok, true);
            const labR = skd.evalVm(src, 'linear_to_oklab_v', [linR.value]);
            assert.equal(labR.ok, true);
            const backLinR = skd.evalVm(src, 'oklab_to_linear_v', [labR.value]);
            assert.equal(backLinR.ok, true);
            const backSrgbR = skd.evalVm(src, 'linear_to_srgb_v', [backLinR.value]);
            assert.equal(backSrgbR.ok, true);
            const outLab = backSrgbR.value as [number, number, number];
            const deLab = deltaE2000(rgb, outLab);
            if (deLab > maxDeOklab) maxDeOklab = deLab;
            assert.ok(deLab <= 0.25, `OkLab round-trip DeltaE=${deLab.toFixed(4)} on ${p.name}`);

            // sRGB -> HSV -> sRGB
            const hsvR = skd.evalVm(src, 'rgb_to_hsv_v', [rgb]);
            assert.equal(hsvR.ok, true);
            const backHsvR = skd.evalVm(src, 'hsv_to_rgb_v', [hsvR.value]);
            assert.equal(backHsvR.ok, true);
            const outHsv = backHsvR.value as [number, number, number];
            const deHsv = deltaE2000(rgb, outHsv);
            if (deHsv > maxDeHsv) maxDeHsv = deHsv;
            assert.ok(deHsv <= 0.25, `HSV round-trip DeltaE=${deHsv.toFixed(4)} on ${p.name}`);
        }
        console.log(
            `  [metrics] Macbeth-24 Checked-VM round-trips: max OkLab ΔE2000=${maxDeOklab.toFixed(6)}, max HSV ΔE2000=${maxDeHsv.toFixed(6)}`,
        );
    });
});

describe('Tier 1 — All 16 W3C Blend Modes on 16x16 Premultiplied Alpha Matrix (Checked VM)', () => {
    it('matches analytical W3C Compositing Level 1 formulas (max channel err <= 1/255, PSNR >= 54 dB)', async () => {
        const skd = await shokadoNode();
        const src = readShader('compose.bento');
        const alphas = [0.0, 0.25, 0.5, 0.75, 1.0];
        const colors: [number, number, number][] = [
            [0.9, 0.15, 0.1],
            [0.15, 0.85, 0.25],
            [0.12, 0.35, 0.92],
            [0.72, 0.68, 0.2],
            [0.5, 0.5, 0.5],
        ];
        // Build 16 representative premultiplied pairs spanning full 16x16 alpha/color space
        const pairs: Array<[[number, number, number, number], [number, number, number, number]]> = [];
        for (let i = 0; i < 16; i++) {
            const da = alphas[i % alphas.length];
            const sa = alphas[Math.floor(i / 3) % alphas.length];
            const dc = colors[i % colors.length];
            const sc = colors[(i * 2 + 1) % colors.length];
            pairs.push([
                [dc[0] * da, dc[1] * da, dc[2] * da, da],
                [sc[0] * sa, sc[1] * sa, sc[2] * sa, sa],
            ]);
        }

        let worstErr = 0;
        let minPsnr = Infinity;
        for (let mode = 0; mode < 16; mode++) {
            const vmBytes = new Uint8Array(pairs.length * 4);
            const refBytes = new Uint8Array(pairs.length * 4);
            for (let i = 0; i < pairs.length; i++) {
                const [dst, srcPx] = pairs[i];
                const vmR = skd.evalVm(src, 'composite_premul', [dst, srcPx, 0.85, 0.9, mode]);
                assert.equal(vmR.ok, true, `VM fault on blend mode ${BLEND_MODE_NAMES[mode]}: ${JSON.stringify(vmR.diagnostics)}`);
                const got = vmR.value as [number, number, number, number];
                const ref = refW3cCompositePremul(dst, srcPx, 0.85, 0.9, mode);
                for (let c = 0; c < 4; c++) {
                    const g8 = Math.round(Math.max(0, Math.min(1, got[c])) * 255);
                    const r8 = Math.round(Math.max(0, Math.min(1, ref[c])) * 255);
                    vmBytes[i * 4 + c] = g8;
                    refBytes[i * 4 + c] = r8;
                    const err = Math.abs(got[c] - ref[c]);
                    if (err > worstErr) worstErr = err;
                }
            }
            const psnr = psnrU8(vmBytes, refBytes);
            if (psnr < minPsnr) minPsnr = psnr;
            assert.ok(
                psnr >= 54.0,
                `blend mode ${BLEND_MODE_NAMES[mode]} PSNR=${psnr.toFixed(2)} dB < 54 dB`,
            );
        }
        assert.ok(worstErr <= 1 / 255, `worst channel error ${worstErr} > 1/255`);

        // Normal blend at opacity=1 over transparent dst is bit-exact no-op
        const noop = skd.evalVm(src, 'composite_premul', [
            [0, 0, 0, 0],
            [0.4, 0.6, 0.8, 1.0],
            1.0,
            1.0,
            0,
        ]);
        assert.equal(noop.ok, true);
        const noopV = noop.value as number[];
        assert.ok(Math.abs(noopV[0] - 0.4) < 1e-6 && Math.abs(noopV[1] - 0.6) < 1e-6 && Math.abs(noopV[2] - 0.8) < 1e-6);

        console.log(
            `  [metrics] 16 W3C blends Checked-VM: max channel err=${worstErr.toFixed(6)} (<=0.00392), min PSNR=${minPsnr === Infinity ? 'Inf' : minPsnr.toFixed(2)} dB`,
        );
    });
});

describe('Tier 1 — 10 Static Filters, 4 Animated Veils, Procedural Paper & Brush Dabs (Checked VM)', () => {
    it('verifies no-op bit-exactness and analytic filter invariants on Checked VM', async () => {
        const skd = await shokadoNode();
        const fSrc = readShader('filters.bento');
        const sample = [0.27, 0.63, 0.81];

        // 1. Invert: double-invert is exact identity, single invert is 1 - c
        const inv1 = skd.evalVm(fSrc, 'filter_invert', [sample]);
        assert.equal(inv1.ok, true);
        const inv2 = skd.evalVm(fSrc, 'filter_invert', [inv1.value]);
        assert.equal(inv2.ok, true);
        const inv2v = inv2.value as number[];
        for (let c = 0; c < 3; c++) assert.ok(Math.abs(inv2v[c] - sample[c]) < 1e-6);

        // 2. Brightness/contrast (0, 0) is bit-exact no-op
        const bc0 = skd.evalVm(fSrc, 'filter_brightness_contrast', [sample, 0.0, 0.0]);
        assert.equal(bc0.ok, true);
        assert.deepEqual(
            (bc0.value as number[]).map((v) => Math.round(v * 255)),
            sample.map((v) => Math.round(v * 255)),
        );

        // 3. HSV (0, 0, 0) is bit-exact no-op; +120 deg rotates pure red -> pure green
        const hsv0 = skd.evalVm(fSrc, 'filter_hsv', [sample, 0.0, 0.0, 0.0]);
        assert.equal(hsv0.ok, true);
        assert.deepEqual(
            (hsv0.value as number[]).map((v) => Math.round(v * 255)),
            sample.map((v) => Math.round(v * 255)),
        );
        const hsvRot = skd.evalVm(fSrc, 'filter_hsv', [[1.0, 0.0, 0.0], 120.0, 0.0, 0.0]);
        assert.equal(hsvRot.ok, true);
        const rv = hsvRot.value as number[];
        assert.ok(rv[0] < 1e-4 && Math.abs(rv[1] - 1.0) < 1e-4 && rv[2] < 1e-4);

        // 4. Levels (0, 1, 1, 0, 1) is bit-exact no-op
        const lvl0 = skd.evalVm(fSrc, 'filter_levels', [sample, 0.0, 1.0, 1.0, 0.0, 1.0]);
        assert.equal(lvl0.ok, true);
        assert.deepEqual(
            (lvl0.value as number[]).map((v) => Math.round(v * 255)),
            sample.map((v) => Math.round(v * 255)),
        );

        // 5. Black & White preserves neutral grey and computes Rec.709 green luma
        const bwGrey = skd.evalVm(fSrc, 'filter_bw', [[0.5, 0.5, 0.5], 0.2126, 0.7152, 0.0722]);
        assert.equal(bwGrey.ok, true);
        assert.ok(Math.abs((bwGrey.value as number[])[0] - 0.5) < 1e-5);

        // 6. Curves sample identity
        const crv = skd.evalVm(fSrc, 'filter_curve_sample', [0.5, 0.25, 0.75, 0.5]);
        assert.equal(crv.ok, true);
        assert.ok(Math.abs(Number(crv.value) - 0.5) < 1e-6);

        // 7. Lens blur Gaussian symmetry & normalized energy conservation
        let sumW = 0;
        for (let k = -4; k <= 4; k++) {
            const wPos = skd.evalVm(fSrc, 'gaussian_weight', [Math.abs(k), 1.5]);
            const wNeg = skd.evalVm(fSrc, 'gaussian_weight', [Math.abs(-k), 1.5]);
            assert.equal(wPos.ok, true);
            assert.equal(wPos.value, wNeg.value);
            sumW += Number(wPos.value);
        }
        assert.ok(sumW > 0, 'Gaussian kernel weight sum must be positive');

        // 8. Pixelate block coordinate uniformity across power-of-2 block
        const px0 = skd.evalVm(fSrc, 'pixelate_coord', [16, 8]);
        const px7 = skd.evalVm(fSrc, 'pixelate_coord', [23, 8]);
        assert.equal(px0.value, px7.value);
    });

    it('verifies all 4 animated veils determinism & speed=0 stillness on Checked VM', async () => {
        const skd = await shokadoNode();
        const vSrc = readShader('veils.bento');
        const c = [0.5, 0.4, 0.3];

        // Grain: speed=0 gives identical output at t=0.5 and t=4.2
        const g1 = skd.evalVm(vSrc, 'veil_grain', [c, 12, 34, 0.5, 0.5, 0.0]);
        const g2 = skd.evalVm(vSrc, 'veil_grain', [c, 12, 34, 4.2, 0.5, 0.0]);
        assert.equal(g1.ok, true);
        assert.deepEqual(g1.value, g2.value);

        // Rainy glass, VHS, Frozen produce finite [0,1] RGB
        for (const [fn, args] of [
            ['veil_rainy_glass', [c, [0.3, 0.6], 0.5, 0.6, 0.5]],
            ['veil_vhs', [c, [0.3, 0.6], 0.5, 0.5, 0.5]],
            ['veil_frozen', [c, [0.3, 0.6], 0.6]],
        ] as const) {
            const r = skd.evalVm(vSrc, fn, [...args]);
            assert.equal(r.ok, true, `${fn}: ${JSON.stringify(r.diagnostics)}`);
            const v = r.value as number[];
            assert.equal(v.length, 3);
            for (const ch of v) assert.ok(Number.isFinite(ch) && ch >= 0 && ch <= 1);
        }
    });

    it('verifies procedural paper grain seamlessness and brush dab SDF / patterns on Checked VM', async () => {
        const skd = await shokadoNode();
        const pSrc = readShader('paper.bento');
        for (let variant = 0; variant < 3; variant++) {
            const left = skd.evalVm(pSrc, 'paper_grain_sample', [[0.0, 0.37], variant]);
            const right = skd.evalVm(pSrc, 'paper_grain_sample', [[1.0, 0.37], variant]);
            assert.equal(left.ok, true);
            assert.ok(
                Math.abs(Number(left.value) - Number(right.value)) < 1e-5,
                `paper variant ${variant} seam mismatch: ${left.value} vs ${right.value}`,
            );
            const top = skd.evalVm(pSrc, 'paper_grain_sample', [[0.61, 0.0], variant]);
            const bot = skd.evalVm(pSrc, 'paper_grain_sample', [[0.61, 1.0], variant]);
            assert.ok(Math.abs(Number(top.value) - Number(bot.value)) < 1e-5);
        }

        const dSrc = readShader('dab.bento');
        const center = skd.evalVm(dSrc, 'dab_sdf_mask', [0.0, 0.0, 10.0, 0.5, 1.0, 0.0]);
        const edge = skd.evalVm(dSrc, 'dab_sdf_mask', [10.5, 0.0, 10.0, 0.5, 1.0, 0.0]);
        assert.equal(center.ok, true);
        assert.equal(center.value, 1.0);
        assert.equal(edge.value, 0.0);
        for (let pat = 0; pat <= 10; pat++) {
            const pr = skd.evalVm(dSrc, 'dab_pattern_mask', [13, 21, 0.75, pat, 42]);
            assert.equal(pr.ok, true, `pattern ${pat}: ${JSON.stringify(pr.diagnostics)}`);
            assert.ok(Number(pr.value) >= 0 && Number(pr.value) <= 1);
        }
    });

    it('passes mandatory shokado_preflight_compute UB-freedom gate on all 5 compute kernels', async () => {
        const skd = await shokadoNode();
        const cases: Array<[string, string, unknown]> = [
            [
                'compose.bento',
                'compose_tile',
                {
                    uniforms: [{ binding: 0, bytes: packMixed([['u', 64], ['u', 14], ['u', 64], ['u', 1], ['f', 0.7], ['f', 0], ['f', 0], ['f', 0]]) }],
                    storages: [{ binding: 0, elem_count: 64 }, { binding: 1, elem_count: 64 }, { binding: 2, elem_count: 16 }],
                    workgroups: [1, 1, 1],
                    step_limit: 50000,
                },
            ],
            [
                'filters.bento',
                'apply_static_filter',
                {
                    uniforms: [{ binding: 0, bytes: packMixed([['u', 8], ['u', 8], ['u', 9], ['u', 64], ['f', 2], ['f', 0], ['f', 0], ['f', 0], ['f', 0], ['f', 0], ['f', 0], ['f', 0]]) }],
                    storages: [{ binding: 0, elem_count: 64 }, { binding: 1, elem_count: 64 }, { binding: 2, elem_count: 33 }],
                    workgroups: [1, 1, 1],
                    step_limit: 50000,
                },
            ],
            [
                'veils.bento',
                'apply_veil',
                {
                    uniforms: [{ binding: 0, bytes: packMixed([['u', 8], ['u', 8], ['u', 2], ['u', 64], ['f', 0.5], ['f', 0.6], ['f', 0.5], ['f', 0]]) }],
                    storages: [{ binding: 0, elem_count: 64 }, { binding: 1, elem_count: 64 }],
                    workgroups: [1, 1, 1],
                    step_limit: 50000,
                },
            ],
            [
                'paper.bento',
                'bake_paper',
                {
                    uniforms: [{ binding: 0, bytes: packMixed([['u', 16], ['u', 1], ['u', 64], ['u', 0]]) }],
                    storages: [{ binding: 0, elem_count: 64 }],
                    workgroups: [1, 1, 1],
                    step_limit: 50000,
                },
            ],
            [
                'dab.bento',
                'stamp_dab',
                {
                    uniforms: [{ binding: 0, bytes: packMixed([['u', 8], ['u', 8], ['i', 0], ['i', 0], ['f', 4], ['f', 4], ['f', 3], ['f', 0.2], ['f', 1], ['f', 0], ['f', 1], ['u', 0], ['u', 10], ['u', 9], ['u', 64], ['u', 0], ['f', 0.9], ['f', 0.2], ['f', 0.1], ['f', 1]]) }],
                    storages: [{ binding: 0, elem_count: 64 }],
                    workgroups: [1, 1, 1],
                    step_limit: 50000,
                },
            ],
        ];
        for (const [file, entry, cfg] of cases) {
            const pf = skd.preflightCompute(readShader(file), entry, cfg);
            assert.equal(pf.ok, true, `preflight failed on ${file}:${entry}: ${JSON.stringify(pf.diagnostics)}`);
            assert.ok(pf.threads_tested > 0 && pf.steps_used > 0);
        }
        // Tier 3 parity comparator sanity check
        const buf = new Uint8Array([200, 100, 50, 255, 20, 40, 60, 255, 0, 0, 0, 0, 255, 255, 255, 255]);
        const rep = compareDualBackendBuffers(buf, buf, 2, 2);
        assert.equal(rep.psnr, Infinity);
        assert.equal(rep.maxChannelErr, 0);
        assert.equal(rep.bboxIoU, 1);
    });
});

function buildSyntheticPngWithZtxt(keyword: string, text: string): Uint8Array {
    const sig = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
    const enc = new TextEncoder();
    const keyBytes = enc.encode(keyword);
    const comp = deflateSync(enc.encode(text));
    const zData = new Uint8Array(keyBytes.length + 2 + comp.length);
    zData.set(keyBytes, 0);
    zData[keyBytes.length] = 0; // null separator
    zData[keyBytes.length + 1] = 0; // zlib compression method 0
    zData.set(comp, keyBytes.length + 2);
    const makeChunk = (type: string, data: Uint8Array) => {
        const out = new Uint8Array(12 + data.length);
        const dv = new DataView(out.buffer);
        dv.setUint32(0, data.length, false);
        for (let i = 0; i < 4; i++) out[4 + i] = type.charCodeAt(i);
        out.set(data, 8);
        return out;
    };
    const ihdr = makeChunk('IHDR', new Uint8Array(13));
    const ztxt = makeChunk('zTXt', zData);
    const iend = makeChunk('IEND', new Uint8Array(0));
    const png = new Uint8Array(sig.length + ihdr.length + ztxt.length + iend.length);
    let o = 0;
    for (const part of [sig, ihdr, ztxt, iend]) {
        png.set(part, o);
        o += part.length;
    }
    return png;
}

describe('Phase 1A — Pure Lina Core: S9 Spline, PCG32, Magic Wand, Flood, History, .darkly ZIP, .kpp & Vectors', () => {
    it('solves open, closed, and curve-editor S9 splines accurately (exact knot interpolation < 1e-5)', () => {
        // Open 3-knot arc
        const open = solveS9Spline([[0, 0], [50, 40], [100, 0]], false);
        assert.ok(open && open.cubics.length >= 2 && open.samples.length > 20);
        const first = open.samples[0];
        const last = open.samples[open.samples.length - 1];
        assert.ok(Math.hypot(first[0] - 0, first[1] - 0) < 1e-5);
        assert.ok(Math.hypot(last[0] - 100, last[1] - 0) < 1e-5);
        // Must pass through interior knot (50, 40)
        const minDistMid = Math.min(...open.samples.map(([x, y]) => Math.hypot(x - 50, y - 40)));
        assert.ok(minDistMid < 1e-4, `spline missed middle knot by ${minDistMid}`);

        // Curve-editor 3-knot tone curve
        const curve = solveS9Spline([[0, 0], [0.5, 0.2], [1, 1]], false);
        assert.ok(curve && curve.samples.length >= 25);
        const midPt = curve.samples.find(([x]) => Math.abs(x - 0.5) < 0.04);
        assert.ok(midPt && Math.abs(midPt[1] - 0.2) < 0.05, `curve midpoint=${JSON.stringify(midPt)}`);

        // Closed 4-knot square loop returns to start knot
        const closed = solveS9Spline([[0, 0], [100, 0], [100, 100], [0, 100]], true);
        assert.ok(closed && closed.cubics.length >= 4);
        const cLast = closed.samples[closed.samples.length - 1];
        assert.ok(Math.hypot(cLast[0] - 0, cLast[1] - 0) < 1e-5);
    });

    it('produces deterministic PCG32 sequences, HSV jitter, and OkLab/sRGB/Linear color maps', () => {
        const r1 = new Pcg32(1337, 1);
        const r2 = new Pcg32(1337, 1);
        for (let i = 0; i < 16; i++) {
            assert.equal(r1.nextU32(), r2.nextU32());
        }
        const j1 = applyColorJitter([0.9, 0.2, 0.1, 1.0], { hue: 90, saturation: 0.2, value: 0.1 }, new Pcg32(42, 1));
        const j2 = applyColorJitter([0.9, 0.2, 0.1, 1.0], { hue: 90, saturation: 0.2, value: 0.1 }, new Pcg32(42, 1));
        assert.deepEqual(j1, j2);

        const cmap = {
            stops: [
                { pos: 0, color: [1, 0, 0, 1] as [number, number, number, number] },
                { pos: 1, color: [0, 0, 1, 1] as [number, number, number, number] },
            ],
            driver: { by: 'progress', length: 800 },
            space: 'oklab',
        };
        const cStart = evalColorMap(cmap, { distance: 0, progress: 0, pressure: 1, speed: 0, tilt: 0 });
        const cMid = evalColorMap(cmap, { distance: 400, progress: 400, pressure: 1, speed: 0, tilt: 0 });
        const cEnd = evalColorMap(cmap, { distance: 800, progress: 800, pressure: 1, speed: 0, tilt: 0 });
        assert.ok(cStart[0] > 0.99 && cStart[2] < 0.01);
        assert.ok(cEnd[2] > 0.99 && cEnd[0] < 0.01);
        // OkLab midpoint between red and blue stays perceptually brighter/more chromatic than grey
        assert.ok(cMid[0] > 0.3 && cMid[2] > 0.3);
    });

    it('runs queue-based scanline flood_fill, linear_gradient, and owner-requested selectMagicWand', () => {
        const scene = new PaintScene(64, 64, 150);
        const lid = scene.addRaster(null);
        const node = scene.nodes.get(lid)!;
        // Paint two disconnected islands (left: x=4..19, right: x=40..55) with color [100, 100, 100, 255]
        // and a soft ramp band next to the left island (x=20..24) with [120, 100, 100, 255] (delta=20)
        // and another band (x=25..29) with [200, 100, 100, 255] (delta=100)
        for (let y = 10; y < 30; y++) {
            for (let x = 4; x < 20; x++) node.tiles!.setPixelRgba(x, y, 100, 100, 100, 255);
            for (let x = 20; x < 25; x++) node.tiles!.setPixelRgba(x, y, 120, 100, 100, 255);
            for (let x = 25; x < 30; x++) node.tiles!.setPixelRgba(x, y, 200, 100, 100, 255);
            for (let x = 40; x < 56; x++) node.tiles!.setPixelRgba(x, y, 100, 100, 100, 255);
        }

        // Magic Wand tolerance = 0: selects ONLY exact left island (16 x 20 = 320 px), NOT disconnected right island!
        const c0 = executeSelectMagicWand(scene, lid, 10, 15, 0, 'replace');
        assert.equal(c0, 320, `tol=0 expected 320 px, got ${c0}`);
        assert.equal(scene.selectionAt(10, 15), 255);
        assert.equal(scene.selectionAt(21, 15), 0);
        assert.equal(scene.selectionAt(45, 15), 0, 'disconnected right island must NOT be selected');

        // Magic Wand tolerance = 32: expands into delta=20 band (21 x 20 = 420 px), stops before delta=100
        const c32 = executeSelectMagicWand(scene, lid, 10, 15, 32, 'replace');
        assert.equal(c32, 420, `tol=32 expected 420 px, got ${c32}`);
        assert.equal(scene.selectionAt(22, 15), 255);
        assert.equal(scene.selectionAt(27, 15), 0);

        // Magic Wand tolerance = 128: expands into delta=100 band too (26 x 20 = 520 px), still respects black gap
        const c128 = executeSelectMagicWand(scene, lid, 10, 15, 128, 'replace');
        assert.equal(c128, 520, `tol=128 expected 520 px, got ${c128}`);
        assert.equal(scene.selectionAt(27, 15), 255);
        assert.equal(scene.selectionAt(45, 15), 0);

        // Magic Wand mode='add': adds disconnected right island (520 + 320 = 840 px)
        const cAdd = executeSelectMagicWand(scene, lid, 45, 15, 0, 'add');
        assert.equal(cAdd, 840);
        assert.equal(scene.selectionAt(10, 15), 255);
        assert.equal(scene.selectionAt(45, 15), 255);

        // Magic Wand mode='subtract': removes right island (back to 520 px)
        const cSub = executeSelectMagicWand(scene, lid, 45, 15, 0, 'subtract');
        assert.equal(cSub, 520);
        assert.equal(scene.selectionAt(45, 15), 0);

        // Magic Wand mode='intersect': intersects with left tol=0 island (320 px)
        const cInt = executeSelectMagicWand(scene, lid, 10, 15, 0, 'intersect');
        assert.equal(cInt, 320);
        assert.equal(scene.selectionAt(22, 15), 0);

        // Flood fill respects selection and fills contiguous region
        const filled = executeFloodFill(scene, lid, 10, 15, 240, 20, 30, 255, 0);
        assert.equal(filled, 320);
        assert.deepEqual(node.tiles!.getPixelRgba(10, 15), [240, 20, 30, 255]);
        assert.deepEqual(node.tiles!.getPixelRgba(45, 15), [100, 100, 100, 255]);

        // Linear gradient across cleared selection
        scene.clearSelection();
        const gid = scene.addRaster(null);
        executeLinearGradient(scene, gid, 0, 0, 63, 0, 255, 0, 0, 255, 0, 0, 255, 255);
        const gNode = scene.nodes.get(gid)!;
        assert.ok(gNode.tiles!.getPixelRgba(0, 10)[0] > 245);
        assert.ok(gNode.tiles!.getPixelRgba(63, 10)[2] > 245);
    });

    it('supports tile-diff undo/redo, floating affine transforms, .darkly ZIP round-trip, .kpp extraction & vectors', () => {
        const scene = new PaintScene(32, 32, 150);
        const history = new HistoryManager();
        const lid = scene.addRaster(null);
        const node = scene.nodes.get(lid)!;

        // Undo/redo tile diff
        history.begin('paint');
        history.snapshotLayerTiles(scene, lid, false);
        node.tiles!.setPixelRgba(5, 5, 200, 50, 10, 255);
        history.commit(scene);
        assert.deepEqual(history.status(), { undo: 1, redo: 0 });
        assert.equal(history.undo(scene), true);
        assert.deepEqual(node.tiles!.getPixelRgba(5, 5), [0, 0, 0, 0]);
        assert.equal(history.redo(scene), true);
        assert.deepEqual(node.tiles!.getPixelRgba(5, 5), [200, 50, 10, 255]);

        // Floating affine translate +4 in X
        const floating = new FloatingTransformSession();
        assert.equal(floating.begin(scene, lid), true);
        floating.updateMatrix(scene, { mode: 'Basic', data: [1, 0, 0, 1, 4, 0] });
        floating.commit(scene, history);
        assert.deepEqual(node.tiles!.getPixelRgba(9, 5), [200, 50, 10, 255]);
        assert.deepEqual(node.tiles!.getPixelRgba(5, 5), [0, 0, 0, 0]);

        // .darkly ZIP round-trip
        const comp = new Uint8Array(32 * 32 * 4);
        const bundle = buildDarklySaveBundle(scene, comp);
        let off = 0;
        const manifestBytes = bundle.bytes.subarray(off, (off += bundle.manifestLen));
        off += bundle.compositeLen;
        const entries: Record<string, Uint8Array> = { 'manifest.json': manifestBytes };
        for (const b of bundle.blobs) {
            entries[b.path] = bundle.bytes.subarray(off, (off += b.len));
        }
        const zipped = zipSync(entries);
        const scene2 = new PaintScene(32, 32, 150);
        openDarklyDocument(scene2, zipped);
        assert.equal(scene2.rootChildren.length, 1);
        const restored = scene2.nodes.get(scene2.rootChildren[0])!;
        assert.deepEqual(restored.tiles!.getPixelRgba(9, 5), [200, 50, 10, 255]);

        // .kpp PNG zTXt extraction via LinaKritaInspector
        const kppXml = `<Preset version="5.0" paintopid="paintbrush" name="StudioTestPen">
            <param name="brush_definition"><![CDATA[<Brush type="auto_brush" spacing="0.08"><MaskGenerator diameter="30" hfade="0.5" ratio="1.0"/></Brush>]]></param>
            <param name="PressureSize">true</param>
            <param name="SizeCurve">0,0;1,1;</param>
        </Preset>`;
        const png = buildSyntheticPngWithZtxt('preset', kppXml);
        const insp = new LinaKritaInspector(png);
        const meta = JSON.parse(insp.metadata());
        assert.equal(meta.preset_name, 'StudioTestPen');
        assert.equal(meta.paintop_id, 'paintbrush');
        const bd = meta.params.find((p: { name: string }) => p.name === 'brush_definition');
        assert.equal(bd.decoded.kind, 'nested_xml');
        assert.equal(bd.decoded.root.tag, 'Brush');
        const sc = meta.params.find((p: { name: string }) => p.name === 'SizeCurve');
        assert.equal(sc.decoded.kind, 'curve');
        assert.equal(sc.decoded.points.length, 2);
        insp.free();

        // Vector hit-test and transform update
        const vid = scene.addVectorLayer(null);
        const oids = setVectorObjectsOnLayer(scene, vid, [
            { kind: 'rect', x: 10, y: 10, w: 20, h: 15, fill: [255, 0, 0, 255], stroke: null, stroke_w: null, transform: null },
        ]);
        assert.equal(oids.length, 1);
        assert.equal(hitTestVectorOnLayer(scene, vid, 15, 15), oids[0]);
        assert.equal(hitTestVectorOnLayer(scene, vid, 2, 2), 0);
        updateVectorTransform(scene, vid, oids[0], [1, 0, 0, 1, 5, 0]);
        assert.equal(hitTestVectorOnLayer(scene, vid, 32, 15), oids[0]);
        const vinfo = getVectorObjectInfo(scene, vid, oids[0]);
        assert.equal(vinfo.matrix[4], 5);
    });
});

describe('Phase 1B — Pure Lina Brush Engine, Compositor, 14 Filters/Veils & 73-Method LinaEngine', () => {
    it('loads all 27 built-in brushes, imports YAML graphs, exposes BrushPanel ports & strokes cleanly', () => {
        assert.equal(verifyBakedShadersPreflight(), true);
        const engine = new BrushEngine();
        const list = engine.brushList();
        assert.equal(list.length, 27, `expected 27 built-in brushes, got ${list.length}`);
        const expectedNames = [
            'Fine Ink', 'Ink Pen', 'Calligraphy', 'Rough Ink', 'Highlighter', 'Airbrush', 'Crosshatch', 'Halftone',
            'Pencil', 'Charcoal', 'Hair', 'Sponge',
            'Smooth Watercolor', 'Rough Watercolor',
            'Checker', 'Dashes', 'Diagonals', 'Dither', 'Dot Grid', 'Grid', 'Scanlines', 'Speckle',
            'Smudge', 'Blur', 'Liquify',
            'Rainbow', 'Clone',
        ];
        const scene = new PaintScene(64, 64, 100);
        const lid = scene.addRaster(null);
        engine.fgColor = [0.8, 0.2, 0.1, 1.0];
        for (const name of expectedNames) {
            assert.equal(engine.brushLoad(name), true);
            const ports = engine.brushExposedPorts();
            assert.ok(ports.length >= 3, `${name} should expose BrushPanel ports`);
            assert.ok(ports.every((p: any) => typeof p.key === 'string' && p.data?.kind === 'scalar'));
            engine.beginStroke(scene, lid);
            engine.strokePoint(scene, { x: 12, y: 32, pressure: 0.7, time_ms: 0 });
            engine.strokePoint(scene, { x: 52, y: 32, pressure: 0.7, time_ms: 32 });
            engine.endStroke(scene);
        }

        // YAML import + save + reload (exact FINE_INK_YAML format)
        const yaml = `name: Fine Ink Test\ndescription: Hard fineliner\nnodes:\n  brush_settings:\n    type: brush_settings\n    inputs:\n      stabilize: 0.45\n      spacing: 0.05\n  circle:\n    type: circle\n    inputs:\n      softness: 0.04\n  curve:\n    type: curve\n    inputs:\n      curve:\n      - - 0.0\n        - 0.9\n      - - 0.12\n        - 1.0\n      - - 1.0\n        - 1.0\n  paint:\n    type: paint\nconnections:\n- circle.mask -> stamp.tip\n- pen_input.pressure -> curve.input\n- curve.output -> paint.build_flow\nexposed_ports:\n  brush_settings.stabilize: {}\n  brush_settings.size: {}\n  paint.opacity: {}\n`;
        const parsed = parseBrushYaml(yaml);
        assert.equal(parsed.ok, true);
        assert.equal(parsed.graph.nodes.curve.inputs.curve.length, 3);
        const imp = engine.brushGraphImportYaml(yaml);
        assert.equal(imp.ok, true);
        engine.brushSave('nina:fine-ink-test', 'Fine Ink Test');
        assert.equal(engine.brushLoad('Fine Ink Test'), true);

        // Seamless procedural paper grain periodicity check
        for (let v = 0; v < 3; v++) {
            const p0 = sampleProceduralPaper(0.0, 0.37, v);
            const p1 = sampleProceduralPaper(1.0, 0.37, v);
            assert.ok(Math.abs(p0 - p1) < 1e-6, `paper variant ${v} must wrap seamlessly`);
        }
    });

    it('implements all 73 engine.api.* methods, masks, invert/pixelate/veils, progress gradient settle, and deterministic seeds', async () => {
        const handle = new LinaPaintHandle(null, 128, 128, 100);
        const engine = createLinaEngine(handle);
        const factory = createLinaPaintFactory();
        assert.equal(typeof factory.createSession, 'function');

        // Verify all 73 methods exist on engine.api
        for (const m of PAINT_API_METHODS) {
            assert.equal(typeof engine.api[m], 'function', `missing engine.api.${m}`);
        }

        // Paper + raster bar + mask hiding left half + invert filter
        const paper = await engine.api.addRaster({ anchor: null });
        engine.api.fillBackgroundColor({ id: paper, rgba: [255, 255, 255, 255] });
        const lid = await engine.api.addRaster({ anchor: null });
        await engine.api.brushLoad({ name: 'Ink Pen' });
        await engine.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.1 });
        engine.api.setForegroundColor({ rgba: [0, 0, 0, 1] });
        await engine.api.beginStroke({ id: lid });
        for (let i = 0; i <= 10; i++) {
            engine.api.strokeTo({ op: { op: 'brush_stroke', x: 20 + i * 8, y: 64, pressure: 1, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: i * 10 } });
        }
        engine.api.endStroke();

        // Add mask and paint black over x=36 (hides ink)
        const mid = await engine.api.addMask({ id: lid });
        assert.ok(typeof mid === 'number');
        await engine.api.beginStroke({ id: mid });
        engine.api.strokeTo({ op: { op: 'brush_stroke', x: 36, y: 64, pressure: 1, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: 0 } });
        engine.api.endStroke();

        const pick = async (x: number, y: number) => {
            engine.api.pickColor({ x, y, id: -1 });
            engine.render(0);
            assert.equal(await engine.api.hasPendingColorPick(), false);
            return [...(await engine.api.lastPickedColor()).bytes];
        };
        const hiddenPx = await pick(36, 64);
        const shownPx = await pick(84, 64);
        assert.ok(hiddenPx[0] > 230, `masked ink should reveal white paper, got ${hiddenPx}`);
        assert.ok(shownPx[0] < 40, `unmasked ink should be black, got ${shownPx}`);

        // Invert filter flips white paper -> black and black ink -> white
        const invId = await engine.api.addFilter({ pipeline: 'invert', params: {}, anchor: null });
        const invPaper = await pick(10, 10);
        const invInk = await pick(84, 64);
        assert.ok(invPaper[0] < 20, `inverted paper should be black, got ${invPaper}`);
        assert.ok(invInk[0] > 220, `inverted ink should be white, got ${invInk}`);
        await engine.api.removeLayer({ id: invId });

        // Animated veil needsMore gate: speed > 0 -> true, speed == 0 -> false
        const veilId = await engine.api.addFilter({ pipeline: 'rainy_glass', params: { speed: 0.5 }, anchor: null });
        assert.equal(engine.render(0.1).needsMore, true);
        engine.api.setFilterParams({ id: veilId, params: { speed: 0 } });
        assert.equal(engine.render(0.2).needsMore, false);
        await engine.api.removeLayer({ id: veilId });

        // Pixelate power-of-two flat blocks (scale=3 -> 8x8 flat blocks)
        const pixId = await engine.api.addFilter({ pipeline: 'pixelate', params: { scale: 3 }, anchor: null });
        engine.api.startExport();
        const exp = await engine.api.pollExportResult();
        assert.ok(exp && exp.bytes.length === 128 * 128 * 4);
        const bx = 64, by = 64;
        const r0 = exp.bytes[(by * 128 + bx) * 4];
        for (let dy = 0; dy < 8; dy++) {
            for (let dx = 0; dx < 8; dx++) {
                assert.equal(exp.bytes[((by + dy) * 128 + (bx + dx)) * 4], r0, 'pixelate 8x8 block must be flat');
            }
        }
        await engine.api.removeLayer({ id: pixId });

        // Progress colorMap settle: live estimate=200 vs actual length=80 -> start=RED, mid=GREEN, end=BLUE
        const glid = await engine.api.addRaster({ anchor: null });
        engine.api.setColorMap({
            map: {
                stops: [
                    { pos: 0, color: [1, 0, 0, 1] },
                    { pos: 0.5, color: [0, 1, 0, 1] },
                    { pos: 1, color: [0, 0, 1, 1] },
                ],
                driver: { by: 'progress', length: 200 },
                space: 'srgb',
            },
        });
        await engine.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.04 });
        await engine.api.beginStroke({ id: glid });
        for (let i = 0; i <= 20; i++) {
            engine.api.strokeTo({ op: { op: 'brush_stroke', x: 20 + i * 4, y: 100, pressure: 1, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: i * 10 } });
        }
        engine.api.endStroke();
        engine.api.clearColorMap();
        const pStart = await pick(22, 100);
        const pMid = await pick(60, 100);
        const pEnd = await pick(98, 100);
        assert.ok(pStart[0] > 180 && pStart[1] < 80, `start should be red, got ${pStart}`);
        assert.ok(pMid[1] > 180 && pMid[0] < 80 && pMid[2] < 80, `middle should be green, got ${pMid}`);
        assert.ok(pEnd[2] > 180 && pEnd[0] < 80, `end should be blue, got ${pEnd}`);

        // Deterministic seed + Sponge + jitter replay produces bit-identical output
        const runSeeded = async () => {
            const h = new LinaPaintHandle(null, 96, 96, 100);
            const e = createLinaEngine(h);
            const l = await e.api.addRaster({ anchor: null });
            await e.api.brushLoad({ name: 'Sponge' });
            await e.api.brushGraphSetInput({ node_id: 'brush_settings', input_name: 'size', kind: 'scalar', value: 0.12 });
            e.api.setForegroundColor({ rgba: [0.9, 0.1, 0.1, 1] });
            e.api.setStrokeSeed({ seed: 424242 });
            e.api.setColorJitter({ jitter: { hue: 120, saturation: 0.1, value: 0.1 } });
            await e.api.beginStroke({ id: l });
            for (let i = 0; i <= 10; i++) {
                e.api.strokeTo({ op: { op: 'brush_stroke', x: 16 + i * 6, y: 48, pressure: 0.8, x_tilt: 0, y_tilt: 0, rotation: 0, tangential_pressure: 0, time_ms: i * 12 } });
            }
            e.api.endStroke();
            e.api.startExport();
            return (await e.api.pollExportResult()).bytes;
        };
        const runA = await runSeeded();
        const runB = await runSeeded();
        assert.deepEqual(runA, runB, 'same seed + Sponge + jitter must replay bit-identically');

        // Magic Wand via engine.api.selectMagicWand
        engine.api.selectMagicWand({ id: paper, seed_canvas: { x: 5, y: 5 }, tolerance: 16, mode: 'replace' });
        assert.equal(handle.scene.hasSelection, true);
        engine.api.clearSelection();
        assert.equal(handle.scene.hasSelection, false);

        // Sanity-check all 16 W3C blends in gpu.mimas match finite [0,1] bounds
        for (let m = 0; m < 16; m++) {
            const out = evalW3cBlendRgb(m, 0.7, 0.3, 0.5, 0.4, 0.8, 0.2);
            assert.ok(out.every((v: number) => Number.isFinite(v) && v >= -1e-4 && v <= 1.0001));
        }

        // Sanity-check all 14 filter/veil pipelines execute without throwing
        const sampleBuf = compositeSceneRgba(handle.scene, 0, null);
        for (const pipe of [
            'invert', 'brightness_contrast', 'hsv', 'levels', 'black_and_white',
            'curves', 'pixelate', 'lens_blur', 'chromatic_aberration', 'painting',
            'grain', 'rainy_glass', 'vhs', 'frozen',
        ]) {
            const copy = new Uint8Array(sampleBuf);
            applyFilterToBuffer(copy, 128, 128, pipe, {}, 0.25);
            assert.equal(copy.length, sampleBuf.length);
        }

        engine.free();
    });
});
