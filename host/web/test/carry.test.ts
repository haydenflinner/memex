// carry.test.ts. The bookshelf manifest as a doc: the `meta.carry.*`
// codec round-trips through real wasm PageHandles, a legacy JSON
// manifest imports field-by-field, and two devices' manifests merge
// to a union. Needs `npm run wasm:lite` once; skips with a note when
// the lite pkg isn't built.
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
const stable = (v: unknown): string => {
    if (Array.isArray(v)) return `[${v.map(stable).join(',')}]`;
    if (v && typeof v === 'object')
        return `{${Object.keys(v)
            .sort()
            .map((k) => `${JSON.stringify(k)}:${stable((v as Record<string, unknown>)[k])}`)
            .join(',')}}`;
    return JSON.stringify(v);
};
const eq = <T>(a: T, b: T, label: string) =>
    ok(stable(a) === stable(b), `${label}: ${stable(a)} != ${stable(b)}`);

const pkgJs = join(dirname(fileURLToPath(import.meta.url)), '../../wasm/pkg-lite/literate_wasm.js');
const pkgBin = pkgJs.replace(/\.js$/, '_bg.wasm');
if (!existsSync(pkgJs) || !existsSync(pkgBin)) {
    console.log('carry: wasm pkg-lite not built — skipping (npm run wasm:lite)');
    process.exit(0);
}
const wasm = await import(pkgJs);
wasm.initSync({ module: readFileSync(pkgBin) });
const { PageHandle } = wasm;
const { materializeCarry, writeCarry, importLegacyCarry } = await import('../src/carry.ts');

// — round-trip: writeCarry → meta entries → materializeCarry ————
{
    const h = PageHandle.empty();
    const shelf = {
        order: ['a', 'b'],
        current: 'a',
        names: { a: 'one', b: 'two' },
        gone: { old: 'oldid' },
        pub: { a: true },
        book: { b: 'one' },
        bookVer: 3,
    };
    ok(writeCarry(h, shelf as any), 'writeCarry reports the change');
    eq(materializeCarry(h), shelf as any, 'materialize round-trips every field');
    ok(!writeCarry(h, shelf as any), 'an unchanged save writes nothing');
}

// — absent vs empty vs torn ————————————————————————————————————
{
    const h = PageHandle.empty();
    writeCarry(h, { order: ['x'], current: 'x', names: { x: 'ex' } } as any);
    const shelf = materializeCarry(h);
    ok(shelf.pub === undefined && shelf.gone === undefined, 'never-written fields stay absent');
    h.metaSet('carry.order', 'not json {');
    ok(materializeCarry(h).order.length === 0, 'a torn field reads as absent, not fatal');
    h.metaSet('carry.pub', '');
    ok(materializeCarry(h).pub === undefined, 'blank entry reads as absent');
}

//, save→load persists the doc —————————————————————————————————
{
    const h = PageHandle.empty();
    writeCarry(h, { order: ['a'], current: 'a', names: { a: 'one' }, livePos: { 'a:s': [1, 2] } } as any);
    const again = PageHandle.load(h.save());
    eq(materializeCarry(again).names, { a: 'one' }, 'reloaded doc materializes');
}

//, legacy JSON manifest imports field-by-field ————————————————
{
    const legacy = JSON.stringify({
        order: ['p1', 'p2'],
        current: 'p2',
        names: { p1: 'one' },
        seedGone: { pong: true },
        patchCur: { p1: 'draft' },
        bookVer: 4,
    });
    const h = PageHandle.empty();
    importLegacyCarry(h, legacy);
    const shelf = materializeCarry(h);
    eq(shelf.order, ['p1', 'p2'], 'legacy order migrates');
    eq(shelf.current, 'p2', 'legacy current migrates');
    eq(shelf.gone, { pong: true }, 'legacy tombstones migrate');
    eq(shelf.patchCur, { p1: 'draft' }, 'legacy patch state migrates');
    eq(shelf.bookVer, 4, 'legacy version markers migrate');
    const bad = PageHandle.empty();
    importLegacyCarry(bad, '{oops');
    ok(materializeCarry(bad).order.length === 0, 'corrupt legacy JSON imports nothing');
}

//, merge: two devices' manifests converge field-wise ———————————
{
    const a = PageHandle.empty();
    a.setPeerId('1001');
    const b = PageHandle.empty();
    b.setPeerId('2002');
    // A common base both sides hold.
    writeCarry(a, { order: ['a'], current: 'a', names: { a: 'one' } } as any);
    b.merge(a.exportSince(new Uint8Array()));
    // Divergent edits: different fields merge, same field LWWs.
    writeCarry(a, { order: ['a', 'x'], current: 'a', names: { a: 'one', x: 'ex' }, gone: { old: 'o' } } as any);
    writeCarry(b, { order: ['a', 'y'], current: 'a', names: { a: 'one', y: 'why' }, pub: { y: true } } as any);
    a.merge(b.exportSince(new Uint8Array()));
    b.merge(a.exportSince(new Uint8Array()));
    const wa = materializeCarry(a);
    const wb = materializeCarry(b);
    eq(wa, wb, 'devices converge on identical manifests');
    ok(wa.gone?.old === 'o' && wa.pub?.y === true, 'different-field writes both land');
    ok(wa.names?.x === 'ex' && wa.names?.y === 'why', 'concurrent name adds on distinct keys converge');
    ok(
        (wa.order?.length === 2 && wa.order.includes('x')) || wa.order?.includes('y'),
        'order is LWW — one device\'s ordering wins whole',
    );
    // A key deleted on one side clears on the other after sync.
    const ws2 = materializeCarry(a);
    delete (ws2.names as Record<string, string>).x;
    writeCarry(a, ws2);
    b.merge(a.exportSince(new Uint8Array()));
    ok(materializeCarry(b).names?.x === undefined, 'a deleted record key clears on merge');
}

//, hostile key names round-trip ———————————————————————————————
{
    const h = PageHandle.empty();
    // a literal's `__proto__:` sets the prototype, never a key,
    // a null-proto object is the only way to carry one.
    const names = Object.create(null) as Record<string, string>;
    names.a = 'one';
    names['__proto__'] = 'proto';
    names['x.y'] = 'dotted';
    writeCarry(h, { order: ['a'], current: 'a', names } as any);
    const shelf = materializeCarry(h);
    ok(
        Object.hasOwn(shelf.names as object, '__proto__') && (shelf.names as any)['__proto__'] === 'proto',
        'a page named __proto__ is a key, not a prototype write',
    );
    eq((shelf.names as any)['x.y'], 'dotted', 'a dotted page name round-trips');
}

console.log(`carry: ${pass} ok, ${fail} failed`);
process.exit(fail ? 1 : 0);
