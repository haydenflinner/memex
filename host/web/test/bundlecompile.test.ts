// node test/bundlecompile.test.ts. Every page a bundle spec forges
// compiles, and its checks pass, the way the app compiles it.
//
// The publisher forges the shipped pages from the bundle specs
// (95c24c10), so a page whose code a language change broke ships broken
// unless something compiles it: corpus_compile reads the repo's
// `.lina` files, not what bundle.ts writes around them (the front
// `nina` page's cards, a chapter's planted text, a game's extra cards).
// Each built page goes into a real wasm page in the builder's card
// order, `assembleSource` lowers its tables and splices its includes as
// App.svelte does, and `runChecksSource` compiles it and runs its checks.
//
// A page whose checks fail on purpose says so: an exercise stub
// (`exercise` meta), a course submission built to fail, a page that
// shows a red check as its lesson. Those are listed in RED_OK with the
// reason, and they still have to compile.
//
//   node test/bundlecompile.test.ts             # every page
//   BUNDLE_ONLY=nina,games/pong node test/bundlecompile.test.ts
//
// r[verify bundle.compiles]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { assembleSource } from '../src/assemble.ts';
import { importTarget } from '../src/includes.ts';
import { leafOf } from '../src/shelves.ts';
import { pickUse } from '../src/usepick.ts';
import { recorder, server, web, type Card } from './bundleharness.ts';
import { inShard } from './shard.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

let failed = 0;
// one line per failure: a pass on each of ~1500 pages would bury them
const check = (name: string, ok: boolean, detail = '') => {
    if (ok) return;
    console.log(`❌ ${name}${detail ? `. ${detail}` : ''}`);
    failed++;
};

/// Pages whose red checks are the point, with the reason.
const RED_OK: [RegExp, string][] = [
    [/^(?!ta\/)[a-z]+\/hw\d$/, 'a course submission: the gradebook grades it, and some are built to fail'],
    [/^dcic\/dcic-\d+/, "a chapter as the reader gets it: the stubs are the exercises (books and chapters tests prove the solved form)"],
];
/// Pages a node compile cannot judge, with the reason.
const SKIP: [RegExp, string][] = [
    [/^gpu\/|^wost\/wost-guide$/, "`Gpu::` is the goose transpiler's generated tail, which needs the goose wasm"],
    [/^games\/brawl$/, 'its levels chunk is generated (eval tests/brawl.rs owns it)'],
    [/^lphw\/lphw-26$/, 'exercise 26 is a page of bugs the reader fixes: it does not compile by design'],
    [/^ta\/hw\d-secret$/, 'the gradebook appends it to a submission; it never compiles alone'],
];
const why = (list: [RegExp, string][], name: string) => list.find(([re]) => re.test(name))?.[1] ?? '';

type Spec = { name: string; url?: string; build?: (d: unknown, ctx: unknown) => unknown };

try {
    const bundle = await server.ssrLoadModule('/src/bundle.ts');
    const specs = bundle.bundleSpecs() as Spec[];
    // The browser loads the admin kit and its dependencies on demand.
    const loaders = await server.ssrLoadModule('/src/bundleloaders.gen.ts');
    const parts = await loaders.loadBookById('parts-singles') as Spec[];
    const existing = new Set(specs.map((s) => s.name));
    specs.push(...parts.filter((s) => !existing.has(s.name)));
    const only = process.env.BUNDLE_ONLY?.split(',').map((s) => s.trim().toLowerCase());

    // Build every page first: an include names another shipped page, and
    // the resolver reads that page's forged source.
    const pages = new Map<string, { cards: Card[]; meta: Map<string, string>; own: string }>();
    for (const s of specs) {
        let cards: Card[];
        let meta = new Map<string, string>();
        if (s.url) {
            const h = PageHandle.load(new Uint8Array(readFileSync(join(web, s.url.split('?')[0]))));
            cards = JSON.parse(h.cardsJson()) as Card[];
        } else {
            const r = recorder();
            try {
                await s.build!(r.d, { paperW: 1600 });
            } catch (e) {
                check(`build ${s.name}`, false, String(e));
                continue;
            }
            cards = r.cards;
            meta = r.meta;
        }
        // the card order and the code concat a real page gives
        const h = PageHandle.empty();
        for (const c of cards) {
            const id = h.addCard(c.x, c.y, c.w, c.kind, c.text);
            if (c.h) h.setCardRect(id, c.x, c.y, c.w, c.h);
        }
        pages.set(s.name.toLowerCase(), { cards: JSON.parse(h.cardsJson()) as Card[], meta, own: h.source() });
    }
    const byLeaf = new Map<string, string>();
    for (const n of pages.keys()) if (!byLeaf.has(leafOf(n))) byLeaf.set(leafOf(n), n);
    const resolve = (name: string): string | null => {
        const target = importTarget(name);
        const n = target.stem.toLowerCase();
        const hit = pages.get(n) ?? pages.get(byLeaf.get(leafOf(n)) ?? '');
        if (hit) return hit.own;
        // No loose-file fallback: the live desk answers an include by
        // forging a bundle page, never by reading `lessons/*.lina` from
        // the repository. The old fallback let a book pass here while a
        // fresh shelf answered `missing kit` (bizdash-kit, 2026-12-06).
        return null;
    };

    const names = [...pages.keys()].sort();
    // the bundle held 3,696 pages on 2026-12-23
    check('the bundle holds the corpus', names.length >= 3000, `${names.length} pages`);
    const selected = (name: string) => !only || only.some((o) => name === o || leafOf(name) === o);
    // Check the whole selection before sharding. A shard may have no matches.
    if (only) check('BUNDLE_ONLY selects a runnable page', names.some((name) =>
        selected(name) && pages.get(name)!.own.trim() && !why(SKIP, name)), only.join(', '));
    let compiled = 0;
    const slow: string[] = [];
    // A part (a kit whose own code needs its user's names) fails alone
    // and compiles inside each page that uses it: a compile failure on a
    // page that another compiling page splices in, at any depth, passes.
    const includedLeaf = (name: string) => leafOf(importTarget(name).stem.toLowerCase());
    const broken = new Map<string, string>();
    const usedByGood = new Set<string>();
    names.forEach((name, i) => {
        if (!inShard(i)) return;
        if (!selected(name)) return;
        const p = pages.get(name)!;
        if (!p.own.trim() || why(SKIP, name)) return;
        const t0 = Date.now();
        const resolveInclude = leafOf(name) === 'dsa-sort-hw' ? (include: string) => {
            if (include !== 'dsa-kit') return resolve(include);
            const kit = 'dsa/dsa-kit';
            const replica = { id: 'library-old-dsa-kit', name: kit };
            const picked = pickUse(include, (n) => n === kit ? [replica] : [], kit, false);
            const current = resolve(picked.kit ?? include);
            return picked.entry?.id === replica.id ? current?.replace('Key::ArrowRight', '"arrowright"') ?? null : current;
        } : resolve;
        const { src, missing, includedNames } = assembleSource(p.cards, p.own, resolveInclude);
        let rep: { compileError?: string; results?: { ok: boolean; name: string; message?: string }[] };
        try {
            rep = JSON.parse(new PageHandle().runChecksSource(src));
        } catch (e) {
            check(`${name}: runs`, false, String(e));
            return;
        }
        const ms = Date.now() - t0;
        if (ms > 5000) slow.push(`${name} ${ms}ms`);
        compiled++;
        check(`${name}: includes resolve`, !missing?.length, (missing ?? []).join(', '));
        if (rep.compileError) {
            broken.set(name, rep.compileError.split('\n').slice(0, 6).join(' | '));
            return;
        }
        if (only && !missing?.length) console.log(`${name}: includes resolve, compiles`);
        // every page spliced in, at any depth, compiled inside this one
        for (const included of includedNames) usedByGood.add(includedLeaf(included));
        const red = (rep.results ?? []).filter((r) => !r.ok);
        const ok = why(RED_OK, name) || (p.meta.get('exercise') ? 'an exercise stub' : '');
        if (!ok) check(`${name}: checks pass`, !red.length, red.slice(0, 4).map((r) => `${r.name}: ${r.message ?? ''}`).join(' | '));
    });
    // Under `test/run.mjs` this file runs as four shards, and a part's
    // users often sit in another shard than the part: the part would
    // fail with no compiling user in sight. So a broken page that no
    // compiling page of this shard spliced in gets its users from the
    // whole list, and the first user that compiles here clears it.
    const compilesWith = (leaf: string) =>
        names.some((user) => {
            if (inShard(names.indexOf(user)) || why(SKIP, user)) return false;
            const p = pages.get(user)!;
            if (!p.own.trim()) return false;
            const { src, includedNames } = assembleSource(p.cards, p.own, resolve);
            if (!includedNames.some(n => includedLeaf(n) === leaf)) return false;
            try {
                return !JSON.parse(new PageHandle().runChecksSource(src)).compileError;
            } catch {
                return false;
            }
        });
    for (const [name, err] of broken)
        check(`${name}: compiles`, !only && (usedByGood.has(leafOf(name)) || compilesWith(leafOf(name))), err);
    check('compiled some pages', compiled > 0 || !!only, `${compiled}`);
    console.log(`${compiled} pages compiled`);
    if (slow.length) console.log(`slow: ${slow.join(', ')}`);
} finally {
    await server.close();
}

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
