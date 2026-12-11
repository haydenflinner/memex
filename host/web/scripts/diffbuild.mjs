// Thin ES-module shim delegating compilation, toolchain caps, and concurrent
// native execution diffs to pure-Mimas `host/web/scripts/diffbuild.lina`
// (preserves module exports for `diffbuildBridge.mjs`, `vite.config.ts`, and
// `test/diffbuild.test.ts`).
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptsDir = dirname(fileURLToPath(import.meta.url));
const root = join(scriptsDir, '../../..');
const mimasBin =
    [join(root, 'tools/mimas'), join(root, 'host/target/debug/mimas'), join(root, 'mimas/target/debug/mimas')].find(
        (p) => existsSync(p),
    ) ?? 'mimas';
const diffbuildScript = join(scriptsDir, 'diffbuild.lina');

function findPlironRoot() {
    for (const start of [scriptsDir, process.cwd()]) {
        for (let d = resolve(start); ; ) {
            const cand = join(d, 'rustc_codegen_pliron');
            if (existsSync(join(cand, 'Cargo.toml'))) return cand;
            const parent = dirname(d);
            if (parent === d) break;
            d = parent;
        }
    }
    return join(scriptsDir, '..', '..', '..', 'rustc_codegen_pliron');
}
const plironRoot = findPlironRoot();

export const SCHEMA = 1;
export const TOOLCHAIN = process.env.DIFFBUILD_TOOLCHAIN || 'nightly-2026-10-06';
export const BACKEND_DLL =
    process.env.DIFFBUILD_BACKEND || join(plironRoot, 'target', 'debug', 'rustc_codegen_pliron.dll');
export const PLIRON_WLD =
    process.env.DIFFBUILD_WLD || join(plironRoot, 'tools', 'pliron-wasm-ld', 'target', 'release', 'pliron-wasm-ld.exe');
export const CACHE_DIR = process.env.DIFFBUILD_CACHE || join(homedir(), '.cache', 'nina-diffbuild');

export const FLAGS = {
    nostd: ['-O', '-Cpanic=abort', 'cdylib'],
    std: ['-O', '-Cpanic=abort', 'cdylib'],
    native: ['-O', '-Cpanic=abort', 'bin', '-Ccodegen-units=1'],
};

export const sha256 = (b) => createHash('sha256').update(b).digest('hex');
export const srcMode = (source) =>
    /fn\s+main\s*\(/.test(source) ? 'native' : /#!?\s*\[\s*no_std\s*\]/.test(source) ? 'nostd' : 'std';
export function descriptorOf({ rustc, backend, wld, env = '', mode, src }) {
    return { v: SCHEMA, rustc, backend, wld, env, flags: FLAGS[mode], mode, src };
}
export const buildKeyOf = (desc) => sha256(JSON.stringify(desc));

export function firstStdoutDiff(a, b) {
    const la = a.replace(/\r\n/g, '\n').replace(/\n$/, '').split('\n');
    const lb = b.replace(/\r\n/g, '\n').replace(/\n$/, '').split('\n');
    const n = Math.max(la.length, lb.length);
    for (let i = 0; i < n; i++)
        if (la[i] !== lb[i]) return { line: i + 1, llvm: la[i] ?? '', pliron: lb[i] ?? '' };
    return null;
}

export class DiffBuildError extends Error {
    constructor(msg, log) {
        super(msg);
        this.log = log;
    }
}

function runMimas(args, stdinText = null) {
    return new Promise((res, rej) => {
        const p = spawn(mimasBin, ['run', diffbuildScript, '--', ...args], {
            stdio: [stdinText !== null ? 'pipe' : 'ignore', 'pipe', 'pipe'],
        });
        let stdout = '', stderr = '';
        p.stdout.on('data', (d) => (stdout += d));
        p.stderr.on('data', (d) => (stderr += d));
        p.on('error', rej);
        p.on('exit', (code) => {
            if (code !== 0) {
                const lines = stderr.trim().split('\n');
                rej(new DiffBuildError(lines[0] || `diffbuild.lina exited ${code}`, lines.slice(1).join('\n') || stderr));
            } else {
                res(stdout.trim());
            }
        });
        if (stdinText !== null) {
            p.stdin.write(stdinText);
            p.stdin.end();
        }
    });
}

export async function toolchainCaps() {
    return JSON.parse(await runMimas(['--caps']));
}

export async function runPair(llvmPath, plironPath, timeoutMs = 20_000) {
    return JSON.parse(await runMimas(['--run-pair', llvmPath, plironPath, String(timeoutMs)]));
}

export async function compilePair({ source, mode = srcMode(source), cacheDir = CACHE_DIR } = {}) {
    const m = JSON.parse(await runMimas(['--compile-json'], JSON.stringify({ source, mode, cacheDir })));
    return {
        ...m,
        llvm: { path: m.llvm.path, bytes: m.llvm.base64 ? Buffer.from(m.llvm.base64, 'base64') : readFileSync(m.llvm.path) },
        pliron: { path: m.pliron.path, bytes: m.pliron.base64 ? Buffer.from(m.pliron.base64, 'base64') : readFileSync(m.pliron.path) },
    };
}

export function loadCached(key, cacheDir = CACHE_DIR) {
    const out = join(cacheDir, 'build', key);
    try {
        const m = JSON.parse(readFileSync(join(out, 'manifest.json'), 'utf8'));
        return {
            ...m,
            cached: true,
            llvm: { path: m.llvm.path, bytes: readFileSync(m.llvm.path) },
            pliron: { path: m.pliron.path, bytes: readFileSync(m.pliron.path) },
        };
    } catch {
        return null;
    }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) {
    const out = await runMimas(process.argv.slice(2)).catch((e) => {
        console.error(e.log ? `${e.message}\n${e.log}` : String(e));
        process.exit(1);
    });
    console.log(out);
}
