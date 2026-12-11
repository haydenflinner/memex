#!/usr/bin/env node
// Engine-level edit-to-first-output measurement for a Nina control law.
//
// Scope: replacing the control-law source and calling the same wasm host APIs
// a Nina game session uses, then reading the first frame's output primitive.
// This is not keystroke-to-pixel time: it excludes the editor, debounce,
// document sync, tape replay, browser compositing and actual pixels. Those
// exclusions are deliberate and recorded in the output.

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
    console.error('usage: node tools/wpilibbench/nina-edit-bench.mjs [--trials 40] [--out PATH] [--raw PATH]');
    process.exit(2);
}
function argValue(args, name) {
    const i = args.indexOf(name);
    return i < 0 ? null : args[i + 1];
}
const args = process.argv.slice(2);
if (args.includes('--help') || args.includes('-h')) usage();
const trials = Number(argValue(args, '--trials') ?? 40);
if (!Number.isInteger(trials) || trials < 4) throw new Error('--trials must be an integer >= 4');
const stamp = new Date().toISOString().replace(/[:.]/g, '-');
const outPath = path.resolve(argValue(args, '--out') ?? path.join(here, 'results', `nina-edit-${stamp}.json`));
const rawPath = path.resolve(argValue(args, '--raw') ?? outPath.replace(/\.json$/, '.raw.ndjson'));
fs.mkdirSync(path.dirname(outPath), { recursive: true });
fs.mkdirSync(path.dirname(rawPath), { recursive: true });

function sourceFor(kp, bias) {
    return `use game;
struct W { x: float, v: float, u: float, n: int }
fn init() -> W { W { x = 0.0, v = 0.0, u = 0.0, n = 0 } }
fn clamp(v: float, lo: float, hi: float) -> float { if v < lo { lo } else if v > hi { hi } else { v } }
fn tick(w: W, inp: Input, _evs: [Ev]) -> W {
  let dt = inp.dt.to(1s);
  let target = if inp.pads.len() > 0 { inp.pads[0].lx } else { 0.0 };
  let err = target - w.x;
  w.u = clamp(${kp.toFixed(2)} * err + ${bias.toFixed(2)}, -1.0, 1.0);
  w.v += (4.0 * w.u - 1.2 * w.v) * dt;
  w.x += w.v * dt;
  w.n += 1;
  w
}
fn draw(w: W) {
  game::text(100.0px, 100.0px, "kp ${kp.toFixed(2)} bias ${bias.toFixed(2)}", 20.0px, "#fff");
  game::rect(100.0px, 120.0px, (w.u + 1.0) * 100.0px, 12.0px, "#0f8", "", 0.0px);
}
`;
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
    return Object.fromEntries(Object.entries(obj).map(([k, v]) => [k, typeof v === 'number' ? Number(v.toFixed(4)) : v]));
}
const input = JSON.stringify({
    held: [],
    mouseX: 0,
    mouseY: 0,
    mouseDown: false,
    dt: 0.02,
    pads: [{ lx: 0.65, ly: 0, rx: 0, ry: 0, lt: 0, rt: 0, buttons: [] }],
    events: [],
});

async function main() {
    const { initSync, PageHandle } = await import(pathToFileURL(path.join(wasmDir, 'literate_wasm.js')).href);
    const wasmBytes = fs.readFileSync(path.join(wasmDir, 'literate_wasm_bg.wasm'));
    initSync({ module: wasmBytes });
    const page = PageHandle.bare();

    const rows = [];
    const variants = [
        [2.8, 0.1],
        [4.2, 0.2],
    ];
    // Warm both variants so the measurement is steady-state recompilation,
    // not first-load module/setup cost.
    for (const [kp, bias] of variants) {
        page.gameStartAt(0, sourceFor(kp, bias), null);
        JSON.parse(page.gameFrameAt(0, input, null));
    }

    for (let i = 0; i < trials; i++) {
        const [kp, bias] = variants[i % variants.length];
        const src = sourceFor(kp, bias);
        const marker = `kp ${kp.toFixed(2)} bias ${bias.toFixed(2)}`;
        const tEditApplied = performance.now();
        const startRepJson = page.gameStartAt(0, src, null);
        const tCompiled = performance.now();
        const frameJson = page.gameFrameAt(0, input, null);
        const tFirstFrame = performance.now();
        const frame = JSON.parse(frameJson);
        const text = frame.prims?.find((p) => p.kind === 'text')?.text ?? '';
        const bar = frame.prims?.find((p) => p.kind === 'rect' && typeof p.w === 'number');
        const tOutput = performance.now();
        const compileRep = JSON.parse(startRepJson);
        rows.push({
            i,
            kp,
            bias,
            compileMs: tCompiled - tEditApplied,
            firstFrameMs: tFirstFrame - tCompiled,
            parseMs: tOutput - tFirstFrame,
            editToFirstOutputMs: tOutput - tEditApplied,
            compileWarnings: compileRep.compileWarnings?.length ?? null,
            markerFound: text === marker,
            outputU: typeof bar?.w === 'number' ? bar.w / 100 - 1 : null,
            vmSteps: frame.steps,
            sourceSha256: sha256Text(src),
        });
    }

    fs.writeFileSync(rawPath, rows.map((r) => JSON.stringify(r)).join('\n') + '\n');
    const bad = rows.filter((r) => !r.markerFound || r.outputU == null).length;
    const pick = (name) => rows.map((r) => r[name]);
    const result = {
        kind: 'nina-edit-to-first-output-bench-v1',
        honesty: {
            scope: 'engine-level edit-applied-to-first-output-primitive measurement',
            notMeasured: [
                'keystrokes and editor input',
                'live-edit debounce and tape replay',
                'document CRDT replication or sync',
                'browser rendering, compositing and pixels',
                'WPILib/Systemcore or robot hardware',
            ],
            comparisonUse: 'lower bound and component measurement for Nina iteration time; not a WPILib comparison by itself',
        },
        exactCommand: ['node', ...process.argv.slice(1)].join(' '),
        at: new Date().toISOString(),
        trials,
        machine: {
            platform: os.platform(),
            release: os.release(),
            arch: os.arch(),
            cpu: os.cpus()?.[0]?.model ?? 'unknown',
            cores: os.cpus()?.length ?? null,
            node: process.version,
            totalMemBytes: os.totalmem(),
            freeMemBytes: os.freemem(),
            loadavg: os.loadavg(),
        },
        repo: {
            head: tryExec('git', ['rev-parse', 'HEAD']),
            branch: tryExec('git', ['branch', '--show-current']),
        },
        artifacts: {
            wasm: {
                path: path.relative(repo, path.join(wasmDir, 'literate_wasm_bg.wasm')),
                bytes: wasmBytes.length,
                sha256: crypto.createHash('sha256').update(wasmBytes).digest('hex'),
                profile: fs.existsSync(path.join(wasmDir, 'PROFILE')) ? fs.readFileSync(path.join(wasmDir, 'PROFILE'), 'utf8').trim() : null,
                mtime: fs.statSync(path.join(wasmDir, 'literate_wasm_bg.wasm')).mtime.toISOString(),
            },
            variants: variants.map(([kp, bias]) => ({ kp, bias, sourceSha256: sha256Text(sourceFor(kp, bias)) })),
        },
        counts: { rows: rows.length, badRows: bad },
        statsMs: {
            compile: roundStats(summarize(pick('compileMs'))),
            firstFrame: roundStats(summarize(pick('firstFrameMs'))),
            parse: roundStats(summarize(pick('parseMs'))),
            editToFirstOutput: roundStats(summarize(pick('editToFirstOutputMs'))),
        },
        rawPath: path.relative(repo, rawPath),
    };
    fs.writeFileSync(outPath, JSON.stringify(result, null, 2) + '\n');
    console.log(JSON.stringify({ out: path.relative(repo, outPath), raw: path.relative(repo, rawPath), counts: result.counts, statsMs: result.statsMs }, null, 2));
}

main().catch((e) => {
    console.error(e?.stack || e);
    process.exit(1);
});
