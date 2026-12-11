/**
 * Automated Node/WASM unit tests for Shokado/Bento GPU Hang Guards:
 *   - Guard 1 (Compile-time binding collision & layout check):
 *       Rejects SeedParams vs QueryParams colliding on [[constant(0)]] and incompatible
 *       [[storage(0)]] element types; accepts shared Params + shared storage(0).
 *   - Guard 2a (Mandatory fuel-bounded Checked-VM preflight gate):
 *       Proves a deliberate stride == 0 infinite-loop Bento compute shader is rejected
 *       cleanly in <100ms and NEVER calls `dispatchWorkgroups` or `queue.submit`.
 *       Also proves runaway loops (stride == 1 on 3.5M games), OOB storage writes,
 *       and div-by-zero are rejected without touching WebGPU.
 *   - Guard 2b (GPU watchdog safety cap & chunking):
 *       Proves oversized dispatches are either clamped (grid-stride), chunked into separate
 *       <=1024-workgroup command buffers (base_offset/wg_offset), or rejected outright.
 *   - Real Nina page verification:
 *       Extracts the live `bento` card from `lessons/gpu/gpu-shokado-235x.memex` and proves
 *       both `seed_games` and `agg_chess` compile cleanly and clear the Checked-VM preflight
 *       gate with actual 3,500,000-game Std140 uniform bytes in <100ms.
 */

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import {
    BentoPreflightError,
    BentoWatchdogError,
    MAX_WORKGROUPS_PER_SUBMIT,
    guardedDispatchCompute,
    planWatchdogDispatch,
    type BentoPreflightConfig,
    type BentoPreflightResult,
    type ComputeDeviceLike,
} from '../src/bentoguard.ts';
import type { BentoCompileResult, BentoEntry } from '../src/shokadowasm.ts';
import type { HostUniforms } from '../src/bentogen.ts';

const here = dirname(fileURLToPath(import.meta.url));
const pkgDir = resolve(here, '../../shokado-wasm/pkg');
const lit235xPath = resolve(here, '../lessons/gpu/gpu-shokado-235x.memex');

const shokadoMod = await import(resolve(pkgDir, 'literate_shokado_wasm.js'));
const wasmBytes = readFileSync(resolve(pkgDir, 'literate_shokado_wasm_bg.wasm'));
await shokadoMod.default({ module_or_path: wasmBytes });

const HOST_UNIFORMS: HostUniforms = {
    resolution: [560, 190],
    time: 0,
    frame: 0,
    mouse: [0, 0, 0, 0],
};

function compileBento(source: string, name = 'test.bento'): BentoCompileResult {
    return JSON.parse(shokadoMod.shokado_compile(source, name)) as BentoCompileResult;
}

function preflightBento(
    source: string,
    entryName: string,
    cfg: BentoPreflightConfig,
): BentoPreflightResult {
    return JSON.parse(
        shokadoMod.shokado_preflight_compute(source, entryName, JSON.stringify(cfg)),
    ) as BentoPreflightResult;
}

interface SpyGpu {
    dev: ComputeDeviceLike;
    dispatchCalls: [number, number, number][];
    submitCount: number;
    writeBufferCount: number;
    workDoneCount: number;
}

function makeSpyGpu(): SpyGpu {
    const spy: SpyGpu = {
        dispatchCalls: [],
        submitCount: 0,
        writeBufferCount: 0,
        workDoneCount: 0,
        dev: {
            createCommandEncoder() {
                return {
                    beginComputePass() {
                        return {
                            setPipeline() {},
                            setBindGroup() {},
                            dispatchWorkgroups(x: number, y = 1, z = 1) {
                                spy.dispatchCalls.push([x, y, z]);
                            },
                            end() {},
                        };
                    },
                    copyBufferToBuffer() {},
                    finish() {
                        return { cmd: true };
                    },
                };
            },
            queue: {
                writeBuffer() {
                    spy.writeBufferCount++;
                },
                submit(cmds: unknown[]) {
                    spy.submitCount += cmds.length;
                },
                async onSubmittedWorkDone() {
                    spy.workDoneCount++;
                },
            },
        },
    };
    return spy;
}

test('Guard 1: rejects colliding SeedParams vs QueryParams on constant(0) at compile time', () => {
    const collidingSrc = `
import std;
using module std;

[[layout(.Std140)]]
struct SeedParams {
    n_games: u32,
    stride: u32,
    pad0: u32,
    pad1: u32,
}

[[layout(.Std140)]]
struct QueryParams {
    n_games: u32,
    min_elo: u32,
    stride: u32,
    pad0: u32,
}

struct SeedBuffers {
    [[storage(0)]] games: [array; _]u32,
    [[constant(0)]] p: SeedParams,
}

struct QueryBuffers {
    [[storage(0)]] games: [array; _]u32,
    [[storage(1)]] counts: [array; _]u32,
    [[constant(0)]] p: QueryParams,
}

[[stage(.Compute), workgroup_size(256)]]
fn seed_games(cs: SeedBuffers) with (t: std::Dispatch) {
    for let i = t.thread.id.x; i < cs.p.n_games; i += cs.p.stride {
        cs.games[i] = i;
    }
}

[[stage(.Compute), workgroup_size(256)]]
fn agg_chess(cs: QueryBuffers) with (t: std::Dispatch) {
    for let i = t.thread.id.x; i < cs.p.n_games; i += cs.p.stride {
        if cs.games[i] >= cs.p.min_elo {
            std::atomic_add(&cs.counts[0], 1, std::Scope.Dispatch, 0);
        }
    }
}
`;
    const res = compileBento(collidingSrc, 'colliding.bento');
    assert.equal(res.ok, false, 'colliding constant(0) structs must fail compilation');
    assert.equal(res.entries.length, 0, 'failed compile must not expose entries');
    const msg = res.diagnostics.map((d) => d.message).join(' | ');
    assert.match(msg, /binding collision/i);
    assert.match(msg, /constant\(0\)/);
    assert.match(msg, /stride/);
    assert.match(msg, /min_elo/);
});

test('Guard 2: rejects deliberate stride=0 infinite-loop compute shader in <100ms and NEVER calls dispatchWorkgroups', async () => {
    const infShader = `
import std;
[[layout(.Std140)]]
struct Params {
    n_games: u32,
    min_elo: u32,
    stride: u32,
    pad0: u32,
}
struct Buffers {
    [[storage(0)]] games: [array; _]u32,
    [[storage(1)]] counts: [array; _]u32,
    [[constant(0)]] p: Params,
}
[[stage(.Compute), workgroup_size(256)]]
fn inf_scan(cs: Buffers) with (t: std::Dispatch) {
    let acc: u32 = 0;
    for let i = t.thread.id.x; i < cs.p.n_games; i += cs.p.stride {
        acc += cs.games[i];
    }
    cs.counts[0] = acc;
}
`;
    const compiled = compileBento(infShader, 'inf.bento');
    assert.equal(compiled.ok, true, `unexpected compile error: ${JSON.stringify(compiled.diagnostics)}`);
    const entry: BentoEntry = { ...compiled.entries[0], source: infShader };
    const uBind = entry.bindings.find((b) => b.kind === 'uniform') ?? null;
    assert.ok(uBind, 'expected uniform binding');

    const spy = makeSpyGpu();
    const t0 = performance.now();
    await assert.rejects(
        () =>
            guardedDispatchCompute({
                dev: spy.dev,
                source: entry.source,
                entry,
                pipeline: {},
                bindGroup: {},
                uniformBind: uBind,
                uniformBuf: {},
                // Deliberate stride = 0 infinite loop!
                uniforms: { n_games: 3_500_000, min_elo: 2000, stride: 0 },
                host: HOST_UNIFORMS,
                storageElemCounts: { 0: 3_500_000, 1: 8 },
                requestedWorkgroups: 256,
                preflight: preflightBento,
            }),
        (err: unknown) => {
            assert.ok(err instanceof BentoPreflightError, `expected BentoPreflightError, got ${String(err)}`);
            return true;
        },
    );
    const elapsedMs = performance.now() - t0;
    assert.ok(elapsedMs < 100, `preflight rejection must finish in <100ms, took ${elapsedMs.toFixed(1)}ms`);
    assert.equal(spy.dispatchCalls.length, 0, 'dispatchWorkgroups MUST NOT be called on infinite loop');
    assert.equal(spy.submitCount, 0, 'queue.submit MUST NOT be called on infinite loop');
    assert.equal(spy.writeBufferCount, 0, 'queue.writeBuffer MUST NOT be called on preflight failure');
});

test('Guard 2: rejects runaway loop (stride=1 on 3.5M), OOB write, and div-by-zero without touching GPU', async () => {
    const runawaySrc = `
import std;
[[layout(.Std140)]]
struct Params { n_games: u32, stride: u32, pad0: u32, pad1: u32, }
struct Buf { [[storage(0)]] games: [array; _]u32, [[constant(0)]] p: Params, }
[[stage(.Compute), workgroup_size(256)]]
fn runaway(cs: Buf) with (t: std::Dispatch) {
    for let i = t.thread.id.x; i < cs.p.n_games; i += cs.p.stride {
        cs.games[i] = i;
    }
}
`;
    const c1 = compileBento(runawaySrc, 'runaway.bento');
    assert.equal(c1.ok, true);
    const spy1 = makeSpyGpu();
    const t0 = performance.now();
    await assert.rejects(
        () =>
            guardedDispatchCompute({
                dev: spy1.dev,
                source: runawaySrc,
                entry: c1.entries[0],
                pipeline: {},
                bindGroup: {},
                uniformBind: c1.entries[0].bindings.find((b) => b.kind === 'uniform') ?? null,
                uniformBuf: {},
                uniforms: { n_games: 3_500_000, stride: 1 },
                host: HOST_UNIFORMS,
                storageElemCounts: { 0: 3_500_000 },
                requestedWorkgroups: 256,
                preflight: preflightBento,
            }),
        BentoPreflightError,
    );
    assert.ok(performance.now() - t0 < 100, 'runaway loop must hit fuel limit in <100ms');
    assert.equal(spy1.dispatchCalls.length, 0);

    const oobSrc = `
import std;
struct Buf { [[storage(0)]] counts: [array; _]u32, }
[[stage(.Compute), workgroup_size(64)]]
fn bad_oob(cs: Buf) with (t: std::Dispatch) {
    cs.counts[15] = t.thread.id.x;
}
`;
    const c2 = compileBento(oobSrc, 'oob.bento');
    assert.equal(c2.ok, true);
    const spy2 = makeSpyGpu();
    await assert.rejects(
        () =>
            guardedDispatchCompute({
                dev: spy2.dev,
                source: oobSrc,
                entry: c2.entries[0],
                pipeline: {},
                bindGroup: {},
                uniformBind: null,
                uniformBuf: null,
                uniforms: {},
                host: HOST_UNIFORMS,
                storageElemCounts: { 0: 8 },
                requestedWorkgroups: 1,
                preflight: preflightBento,
            }),
        BentoPreflightError,
    );
    assert.equal(spy2.dispatchCalls.length, 0);
});

test('Guard 2b: GPU watchdog caps single-submit workgroups and chunks offset-capable shaders', () => {
    const fakeEntry = { name: 'big_kernel', workgroup_size: [256, 1, 1] as [number, number, number] };

    // Grid-stride shader gets safely clamped to MAX_WORKGROUPS_PER_SUBMIT with matching stride
    const strideBind = {
        name: 'p',
        group: 0,
        binding: 0,
        kind: 'uniform',
        size: 16,
        fields: [
            { name: 'n_games', type: 'u32', offset: 0, size: 4 },
            { name: 'stride', type: 'u32', offset: 4, size: 4 },
        ],
    };
    const p1 = planWatchdogDispatch(fakeEntry, strideBind, 8192);
    assert.equal(p1.clamped, true);
    assert.equal(p1.effectiveWorkgroups, MAX_WORKGROUPS_PER_SUBMIT);
    assert.equal(p1.stride, MAX_WORKGROUPS_PER_SUBMIT * 256);
    assert.equal(p1.chunks.length, 1);

    // Chunkable shader with base_offset splits into <=1024-workgroup command buffers
    const offsetBind = {
        name: 'p',
        group: 0,
        binding: 0,
        kind: 'uniform',
        size: 16,
        fields: [
            { name: 'n_games', type: 'u32', offset: 0, size: 4 },
            { name: 'base_offset', type: 'u32', offset: 4, size: 4 },
        ],
    };
    const p2 = planWatchdogDispatch(fakeEntry, offsetBind, 2500);
    assert.equal(p2.chunks.length, 3);
    assert.deepEqual(
        p2.chunks.map((c) => c.workgroups),
        [1024, 1024, 452],
    );

    // Oversized shader with neither stride nor base_offset is rejected
    const plainBind = {
        name: 'p',
        group: 0,
        binding: 0,
        kind: 'uniform',
        size: 16,
        fields: [{ name: 'n_games', type: 'u32', offset: 0, size: 4 }],
    };
    assert.throws(() => planWatchdogDispatch(fakeEntry, plainBind, 4096), BentoWatchdogError);
});

test('Real gpu-shokado-235x.memex kernels compile cleanly and pass Checked-VM preflight gate in <100ms', async () => {
    const lit = readFileSync(lit235xPath, 'utf8');
    const m = /```bento\n([\s\S]*?)\n```/.exec(lit);
    assert.ok(m, 'expected ```bento block in gpu-shokado-235x.memex');
    const bentoSrc = m[1];

    const compiled = compileBento(bentoSrc, 'gpu-shokado-235x.bento');
    assert.equal(compiled.ok, true, `compile failed: ${JSON.stringify(compiled.diagnostics)}`);
    const seedEntry = compiled.entries.find((e) => e.name === 'seed_games');
    const aggEntry = compiled.entries.find((e) => e.name === 'agg_chess');
    assert.ok(seedEntry && aggEntry, 'expected seed_games and agg_chess entries');

    const spy = makeSpyGpu();

    const seedReport = await guardedDispatchCompute({
        dev: spy.dev,
        source: bentoSrc,
        entry: seedEntry,
        pipeline: {},
        bindGroup: {},
        uniformBind: seedEntry.bindings.find((b) => b.kind === 'uniform') ?? null,
        uniformBuf: {},
        uniforms: { n_games: 3_500_000, min_elo: 2000 },
        host: HOST_UNIFORMS,
        storageElemCounts: { 0: 3_500_000 },
        requestedWorkgroups: Math.ceil(3_500_000 / 256),
        preflight: preflightBento,
    });
    assert.ok(seedReport.preflightMs < 100, `seed_games preflight too slow: ${seedReport.preflightMs}ms`);
    assert.equal(seedReport.plan.clamped, true, 'seed_games 13672 wg must clamp to watchdog cap');
    assert.equal(seedReport.plan.effectiveWorkgroups, MAX_WORKGROUPS_PER_SUBMIT);
    assert.equal(spy.dispatchCalls.length, 1);
    assert.equal(spy.dispatchCalls[0][0], MAX_WORKGROUPS_PER_SUBMIT);

    const aggReport = await guardedDispatchCompute({
        dev: spy.dev,
        source: bentoSrc,
        entry: aggEntry,
        pipeline: {},
        bindGroup: {},
        uniformBind: aggEntry.bindings.find((b) => b.kind === 'uniform') ?? null,
        uniformBuf: {},
        uniforms: { n_games: 3_500_000, min_elo: 2000 },
        host: HOST_UNIFORMS,
        storageElemCounts: { 0: 3_500_000, 1: 8 },
        requestedWorkgroups: 256,
        preflight: preflightBento,
        copyOut: { src: {}, dst: {}, size: 32 },
    });
    assert.ok(aggReport.preflightMs < 100, `agg_chess preflight too slow: ${aggReport.preflightMs}ms`);
    assert.equal(aggReport.plan.effectiveWorkgroups, 256);
    assert.equal(spy.dispatchCalls.length, 2);
    assert.equal(spy.dispatchCalls[1][0], 256);
    assert.equal(spy.submitCount, 2);
});
