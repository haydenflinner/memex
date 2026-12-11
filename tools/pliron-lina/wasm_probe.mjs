#!/usr/bin/env node
// Probe the wasm32 `jit::Layout` out of a standalone `mimas_plwasm.wasm`
// build: `mimas_wasm_layout` returns `layout_pairs(jit::layout())` — the
// wasm32 offsets/discriminants `emit_module(.., wasm=true)` needs.
//
//   node wasm_probe.mjs <probe.wasm> <out.txt>
//
// Writes the u64 pairs space-separated; pliron-mimas --wasm reads them
// via `vm::bc::jit::layout_from_pairs`.
import { readFileSync, writeFileSync } from "node:fs";

const [wasmPath, outPath] = process.argv.slice(2);
if (!wasmPath || !outPath) {
  console.error("usage: node wasm_probe.mjs <probe.wasm> <out.txt>");
  process.exit(2);
}
const buf = readFileSync(wasmPath);
const mod = new WebAssembly.Module(buf);

// Whatever imports the build left unresolved (a probe build without the
// generated .wobj keeps mimas_pliron_* as imports) get inert stand-ins —
// the layout probe never calls them.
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
const mem = new Uint8Array(ex.memory.buffer);
const n = ex.lina_wasm_layout_len();
const ptr = ex.lina_wasm_layout();
const vals = new BigUint64Array(ex.memory.buffer, ptr, n);
writeFileSync(outPath, Array.from(vals, (v) => v.toString()).join(" "));
console.log(`wasm32 layout: ${n} pairs -> ${outPath}`);
