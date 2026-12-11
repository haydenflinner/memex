// html.mjs: turn a bake (bake-page.mjs out-dir) into one self-contained
// index.html: the module, its glue, the prose as pictures and the sliders,
// in a single file with no other requests (⚡/page-bake).
//
//   node tools/bake/html.mjs out-dir [--port 4415] [--open <app url>]
//
// A static page has no Typst, so each prose card is set once, through the
// thin's `typeset`, with every hole replaced by an empty link box sized for
// its default value. The picture is shrunk 2x and stored as a PNG; each
// hole becomes a text span laid over its link's rectangle (in percent, so
// it scales with the picture on a phone). A slider move runs the module
// again with the new inputs and refills the spans.
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';
import { makeHost } from './glue.mjs';
import { bridgeHeaders } from '../bridge-auth.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const portAt = argv.indexOf('--port');
const port = portAt >= 0 ? argv.splice(portAt, 2)[1] : '4415';
// --open <app url>: where "Open in Nina" points. The link is
// `<app url>#/<page>?set=<name>:<value>,...` with the sliders' current
// values, so the app starts where the reader left them (app.link.set).
const openAt = argv.indexOf('--open');
const openBase = openAt >= 0 ? argv.splice(openAt, 2)[1] : 'https://nina.family/';
const [dir] = argv;
if (!dir) { console.error('usage: node tools/bake/html.mjs out-dir [--port 4415] [--open <app url>]'); process.exit(2); }
const at = (f) => resolve(dir, f);
const meta = JSON.parse(readFileSync(at('meta.json'), 'utf8'));
const man = JSON.parse(readFileSync(at('page.json'), 'utf8'));
const wasm = readFileSync(at('page.wasm'));

async function issue(op, args) {
    const r = await fetch(`http://127.0.0.1:${port}/agent/issue`, { method: 'POST', headers: bridgeHeaders(port), body: JSON.stringify({ op, args }) });
    const j = await r.json();
    if (!j.ok) throw new Error(`${op}: ${j.error}`);
    return j.result;
}

// the defaults, so each hole's box is as wide as the value it will hold
const mod = new WebAssembly.Module(wasm);
const host = makeHost(man, [meta.page]);
const inst = new WebAssembly.Instance(mod, host.imports(mod));
host.bind(inst.exports);
inst.exports.b0();
const defaults = Object.fromEntries(meta.holes.map((h, i) => [h, host.value(host.echoes[host.echoes.length - meta.holes.length + i])]));

// Typst's calc.round: half away from zero, and a whole float prints bare
const HOLE = /#(calc\.round\(m\.([\p{L}_][\p{L}\p{N}_]*)\s*,\s*digits:\s*(\d+)\)|raw\(m\.([\p{L}_][\p{L}\p{N}_]*)\)|m\.([\p{L}_][\p{L}\p{N}_]*))/gu;
const roundT = (v, n) => { const k = 10 ** n; return String(Math.sign(v) * Math.round(Math.abs(v) * k) / k); };
const shown = (fmt, v) => (fmt.kind === 'round' ? roundT(v, fmt.digits) : String(v));

function png(rgba, w, h) {
    // shrink 2x (box filter on premultiplied alpha), then filter-0 scanlines
    const W = w >> 1, H = h >> 1, raw = Buffer.alloc((W * 4 + 1) * H);
    for (let y = 0; y < H; y++) {
        raw[y * (W * 4 + 1)] = 0;
        for (let x = 0; x < W; x++) {
            let r = 0, g = 0, b = 0, a = 0;
            for (const [dx, dy] of [[0, 0], [1, 0], [0, 1], [1, 1]]) {
                const i = ((2 * y + dy) * w + 2 * x + dx) * 4, al = rgba[i + 3];
                r += rgba[i] * al; g += rgba[i + 1] * al; b += rgba[i + 2] * al; a += al;
            }
            const o = y * (W * 4 + 1) + 1 + x * 4;
            raw[o] = a ? r / a : 0; raw[o + 1] = a ? g / a : 0; raw[o + 2] = a ? b / a : 0; raw[o + 3] = a / 4;
        }
    }
    const crcT = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
    const crc = (buf) => { let c = 0xffffffff; for (const x of buf) c = crcT[(c ^ x) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
    const chunk = (type, data) => {
        const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
        const td = Buffer.concat([Buffer.from(type), data]);
        const c = Buffer.alloc(4); c.writeUInt32BE(crc(td));
        return Buffer.concat([len, td, c]);
    };
    const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(W, 0); ihdr.writeUInt32BE(H, 4); ihdr[8] = 8; ihdr[9] = 6;
    return { png: Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw, { level: 9 })), chunk('IEND', Buffer.alloc(0))]), W, H };
}

const prose = [];
for (const c of meta.prose) {
    const fmts = {};
    const markup = c.text.replace(HOLE, (_, __, rn, rd, rawn, pn) => {
        const name = rn ?? rawn ?? pn;
        const fmt = rn ? { kind: 'round', digits: Number(rd) } : rawn ? { kind: 'raw' } : { kind: 'plain' };
        fmts[name] = fmt;
        const text = shown(fmt, defaults[name] ?? '');
        // raw is monospace at Typst's 0.8em; proportional digits run ~0.55em
        const em = fmt.kind === 'raw' ? Math.max(1, [...text].length) * 0.6 * 0.8 : Math.max(1, [...text].length) * 0.55 + 0.3;
        return `#link("hole:${name}")[#box(width: ${em.toFixed(2)}em, height: 0.8em)[]]`;
    });
    const t = await issue('typeset', { markup, w: c.w });
    const { png: buf, W, H } = png(Buffer.from(t.rgba, 'base64'), t.w, t.h);
    const holes = t.links.filter((l) => l.dest.startsWith('hole:')).map((l) => {
        const name = l.dest.slice(5);
        return { name, fmt: fmts[name], x: l.x / t.w, y: l.y / t.h, w: l.w / t.w, h: l.h / t.h, fs: (l.h / 0.8 / t.w) * (fmts[name]?.kind === 'raw' ? 0.8 : 1) };
    });
    prose.push({ id: c.id, png: buf.toString('base64'), aspect: H / W, holes });
}

// only the natives this module imports travel with it
const used = new Set(WebAssembly.Module.imports(mod).map((i) => /^n(\d+)_/.exec(i.name)?.[1]).filter(Boolean));
const slim = { natives: Object.fromEntries(Object.entries(man.natives).filter(([k]) => used.has(k))), strs: man.strs };
const glue = readFileSync(resolve(HERE, 'glue.mjs'), 'utf8').replace('export function makeHost', 'function makeHost');

const esc = (s) => String(s).replace(/[&<>"]/g, (ch) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[ch]);
// `@owner/page` links as `#/owner/page`, the spelling the app's nav and
// its first-load snapshot painter both read
const openUrl = openBase + '#/' + meta.page.replace(/^@/, '').split('/').map(encodeURIComponent).join('/');
const title = meta.page.replace(/^@[^/]+\//, '');
const html = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(title)}</title>
<style>
:root { color-scheme: light; --ink: #1f2328; --mute: #59636e; --paper: #fbfaf7; }
body { margin: 0; background: var(--paper); color: var(--ink); font: 16px/1.4 system-ui, sans-serif; }
main { max-width: 560px; margin: 0 auto; padding: 16px; }
.card { position: relative; container-type: inline-size; margin: 0 0 20px; }
.card img { display: block; width: 100%; height: auto; }
.hole { position: absolute; white-space: pre; line-height: 1; color: var(--ink); }
.hole.raw { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }
.w { display: grid; grid-template-columns: 5.5em 1fr 4em; gap: 8px; align-items: center; margin: 6px 0; }
.w output { text-align: right; font-variant-numeric: tabular-nums; }
footer { color: var(--mute); font-size: 13px; margin-top: 28px; }
a { color: inherit; }
</style></head><body><main>
<section id="widgets">
${meta.widgets.map((w) => `<label class="w"><span>${esc(w.name)}</span><input type="range" min="${w.lo}" max="${w.hi}" step="1" value="${w.def}" data-arg="${w.arg}"><output>${w.def}</output></label>`).join('\n')}
</section>
${prose.map((p, i) => `<div class="card" data-i="${i}"><img alt="" width="1000" height="${Math.round(1000 * p.aspect)}" src="data:image/png;base64,${p.png}">${p.holes.map((h) => `<span class="hole${h.fmt.kind === 'raw' ? ' raw' : ''}" data-hole="${esc(h.name)}" style="left:${(h.x * 100).toFixed(3)}%;top:${(h.y * 100).toFixed(3)}%;font-size:${(h.fs * 100).toFixed(3)}cqw"></span>`).join('')}</div>`).join('\n')}
<footer>A baked copy of <a id="open" href="${esc(openUrl)}">${esc(meta.page)}</a> (open in Nina, with these settings): its code runs here as one small wasm module. <span id="took"></span></footer>
</main>
<script>
${glue}
const MAN = ${JSON.stringify(slim)};
const HOLES = ${JSON.stringify(meta.holes)};
const FMT = ${JSON.stringify(Object.fromEntries(prose.flatMap((p) => p.holes.map((h) => [h.name, h.fmt]))))};
const WASM = Uint8Array.from(atob("${wasm.toString('base64')}"), (c) => c.charCodeAt(0));
const roundT = ${roundT.toString()};
const shown = (fmt, v) => (fmt && fmt.kind === 'round' ? roundT(v, fmt.digits) : String(v));
const mod = new WebAssembly.Module(WASM);
const inputs = [...document.querySelectorAll('#widgets input')];
const OPEN = ${JSON.stringify(openUrl)};
function run() {
  const args = [${JSON.stringify(meta.page)}];
  for (const el of inputs) { args[Number(el.dataset.arg)] = el.value; el.nextElementSibling.value = el.value; }
  // r[impl app.link.set]: the app link carries the sliders as they stand
  document.getElementById('open').href = OPEN + '?set=' + inputs.map((el) => encodeURIComponent(el.previousElementSibling.textContent) + ':' + encodeURIComponent(el.value)).join(',');
  const host = makeHost(MAN, args);
  const inst = new WebAssembly.Instance(mod, host.imports(mod));
  host.bind(inst.exports);
  const t0 = performance.now();
  inst.exports.b0();
  const ms = performance.now() - t0;
  const ev = host.echoes.slice(-HOLES.length);
  HOLES.forEach((h, i) => { const v = host.value(ev[i]); for (const el of document.querySelectorAll('[data-hole="' + h + '"]')) el.textContent = shown(FMT[h], v); });
  document.getElementById('took').textContent = 'Last run: ' + Math.round(ms) + ' ms.';
  // for tools/bake/phone.mjs: when the page first had its values, and the last run's cost
  window.__bake = { ready: window.__bake?.ready ?? performance.now(), runMs: ms, runs: (window.__bake?.runs ?? 0) + 1 };
}
let queued = false;
for (const el of inputs) el.addEventListener('input', () => { if (!queued) { queued = true; requestAnimationFrame(() => { queued = false; run(); }); } });
run();
</script></body></html>
`;
writeFileSync(at('index.html'), html);
console.log(JSON.stringify({ html: at('index.html'), bytes: Buffer.byteLength(html), wasm: wasm.length, prose: prose.map((p) => ({ png: Buffer.from(p.png, 'base64').length, holes: p.holes.length })) }));
