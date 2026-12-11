// node test/collab_merge.test.ts. Three replicas of one page edit at
// once and swap updates in a seeded random order; every seed must end
// with the same page everywhere, nothing typed lost or doubled.
//
// The ops are the ones the app's writers make: add a card, insert a
// token at a line start, rewrite a card whole (widgets, sheets, data
// rows), move, delete a card, add a layer, reorder the layers, set the
// title. Updates travel as exportSince deltas, sometimes late and out
// of order, sometimes as a whole snapshot (a late joiner).
//
// Needs the wasm pkg-lite; skips with a note when it is not built.
//
// r[verify page.splice.narrow]
import { readFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const pkgJs = join(dirname(fileURLToPath(import.meta.url)), '../../wasm/pkg-lite/literate_wasm.js');
const pkgBin = pkgJs.replace(/\.js$/, '_bg.wasm');
if (!existsSync(pkgJs) || !existsSync(pkgBin)) {
    console.log('collab_merge: wasm pkg-lite not built — skipping (npm run wasm:lite)');
    process.exit(0);
}
const wasm = await import(pkgJs);
wasm.initSync({ module: readFileSync(pkgBin) });
const { PageHandle } = wasm;

let pass = 0;
let fail = 0;
const ok = (cond: unknown, label: string, detail: unknown = '') => {
    if (cond) pass++;
    else {
        fail++;
        console.log(`FAIL ${label}${detail === '' ? '' : ` — ${typeof detail === 'string' ? detail : JSON.stringify(detail)}`}`);
    }
};

function rng(seed: number) {
    let a = seed >>> 0;
    return () => {
        a = (a + 0x6d2b79f5) >>> 0;
        let t = a;
        t = Math.imul(t ^ (t >>> 15), t | 1);
        t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

type Card = { id: string; kind: string; text: string; x: number; y: number; w: number; h: number };
const cards = (h: any): Card[] => JSON.parse(h.cardsJson());
const view = (h: any) =>
    JSON.stringify({
        cards: cards(h)
            .map((c) => [c.id, c.kind, c.text, Math.round(c.x), Math.round(c.y), Math.round(c.w)])
            .sort((a, b) => (String(a[0]) < String(b[0]) ? -1 : 1)),
        layers: JSON.parse(h.layerOrderJson()),
        title: h.metaGet('title') ?? null,
    });

/// Send `from`'s ops to `to` (all of them; a merge skips what it has).
const deliver = (from: any, to: any) => to.merge(from.exportSince(new Uint8Array()));

const SEEDS = (process.env.MERGE_SEEDS ?? '1,2,3,4,5,6,7,8,9,10,11,12').split(',').map(Number);
const OPS = Number(process.env.MERGE_OPS ?? 150);

for (const seed of SEEDS) {
    const r = rng(seed);
    const pick = <T>(xs: T[]): T => xs[Math.floor(r() * xs.length)];
    const seedDoc = PageHandle.empty();
    seedDoc.setPeerId('1');
    const first = seedDoc.addCard(0, 0, 300, 'code', '<seed>\n');
    const base = seedDoc.save();
    const reps = [0, 1, 2].map((i) => {
        const h = PageHandle.load(base);
        h.setPeerId(String(100 + i));
        return h;
    });
    const tokens = new Map<string, string>(); // token → card id
    tokens.set('<seed>', first);
    const deleted = new Set<string>();
    let layer = 0;
    for (let n = 0; n < OPS; n++) {
        const h = pick(reps);
        const live = cards(h).filter((c) => !deleted.has(c.id));
        const roll = r();
        const tok = `<s${seed}o${n}>`;
        if (roll < 0.15 || live.length === 0) {
            const id = h.addCard(Math.floor(r() * 900), Math.floor(r() * 900), 300, 'code', `${tok}\n`);
            tokens.set(tok, id);
        } else if (roll < 0.45) {
            const c = pick(live);
            const at = [0];
            for (let i = 0; i < c.text.length; i++) if (c.text[i] === '\n') at.push(i + 1);
            h.spliceCard(c.id, pick(at), 0, `${tok}\n`);
            tokens.set(tok, c.id);
        } else if (roll < 0.6) {
            // a whole-card rewrite that appends: the widget/sheet writer path
            const c = pick(live);
            h.spliceCard(c.id, 0, c.text.length, `${c.text}${tok}\n`);
            tokens.set(tok, c.id);
        } else if (roll < 0.7) {
            const c = pick(live);
            h.setCardRect(c.id, Math.floor(r() * 900), Math.floor(r() * 900), c.w, c.h);
        } else if (roll < 0.75) {
            const c = pick(live);
            h.deleteCard(c.id);
            deleted.add(c.id);
        } else if (roll < 0.8) {
            h.addLayer(`s${seed}L${layer}`, `s${seed}L${layer}`);
            layer++;
        } else if (roll < 0.85) {
            const order: string[] = JSON.parse(h.layerOrderJson());
            for (let i = order.length - 1; i > 0; i--) {
                const j = Math.floor(r() * (i + 1));
                [order[i], order[j]] = [order[j], order[i]];
            }
            h.setLayerOrder(JSON.stringify(order));
        } else if (roll < 0.9) {
            h.metaSet('title', `Title ${seed}.${n}`);
        } else {
            // a partial, out-of-order sync between two replicas
            const [a, b] = [pick(reps), pick(reps)];
            if (a !== b) deliver(a, b);
        }
    }
    // a late joiner from one replica's snapshot
    const late = PageHandle.load(pick(reps).save());
    late.setPeerId('999');
    const all = [...reps, late];
    for (let round = 0; round < 2; round++) for (const a of all) for (const b of all) if (a !== b) deliver(a, b);
    const views = all.map(view);
    ok(views.every((v) => v === views[0]), `seed ${seed}: four replicas converge after ${OPS} ops`, views.map((v) => v.slice(0, 200)));
    const text = new Map(cards(reps[0]).map((c) => [c.id, c.text]));
    const lost: string[] = [];
    const doubled: string[] = [];
    for (const [tok, id] of tokens) {
        if (deleted.has(id) || !text.has(id)) continue;
        const k = text.get(id)!.split(tok).length - 1;
        if (k === 0) lost.push(tok);
        if (k > 1) doubled.push(`${tok}×${k}`);
    }
    ok(lost.length === 0, `seed ${seed}: no token in a kept card is lost`, lost.join(' '));
    ok(doubled.length === 0, `seed ${seed}: no token is doubled`, doubled.join(' '));
    // a reload of each replica gives the same page
    ok(all.every((h) => view(PageHandle.load(h.save())) === views[0]), `seed ${seed}: save and load keep the merged page`);
}

// Two people rewrite one card whole at the same moment: no doubling.
{
    const a = PageHandle.empty();
    a.setPeerId('11');
    const id = a.addCard(0, 0, 200, 'widget', 'done\ncheck = false');
    const b = PageHandle.load(a.save());
    b.setPeerId('22');
    a.spliceCard(id, 0, 'done\ncheck = false'.length, 'done\ncheck = true');
    b.spliceCard(id, 0, 'done\ncheck = false'.length, 'done\ncheck = true');
    deliver(a, b);
    deliver(b, a);
    const t = cards(a).find((c) => c.id === id)!.text;
    ok(t === cards(b).find((c) => c.id === id)!.text, 'a concurrent checkbox tick converges');
    ok(t.split('done').length === 2, 'and leaves one widget, not two', t);
}

console.log(`collab_merge: ${pass} ok, ${fail} failed`);
process.exit(fail ? 1 : 0);
