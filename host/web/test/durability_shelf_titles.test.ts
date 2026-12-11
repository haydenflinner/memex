// node test/durability_shelf_titles.test.ts. The names a person sees
// are never forgotten, the pure halves:
//
// - the bookshelf's `names` record is always an object, also when the
//   carry doc holds no `carry.names.*` entry (every page deleted,
//   storage cleared under a running tab); a missing one used to make
//   every page lookup throw;
// - the per-page `titles` record round-trips through the carry doc,
//   merges per page across tabs and devices, and clears on delete;
// - the page picker labels and finds a page by its title, falls back
//   to the slug's label, and escapes a hostile title;
// - the presence name is generated once per profile and then kept.
//
// Needs the wasm pkg-lite; skips with a note when it is not built.
//
// r[verify store.shelf.names-always]
// r[verify app.pages.title-durable]
// r[verify app.presence.name-stable]
import { readFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

let pass = 0;
let fail = 0;
const ok = (cond: unknown, label: string, detail: unknown = '') => {
    if (cond) pass++;
    else {
        fail++;
        console.log(`FAIL ${label}${detail === '' ? '' : ` — ${JSON.stringify(detail)}`}`);
    }
};

// A localStorage for the presence half (profiles.ts reads it too).
const mem = new Map<string, string>();
(globalThis as any).localStorage = {
    getItem: (k: string) => (mem.has(k) ? mem.get(k)! : null),
    setItem: (k: string, v: string) => void mem.set(k, String(v)),
    removeItem: (k: string) => void mem.delete(k),
    key: (i: number) => [...mem.keys()][i] ?? null,
    get length() {
        return mem.size;
    },
    clear: () => mem.clear(),
};

// ── presence: one name per profile, kept ───────────────────────────
{
    const { stableName } = await import('../src/presence.ts');
    const first = stableName();
    ok(/^[a-z]+-[a-z]+$/.test(first), 'a fresh profile gets an adjective-noun name', first);
    const again = [stableName(), stableName(), stableName()];
    ok(again.every((n) => n === first), 'the same profile keeps that name on every boot', again);
    const key = [...mem.keys()].find((k) => k.endsWith('nina:name'));
    ok(!!key && mem.get(key!) === first, 'the name is saved in the profile storage', [...mem.entries()]);
    mem.set(key!, '  ada  ');
    ok(stableName() === 'ada', 'a saved name is used, trimmed', stableName());
    mem.set(key!, '   ');
    const fresh = stableName();
    ok(/^[a-z]+-[a-z]+$/.test(fresh) && mem.get(key!) === fresh, 'a blank saved name is replaced once and kept', [fresh, mem.get(key!)]);
}

// ── the picker labels and finds a page by its title ────────────────
{
    const { Picker } = await import('../src/pickrank.ts');
    const p = new Picker();
    p.setPages({
        list: [
            { id: 'a', name: 'dur-notes', title: 'Groceries list' },
            { id: 'b', name: 'plain-page' },
            { id: 'c', name: 'xss', title: '<img src=x onerror=alert(1)>' },
        ],
        claims: {},
        names: { a: 'dur-notes', b: 'plain-page', c: 'xss' },
    } as any);
    const all = p.run({ q: '', expanded: {}, rows: 50 } as any);
    const byId = new Map(all.map((r: any) => [r.id, r]));
    ok((byId.get('a') as any)?.label === 'Groceries list', 'a titled page is labelled by its title', byId.get('a'));
    ok((byId.get('b') as any)?.label === 'plain-page', 'an untitled page keeps its slug label', byId.get('b'));
    ok(!String((byId.get('c') as any)?.html).includes('<img'), 'a hostile title is escaped in the row html', (byId.get('c') as any)?.html);
    const hits = p.run({ q: 'groc', expanded: {}, rows: 50 } as any).map((r: any) => r.id);
    ok(hits[0] === 'a', 'typing part of the title finds the page first', hits);
    const slugHits = p.run({ q: 'dur-notes', expanded: {}, rows: 50 } as any).map((r: any) => r.id);
    ok(slugHits.includes('a'), 'the slug still finds the titled page', slugHits);
}

// ── carry: names always present, titles round-trip and merge ───────
const pkgJs = join(dirname(fileURLToPath(import.meta.url)), '../../wasm/pkg-lite/literate_wasm.js');
const pkgBin = pkgJs.replace(/\.js$/, '_bg.wasm');
if (!existsSync(pkgJs) || !existsSync(pkgBin)) {
    console.log('durability_shelf_titles: wasm pkg-lite not built — skipping the carry half (npm run wasm:lite)');
} else {
    const wasm = await import(pkgJs);
    wasm.initSync({ module: readFileSync(pkgBin) });
    const { PageHandle } = wasm;
    const { materializeCarry, writeCarry, mergeShelf, cloneShelf } = await import('../src/carry.ts');

    {
        const h = PageHandle.empty();
        const s = materializeCarry(h);
        ok(s.names && typeof s.names === 'object', 'an empty carry doc materializes a names object', s);
    }
    {
        // only a scalar field stored: the shape a cleared profile left
        const h = PageHandle.empty();
        h.metaSet('carry.bookVer', '1');
        h.metaSet('carry.order', '[]');
        const s = materializeCarry(h);
        ok(s.names && typeof s.names === 'object' && Object.keys(s.names).length === 0, 'a carry doc with no names entry still has names {}', s);
        ok(s.names['bnd07'] === undefined, 'looking a page up in it does not throw');
    }
    {
        // every page deleted: the record's last entry cleared
        const h = PageHandle.empty();
        writeCarry(h, { order: ['a'], current: 'a', names: { a: 'one' } } as any);
        writeCarry(h, { order: [], current: '', names: {} } as any);
        const s = materializeCarry(PageHandle.load(h.save()));
        ok(s.names && Object.keys(s.names).length === 0, 'deleting the last page leaves names {}, not undefined', s);
    }
    {
        const merged = mergeShelf({ order: [], current: '' } as any, { order: [], current: '' } as any, { order: [], current: '' } as any);
        ok(merged.names && typeof merged.names === 'object', 'a merge of shelves without names yields names {}', merged);
    }
    {
        const h = PageHandle.empty();
        const shelf = { order: ['a', 'b'], current: 'a', names: { a: 'one', b: 'two' }, titles: { a: 'First Title' } };
        writeCarry(h, shelf as any);
        const back = materializeCarry(PageHandle.load(h.save()));
        ok(back.titles?.a === 'First Title' && back.titles?.b === undefined, 'titles round-trip through the carry doc', back.titles);
        ok(h.metaGet('carry.titles.a') === '"First Title"', 'each title is its own carry entry (per-page merge)', h.metaKeys());
    }
    {
        // two devices title different pages at once: both land
        const a = PageHandle.empty();
        a.setPeerId('1001');
        const b = PageHandle.empty();
        b.setPeerId('2002');
        writeCarry(a, { order: ['x', 'y'], current: 'x', names: { x: 'ex', y: 'why' } } as any);
        b.merge(a.exportSince(new Uint8Array()));
        writeCarry(a, { order: ['x', 'y'], current: 'x', names: { x: 'ex', y: 'why' }, titles: { x: 'Title X' } } as any);
        writeCarry(b, { order: ['x', 'y'], current: 'x', names: { x: 'ex', y: 'why' }, titles: { y: 'Title Y' } } as any);
        a.merge(b.exportSince(new Uint8Array()));
        b.merge(a.exportSince(new Uint8Array()));
        const wa = materializeCarry(a);
        const wb = materializeCarry(b);
        ok(wa.titles?.x === 'Title X' && wa.titles?.y === 'Title Y', 'concurrent titles on different pages both land', wa.titles);
        ok(JSON.stringify(wa.titles) === JSON.stringify(wb.titles), 'both devices converge on the same titles', [wa.titles, wb.titles]);
        // the same page titled on both: one wins, both agree
        writeCarry(a, { ...wa, titles: { ...wa.titles, x: 'From A' } } as any);
        writeCarry(b, { ...wb, titles: { ...wb.titles, x: 'From B' } } as any);
        a.merge(b.exportSince(new Uint8Array()));
        b.merge(a.exportSince(new Uint8Array()));
        const ta = materializeCarry(a).titles?.x;
        const tb = materializeCarry(b).titles?.x;
        ok(ta === tb && (ta === 'From A' || ta === 'From B'), 'a page titled on two devices at once converges to one title', [ta, tb]);
        // a cleared title clears everywhere
        const now = materializeCarry(a);
        delete (now.titles as any).y;
        writeCarry(a, now);
        b.merge(a.exportSince(new Uint8Array()));
        ok(materializeCarry(b).titles?.y === undefined, 'a cleared title clears on the other device', materializeCarry(b).titles);
    }
    {
        // a tab's 3-way merge keeps a sibling's title it never saw
        const base = { order: ['p'], current: 'p', names: { p: 'p' } };
        const mine = { ...cloneShelf(base as any), titles: { p: 'Mine' } };
        const theirs = { ...cloneShelf(base as any), titles: { q: 'Theirs' }, names: { p: 'p', q: 'q' }, order: ['p', 'q'] };
        const m = mergeShelf(base as any, mine as any, theirs as any);
        ok(m.titles?.p === 'Mine' && m.titles?.q === 'Theirs', 'a 3-way shelf merge keeps both tabs\' titles', m.titles);
        ok(m.names?.q === 'q' && (m.order ?? []).includes('q'), 'and the sibling tab\'s new page', m);
    }
}

console.log(`durability_shelf_titles: ${pass} ok, ${fail} failed`);
process.exit(fail ? 1 : 0);
