#!/usr/bin/env node
// figma-import.js: the Figma seam. It turns Figma exports into the same
// token and component data the npm import writes, and it keeps every token
// tied to its Figma variable ID, so a design change in Figma can be traced
// to the Nina kit.
//
// What it reads, all local files:
//   --ob-map F     OpenBridge's own Figma variable map (variable ID → CSS
//                  token), `script/figmavariables.json` in the Apache-2.0
//                  release commit a1f04f05. The repo keeps that file as
//                  openbridge/fixtures/figmavariables-a1f04f05.json. Real data.
//   --variables F  a Figma REST response of GET /v1/files/:key/variables/local
//   --file F       a Figma REST response of GET /v1/files/:key
// What it writes to --out (default openbridge/out, untracked):
//   figma-id-map.json      each imported token with its Figma variable ID, or null
//   figma-tokens.json      tokens per Figma mode, from --variables
//   figma-components.json  components and auto-layout metadata, from --file
//
// The one step it cannot do alone is the download. With a Figma personal
// access token in FIGMA_TOKEN and a file key:
//   node openbridge/figma-import.js --fetch --key <file key> --out <dir>
// saves the two raw responses to <dir> (the token is sent to api.figma.com
// only and is never written). Two things are outside this script: the
// variables endpoint answers only for members of a Figma Enterprise
// organization, and the licence of the OpenBridge Figma file must be
// checked before anything from it is committed. Until both are settled,
// only --ob-map runs on real data, and nothing from Figma is in the repo.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const arg = (k) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : undefined; };

const hex2 = (v) => Math.round(Math.max(0, Math.min(1, v)) * 255).toString(16).padStart(2, '0');
/// A Figma colour ({r, g, b, a} in 0..1) as `#rrggbb` or `#rrggbbaa`.
export const figmaHex = ({ r, g, b, a = 1 }) => `#${hex2(r)}${hex2(g)}${hex2(b)}${a < 1 ? hex2(a) : ''}`;

/// OpenBridge names its CSS tokens `group-name-color`; a Figma variable
/// path `Group/Name` maps to the same name when no ID map knows it.
export const tokenName = (figmaName) => figmaName.trim().toLowerCase().replace(/[/\s_]+/g, '-').replace(/-+/g, '-') + (/(-color)$/i.test(figmaName) ? '' : '-color');

/// Imported tokens joined to OpenBridge's own variable map.
export function idMap(obMap, tokenNames) {
    const byName = new Map();
    for (const [id, name] of Object.entries(obMap)) if (!byName.has(name)) byName.set(name, id);
    return Object.fromEntries(tokenNames.map((t) => [t, byName.get(t) ?? null]));
}

/// The documented shape of GET /v1/files/:key/variables/local:
/// `meta.variables[id] = { name, resolvedType, variableCollectionId,
/// valuesByMode: { modeId: colour | { type: 'VARIABLE_ALIAS', id } } }` and
/// `meta.variableCollections[id] = { modes: [{ modeId, name }], defaultModeId }`.
/// Colour variables only; an alias resolves in the same mode name, else in
/// the target collection's default mode. Names go through `obMap` by ID
/// first, then `tokenName`.
export function fromVariables(resp, obMap = {}) {
    const vars = resp?.meta?.variables ?? {}, cols = resp?.meta?.variableCollections ?? {};
    const modeName = (colId, modeId) => cols[colId]?.modes?.find((m) => m.modeId === modeId)?.name ?? modeId;
    const resolve = (id, wantMode, depth = 0) => {
        const v = vars[id];
        if (!v || depth > 16) return null;
        const col = cols[v.variableCollectionId];
        const modeId = col?.modes?.find((m) => m.name === wantMode)?.modeId ?? col?.defaultModeId ?? Object.keys(v.valuesByMode)[0];
        const val = v.valuesByMode[modeId];
        if (val?.type === 'VARIABLE_ALIAS') return resolve(val.id, wantMode, depth + 1);
        return val && typeof val.r === 'number' ? figmaHex(val) : null;
    };
    const out = {};
    for (const [id, v] of Object.entries(vars)) {
        if (v.resolvedType !== 'COLOR') continue;
        const name = obMap[id] ?? tokenName(v.name);
        for (const modeId of Object.keys(v.valuesByMode)) {
            const mode = modeName(v.variableCollectionId, modeId);
            const hex = resolve(id, mode);
            if (hex) (out[mode] ??= {})[name] = { hex, figma_id: id };
        }
    }
    return out;
}

/// Components from GET /v1/files/:key: every COMPONENT and COMPONENT_SET
/// with its size and auto-layout (direction, gap, padding), for layout
/// metadata. Geometry is not converted here.
export function fromFile(resp) {
    const out = [];
    const walk = (n, page) => {
        if (n.type === 'CANVAS') page = n.name;
        if (n.type === 'COMPONENT' || n.type === 'COMPONENT_SET') {
            const b = n.absoluteBoundingBox ?? {};
            out.push({
                id: n.id, name: n.name, type: n.type, page,
                w: b.width ?? null, h: b.height ?? null,
                layout: n.layoutMode ?? 'NONE', gap: n.itemSpacing ?? 0,
                padding: [n.paddingTop ?? 0, n.paddingRight ?? 0, n.paddingBottom ?? 0, n.paddingLeft ?? 0],
                children: (n.children ?? []).length,
            });
        }
        for (const c of n.children ?? []) walk(c, page);
    };
    walk(resp?.document ?? {}, '');
    return out;
}

async function fetchFigma(key, out) {
    const token = process.env.FIGMA_TOKEN;
    if (!token) throw new Error('set FIGMA_TOKEN to a Figma personal access token first');
    const get = async (path) => {
        const r = await fetch(`https://api.figma.com${path}`, { headers: { 'X-Figma-Token': token } });
        if (!r.ok) throw new Error(`${path}: HTTP ${r.status} ${(await r.text()).slice(0, 200)}`);
        return r.json();
    };
    mkdirSync(out, { recursive: true });
    writeFileSync(join(out, 'figma-file.json'), JSON.stringify(await get(`/v1/files/${encodeURIComponent(key)}`)));
    try {
        writeFileSync(join(out, 'figma-variables.json'), JSON.stringify(await get(`/v1/files/${encodeURIComponent(key)}/variables/local`)));
    } catch (e) {
        console.error(`variables not fetched (the endpoint needs an Enterprise seat): ${e.message}`);
    }
    console.log(`saved the raw responses in ${out}`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
    const out = arg('--out') ?? join(here, 'out');
    if (process.argv.includes('--fetch')) {
        const key = arg('--key');
        if (!key) { console.error('--fetch needs --key <figma file key>'); process.exit(2); }
        await fetchFigma(key, out);
        process.exit(0);
    }
    mkdirSync(out, { recursive: true });
    const obMap = JSON.parse(readFileSync(arg('--ob-map') ?? join(here, 'fixtures/figmavariables-a1f04f05.json'), 'utf8'));
    const imported = JSON.parse(readFileSync(join(here, 'imported.json'), 'utf8'));
    const ids = idMap(obMap, Object.keys(imported.tokens.day));
    const known = Object.values(ids).filter(Boolean).length;
    writeFileSync(join(out, 'figma-id-map.json'), JSON.stringify(ids, null, 1) + '\n');
    console.log(`figma ids: ${known} of ${Object.keys(ids).length} imported tokens appear in OpenBridge's variable map (${Object.keys(obMap).length} ids, ${new Set(Object.values(obMap)).size} names)`);
    if (arg('--variables')) {
        const t = fromVariables(JSON.parse(readFileSync(arg('--variables'), 'utf8')), obMap);
        writeFileSync(join(out, 'figma-tokens.json'), JSON.stringify(t, null, 1) + '\n');
        console.log(`figma tokens: ${Object.entries(t).map(([m, v]) => `${m} ${Object.keys(v).length}`).join(', ')}`);
    }
    if (arg('--file')) {
        const c = fromFile(JSON.parse(readFileSync(arg('--file'), 'utf8')));
        writeFileSync(join(out, 'figma-components.json'), JSON.stringify(c, null, 1) + '\n');
        console.log(`figma components: ${c.length}`);
    }
}
