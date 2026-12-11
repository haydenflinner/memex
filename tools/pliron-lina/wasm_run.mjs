#!/usr/bin/env node
// Run a fixture under the linked pliron wasm module and print what the
// interpreter-side comparison expects: the TEST_VALUE Display text (or
// `ERR <err>`). Exit 0 on a resolved value, 1 on a run error.
//
//   node wasm_run.mjs <mimas.wasm> <fixture.lina>
import { readFileSync } from "node:fs";

const [wasmPath, srcPath] = process.argv.slice(2);
if (!wasmPath || !srcPath) {
  console.error("usage: node wasm_run.mjs <mimas.wasm> <fixture.lina>");
  process.exit(2);
}
const buf = readFileSync(wasmPath);
const mod = new WebAssembly.Module(buf);
const imports = {};
for (const imp of WebAssembly.Module.imports(mod)) {
  const m = (imports[imp.module] ??= {});
  if (imp.kind === "function") m[imp.name] = () => 0;
  else if (imp.kind === "memory")
    m[imp.name] = new WebAssembly.Memory({ initial: 2 });
  else if (imp.kind === "table")
    m[imp.name] = new WebAssembly.Table({ initial: 64, element: "anyfunc" });
  else if (imp.kind === "global")
    m[imp.name] = new WebAssembly.Global({ value: "i32", mutable: true }, 0);
}
const inst = new WebAssembly.Instance(mod, imports);
const ex = inst.exports;

const src = readFileSync(srcPath);
const sp = ex.lina_wasm_alloc(src.length);
new Uint8Array(ex.memory.buffer, sp, src.length).set(src);
const status = ex.lina_wasm_run(sp, src.length);
const rp = ex.lina_wasm_result_ptr();
const rl = ex.lina_wasm_result_len();
const text = new TextDecoder().decode(
  new Uint8Array(ex.memory.buffer, rp, rl),
);
console.log(text);
process.exit(status);
