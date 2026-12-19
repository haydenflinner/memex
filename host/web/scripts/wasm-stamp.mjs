#!/usr/bin/env node
// Thin compatibility shim over the pure-Mimas build-graph engine
// (`tools/build-graph.lina` via `tools/nina bg`).
//
//   node scripts/wasm-stamp.mjs --digest            # print the digest of the sources here
//   node scripts/wasm-stamp.mjs --crate-digest DIR  # print one crate closure digest
//   node scripts/wasm-stamp.mjs <pkgdir>...         # write <pkgdir>/SOURCES (after a build)
//   node scripts/wasm-stamp.mjs --adopt <canon> <pkgdir>...
//   node scripts/wasm-stamp.mjs --adopt-crate <canon> <crate-rel> <pkgdir>
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, statSync, writeFileSync, existsSync } from 'node:fs';
import { join, dirname, resolve, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const REPO_ROOT = resolve(WEB, '../..');
const NINA_BIN = join(REPO_ROOT, 'tools/nina');

function ninaBgJson(args) {
    const cmd = process.platform === 'win32' ? 'sh' : NINA_BIN;
    const argv = process.platform === 'win32' ? [NINA_BIN, 'bg', ...args] : ['bg', ...args];
    const out = execFileSync(cmd, argv, {
        cwd: REPO_ROOT,
        encoding: 'utf8',
        maxBuffer: 32 * 1024 * 1024,
    });
    return JSON.parse(out);
}

function repoRootForWeb(web) {
    return resolve(web, '../..');
}

function hashFilesRaw(files, labelBase) {
    const h = createHash('sha256');
    const uniq = new Map();
    for (const p of files) {
        const abs = resolve(p);
        if (!existsSync(abs)) continue;
        const rel = relative(labelBase, abs).split('\\').join('/');
        if (!uniq.has(rel)) uniq.set(rel, abs);
    }
    const sorted = [...uniq.entries()].sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
    for (const [rel, abs] of sorted) {
        h.update(rel);
        h.update('\0');
        h.update(readFileSync(abs));
        h.update('\0');
    }
    return h.digest('hex');
}

export function crateDirs(web = WEB) {
    const root = repoRootForWeb(web);
    return ninaBgJson(['crate-closure', '--root', root, '--rs-only', join(web, '../wasm')]).crates;
}

export function sourceFiles(web = WEB) {
    const root = repoRootForWeb(web);
    return ninaBgJson(['crate-closure', '--root', root, '--rs-only', join(web, '../wasm')]).files;
}

export function sourceDigest(web = WEB) {
    return hashFilesRaw(sourceFiles(web), web);
}

export function newestSource(web = WEB) {
    let best = 0;
    for (const p of sourceFiles(web)) best = Math.max(best, statSync(p).mtimeMs);
    return best;
}

export function crateClosureFiles(crateDir, web = WEB) {
    const root = repoRootForWeb(web);
    return ninaBgJson(['crate-closure', '--root', root, resolve(crateDir)]).files;
}

export function crateClosureCrates(crateDir, web = WEB) {
    const root = repoRootForWeb(web);
    return ninaBgJson(['crate-closure', '--root', root, '--no-ws-meta', resolve(crateDir)]).crates;
}

export function crateDigest(crateDir, web = WEB) {
    return hashFilesRaw(crateClosureFiles(crateDir, web), web);
}

export function readStamp(pkgDir) {
    try {
        return readFileSync(join(pkgDir, 'SOURCES'), 'utf8').trim() || null;
    } catch {
        return null;
    }
}

export function readArtifactManifest(pkgDir) {
    try {
        return JSON.parse(readFileSync(join(pkgDir, 'ARTIFACT.json'), 'utf8'));
    } catch {
        return null;
    }
}

const writeStamp = (pkgDir, digest) => writeFileSync(join(pkgDir, 'SOURCES'), digest + '\n');

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
    const args = process.argv.slice(2);
    if (args[0] === '--digest') {
        console.log(sourceDigest());
    } else if (args[0] === '--crate-digest') {
        console.log(crateDigest(resolve(args[1])));
    } else if (args[0] === '--adopt-crate') {
        const canon = resolve(args[1]);
        const crateRel = args[2];
        const pkg = resolve(args[3]);
        const wasm = readdirSync(pkg).find((f) => f.endsWith('.wasm'));
        if (!wasm || readStamp(pkg)) {
            console.log(`wasm stamp ${pkg}: ${wasm ? 'already stamped' : 'no wasm'}, left alone`);
        } else {
            const canonWasm = join(canon, relative(resolve(WEB, '../..'), resolve(join(pkg, wasm))));
            let built = 0;
            try {
                built = statSync(canonWasm).mtimeMs;
            } catch {
                built = 0;
            }
            const canonCrate = join(canon, crateRel);
            const canonWeb = join(canon, 'host/web');
            const newest = crateClosureFiles(canonCrate, canonWeb).reduce(
                (best, f) => Math.max(best, statSync(f).mtimeMs),
                0,
            );
            if (!built || built < newest) {
                console.log(`wasm stamp ${pkg}: canonical package predates its sources, left unstamped`);
            } else {
                writeStamp(pkg, crateDigest(canonCrate, canonWeb));
                console.log(`wasm stamp ${pkg}: stamped from the canonical sources`);
            }
        }
    } else if (args[0] === '--adopt') {
        const canon = resolve(args[1]);
        const canonWeb = join(canon, 'host/web');
        let digest = null;
        for (const pkg of args.slice(2)) {
            const wasm = join(pkg, 'literate_wasm_bg.wasm');
            if (!existsSync(wasm) || readStamp(pkg)) continue;
            const canonWasm = join(canon, relative(resolve(WEB, '../..'), resolve(wasm)));
            let built;
            try {
                built = statSync(canonWasm).mtimeMs;
            } catch {
                continue;
            }
            if (built < newestSource(canonWeb)) {
                console.log(`wasm stamp ${pkg}: canonical package predates its sources, left unstamped`);
                continue;
            }
            digest ??= sourceDigest(canonWeb);
            writeStamp(pkg, digest);
            console.log(`wasm stamp ${pkg}: stamped from the canonical sources`);
        }
    } else if (args.length) {
        const digest = sourceDigest();
        for (const pkg of args) writeStamp(pkg, digest);
    } else {
        console.error('usage: wasm-stamp.mjs --digest | --crate-digest <dir> | <pkgdir>... | --adopt <canon> <pkgdir>...');
        process.exit(2);
    }
}
