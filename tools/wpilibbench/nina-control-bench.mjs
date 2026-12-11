#!/usr/bin/env node
// Toy fixed-cadence control-loop measurement through Nina's wasm game host.
//
// This is deliberately a host-level microbenchmark, not a robot benchmark:
// Node supplies a due-time schedule and a scripted pad input, Nina compiles and
// steps a Mimas control law, the returned draw primitive is the output intent,
// and the harness journal is memory-resident until the final JSON write.
// No pixels are rendered and no CRDT, network, motor controller, watchdog,
// Driver Station, or real sensor is in the measured path.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '../..');
const wasmDir = path.join(repo, 'host/wasm/pkg');

function usage() {
    console.error(`usage: node tools/wpilibbench/nina-control-bench.mjs [--hz 50] [--steps 1000] [--warmup 100] [--seed 12648430] [--out PATH] [--raw PATH]\n\nRuns a real-time fixed-cadence host harness. Defaults write timestamped files under tools/wpilibbench/results/.`);
    process.exit(2);
}

function argValue(args, name) {
    const i = args.indexOf(name);
    if (i < 0) return null;
    if (i + 1 >= args.length) usage();
    return args[i + 1];
}

const args = process.argv.slice(2);
if (args.includes('--help') || args.includes('-h')) usage();
const hz = Number(argValue(args, '--hz') ?? 50);
const steps = Number(argValue(args, '--steps') ?? 1000);
const warmup = Number(argValue(args, '--warmup') ?? 100);
const seed = Number(argValue(args, '--seed') ?? 12648430) >>> 0;
if (!Number.isFinite(hz) || hz <= 0 || hz > 1000) throw new Error('--hz must be in (0, 1000]');
if (!Number.isInteger(steps) || steps < 10) throw new Error('--steps must be an integer >= 10');
if (!Number.isInteger(warmup) || warmup < 0) throw new Error('--warmup must be an integer >= 0');

const stamp = new Date().toISOString().replace(/[:.]/g, '-');
const defaultOut = path.join(here, 'results', `nina-control-${stamp}.json`);
const outPath = path.resolve(argValue(args, '--out') ?? defaultOut);
const rawPath = path.resolve(argValue(args, '--raw') ?? outPath.replace(/\.json$/, '.raw.ndjson'));
fs.mkdirSync(path.dirname(outPath), { recursive: true });
fs.mkdirSync(path.dirname(rawPath), { recursive: true });

const controlSource = `use game;
struct W { x: float, v: float, i: float, u: float, n: int }
fn init() -> W { W { x = 0.0, v = 0.0, i = 0.0, u = 0.0, n = 0 } }
fn clamp(v: float, lo: float, hi: float) -> float { if v < lo { lo } else if v > hi { hi } else { v } }
fn tick(w: W, inp: Input, _evs: [Ev]) -> W {
  let dt = inp.dt.to(1s);
  let target = if inp.pads.len() > 0 { inp.pads[0].lx } else { 0.0 };
  let err = target - w.x;
  w.i += err * dt;
  w.u = clamp(2.8 * err + 0.35 * w.i, -1.0, 1.0);
  w.v += (4.0 * w.u - 1.2 * w.v) * dt;
  w.x += w.v * dt;
  w.n += 1;
  w
}
fn draw(w: W) {
  game::rect(100.0px, 100.0px, 200.0px, 12.0px, "#223", "", 0.0px);
  game::rect(100.0px, 100.0px, (w.u + 1.0) * 100.0px, 12.0px, "#0f8", "", 0.0px);
}
`;

function sha256Bytes(bytes) {
    return crypto.createHash('sha256').update(bytes).digest('hex');
}
function sha256Text(text) {
    return crypto.createHash('sha256').update(text, 'utf8').digest('hex');
}
function tryExec(file, args) {
    try {
        return execFileSync(file, args, { cwd: repo, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
    } catch {
        return null;
    }
}
function percentile(sorted, p) {
    if (!sorted.length) return null;
    return sorted[Math.max(0, Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1))];
}
function summarize(values) {
    const a = values.filter((v) => Number.isFinite(v)).slice().sort((x, y) => x - y);
    if (!a.length) return { n: 0 };
    const sum = a.reduce((x, y) => x + y, 0);
    return {
        n: a.length,
        min: a[0],
        mean: sum / a.length,
        median: percentile(a, 50),
        p95: percentile(a, 95),
        p99: percentile(a, 99),
        max: a[a.length - 1],
    };
}
function roundStats(obj) {
    const out = {};
    for (const [k, v] of Object.entries(obj)) {
        out[k] = typeof v === 'number' ? Number(v.toFixed(4)) : v;
    }
    return out;
}
function sleep(ms) {
    if (ms <= 0) return Promise.resolve();
    return new Promise((resolve) => setTimeout(resolve, ms));
}

function xorshift32(state) {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return state >>> 0;
}

function targetAt(i, random01) {
    // A square-wave reference with a tiny deterministic dither. The tape is
    // reproducible from the seed; the noise is input data, not control entropy.
    const phase = Math.floor((i / hz) / 2.5) % 2;
    const square = phase ? -0.65 : 0.65;
    return square + (random01() - 0.5) * 0.04;
}

function inputFor(target) {
    return {
        held: [],
        mouseX: 0,
        mouseY: 0,
        mouseDown: false,
        dt: 1 / hz,
        pads: [{ lx: target, ly: 0, rx: 0, ry: 0, lt: 0, rt: 0, buttons: [] }],
        events: [],
    };
}

function machine() {
    let swap = null;
    try {
        swap = execFileSync('sysctl', ['-n', 'vm.swapusage'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
    } catch {}
    return {
        platform: os.platform(),
        release: os.release(),
        arch: os.arch(),
        cpu: os.cpus()?.[0]?.model ?? 'unknown',
        cores: os.cpus()?.length ?? null,
        node: process.version,
        totalMemBytes: os.totalmem(),
        freeMemBytesAtStart: os.freemem(),
        loadavgAtStart: os.loadavg(),
        swap,
    };
}

async function main() {
    if (!fs.existsSync(path.join(wasmDir, 'literate_wasm.js'))) {
        throw new Error(`missing ${path.join(wasmDir, 'literate_wasm.js')}; run ./setup-worktree.sh --pkgs first`);
    }
    const wasmJsUrl = pathToFileURL(path.join(wasmDir, 'literate_wasm.js')).href;
    const { initSync, PageHandle } = await import(wasmJsUrl);
    const wasmBytes = fs.readFileSync(path.join(wasmDir, 'literate_wasm_bg.wasm'));
    initSync({ module: wasmBytes });

    const page = PageHandle.bare();
    const compileStarted = performance.now();
    const compileRep = JSON.parse(page.gameStartAt(0, controlSource, null));
    const compileMs = performance.now() - compileStarted;

    let rngState = seed || 1;
    const random01 = () => {
        rngState = xorshift32(rngState);
        return rngState / 0x100000000;
    };

    const periodMs = 1000 / hz;
    const inputShapeCheck = inputFor(0);
    for (let i = 0; i < warmup; i++) {
        const repJson = page.gameFrameAt(0, JSON.stringify(inputShapeCheck), null);
        const rep = JSON.parse(repJson);
        if (rep.error) throw new Error(`warmup control fault: ${rep.error}`);
    }

    const rows = [];
    const rawLines = [];
    const machineStart = machine();
    const startedWall = new Date().toISOString();
    const tRunStart = performance.now();
    const baseDue = tRunStart + 50;
    let previousInputAt = null;

    for (let i = 0; i < steps; i++) {
        const due = baseDue + i * periodMs;
        await sleep(due - performance.now());

        const tInput = performance.now();
        const target = targetAt(i, random01);
        const input = inputFor(target);
        const tPrepared = performance.now();
        const inputJson = JSON.stringify(input);
        const tSerialized = performance.now();
        const repJson = page.gameFrameAt(0, inputJson, null);
        const tEvaluated = performance.now();
        const rep = JSON.parse(repJson);
        if (rep.error) throw new Error(`control fault at step ${i}: ${rep.error}`);
        const bar = rep.prims?.find((p) => p.kind === 'rect' && p.fill?.[1] === 255 && p.fill?.[0] === 0) ?? rep.prims?.[1] ?? null;
        const outputWidthPx = typeof bar?.w === 'number' ? bar.w : null;
        const outputU = outputWidthPx == null ? null : outputWidthPx / 100 - 1;
        const tOutput = performance.now();
        const sample = Array.from(page.gameSample(0, JSON.stringify(['__w.u', '__w.x', '__w.v', '__w.n'])));
        const tSampled = performance.now();

        const intervalMs = previousInputAt == null ? null : tInput - previousInputAt;
        const row = {
            i,
            dueOffsetMs: tInput - due,
            intervalMs,
            intervalErrorMs: intervalMs == null ? null : intervalMs - periodMs,
            target,
            inputToPreparedMs: tPrepared - tInput,
            serializeMs: tSerialized - tPrepared,
            evalCallMs: tEvaluated - tSerialized,
            parseMs: tOutput - tEvaluated,
            sampleMs: tSampled - tOutput,
            inputToEvalEndMs: tEvaluated - tInput,
            inputToOutputIntentMs: tOutput - tInput,
            outputU,
            sampledU: sample[0],
            sampledX: sample[1],
            sampledV: sample[2],
            sampledN: sample[3],
            vmSteps: rep.steps,
        };
        const line = JSON.stringify(row);
        rawLines.push(line);
        rows.push(row);
        const tJournaled = performance.now();
        row.inputToJournalMs = tJournaled - tInput;
        row.journalWriteMs = tJournaled - tSampled;
        row.completedAfterNextDue = tJournaled > due + periodMs;
        // The first serialized line cannot contain its own completion time.
        // Replace it after the measured write so the raw artifact is complete.
        rawLines[rawLines.length - 1] = JSON.stringify(row);
        previousInputAt = tInput;
    }

    const tRunEnd = performance.now();
    const endedWall = new Date().toISOString();
    fs.writeFileSync(rawPath, rawLines.join('\n') + '\n');

    const pick = (name) => rows.map((r) => r[name]).filter((v) => typeof v === 'number' && Number.isFinite(v));
    const intervalErrors = rows.map((r) => r.intervalErrorMs).filter((v) => typeof v === 'number' && Number.isFinite(v));
    const absIntervalErrors = intervalErrors.map(Math.abs);
    const completedAfterNextDue = rows.filter((r) => r.completedAfterNextDue).length;
    const outputErrors = rows.filter((r) => r.outputU == null || !Number.isFinite(r.outputU)).length;
    const sampledMismatch = rows.filter((r) => r.outputU != null && Number.isFinite(r.sampledU) && Math.abs(r.outputU - r.sampledU) > 0.01).length;

    const result = {
        kind: 'nina-control-loop-bench-v1',
        honesty: {
            scope: 'toy host-level microbenchmark',
            notMeasured: [
                'browser rendering or pixels',
                'document/CRDT writes or sync',
                'WPILib/Systemcore hardware',
                'motor controllers, watchdogs, Driver Station, FMS, sensors or actuators',
            ],
            comparisonUse: 'baseline for a future same-plant same-input-tape comparison; not evidence that Nina robot control is currently better',
        },
        exactCommand: ['node', ...process.argv.slice(1)].join(' '),
        startedWall,
        endedWall,
        runWallSeconds: (tRunEnd - tRunStart) / 1000,
        config: { hz, steps, warmup, seed, periodMs, scheduling: 'absolute due times through Node setTimeout; no busy wait' },
        machine: {
            ...machineStart,
            freeMemBytesAtEnd: os.freemem(),
            loadavgAtEnd: os.loadavg(),
        },
        repo: {
            head: tryExec('git', ['rev-parse', 'HEAD']),
            branch: tryExec('git', ['branch', '--show-current']),
            dirty: tryExec('git', ['status', '--porcelain']) !== '',
        },
        artifacts: {
            wasm: {
                path: path.relative(repo, path.join(wasmDir, 'literate_wasm_bg.wasm')),
                bytes: wasmBytes.length,
                sha256: sha256Bytes(wasmBytes),
                profile: fs.existsSync(path.join(wasmDir, 'PROFILE')) ? fs.readFileSync(path.join(wasmDir, 'PROFILE'), 'utf8').trim() : null,
                mtime: fs.statSync(path.join(wasmDir, 'literate_wasm_bg.wasm')).mtime.toISOString(),
                note: 'generated package is untracked; compare this hash when reproducing',
            },
            controlLaw: {
                sha256: sha256Text(controlSource),
                source: controlSource,
            },
        },
        compileMs,
        warmupFrames: warmup,
        rawPath: path.relative(repo, rawPath),
        counts: {
            rows: rows.length,
            outputErrors,
            sampledOutputMismatchOver0p01: sampledMismatch,
            completedAfterNextDue,
        },
        statsMs: {
            dueOffset: roundStats(summarize(pick('dueOffsetMs'))),
            intervalErrorSigned: roundStats(summarize(intervalErrors)),
            intervalErrorAbs: roundStats(summarize(absIntervalErrors)),
            evalCall: roundStats(summarize(pick('evalCallMs'))),
            inputToEvalEnd: roundStats(summarize(pick('inputToEvalEndMs'))),
            inputToOutputIntent: roundStats(summarize(pick('inputToOutputIntentMs'))),
            inputToJournal: roundStats(summarize(pick('inputToJournalMs'))),
            journalWrite: roundStats(summarize(pick('journalWriteMs'))),
            sample: roundStats(summarize(pick('sampleMs'))),
        },
        finalState: rows.at(-1),
    };
    fs.writeFileSync(outPath, JSON.stringify(result, null, 2) + '\n');
    console.log(JSON.stringify({ out: path.relative(repo, outPath), raw: path.relative(repo, rawPath), counts: result.counts, statsMs: result.statsMs, compileMs: Number(compileMs.toFixed(3)), runWallSeconds: Number(result.runWallSeconds.toFixed(3)) }, null, 2));
}

main().catch((e) => {
    console.error(e?.stack || e);
    process.exit(1);
});
