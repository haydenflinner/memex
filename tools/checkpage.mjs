#!/usr/bin/env node
// checkpage — check a world page the way a browser client compiles it.
//
//   node tools/checkpage.mjs <@owner/page | page> [--port 4414] [--json]
//
// A thin's `checksrc` compiles code cards only. It does not lower `data`
// cards into column bindings (that lowering lives in tablekit.ts), and it
// cannot resolve the kits the app ships (`img`, `pic-kit`, ...), because
// they are repo files, not world pages. So a page with a table or a
// shipped kit fails on a thin with "`x` not in scope" while it passes in a
// browser. This tool closes that gap without hand-lowering:
//
//   1. read the page through a bridge (`readpage`), as a cold client gets it;
//   2. resolve each `use "name"`: the owner's world page `@owner/name` first,
//      then a shipped kit (scripts/pagesrc.ts `litResolver`), then the bare
//      name on the bridge;
//   3. assemble with the client's own `assembleSource` (tables included);
//   4. send the result to the bridge's `checksrc` and print one witness line.
//
//   5. typeset every prose card through the app's typesetter (the
//      host/typeset-wasm module, under the page's `typePrelude`) and
//      name each Typst error with its card id and line.
//
// Exit 0 when it compiles, every check passes and every prose card
// typesets, 1 otherwise, 2 on a read or bridge error. Needs node >= 23
// (it imports host/web's .ts).
//
//   node tools/checkpage.mjs --sweep [--prose-only] [--db keeper.db] [--port N]
//
// `--sweep` checks every published page: the keeper's `names` table,
// read-only, joined to `handles` for the `@owner/page` form. One line
// per page, then one line per problem. `--prose-only` skips the code
// compile (about 4 s a page on the bridge) and typesets prose alone.
// r[impl app.prose.check]
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { bridgeHeaders } from './bridge-auth.mjs';

const web = join(dirname(fileURLToPath(import.meta.url)), '..', 'host', 'web');
const { assembleSource } = await import(join(web, 'src', 'assemble.ts'));
const { parseTable } = await import(join(web, 'src', 'tablekit.ts'));
const { includeNames } = await import(join(web, 'src', 'includes.ts'));
const { litResolver } = await import(join(web, 'scripts', 'pagesrc.ts'));
const { typePrelude } = await import(join(web, 'src', 'typeprelude.ts'));
const { usesLiveEnv, envPrelude, mergeDataEnv } = await import(join(web, 'src', 'liveenv.ts'));
const { wbMarkup } = await import(join(web, 'src', 'wbcells.ts'));
const { isTriggerCard } = await import(join(web, 'src', 'triggers.ts'));
const { isTapeCard } = await import(join(web, 'src', 'cardpayload.ts'));
const { isEditTapeCard } = await import(join(web, 'src', 'edittape.ts'));

function usage(msg) {
    if (msg) console.error(`checkpage: ${msg}`);
    console.error('usage: node tools/checkpage.mjs <@owner/page | page> [--port 4414] [--json] [--prose-only]');
    console.error('       node tools/checkpage.mjs --sweep [--prose-only] [--db keeper.db] [--port 4414] [--json]');
    process.exit(2);
}

const args = process.argv.slice(2);
let page = null;
let port = 4414;
let asJson = false;
let sweep = false;
let proseOnly = false;
// the devnet keeper's database: this checkout's, else the devnet checkout's
let db = [join(web, '.devnet', 'keeper', 'keeper.db'), join(process.env.DSA_DEVNET ?? '/Users/wow/orca/workspaces/dsa/periwinkle', 'host', 'web', '.devnet', 'keeper', 'keeper.db')].find((p) => existsSync(p)) ?? join(web, '.devnet', 'keeper', 'keeper.db');
for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === '--port') port = Number(args[++i]);
    else if (a === '--json') asJson = true;
    else if (a === '--sweep') sweep = true;
    else if (a === '--prose-only') proseOnly = true;
    else if (a === '--db') db = args[++i];
    else if (a === '-h' || a === '--help') usage();
    else if (a.startsWith('-')) usage(`unknown flag ${a}`);
    else if (page === null) page = a;
    else usage(`one page at a time (got ${page} and ${a})`);
}
if (!page && !sweep) usage('name a page, or --sweep');
if (page && sweep) usage('--sweep checks every page; drop the page name');
if (!Number.isInteger(port) || port <= 0) usage('--port needs a number');

// ── prose: the app's typesetter, in process ───────────────────────
const tsPkg = join(web, '..', 'typeset-wasm', 'pkg');
let tsMod = null;
async function typesetter() {
    if (tsMod) return tsMod;
    if (!existsSync(join(tsPkg, 'literate_typeset_wasm_bg.wasm'))) {
        console.error(`checkpage: no typeset module at ${tsPkg}; run \`npm run wasm:typeset\` in host/web`);
        process.exit(2);
    }
    tsMod = await import(join(tsPkg, 'literate_typeset_wasm.js'));
    tsMod.initSync({ module: readFileSync(join(tsPkg, 'literate_typeset_wasm_bg.wasm')) });
    if (!tsMod.typesetCheck) console.error('checkpage: this typeset module predates typesetCheck; prose errors carry no line (npm run wasm:typeset)');
    // Load staged offline Typst packages if present and supported by the module.
    const pkgRoot = join(web, 'public', 'typst-packages');
    const manifestPath = join(pkgRoot, 'manifest.json');
    if (tsMod.typesetAddPackage && existsSync(manifestPath)) {
        const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
        const walk = (base, dir, out) => {
            for (const name of readdirSync(dir)) {
                const full = join(dir, name);
                if (statSync(full).isDirectory()) walk(base, full, out);
                else out[full.slice(base.length + 1).replace(/\\/g, '/')] = readFileSync(full).toString('base64');
            }
        };
        for (const p of manifest.packages ?? []) {
            const dir = join(pkgRoot, p.namespace, p.name, p.version);
            if (!existsSync(dir)) continue;
            const files = {};
            walk(dir, dir, files);
            tsMod.typesetAddPackage(p.spec, JSON.stringify(files));
        }
    }
    return tsMod;
}

const LABEL = /<([\p{L}\p{N}_][\p{L}\p{N}_\-.:]*)>/gu;
const labelsIn = (t) => new Set([...t.matchAll(LABEL)].map((m) => m[1]));

/// Typeset each prose card the way the app's refreshProse does: the
/// page's `typePrelude`, `#m` placeholders (no live values here), the
/// workbook holes, and stand-ins for labels other cards define so a
/// cross-card `@ref` is not an error. Mentions and the label counters
/// are the app's alone; the typesetter's own Nina rewrites still run.
/// Returns one row per Typst error: {card, line, col, message}.
async function proseErrors(cards) {
    const prose = cards.filter((c) => c.kind === 'prose' && c.text.trim() && !isTapeCard(c) && !isEditTapeCard(c) && !isTriggerCard(c));
    if (!prose.length) return [];
    const ts = await typesetter();
    const base = typePrelude(cards);
    const labels = new Map(prose.map((c) => [c.id, labelsIn(c.text)]));
    const out = [];
    for (const c of prose) {
        const mine = labels.get(c.id);
        const foreign = new Set();
        for (const [id, ls] of labels) if (id !== c.id) for (const l of ls) if (!mine.has(l)) foreign.add(l);
        const stand = foreign.size ? [...foreign].map((l) => `#metadata(none)<${l}>`).join('') + '\n' : '';
        const prelude = base + stand + (usesLiveEnv(c.text) ? envPrelude(mergeDataEnv(null, cards), c.text) : '');
        const markup = wbMarkup(c.text);
        if (ts.typesetCheck) {
            const d = JSON.parse(ts.typesetCheck(prelude, markup, true));
            for (const e of d.errors ?? []) out.push({ card: c.id, line: e.line, col: e.col, message: e.message, syntax: e.syntax });
        } else {
            const d = JSON.parse(ts.typesetSvg(prelude + markup, 420, '#1b1b1b'));
            if (d.error && d.error !== 'empty typeset output')
                for (const m of d.error.split('\n').filter(Boolean)) out.push({ card: c.id, line: null, col: null, message: m });
        }
    }
    return out;
}

const proseLine = (e) =>
    `  PROSE card ${e.card.slice(0, 8)} ${e.line === 0 ? 'prelude' : e.line == null ? '(no line)' : `line ${e.line}:${e.col}`}: ${e.message}`;

const bridge = `http://127.0.0.1:${port}/agent/issue`;
async function issue(op, a) {
    let res;
    try {
        res = await fetch(bridge, { method: 'POST', headers: bridgeHeaders(port), body: JSON.stringify({ op, args: a }) });
    } catch (e) {
        console.error(`checkpage: bridge :${port} unreachable (${e.cause?.code ?? e.message})`);
        process.exit(2);
    }
    const body = await res.text();
    if (!body.trim()) return { ok: false, error: 'empty reply (the thin may still be hydrating)' };
    return JSON.parse(body);
}

async function checkOne(page) {
    const read = await issue('readpage', { page });
    if (!read.ok) return { page, readError: read.error };
    const pg = read.result;
    const cards = pg.cards.map((c) => ({ id: c.id, kind: c.kind, text: c.text }));
    const own = pg.own ?? '';
    const owner = page.startsWith('@') && page.includes('/') ? page.slice(0, page.indexOf('/')) : null;

    // Resolve every include ahead of time: assembleSource wants a sync resolver.
    const shipped = litResolver();
    const kits = {}; // name -> where it came from
    const srcs = new Map(); // name -> source
    // --prose-only typesets prose alone: no kits to fetch
    const queue = proseOnly ? [] : [...includeNames(own)];
    while (queue.length) {
        const name = queue.shift();
        if (srcs.has(name)) continue;
        let src = null;
        if (owner) {
            const r = await issue('readpage', { page: `${owner}/${name}` });
            if (r.ok) {
                src = r.result.own ?? '';
                kits[name] = `world:${owner}/${name} (${r.result.roster.slice(0, 12)})`;
            }
        }
        if (src === null) {
            src = shipped(name);
            if (src !== null) kits[name] = 'shipped';
        }
        if (src === null) {
            const r = await issue('readpage', { page: name });
            if (r.ok) {
                src = r.result.own ?? '';
                kits[name] = `world:${name} (${r.result.roster.slice(0, 12)})`;
            }
        }
        srcs.set(name, src);
        if (src !== null) queue.push(...includeNames(src));
    }

    const assembled = assembleSource(cards, own, (n) => srcs.get(n) ?? shipped(n));
    const missing = assembled.missing;
    // The client's splice keeps each `use "x";` line beside the inlined
    // source. The thin's `checksrc` resolves includes again, and when it can
    // resolve `x` itself (a published world page), it splices a second copy
    // and every const in it is "declared multiple times". Comment out the
    // include lines the client already spliced, so the thin sees each once.
    const spliced = new Set([...srcs].filter(([, s]) => s !== null).map(([n]) => n));
    for (const n of includeNames(assembled.src)) if (shipped(n) !== null) spliced.add(n);
    const src = assembled.src
        .split('\n')
        .map((line) => {
            const m = /^\s*use\s+"([^"]+)"\s*;/.exec(line);
            return m && spliced.has(m[1].trim()) ? `// checkpage: spliced above, ${line.trim()}` : line;
        })
        .join('\n');
    const tables = cards
        .filter((c) => c.kind === 'data')
        .map((c) => parseTable(c.text))
        .filter((m) => m.cols.length)
        .map((m) => m.name || '(unnamed)');

    const prose = await proseErrors(cards);
    const chk = proseOnly ? { ok: true, result: { results: [] } } : await issue('checksrc', { src });
    if (!chk.ok) return { page, readError: `checksrc: ${chk.error}` };
    const r = chk.result;
    const results = r.results ?? [];
    const passed = results.filter((x) => x.ok).length;
    const warnings = r.compileWarnings ?? [];
    const out = {
        page,
        roster: pg.roster,
        shadow: pg.shadow,
        cards: cards.length,
        checks: `${passed}/${results.length}`,
        compileError: r.compileError ?? null,
        warnings: warnings.length,
        tables,
        kits,
        // The client's splice keeps each `use` line beside the inlined kit,
        // so the thin's own re-resolve lists shipped kits as missing even
        // when they compiled in. Only the client assembly's list counts.
        missing: missing ?? [],
        failed: results.filter((x) => !x.ok).map((x) => `line ${x.line}: ${x.name} (${x.message})`),
        prose,
        _warnings: warnings,
        _passed: passed,
        _results: results.length,
    };
    return out;
}

const bad = (out) => !!out.readError || !!out.compileError || out._passed < out._results || out.prose.length > 0;
const pub = (out) => {
    const { _warnings, _passed, _results, ...rest } = out;
    return rest;
};

function show(out) {
    if (asJson) {
        console.log(JSON.stringify(pub(out), null, 2));
    } else {
        const kitList = Object.entries(out.kits).map(([k, v]) => `${k}=${v}`).join(', ');
        console.log(
            `${out.page}  roster ${out.roster.slice(0, 12)}  shadow:${out.shadow}  ${out.cards} cards  ` +
                `checks ${out.checks}  compileError ${out.compileError ? 'YES' : 'null'}  warnings ${out.warnings}`,
        );
        console.log(`  tables: [${out.tables.join(', ')}]  kits: [${kitList}]${out.missing.length ? `  missing: [${out.missing.join(', ')}]` : ''}`);
        if (out.compileError) console.log(out.compileError.split('\n').slice(0, 8).join('\n'));
        for (const f of out.failed) console.log(`  FAIL ${f}`);
        for (const e of out.prose) console.log(proseLine(e));
        for (const w of out._warnings) console.log(`  warn ${(w.text ?? String(w)).split('\n')[0]}`);
    }
}

if (!sweep) {
    const out = await checkOne(page);
    if (out.readError) {
        console.error(`checkpage: readpage ${page}: ${out.readError}`);
        process.exit(2);
    }
    show(out);
    process.exit(bad(out) ? 1 : 0);
}

// ── --sweep: every published page, read-only ──────────────────────
const sql =
    "select h.handle, n.name from names n join handles h on json_extract(h.rec, '$.person') = n.person order by h.handle, n.name";
let rows;
try {
    rows = execFileSync('sqlite3', ['-readonly', '-separator', '\t', `file:${db}?mode=ro`, sql], { encoding: 'utf8', maxBuffer: 1 << 26 })
        .split('\n')
        .filter(Boolean)
        .map((l) => l.split('\t'));
} catch (e) {
    console.error(`checkpage: --sweep reads the keeper's names table read-only, and ${db} would not open (${e.message.split('\n')[0]})`);
    process.exit(2);
}
const seen = new Set();
const pages = rows.map(([h, n]) => `@${h}/${n}`).filter((p) => !seen.has(p) && seen.add(p));
const all = [];
let failing = 0;
for (const p of pages) {
    const out = await checkOne(p);
    all.push(out);
    if (out.readError) {
        if (!asJson) console.log(`${p}  READ ${out.readError}`);
        failing++;
        continue;
    }
    if (bad(out)) failing++;
    if (asJson) continue;
    if (proseOnly) {
        console.log(`${p}  ${out.cards} cards  prose errors ${out.prose.length}`);
        for (const e of out.prose) console.log(proseLine(e));
    } else show(out);
}
if (asJson) console.log(JSON.stringify(all.map((o) => (o.readError ? o : pub(o))), null, 2));
else {
    const proseCards = new Set(all.flatMap((o) => (o.prose ?? []).map((e) => `${o.page} ${e.card}`)));
    console.log(`sweep: ${pages.length} pages, ${failing} with a problem, ${proseCards.size} prose cards Typst rejects`);
}
process.exit(failing ? 1 : 0);
