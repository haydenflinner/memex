// run.mjs: run a baked module under node and print its echoes (a probe).
//   node tools/bake/run.mjs page.wasm page.json [input1 input2 ...]
import { readFileSync } from 'node:fs';
import { makeHost } from './glue.mjs';
const [wasmPath, manPath, ...inputs] = process.argv.slice(2);
const man = JSON.parse(readFileSync(manPath, 'utf8'));
const mod = new WebAssembly.Module(readFileSync(wasmPath));
const host = makeHost(man, [wasmPath, ...inputs]);
const inst = new WebAssembly.Instance(mod, host.imports(mod));
host.bind(inst.exports);
const t0 = performance.now();
inst.exports.b0();
const ms = performance.now() - t0;
console.log(JSON.stringify({ ms: Math.round(ms), status: Number(inst.exports.__status.value), echoes: host.echoes.map((e) => host.value(e)) }));
