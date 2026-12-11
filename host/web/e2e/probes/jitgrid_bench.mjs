// Measure one sdf-bird frame's `jit::raster` cost in the same static
// headless-Chrome shape as wasmshim_bench. `BIRD_SRC` is a program
// printed by sdf-ray-kit (`SDF_BIRD_OUT=... sdf_ray::dump` writes one);
// `LIT_WASM_PKG` picks the wasm package.
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from '../drive.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const pkg = process.env.LIT_WASM_PKG ?? join(web, '../wasm/pkg');
const program = readFileSync(process.env.BIRD_SRC ?? '/tmp/birdsrc/cardinal.lina', 'utf8');
const camera = JSON.parse(readFileSync(process.env.BIRD_CAM ?? '/tmp/birdcam.json', 'utf8'));
const types = new Map([['.js', 'text/javascript'], ['.wasm', 'application/wasm'], ['.html', 'text/html']]);
const server = createServer((req, res) => {
    const name = req.url === '/' ? '/index.html' : (req.url ?? '/').split('?')[0];
    if (name === '/index.html') { res.writeHead(200, { 'content-type': 'text/html' }); res.end('<!doctype html><title>jitgrid bench</title>'); return; }
    if (!/^\/[\w.-]+$/.test(name)) { res.writeHead(404).end(); return; }
    try {
        const body = readFileSync(join(pkg, name.slice(1)));
        res.writeHead(200, { 'content-type': types.get(name.slice(name.lastIndexOf('.'))) ?? 'application/octet-stream' });
        res.end(body);
    } catch { res.writeHead(404).end(); }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;
const d = await Driver.launch();
const prog = JSON.stringify(program);
const camList = camera.map((x) => x.toPrecision(17)).join(',');
const mk = (n, seed) => `let cam = [${camList}]\nlet total = 0\nlet k = 1\nwhile k < 8 {\n    cam[0] = ${camera[0].toPrecision(17)} + (k + ${seed} * 7).to_float() * 0.0000001\n    let px = jit::raster(${prog}, ${n}, ${n}, cam)!\n    total += px.len()\n    k += 1\n}\ncheck total == ${n * n * 7}\n`;
const mkHash = (n) => `let px__ = jit::raster(${prog}, ${n}, ${n}, [${camList}])!\nlet h__ = 0\nfor p in px__ { h__ = (h__ * 1000003 + p) mod 2147483647 }\ncheck px__.len() == ${n * n}\ncheck h__ == -1\n`;
const sources = {};
for (const n of [96, 192]) for (let k = 0; k < 6; k++) sources[`${n}:${k}`] = mk(n, k);
for (const n of [96, 192]) sources[`hash:${n}`] = mkHash(n);
const expr = `(async () => {
    const glue = await import('/literate_wasm.js');
    const bytes = await fetch('/literate_wasm_bg.wasm').then((r) => r.arrayBuffer());
    await glue.default({ module_or_path: bytes });
    const h = new glue.PageHandle();
    // The retired JavaScript loop, installed exactly where the pre-change
    // eval module looked for it. The new compiled-loop host prefers its
    // batch exports, so this same probe measures both generations.
    globalThis.__litJitGrid = (f, cols, rows, args) => {
        const out = new Float64Array(cols * rows);
        const a = [0, 0, ...args];
        let k = 0;
        for (let j = 0; j < rows; j++) {
            a[1] = -1 + (2 * j + 1) / rows;
            for (let i = 0; i < cols; i++) {
                a[0] = -1 + (2 * i + 1) / cols;
                out[k++] = Number(f.apply(null, a));
            }
        }
        return out;
    };
    const sources = ${JSON.stringify(sources)};
    const run = (key) => {
        const t0 = performance.now();
        const rep = JSON.parse(h.runChecksSource(sources[key]));
        const results = rep.results ?? [];
        const hashRow = results.find((r) => r.name.includes('h__'));
        const m = /assertion failed: (-?[0-9]+) == -1/.exec(hashRow?.message ?? '');
        // the hash check fails on purpose; anything more is a real failure
        const unexpected = results.filter((r) => !r.ok && !r.name.includes('h__')).length + (hashRow ? (m ? 0 : 1) : 0);
        return { ms: (performance.now() - t0) / (key.startsWith('hash') ? 1 : 7), hash: m ? Number(m[1]) : null, failed: unexpected, compileError: rep.compileError ?? null, cost: rep.cost ?? null };
    };
    run('96:0'); run('192:0');
    const hashes = [96, 192].map((n) => ({ n, ...run('hash:' + n) }));
    const rows = [];
    for (let round = 1; round < 6; round++) for (const n of [96, 192]) rows.push({ n, ...run(n + ':' + round) });
    const med = (n) => { const xs = rows.filter((r) => r.n === n).map((r) => r.ms).sort((a, b) => a - b); return xs[Math.floor(xs.length / 2)]; };
    return { rows, hashes, ms96: med(96), ms192: med(192) };
})()`;
try {
    await d.navigate(`http://127.0.0.1:${port}/`);
    const out = await d.eval(expr, true, 240000);
    console.log(JSON.stringify(out, null, 2));
    if (!out || [...(out.rows ?? []), ...(out.hashes ?? [])].some((r) => r.failed || r.compileError)) process.exitCode = 1;
} finally { await d.close().catch(() => {}); server.close(); }
