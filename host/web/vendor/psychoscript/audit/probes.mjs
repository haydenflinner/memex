// Adversarial probes for the vendored psychoscript. Run: node probes.mjs <dist/index.js> [group]
const [, , dist, group = 'escape'] = process.argv;
const { Runtime, Host } = await import(dist);
const leaks = [];
class Secret { constructor() { this.token = 'host-secret'; } method() { return 1; } }
const make = (limits = { timeoutMs: 2000, maxOutputBytes: 4096 }) => Runtime.make({
  limits,
  globals: () => ({
    data: Host.fn(() => ({ a: 1, nested: { b: [1, 2] }, fn: () => 'host-fn-called', get g() { leaks.push('host getter ran'); return 7; } })),
    inst: Host.fn(() => new Secret()),
    hostfn: Host.fn(() => (() => 'inner')),
    boom: Host.fn(() => { const e = new TypeError('bad'); e.fn = () => 1; e.obj = { deep: true }; Object.defineProperty(e, 'getter', { get() { leaks.push('error getter ran'); return () => 1; }, enumerable: true }); throw e; }),
    take: Host.fn(([v]) => { leaks.push(`take saw ${typeof v} proto=${v && Object.getPrototypeOf(v) === Object.prototype} keys=${v && typeof v === 'object' ? Object.keys(v) : ''}`); return v; }),
    plain: (x) => `plain:${x}`,
  }),
});
const only = process.argv[4];
const run = async (name, code, limits) => {
  if (only && only !== name) return;
  console.error('start', name);
  const t0 = performance.now();
  const r = await make(limits).execute(code);
  const ms = Math.round(performance.now() - t0);
  const out = r.ok ? JSON.stringify(r.value) : `${r.error.kind}: ${r.error.message.split('\n')[0]}`;
  console.log(`[${name}] ${ms}ms ok=${r.ok} ${out.slice(0, 1600)}`);
};
if (group === 'escape') {
  await run('ctor-chain', `const out = {};
    for (const [k, v] of Object.entries({ arrow: () => 1, fn: function () {}, arr: [], str: '', num: 1, obj: {}, cls: class {}, gen: function* () {}, af: async () => 1 })) {
      try { const F = v.constructor.constructor; out[k] = typeof F + ':' + (() => { try { return String(F('return globalThis')()); } catch (e) { return 'throw ' + e.message.slice(0, 60); } })(); }
      catch (e) { out[k] = 'throw ' + e.message.slice(0, 60); }
    }
    return out;`);
  await run('host-return', `const d = data(); const f = hostfn(); const i = (() => { try { return inst(); } catch (e) { return 'inst throws: ' + e.message.slice(0, 80); } })();
    return { proto: Object.getPrototypeOf(d) === Object.prototype, dunder: d.__proto__ === Object.prototype, g: d.g, fnType: typeof d.fn, fnCall: typeof d.fn === 'function' ? d.fn() : null,
      fnCtor: (() => { try { return d.fn.constructor.constructor('return 1')(); } catch (e) { return 'throw ' + e.message.slice(0, 50); } })(),
      inner: typeof f, innerCall: f(), innerCtor: f.constructor === Function, i };`);
  await run('host-error', `try { boom(); } catch (e) {
      return { isTypeError: e instanceof TypeError, proto: Object.getPrototypeOf(e) === TypeError.prototype, keys: Object.keys(e), fn: typeof e.fn, obj: e.obj, getter: typeof e.getter, stack: typeof e.stack,
        ctor: (() => { try { return e.constructor.constructor('return 1')(); } catch (x) { return 'throw ' + x.message.slice(0, 50); } })() }; }`);
  await run('ambient', `const names = ['globalThis','window','self','document','localStorage','sessionStorage','indexedDB','fetch','XMLHttpRequest','WebSocket','importScripts','postMessage','navigator','process','Buffer','setTimeout','setInterval','setImmediate','queueMicrotask','performance','WebAssembly','Atomics','SharedArrayBuffer','Proxy','Reflect','eval','Worker','crypto','Date','__lit','__ninajs_lit'];
    const out = {}; for (const n of names) { try { out[n] = typeof eval === 'x' ? 0 : (new Function ? 1 : 0); } catch (e) {} }
    return 'see next';`);
  await run('ambient2', `const r = {}; ${['globalThis','window','self','document','localStorage','sessionStorage','indexedDB','fetch','XMLHttpRequest','WebSocket','importScripts','postMessage','navigator','process','Buffer','setTimeout','setInterval','setImmediate','queueMicrotask','performance','WebAssembly','Atomics','SharedArrayBuffer','Proxy','Reflect','eval','Worker','crypto','Date','__lit','__ninajs_lit'].map((n) => `try { r.${n} = typeof ${n}; } catch (e) { r.${n} = 'throw'; }`).join(' ')} r.thisTop = typeof this; return r;`);
  await run('require-fs', `try { return typeof require('fs'); } catch (e) { return 'throw ' + e.message.slice(0, 80); }`);
  await run('import-fs', `import fs from 'fs'; return typeof fs;`);
  await run('dyn-import', `return import('data:text/javascript,1');`);
  await run('callee-caller', `function f() { try { return [typeof arguments.callee, typeof f.caller, typeof f.arguments]; } catch (e) { return 'throw ' + e.message.slice(0, 80); } } return f();`);
  await run('with-stmt', `with ({}) { return 1; }`);
  await run('pollute', `Object.prototype.polluted = 'yes'; Array.prototype.push = () => 'hijacked'; String.prototype.trim = () => 'x'; return take({ q: 1 });`);
  console.log('host after pollute:', ({}).polluted, typeof [].push, ' '.trim());
  await run('pollute-next-run', `return [({}).polluted ?? null, typeof Array.prototype.push];`);
  await run('send-fn', `try { take({ f: () => 1 }); return 'sent'; } catch (e) { return 'throw ' + e.message.slice(0, 80); }`);
  await run('send-tostring', `return take({ toString() { return 'evil'; }, valueOf() { return 1; } });`);
  await run('plain-fn', `return [plain('x'), (() => { try { return plain.constructor.constructor('return 1')(); } catch (e) { return 'throw ' + e.message.slice(0, 50); } })()];`);
  await run('symbol', `return [typeof Symbol.for('x'), Object.getOwnPropertySymbols(data()).length, typeof Symbol.unscopables, String(Symbol.iterator in [])];`);
  console.log('host-side effects:', JSON.stringify(leaks));
}
if (group === 'limits') {
  await run('infinite-loop', `while (true) {}`, { timeoutMs: 500 });
  await run('deep-recursion', `function f(n) { return f(n + 1) + 1; } return f(0);`, { timeoutMs: 3000 });
  await run('huge-array', `try { return new Array(1e9).length; } catch (e) { return 'throw ' + e.message; }`, { timeoutMs: 2000 });
  await run('huge-fill', `try { return Array.from({ length: 2e7 }, (_, i) => i).length; } catch (e) { return 'throw ' + e.message; }`, { timeoutMs: 2000 });
  await run('string-doubling', `let s = 'x'; try { while (true) s += s; } catch (e) { return 'throw ' + e.message + ' at ' + s.length; }`, { timeoutMs: 2000 });
  await run('repeat', `try { return 'x'.repeat(2 ** 30).length; } catch (e) { return 'throw ' + e.message; }`, { timeoutMs: 2000 });
  await run('sort-callback', `const a = Array.from({ length: 2e6 }, (_, i) => i); a.sort((x, y) => y - x); return a[0];`, { timeoutMs: 300 });
  await run('redos', `return /(a+)+$/.test('a'.repeat(32) + 'b');`, { timeoutMs: 300 });
  await run('json-deep', `try { return JSON.parse('['.repeat(200000) + ']'.repeat(200000)).length; } catch (e) { return 'throw ' + e.message.slice(0, 80); }`, { timeoutMs: 2000 });
  await run('output-cap', `for (let i = 0; i < 1e5; i++) console.log('line ' + i); return 1;`, { timeoutMs: 2000, maxOutputBytes: 1000 });
  await run('promise-flood', `for (let i = 0; i < 1e6; i++) new Promise(() => {}); return 1;`, { timeoutMs: 2000 });
}
if (group === 'memory') {
  const before = process.memoryUsage().heapUsed;
  await run('alloc-many', `const keep = []; while (true) keep.push(new Array(5e6).fill(1.5));`, { timeoutMs: 1500 });
  console.log('heap grew MB', Math.round((process.memoryUsage().heapUsed - before) / 1e6));
}
