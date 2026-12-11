// bench.mjs: host a wasmgen module (from `sdfemit`) in node or a browser
// and time its exported `bench(n)` on the spike's grid.
// usage (node): node bench.mjs <x.wasm> <x.json> [n] [reps]
export async function run(bytes, man, n = 256, reps = 5, log = console.log, fn = 'bench') {
    const cb = new DataView(new ArrayBuffer(8));
    const asF = (w) => { cb.setBigInt64(0, BigInt(w), true); return cb.getFloat64(0, true); };
    const asW = (f) => { cb.setFloat64(0, f, true); return cb.getBigInt64(0, true); };
    const tc = performance.now();
    const mod = await WebAssembly.compile(bytes);
    const compile_ms = performance.now() - tc;
    const printed = [];
    const calls = {};
    const env = {};
    for (const imp of WebAssembly.Module.imports(mod)) {
        if (imp.kind === 'global') {
            env[imp.name] = new WebAssembly.Global({ value: imp.name === '__fuel' ? 'i64' : 'i32', mutable: true }, imp.name === '__fuel' ? 0n : 0);
            continue;
        }
        if (imp.kind !== 'function') continue;
        const [, id, ps, r] = imp.name.match(/^n(\d+)_(\w*)_(\w)$/);
        const name = man.natives[id] ?? imp.name;
        const fl = (v, c) => (c === 'f' ? v : asF(v));
        const out = (v) => (r === 'f' ? v : r === 'w' ? asW(v) : r === 'i' ? BigInt(Math.trunc(v)) : r === 'b' ? (v ? 1 : 0) : undefined);
        calls[name] = 0;
        let f;
        const F = {
            'float::clamp': (a, lo, hi) => Math.min(Math.max(a, lo), hi),
            'float::sqrt': Math.sqrt, 'float::abs': Math.abs, 'float::floor': Math.floor,
            'float::min': Math.min, 'float::max': Math.max,
        }[name];
        if (name.endsWith('::print')) f = (...a) => { printed.push(a.map((v, i) => (ps[i] === 'f' ? v : asF(v)))); return out(0); };
        else if (F) f = (...a) => { calls[name]++; return out(F(...a.map((v, i) => fl(v, ps[i])))); };
        else f = (...a) => { calls[name]++; return out(0); };
        env[imp.name] = f;
    }
    if (n === 'top') {
        const inst = await WebAssembly.instantiate(mod, { env });
        inst.exports[man.exports['<top>']]();
        log(JSON.stringify(printed));
        return printed;
    }
    const exportName = man.exports[fn];
    if (!exportName) throw new Error(`no ${fn} export;`+' skipped: ' + man.skipped.join('; '));
    let best = Infinity, sum = 0;
    for (let k = 0; k < reps; k++) {
        // fresh instance per rep: the bump arena never frees
        const inst = await WebAssembly.instantiate(mod, { env });
        const f = inst.exports[exportName];
        const t = performance.now();
        sum = f(BigInt(n));
        const dt = performance.now() - t;
        if (k === 0) log(`arena after rep 0: ${inst.exports.__hp?.value ?? '?'} bytes`);
        best = Math.min(best, dt);
    }
    const pts = n * n;
    const res = { fn, n, compile_ms: +compile_ms.toFixed(1), best_ms: +best.toFixed(2), points_per_s: Math.round(pts / (best / 1000)), sum, imports: calls };
    log(JSON.stringify(res));
    return res;
}

if (typeof process !== 'undefined' && process.argv?.[1]?.endsWith('bench.mjs')) {
    const { readFileSync } = await import('node:fs');
    const [w, j, n = '256', reps = '5', fn = 'bench'] = process.argv.slice(2);
    await run(readFileSync(w), JSON.parse(readFileSync(j, 'utf8')), n === 'top' ? 'top' : +n, +reps, console.log, fn);
}
