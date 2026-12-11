// shelfmerge.test.ts. D-4: the bookshelf manifest across tabs. Each
// tab holds its own `shelf` object; a save imports the stored carry doc
// and applies only this tab's changes since its last read (carry.ts
// `mergeShelf`). Simulates two tabs over one stored byte string the way
// page.ts `saveShelf`/`carryRmw` does, with real wasm PageHandles.
import { readFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

let pass = 0,
    fail = 0;
const ok = (cond: boolean, label: string) => {
    if (cond) pass++;
    else {
        fail++;
        console.log(`❌ ${label}`);
    }
};

const pkgJs = join(dirname(fileURLToPath(import.meta.url)), '../../wasm/pkg-lite/literate_wasm.js');
const pkgBin = pkgJs.replace(/\.js$/, '_bg.wasm');
if (!existsSync(pkgJs) || !existsSync(pkgBin)) {
    console.log('shelfmerge: wasm pkg-lite not built — skipping (npm run wasm:lite)');
    process.exit(0);
}
const wasm = await import(pkgJs);
wasm.initSync({ module: readFileSync(pkgBin) });
const { PageHandle } = wasm;
const { materializeCarry, writeCarry, mergeShelf, cloneShelf, adoptShelf } = await import('../src/carry.ts');

/// The store: one value under `shelf`, like IndexedDB.
let stored: Uint8Array | null = null;
let peer = 1n;

/// A tab: its carry doc, its base, and the app's live `shelf` object.
function tab() {
    const h = PageHandle.empty();
    h.setPeerId(String((peer++ << 40n) | 1n));
    if (stored) h.importUpdate(stored);
    const shelf = materializeCarry(h);
    return { h, base: cloneShelf(shelf), shelf };
}
type Tab = ReturnType<typeof tab>;

/// page.ts `saveShelf` minus IndexedDB: import stored, 3-way merge,
/// write, adopt.
function save(t: Tab) {
    if (stored) t.h.importUpdate(stored);
    const theirs = materializeCarry(t.h);
    const merged = mergeShelf(t.base, t.shelf, theirs);
    if (writeCarry(t.h, merged)) stored = t.h.save().slice();
    t.base = cloneShelf(merged);
    adoptShelf(t.shelf, merged);
}

// — the audit scenario ————————————————————————————————————————
{
    const a = tab();
    a.shelf.order = ['p1', 'p2', 'old'];
    a.shelf.current = 'p1';
    a.shelf.names = { p1: 'one', p2: 'two', old: 'old' };
    save(a);

    const b = tab(); // opens now, then goes stale
    // Tab A: forks page p1 to `feature`, deletes `old` (tombstone).
    a.shelf.patchCur = { p1: 'feature' };
    a.shelf.gone = { old: 'old' };
    a.shelf.order = a.shelf.order.filter((x: string) => x !== 'old');
    delete (a.shelf.names as Record<string, string>).old;
    save(a);

    // Tab B never saw that. It renames p2 and saves its whole object.
    b.shelf.names.p2 = 'TWO';
    save(b);

    const now = materializeCarry(PageHandle.load(stored!));
    ok(now.patchCur?.p1 === 'feature', `stale tab kept patchCur: ${JSON.stringify(now.patchCur)}`);
    ok(now.gone?.old === 'old', `stale tab kept the gone tombstone: ${JSON.stringify(now.gone)}`);
    ok(!now.order.includes('old'), `the deleted page did not come back: ${now.order}`);
    ok(now.names.p2 === 'TWO', 'the stale tab\'s own change landed');
    // B's live object now shows A's changes, its next save is not stale.
    ok(b.shelf.patchCur?.p1 === 'feature' && !b.shelf.order.includes('old'), 'caller object adopted the merge');
}

// — record keys merge per key, removals stick ————————————————————
{
    stored = null;
    const a = tab();
    a.shelf.order = ['x', 'y'];
    a.shelf.names = { x: 'x', y: 'y' };
    a.shelf.pub = { x: true };
    save(a);
    const b = tab();
    a.shelf.pub = { x: true, y: true }; // A publishes y
    save(a);
    delete (b.shelf.pub as Record<string, boolean>).x; // B unpublishes x
    save(b);
    const now = materializeCarry(PageHandle.load(stored!));
    ok(now.pub?.y === true && now.pub?.x === undefined, `per-key merge: ${JSON.stringify(now.pub)}`);
}

// — arrays: an unchanged-elsewhere array takes this tab's order whole;
//   a concurrently changed one merges as a set ——————————————————
{
    stored = null;
    const a = tab();
    a.shelf.order = ['a', 'b', 'c'];
    save(a);
    const b = tab();
    b.shelf.order = ['c', 'b', 'a']; // reorder, nobody else touched order
    save(b);
    ok(materializeCarry(PageHandle.load(stored!)).order.join() === 'c,b,a', 'reorder lands whole');
    a.shelf.order.push('d'); // A is stale (still a,b,c + d)
    save(a);
    const order = materializeCarry(PageHandle.load(stored!)).order;
    ok(order.join() === 'c,b,a,d', `concurrent add merges into the newer order: ${order}`);
}

// — a tab that changed nothing writes nothing ——————————————————
{
    const t = tab();
    const before = stored;
    save(t);
    ok(stored === before, 'no-op save leaves the stored bytes alone');
}

console.log(`shelfmerge: ${pass} ok, ${fail} failed`);
process.exit(fail ? 1 : 0);
