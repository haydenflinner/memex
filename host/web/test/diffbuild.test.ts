// node test/diffbuild.test.ts. The [[diff]] page's compile cache:
// descriptor → content key → artifact. Client and server compute the
// SAME key from the same descriptor (webcrypto vs node:crypto, the
// parity is the point), the kv index survives a blob sweep, and a
// store hit skips the bridge entirely.
//
// The tail is a REAL end-to-end. A node http server running
// scripts/diffbuildBridge.mjs' handler in front of the actual
// rustc/cargo toolchain. It only runs with DIFFBUILD_E2E=1, so the
// suite doesn't require a Rust install.
import { srcMode, descriptorOf, buildKeyOf, sha256Hex, buildPair, FLAGS, type BuildStore, type PairRef } from '../src/diffbuild.ts';
import * as DB from '../scripts/diffbuild.mjs';

let fails = 0;
const ok = (name: string, cond: boolean, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};

const SRC = '#![no_std]\n#[panic_handler]\nfn p(_: &core::panic::PanicInfo) -> ! { loop {} }\n#[unsafe(no_mangle)] pub extern "C" fn k_x(i: i32) -> i32 { i + 1 }\n';

// ---- mode detection (client and server must agree) -------------------
ok('no_std detected', srcMode(SRC) === 'nostd');
ok('std when no attr', srcMode('pub fn k_x() {}') === 'std');
ok('fn main → native probe', srcMode('fn main() { println!("x"); }') === 'native');
ok('server agrees on nostd', DB.srcMode(SRC) === 'nostd');
ok('server agrees on std', DB.srcMode('pub fn k_x() {}') === 'std');
ok('server agrees on native', DB.srcMode('fn main() {}') === 'native');
ok('FLAGS parity', JSON.stringify(FLAGS) === JSON.stringify(DB.FLAGS));

// ---- key parity: client webcrypto == server node:crypto --------------
const caps = { v: 1, toolchain: 'nightly-x', rustc: 'rustc 1.x-nightly (abc)', backend: 'b'.repeat(64), wld: 'w'.repeat(64), env: 'e'.repeat(64) };
const src = await sha256Hex(SRC);
const clientKey = await buildKeyOf(descriptorOf(caps, 'nostd', src));
const serverKey = DB.buildKeyOf(DB.descriptorOf({ ...caps, mode: 'nostd', src }));
ok('client key == server key', clientKey === serverKey, `${clientKey} vs ${serverKey}`);
ok('key is sha256 hex', /^[0-9a-f]{64}$/.test(clientKey));
const otherSrc = await sha256Hex(SRC + ' ');
ok('whitespace change re-keys', (await buildKeyOf(descriptorOf(caps, 'nostd', otherSrc))) !== clientKey);
ok('mode change re-keys', (await buildKeyOf(descriptorOf(caps, 'std', src))) !== clientKey);
ok('backend rev re-keys', (await buildKeyOf(descriptorOf({ ...caps, backend: 'c'.repeat(64) }, 'nostd', src))) !== clientKey);

// ---- buildPair against a stub bridge ----------------------------------
{
    // A tiny valid wasm pair isn't needed, buildPair never
    // instantiates; opaque bytes prove the store path.
    const bytes = (n: number) => new Uint8Array([0, 0x61, 0x73, 0x6d, n]);
    const posts: any[] = [];
    const realFetch = globalThis.fetch;
    const blobs = new Map<string, Uint8Array>();
    const kv = new Map<string, PairRef>();
    const store: BuildStore = { get: async (k) => kv.get(k) ?? null, put: async (k, r) => void kv.set(k, r) };
    const io = {
        getBlob: async (h: string) => blobs.get(h) ?? null,
        putBlob: async (b: Uint8Array) => { const h = 'h' + b[4]; blobs.set(h, b); return h; },
    };
    globalThis.fetch = (async (url: any, init?: any) => {
        if (init?.method === 'POST') {
            posts.push(JSON.parse(init.body));
            return new Response(JSON.stringify({ v: 1, key: 'k', cached: false, mode: 'nostd', llvm: btoa(String.fromCharCode(...bytes(1))), pliron: btoa(String.fromCharCode(...bytes(2))), log: 'ok' }));
        }
        return new Response(JSON.stringify(caps));
    }) as typeof fetch;
    try {
        const r1 = await buildPair(SRC, io, '/fake', store);
        ok('first build compiles', !('error' in r1) && r1.cached === 'built', JSON.stringify(r1));
        ok('pair bytes returned', !('error' in r1) && r1.llvm[4] === 1 && r1.pliron[4] === 2);
        ok('index written', !('error' in r1) && kv.get(r1.key)?.llvm === 'h1');
        ok('one POST', posts.length === 1);

        const r2 = await buildPair(SRC, io, '/fake', store);
        ok('second build is an idb hit', !('error' in r2) && r2.cached === 'idb');
        ok('no second POST', posts.length === 1);

        // A swept pair (index lives, blobs gone) falls through to
        // the bridge and re-stores.
        blobs.clear();
        const r3 = await buildPair(SRC, io, '/fake', store);
        ok('swept pair rebuilds', !('error' in r3) && r3.cached === 'built' && posts.length === 2);
    } finally {
        globalThis.fetch = realFetch;
    }
}

// ---- bridge: no server → clean fallback --------------------------------
{
    const realFetch = globalThis.fetch;
    globalThis.fetch = (() => Promise.reject(new Error('conn refused'))) as typeof fetch;
    try {
        const r = await buildPair(SRC, { getBlob: async () => null, putBlob: async () => 'x' }, '/fake');
        ok('no bridge → noBridge error', 'error' in r && r.noBridge === true);
    } finally {
        globalThis.fetch = realFetch;
    }
}

// ---- native run-diff primitives ------------------------------------
ok('identical stdout → null', DB.firstStdoutDiff('a\nb\nc\n', 'a\nb\nc\n') === null);
ok('first differing line named', DB.firstStdoutDiff('a\nb\nc\n', 'a\nX\nc\n')?.line === 2);
ok('diff carries both sides', JSON.stringify(DB.firstStdoutDiff('a\nb\n', 'a\nZ\n')) === JSON.stringify({ line: 2, llvm: 'b', pliron: 'Z' }));
ok('length diff counts', DB.firstStdoutDiff('a\n', 'a\nb\n')?.line === 2);
ok('crlf normalized', DB.firstStdoutDiff('a\r\nb\r\n', 'a\nb\n') === null);

// ---- REAL end-to-end (DIFFBUILD_E2E=1): the handler + the toolchain ----
if (process.env.DIFFBUILD_E2E) {
    const { createServer } = await import('node:http');
    const { handleDiffBuild } = await import('../scripts/diffbuildBridge.mjs');
    const server = createServer((req, res) => void handleDiffBuild(req, res));
    await new Promise((r) => server.listen(0, r));
    const base = `http://127.0.0.1:${(server.address() as any).port}`;
    try {
        const capsRes = await fetch(`${base}/lit-diffbuild`);
        const realCaps = await capsRes.json();
        ok('caps has a rustc', /rustc/.test(realCaps.rustc), realCaps.rustc);
        const t0 = Date.now();
        const post = async (source: string) =>
            (await fetch(`${base}/lit-diffbuild`, { method: 'POST', body: JSON.stringify({ source }) })).json();
        const m1 = await post(SRC);
        ok('bridge compiled', !!m1.llvm && !!m1.pliron, m1.error);
        ok('pair instantiates', m1.llvm.length > 8 && m1.pliron.length > 8);
        const m2 = await post(SRC);
        ok('second POST is a cache hit', m2.cached === true);
        ok('same key both ways', m1.key === m2.key);
        console.log(`   e2e: cold ${m1.ms}ms, total ${Date.now() - t0}ms`);

        // Native leg, a probe source (fn main + k_* registry) compiled
        // to two exes and run; the stdout diff verdict comes back.
        const NATIVE = 'fn main() { for i in 0..3 { println!("k_x {i} {}", i * 7); } }\n';
        const n1 = await post(NATIVE);
        ok('native mode detected', n1.mode === 'native');
        ok('native run verdict', n1.run && n1.run.same === true, JSON.stringify(n1.run));
        ok('native lines counted', n1.run?.lines === 3, JSON.stringify(n1.run));
        ok('native exits clean', n1.run?.exit?.[0] === 0 && n1.run?.exit?.[1] === 0);
        // and re-run: compile-cached but freshly executed.
        const n2 = await post(NATIVE);
        ok('native rerun on cached build', n2.run && n2.run.same === true);
        ok('native no wasm bytes shipped', n1.llvm === null && n1.pliron === null);
    } finally {
        server.close();
    }
} else {
    console.log('   (set DIFFBUILD_E2E=1 to run the real rustc/cargo bridge test)');
}

if (fails) {
    console.error(`${fails} failed`);
    process.exit(1);
}
console.log('all ok');
