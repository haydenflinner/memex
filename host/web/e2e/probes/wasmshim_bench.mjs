// Measure the wasm-to-wasm call cost of the full literate module in
// headless Chrome. A static server is enough: no app boot, no vite.
//
//   node e2e/probes/wasmshim_bench.mjs
//   LIT_WASM_PKG=/path/to/pkg node e2e/probes/wasmshim_bench.mjs
//
// Prints JSON. `hashUs` is one JS -> literate-wasm `hashText("a")`
// call. `jitUs` is the marginal cost of one `jit::call` made by the
// eval wasm into a wasmgen module, from the slope of 100 versus 400 calls.
// The first two rounds warm V8 and the instance cache; `jitUs` is the
// median slope of the last five.
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from '../drive.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const pkg = process.env.LIT_WASM_PKG ?? join(web, '../wasm/pkg');
const types = new Map([['.js', 'text/javascript'], ['.wasm', 'application/wasm'], ['.html', 'text/html']]);
const server = createServer((req, res) => {
    const name = req.url === '/' ? '/index.html' : (req.url ?? '/').split('?')[0];
    if (name === '/index.html') {
        res.writeHead(200, { 'content-type': 'text/html' });
        res.end('<!doctype html><title>wasmshim bench</title>');
        return;
    }
    if (!/^\/[\w.-]+$/.test(name)) {
        res.writeHead(404).end();
        return;
    }
    try {
        const body = readFileSync(join(pkg, name.slice(1)));
        res.writeHead(200, { 'content-type': types.get(name.slice(name.lastIndexOf('.'))) ?? 'application/octet-stream' });
        res.end(body);
    } catch {
        res.writeHead(404).end();
    }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;
const d = await Driver.launch();

const spin = (n) => `
let jsrc = "fn wave(x: float) -> float { x.sin() + x.sqrt().round() }"
fn spin(n: float) -> float {
    let x = 0.0
    let k = 0.0
    while k < n {
        x += jit::call(jsrc, "wave", [3.0])!
        k += 1.0
    }
    x
}
check spin(${n}.0) > 0.0
`;

const expr = `(async () => {
    const glue = await import('/literate_wasm.js');
    const bytes = await fetch('/literate_wasm_bg.wasm').then((r) => r.arrayBuffer());
    await glue.default({ module_or_path: bytes });
    for (let i = 0; i < 100; i++) glue.hashText('a');
    const hashN = 1000;
    const h0 = performance.now();
    for (let i = 0; i < hashN; i++) glue.hashText('a');
    const hashMs = performance.now() - h0;
    const h = new glue.PageHandle();
    const sources = ${JSON.stringify(Object.fromEntries([100, 400].map((n) => [n, spin(n)])))};
    h.runChecksSource(sources[100]);
    const jit = { runs: [] };
    for (let round = 0; round < 7; round++) {
        const row = {};
        for (const n of [100, 400]) {
            const t0 = performance.now();
            const rep = JSON.parse(h.runChecksSource(sources[n]));
            row[n] = { ms: performance.now() - t0, failed: (rep.results ?? []).filter((r) => !r.ok).length, compileError: rep.compileError ?? null };
        }
        row.us = (row[400].ms - row[100].ms) * 1000 / 300;
        jit.runs.push(row);
    }
    const slopes = jit.runs.slice(2).map((r) => r.us).sort((a, b) => a - b);
    const jitUs = slopes[Math.floor(slopes.length / 2)];
    return { hashUs: hashMs * 1000 / hashN, hashMs, jitUs, jit };
})()`;

try {
    await d.navigate(`http://127.0.0.1:${port}/`);
    const out = await d.eval(expr, true, 240000);
    console.log(JSON.stringify(out, null, 2));
    if (!out || !(out.hashUs > 0) || !(out.jitUs > 0) || (out.jit?.runs ?? []).some((r) => r[100].failed || r[100].compileError || r[400].failed || r[400].compileError)) process.exitCode = 1;
} finally {
    await d.close().catch(() => {});
    server.close();
}
