#!/usr/bin/env node
// Eject a Nina machine-replication page (.memex) into a ready-to-run
// NixOS replication bundle: flake.nix, disko-layout.nix, replicate.sh,
// and fleet-manifest.json.
//
// All validation and synthesis happen inside Nina's own Mimas runtime
// (host/wasm/pkg/literate_wasm.js). This script is a thin projector:
// it runs the page's checks, refuses to eject on any validation error,
// and writes the computed strings to --out <dir>.
//
// Usage:
//   node scripts/machine-eject.mjs --out /tmp/nina-fleet
//   node scripts/machine-eject.mjs --page lessons/machines/fleet.memex --out /tmp/nina-fleet
import { chmodSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter } from '../src/chapter.ts';
import { assembleSource } from '../src/assemble.ts';
import { litResolver, ownSource, web } from './pagesrc.ts';

function parseArgs(argv) {
    let page = join(web, 'lessons/machines/fleet.memex');
    let out = '';
    let jsonOnly = false;
    for (let i = 0; i < argv.length; i++) {
        const a = argv[i];
        if (a === '--page' && argv[i + 1]) {
            page = resolve(argv[++i]);
        } else if (a === '--out' && argv[i + 1]) {
            out = resolve(argv[++i]);
        } else if (a === '--json') {
            jsonOnly = true;
        } else if (a === '-h' || a === '--help') {
            console.log(
                'Usage: node scripts/machine-eject.mjs [--page FILE.memex] --out DIR [--json]',
            );
            process.exit(0);
        } else {
            throw new Error(`Unknown argument: ${a}`);
        }
    }
    if (!out && !jsonOnly) {
        throw new Error('Missing required --out DIR (or pass --json to print manifest)');
    }
    return { page, out, jsonOnly };
}

function unquoteMimasStr(v) {
    if (typeof v !== 'string') return '';
    // liveDrawsSource env values are Mimas display strings (quoted if string).
    if (v.length >= 2 && v.startsWith('"') && v.endsWith('"')) {
        try {
            return JSON.parse(v);
        } catch {
            return v.slice(1, -1);
        }
    }
    return v;
}

const { page, out, jsonOnly } = parseArgs(process.argv.slice(2));

await init({
    module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')),
});

const raw = readFileSync(page, 'utf8');
const cells = parseChapter(raw);
const { src, missing } = assembleSource(
    cells,
    ownSource(cells),
    litResolver([dirname(page)]),
);
if (missing.length) {
    console.error(`Missing imports while assembling ${page}: ${missing.join(', ')}`);
    process.exit(1);
}

const handle = new PageHandle();
const checkReport = JSON.parse(handle.runChecksSource(src));
if (checkReport.compileError) {
    console.error(`Mimas compile error:\n${checkReport.compileError}`);
    process.exit(1);
}
const results = checkReport.results ?? [];
const failed = results.filter((c) => !c.ok);
if (failed.length) {
    console.error(`Refusing to eject: ${failed.length} check(s) failed:`);
    for (const c of failed) {
        console.error(`  - ${c.label ?? c.expr ?? 'check'}: ${c.detail ?? 'failed'}`);
    }
    process.exit(1);
}

const live = JSON.parse(handle.liveDrawsSource(src, undefined, undefined, true));
if (live.compileError) {
    console.error(`Mimas eval error:\n${live.compileError}`);
    process.exit(1);
}
const env = live.env ?? {};
const flakeNix = unquoteMimasStr(env.flake_nix);
const diskoNix = unquoteMimasStr(env.disko_layout_nix);
const replicateSh = unquoteMimasStr(env.replicate_sh);
const manifestJson = unquoteMimasStr(env.fleet_manifest_json);
const verdictTxt = unquoteMimasStr(env.verdict_txt);

if (!flakeNix || !diskoNix || !replicateSh || !manifestJson) {
    console.error(
        'Page did not define expected bindings: flake_nix, disko_layout_nix, replicate_sh, fleet_manifest_json',
    );
    process.exit(1);
}

const manifest = JSON.parse(manifestJson);
if (!manifest.valid) {
    console.error(`Refusing to eject invalid fleet plan: ${verdictTxt}`);
    process.exit(1);
}

if (jsonOnly) {
    process.stdout.write(JSON.stringify(manifest, null, 2) + '\n');
    process.exit(0);
}

mkdirSync(out, { recursive: true });
writeFileSync(join(out, 'flake.nix'), flakeNix, 'utf8');
writeFileSync(join(out, 'disko-layout.nix'), diskoNix, 'utf8');
writeFileSync(join(out, 'replicate.sh'), replicateSh, 'utf8');
chmodSync(join(out, 'replicate.sh'), 0o755);
writeFileSync(join(out, 'fleet-manifest.json'), JSON.stringify(manifest, null, 2) + '\n', 'utf8');

console.log(`Ejected ${manifest.fleetName} (${manifest.hosts.length} hosts) -> ${out}`);
console.log(`  verdict: ${verdictTxt}`);
console.log(`  files:   flake.nix, disko-layout.nix, replicate.sh, fleet-manifest.json`);
console.log(`  try:     bash ${join(out, 'replicate.sh')} --dry-run status`);
