// glue.mjs: the JS host for a baked page's wasm (⚡/page-bake). It serves the
// module's `env.n{id}_{params}_{ret}` imports by native name from the bake
// manifest, over the module's own heap (layout from mimas/search/driver.mjs:
// str [tag=2][data][len][cap] + bytes at data; array [tag=1][data][len][cap]
// + i64 words), and collects the page's top-level echoes in order.
//
// Classes: i = i64 (BigInt), f = f64 (Number), b = i32 0/1, w = an i64 word
// (an int's value, a float's bits, or a heap pointer).

// `inputs` are the page's run-time values: `sys::arg(i)` answers inputs[i]
// as a string (index 0 is the page's name, as a script's path is), or null.
// The bake rewrites each widget's `let` to read one, so a slider move
// re-runs the module with new inputs instead of recompiling the page.
export function makeHost(manifest, inputs = []) {
    let X = null, dv = null;
    const fresh = () => { if (!dv || dv.buffer !== X.memory.buffer) dv = new DataView(X.memory.buffer); };
    const cb = new ArrayBuffer(8), cd = new DataView(cb);
    const asF = (w) => { cd.setBigInt64(0, BigInt(w), true); return cd.getFloat64(0, true); };
    const asW = (f) => { cd.setFloat64(0, f, true); return cd.getBigInt64(0, true); };
    const strs = manifest.strs ?? [];
    const STR = 2, ARR = 1;
    function alloc(n) {
        const hp = X.__hp.value;
        const need = hp + n, have = X.memory.buffer.byteLength;
        if (need > have) X.memory.grow(Math.ceil((need - have) / 65536));
        X.__hp.value = (hp + n + 7) & ~7;
        return hp;
    }
    function strOf(w) {
        const p = Number(w);
        if (p >= 16 && !(p & 7)) {
            fresh();
            if (p + 12 <= dv.byteLength && dv.getUint32(p, true) === STR) {
                const d = dv.getUint32(p + 4, true), n = dv.getUint32(p + 8, true);
                return new TextDecoder().decode(new Uint8Array(dv.buffer, d, n));
            }
        }
        return strs[p] ?? '';
    }
    function writeStr(s) {
        const bytes = new TextEncoder().encode(s);
        const h = alloc(16 + bytes.length);
        fresh();
        dv.setUint32(h, STR, true);
        dv.setUint32(h + 4, h + 16, true);
        dv.setUint32(h + 8, bytes.length, true);
        dv.setUint32(h + 12, bytes.length, true);
        new Uint8Array(dv.buffer, h + 16, bytes.length).set(bytes);
        return BigInt(h);
    }
    function words(w) {
        const p = Number(w);
        fresh();
        if (dv.getUint32(p, true) !== ARR) throw new Error(`not an array at ${p}`);
        const d = dv.getUint32(p + 4, true), n = dv.getUint32(p + 8, true);
        return Array.from({ length: n }, (_, i) => dv.getBigInt64(d + i * 8, true));
    }
    const echoes = [];
    // a float-class arg arrives as a Number; a word-class one as its bits
    const fl = (v, c) => (c === 'f' ? v : asF(v));
    const it = (v, c) => (c === 'f' ? Math.trunc(v) : Number(v));
    const ret = (v, r, kind) => {
        if (r === 'f') return Number(v);
        if (r === 'b') return v ? 1 : 0;
        if (r === 'i') return BigInt(Math.trunc(Number(v)));
        // w: a float result travels as bits, an int or pointer as itself
        return kind === 'float' ? asW(Number(v)) : typeof v === 'bigint' ? v : BigInt(Math.trunc(v));
    };
    const missing = new Set();
    function serve(id, ps, r) {
        const name = manifest.natives[id] ?? `n${id}`;
        const f1 = (op) => (a) => ret(op(fl(a, ps[0])), r, 'float');
        const f2 = (op) => (a, b) => ret(op(fl(a, ps[0]), fl(b, ps[1])), r, 'float');
        switch (name) {
            case 'float::ln': return f1(Math.log);
            case 'float::exp': return f1(Math.exp);
            case 'float::cos': return f1(Math.cos);
            case 'float::abs': return f1(Math.abs);
            case 'float::floor': return f1(Math.floor);
            case 'float::ceil': return f1(Math.ceil);
            // Rust rounds half away from zero; JS Math.round rounds half up
            case 'float::round': return f1((x) => Math.sign(x) * Math.round(Math.abs(x)));
            case 'float::pow': return f2(Math.pow);
            case 'float::atan2': return f2(Math.atan2);
            case 'float::hypot': return f2(Math.hypot);
            case 'float::max': return f2(Math.max);
            case 'float::to_int': return (a) => ret(Math.trunc(fl(a, ps[0])), r, 'int');
            case 'int::max': return (a, b) => ret(Math.max(it(a, ps[0]), it(b, ps[1])), r, 'int');
            case 'int::min': return (a, b) => ret(Math.min(it(a, ps[0]), it(b, ps[1])), r, 'int');
            case '[float]::sum': return (a) => ret(words(a).reduce((s, w) => s + asF(w), 0), r, 'float');
            case 'str::repeat': return (s, n) => writeStr(strOf(s).repeat(Math.max(0, it(n, ps[1]))));
            case 'str::slice': return (s, a, b) => {
                const cs = [...strOf(s)];
                return writeStr(cs.slice(it(a, ps[1]), it(b, ps[2])).join(''));
            };
            case 'std::sys::arg': return (i) => {
                const v = inputs[it(i, ps[0])];
                return v == null ? ret(0n, r, 'int') : writeStr(String(v));
            };
            case 'str::ord': return (s) => ret(strOf(s).codePointAt(0) ?? 0, r, 'int');
            case 'echo': return (v) => { echoes.push({ cls: ps[0], v }); return ret(0, r, 'int'); };
            default:
                return (...args) => { missing.add(name); throw new Error(`bake: native ${name} has no JS form`); };
        }
    }
    function imports(module) {
        const env = {};
        for (const i of WebAssembly.Module.imports(module)) {
            const m = /^n(\d+)_([a-z]*)_([a-z]*)$/.exec(i.name);
            if (i.module === 'env' && m) env[i.name] = serve(m[1], m[2], m[3]);
        }
        return { env };
    }
    /** An echoed value as JS: a number, or a string for a heap string. */
    function value(e) {
        if (e.cls === 'f') return e.v;
        if (e.cls === 'i') return Number(e.v);
        const p = Number(e.v);
        fresh();
        if (p >= 16 && !(p & 7) && p + 12 <= dv.byteLength && dv.getUint32(p, true) === STR) return strOf(e.v);
        return asF(e.v);
    }
    return { imports, bind: (x) => { X = x; }, echoes, value, missing };
}
