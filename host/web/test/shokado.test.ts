import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { shokadoNode } from '../scripts/shokadonode.ts';
import { bentoPrelude, extractBentoVmCalls, mergeBento, packBentoUniforms } from '../src/bentogen.ts';
import { parseChapter } from '../src/chapter.ts';

const here = dirname(fileURLToPath(import.meta.url));
const demoPath = join(here, '../lessons/gpu/gpu-shokado.memex');

describe('shokado-wasm + bentogen', () => {
    it('compiles gpu-shokado.memex Bento shader to WGSL + GLSL ES 3.00 and reflects uniforms', async () => {
        const skd = await shokadoNode();
        const cells = parseChapter(readFileSync(demoPath, 'utf8'));
        const bentoCell = cells.find((c) => c.kind === 'bento');
        assert.ok(bentoCell, 'expected a ```bento cell in gpu-shokado.memex');

        const res = skd.compile(bentoCell.text, 'gpu-shokado.bento');
        assert.equal(res.ok, true, `diagnostics: ${JSON.stringify(res.diagnostics)}`);
        assert.equal(res.entries.length, 2, 'expected vs + fs entry points');

        const vs = res.entries.find((e) => e.stage === 'vertex');
        const fs = res.entries.find((e) => e.stage === 'fragment');
        assert.ok(vs && vs.wgsl.includes('@vertex'), 'expected WGSL vertex shader');
        assert.ok(fs && fs.wgsl.includes('@fragment'), 'expected WGSL fragment shader');
        assert.ok(vs.glsl?.includes('#version 300 es'), 'expected GLSL ES 3.00 vertex shader');
        assert.ok(fs.glsl?.includes('#version 300 es'), 'expected GLSL ES 3.00 fragment shader');

        const ubo = fs.bindings.find((b) => b.kind === 'uniform');
        assert.ok(ubo, 'expected reflected Std140 uniform binding');
        const names = ubo.fields.map((f) => f.name);
        assert.deepEqual(names, ['resolution', 'time', 'speed', 'glow', 'morph', 'hue', 'pad0', 'mouse']);

        const packed = packBentoUniforms(
            ubo,
            { speed: 1.5, glow: 0.75, morph: 0.4, hue: 0.25 },
            { resolution: [520, 320], time: 2.5, frame: 10, mouse: [100, 50, 0, 0] },
        );
        const dv = new DataView(packed);
        assert.equal(dv.getFloat32(0, true), 520);
        assert.equal(dv.getFloat32(4, true), 320);
        assert.equal(dv.getFloat32(8, true), 2.5);
        assert.equal(dv.getFloat32(12, true), 1.5);
        assert.equal(dv.getFloat32(16, true), 0.75);
    });

    it('extracts literal Bento:: calls and evaluates them on Shokado checked CPU VM', async () => {
        const skd = await shokadoNode();
        const cells = parseChapter(readFileSync(demoPath, 'utf8'));
        const bentoCell = cells.find((c) => c.kind === 'bento')!;
        const codeText = cells
            .filter((c) => c.kind === 'code')
            .map((c) => c.text)
            .join('\n');

        const res = skd.compile(bentoCell.text, 'gpu-shokado.bento');
        const merged = mergeBento([{ text: bentoCell.text, res }]);
        const calls = extractBentoVmCalls(codeText, new Set(merged.functions.map((f) => f.name)));
        assert.ok(calls.length >= 6, `expected >=6 VM calls, got ${calls.length}`);

        const prelude = await bentoPrelude(merged, codeText, (s, fn, args) => skd.evalVm(s, fn, args));
        assert.ok(prelude.includes('impl Bento {'));
        assert.ok(prelude.includes('fn sd_sphere('));
        assert.ok(prelude.includes('-1.0'));
        assert.ok(prelude.includes('4.0'));
        assert.ok(!prelude.includes('VM FAULT:'), `unexpected VM fault in prelude:\n${prelude}`);
    });

    it('catches UB faults (division by zero, uninitialized read) on Shokado checked VM in WASM', async () => {
        const skd = await shokadoNode();
        const r1 = skd.evalVm('fn f(a: i32, b: i32) -> i32 { return a / b; }', 'f', [9, 0]);
        assert.equal(r1.ok, false);
        assert.match(r1.diagnostics[0]?.message ?? '', /division by zero/i);

        const r2 = skd.evalVm('fn g() -> f32 { let x: f32; return x; }', 'g', []);
        assert.equal(r2.ok, false);
        assert.match(r2.diagnostics[0]?.message ?? '', /uninitialized/i);
    });

    it('lowers Mimas compute kernel directly to Shokado IR + WGSL and runs Checked VM in WASM', async () => {
        const skd = await shokadoNode();
        const mimasSrc = `
fn classify_game(packed: u32, min_elo: u32) -> u32 {
    let w = (packed >> 2) & 4095;
    let b = (packed >> 14) & 4095;
    if w < min_elo || b < min_elo { return 4; }
    return packed & 3;
}

#[kernel(256)]
fn agg_chess(games: [u32], counts: [u32], n_games: u32, min_elo: u32, stride: u32) {
    let i: u32 = gpu_tid();
    let wins: u32 = 0;
    while i < n_games {
        if classify_game(games[i], min_elo) == 1 { wins += 1; }
        i += stride;
    }
    if wins > 0 { atomic_add(counts, 1, wins); }
}
`;
        const res = skd.lowerMimas(mimasSrc, 'chess.lina');
        assert.equal(res.ok, true, `diagnostics: ${JSON.stringify(res.diagnostics)}`);
        assert.ok(res.ir.includes('atomiciadd'), 'expected Shokado SSA IR');
        assert.equal(res.entries.length, 1);
        assert.ok(res.entries[0].wgsl.includes('@compute @workgroup_size(256, 1, 1)'));
        assert.ok(res.entries[0].wgsl.includes('atomicAdd'));

        const vm1 = skd.evalMimasVm(mimasSrc, 'classify_game', [1241555153, 2000]);
        assert.equal(vm1.ok, true, `vm1 diags: ${JSON.stringify(vm1.diagnostics)}`);
        assert.equal(vm1.value, 1);

        const vm2 = skd.evalMimasVm(mimasSrc, 'classify_game', [839718770, 2000]);
        assert.equal(vm2.ok, true);
        assert.equal(vm2.value, 4);
    });
});
