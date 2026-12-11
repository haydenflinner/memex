// Dark-theme contrast audit: boot the real app, plant representative
// cards, open the real menus with real input, and measure every visible
// DOM text node plus input placeholders at WCAG AA. 4.5:1 for ordinary
// text, 3:1 once it is large. The point is not that grey ink is banned;
// the point is that text a reader needs never falls under AA.
//
//   node e2e/darkcontrast_try.js [--shots=docs/devlog/darkshots]
//
// r[verify app.a11y.contrast]
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const shotDir = (process.argv.find((a) => a.startsWith('--shots=')) ?? '').split('=')[1] || null;
if (shotDir) mkdirSync(shotDir, { recursive: true });

const PROBE = String.raw`(async () => {
const parse = (c) => {
    if (!c || c === 'none' || c === 'transparent') return [0, 0, 0, 0];
    let m = String(c).match(/rgba?\(([^)]*)\)/i);
    if (m) {
        const p = m[1].trim().split(/[\s,\/]+/).filter(Boolean).map(Number);
        return [p[0], p[1], p[2], p.length > 3 && !Number.isNaN(p[3]) ? p[3] : 1];
    }
    m = String(c).match(/color\(srgb\s+([^)]*)\)/i);
    if (m) {
        const p = m[1].trim().split(/[\s,\/]+/).filter(Boolean).map(Number);
        return [p[0] * 255, p[1] * 255, p[2] * 255, p.length > 3 && !Number.isNaN(p[3]) ? p[3] : 1];
    }
    m = String(c).match(/^#([0-9a-f]{3,8})$/i);
    if (m) {
        let h = m[1];
        if (h.length === 3 || h.length === 4) h = [...h].map((x) => x + x).join('');
        return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16), h.length >= 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1];
    }
    return null;
};
const lum = (c) => {
    const f = (v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
    return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]);
};
const cr = (a, b) => { const q = [lum(a), lum(b)].sort((x, y) => y - x); return (q[0] + 0.05) / (q[1] + 0.05); };
const over = (top, under) => {
    const a = Math.max(0, Math.min(1, top[3]));
    return [0, 1, 2].map((i) => top[i] * a + under[i] * (1 - a)).concat(1);
};
const cssColor = (name) => parse(getComputedStyle(document.documentElement).getPropertyValue(name));
const paper = cssColor('--paper') || [255, 255, 255, 1];
function visible(el) {
    const r = el.getBoundingClientRect();
    if (!(r.width > 0 && r.height > 0)) return false;
    if (el.checkVisibility) return el.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true });
    const cs = getComputedStyle(el);
    return cs.visibility !== 'hidden' && cs.display !== 'none';
}
function opac(el) {
    let op = 1;
    for (let e = el; e; e = e.parentElement) op *= Number(getComputedStyle(e).opacity);
    return op;
}
function bgOf(el) {
    const chain = [];
    for (let e = el; e; e = e.parentElement) {
        const cs = getComputedStyle(e);
        const c = parse(cs.backgroundColor);
        if (c && c[3] > 0) chain.push(c);
    }
    // Card DOM is transparent over the engine's paper. Use paper there;
    // outside the card layer the desk's body ground is the honest base.
    let base = el.closest('.cards') ? paper.slice() : (parse(getComputedStyle(document.body).backgroundColor) || [255, 255, 255, 1]);
    for (let i = chain.length - 1; i >= 0; i--) base = over(chain[i], base);
    return base;
}
const hex = (c) => '#' + c.slice(0, 3).map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
const where = (el) => {
    const bits = [];
    for (let e = el; e && bits.length < 4; e = e.parentElement) {
        const cls = String(e.className?.baseVal ?? e.className ?? '').trim().split(/\s+/).filter(Boolean).slice(0, 2).join('.');
        bits.unshift(e.tagName.toLowerCase() + (cls ? '.' + cls : ''));
    }
    return bits.join('>');
};
const out = [];
const seen = new Set();
const add = (el, text, fg0, bg, size, weight, kind) => {
    if (!fg0 || !bg) return;
    const op = opac(el);
    if (op < 0.05) return;
    const fg = over([fg0[0], fg0[1], fg0[2], fg0[3] * op], bg);
    const ratio = cr(fg, bg);
    const bold = Number(weight) >= 700;
    const large = size >= 24 || (bold && size >= 18.66);
    const need = large ? 3 : 4.5;
    if (ratio >= need) return;
    const key = [kind, text.slice(0, 30), hex(fg), hex(bg), need, where(el)].join('|');
    if (seen.has(key)) return;
    seen.add(key);
    out.push({ ratio: Math.round(ratio * 100) / 100, need, text: text.slice(0, 60), fg: hex(fg), bg: hex(bg), size: Math.round(size * 10) / 10, kind, at: where(el) });
};
let scanned = 0;
for (const root of [document.body]) {
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let n; (n = w.nextNode()); ) {
        const text = n.textContent.trim();
        if (!text || !/[\p{L}\p{N}]/u.test(text)) continue;
        const el = n.parentElement;
        if (!el || el.closest('.sronly, .textlayer, script, style, noscript, svg, canvas, :disabled, [aria-disabled="true"], .dead, .cmdrow.off')) continue;
        if (!visible(el)) continue;
        const cs = getComputedStyle(el);
        if (cs.visibility === 'hidden') continue;
        scanned++;
        add(el, text, parse(cs.color), bgOf(el), parseFloat(cs.fontSize), Number(cs.fontWeight), 'dom');
    }
}
for (const el of document.querySelectorAll('input[placeholder], textarea[placeholder]')) {
    if (!visible(el) || el.closest(':disabled, [aria-disabled="true"]')) continue;
    const cs = getComputedStyle(el, '::placeholder');
    const text = (el.getAttribute('placeholder') || '').trim();
    if (!text || !/[\p{L}\p{N}]/u.test(text)) continue;
    scanned++;
    add(el, 'placeholder: ' + text, parse(cs.color), bgOf(el), parseFloat(cs.fontSize), Number(cs.fontWeight), 'placeholder');
}
// A prose comment in the editor is a bitmap bake, so the DOM scan
// cannot see it. Its canvas background is transparent; read the painted
// ink pixels and composite them over the editor ground.
for (const cnv of document.querySelectorAll('.cm-cmt canvas')) {
    if (!visible(cnv)) continue;
    const host = cnv.closest('.cm-editor') || cnv;
    await rasterInk(cnv, bgOf(host), 'baked editor comment ink', where(cnv));
    scanned++;
}
// Typeset prose arrives as SVG glyph paths, not DOM text. Rather
// than trusting fill attributes (Typst keeps glyph templates in defs),
// rasterize the inline SVG and read the painted ink pixels. Its ground
// is transparent, so every opaque pixel is the prose mark itself.
async function rasterInk(cnv, bg, label, at) {
    const ctx = cnv.getContext('2d');
    if (!ctx) return;
    let img;
    try { img = ctx.getImageData(0, 0, cnv.width, cnv.height); } catch { return; }
    const colors = new Map();
    for (let i = 0; i < img.data.length; i += 4) {
        const a = img.data[i + 3];
        if (a < 200) continue;
        const key = img.data[i] + ',' + img.data[i + 1] + ',' + img.data[i + 2] + ',' + a;
        colors.set(key, (colors.get(key) || 0) + 1);
    }
    for (const [key, n] of [...colors.entries()].sort((a, b) => b[1] - a[1]).slice(0, 5)) {
        if (n < 8) continue;
        const p = key.split(',').map(Number);
        const fg = over([p[0], p[1], p[2], p[3] / 255], bg);
        const ratio = cr(fg, bg);
        if (ratio < 4.5) out.push({ ratio: Math.round(ratio * 100) / 100, need: 4.5, text: label + ' (' + n + ' px)', fg: hex(fg), bg: hex(bg), size: 12, kind: 'raster-ink', at });
    }
}
async function scanSvg(svg) {
    const host = svg.closest('.proseimg, .liveprose') || svg;
    const bg = bgOf(host);
    const r = svg.getBoundingClientRect();
    const w = Math.max(1, Math.ceil(r.width * devicePixelRatio));
    const h = Math.max(1, Math.ceil(r.height * devicePixelRatio));
    const clone = svg.cloneNode(true);
    clone.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
    clone.setAttribute('width', String(w));
    clone.setAttribute('height', String(h));
    const url = URL.createObjectURL(new Blob([new XMLSerializer().serializeToString(clone)], { type: 'image/svg+xml' }));
    try {
        const im = new Image();
        await new Promise((res, rej) => { im.onload = res; im.onerror = rej; im.src = url; });
        const cnv = document.createElement('canvas');
        cnv.width = w; cnv.height = h;
        const ctx = cnv.getContext('2d');
        if (!ctx) return;
        ctx.drawImage(im, 0, 0, w, h);
        await rasterInk(cnv, bg, 'typeset prose ink', where(svg));
    } finally {
        URL.revokeObjectURL(url);
    }
    scanned++;
}
for (const svg of document.querySelectorAll('.proseimg svg, .liveprose svg')) {
    if (visible(svg)) await scanSvg(svg);
}
out.sort((a, b) => a.ratio - b.ratio);
return { scanned, failures: out.slice(0, 40), totalFailures: out.length };
})()`;

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (e) => d.eval(e, true);
const fmt = (r) => (r?.failures ?? []).slice(0, 8).map((x) => `${x.ratio}:1<${x.need} ${x.kind} "${x.text}" ${x.fg}/${x.bg} at ${x.at}`).join(' | ') || `scanned ${r?.scanned ?? 0}`;
async function audit(label, scope = null) {
    const r = await ev(PROBE);
    check(`dark: ${label} meets WCAG AA`, r.totalFailures === 0, fmt(r));
    return r;
}
async function shot(name) {
    if (!shotDir) return;
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(join(shotDir, `${name}.png`), Buffer.from(s.data, 'base64'));
}
const visibleButton = (title) => `[...document.querySelectorAll('button[title^=${JSON.stringify(title)}]')].find((e) => e.checkVisibility && e.checkVisibility())`;

try {
    await d.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
    await d.boot(BASE);
    await ev(`__lit.theme = 'dark'; 1`);
    await ev(`(async () => { await __lit.agentOp('goto', { page: 'zz-dark-contrast', create: true }); })()`);
    await d.waitForPage('zz-dark-contrast');
    const code = `// a quiet comment explains the next line
fn brightness(width: int) -> int {
    let scale = 42
    width * scale
}
check brightness(2) == 84`;
    await ev(`(() => {
        const doc = __lit.doc;
        for (const c of doc.cards()) doc.deleteCard(c.id);
        doc.addCard(40, 40, 560, 'code', ${JSON.stringify(code)});
        doc.addCard(40, 400, 430, 'markdown', '# Notes\\n\\nPlain markdown words.\\n\\n> quoted secondary words\\n\\n[a markdown link](https://nina.family)');
        doc.addCard(500, 400, 360, 'prose', '= Dark prose\\n\\nTypeset prose words stay readable.');
        doc.addCard(40, 780, 560, 'repl', '');
        doc.dirty(); __lit.syncCards(); __lit.kick();
        return 1;
    })()`);
    await d.waitForEl('.card-editor .cm-editor', { timeout: 15000 });
    await d.waitForEl('.mdcard', { timeout: 15000 });
    await d.waitForEl('.replinput', { timeout: 15000 });
    await eventually(() => ev(`!!document.querySelector('.proseimg svg')`), { timeout: 30000, interval: 250 });
    await eventually(() => ev(`!!document.querySelector('.cm-cmt canvas')`), { timeout: 30000, interval: 250 });
    await d.frames(3);

    // The probe is not blind: planted dark-on-dark text fails it.
    await ev(`(() => { const b = document.createElement('span'); b.id = 'zz-contrast-plant'; b.textContent = 'planted unreadable words'; b.style.cssText = 'position:fixed;left:4px;top:4px;z-index:99999;color:#45464a;font-size:12px'; document.body.appendChild(b); return 1; })()`);
    const planted = await ev(PROBE);
    await ev(`document.getElementById('zz-contrast-plant')?.remove(); 1`);
    check('the audit probe catches planted low-contrast text', planted.failures.some((x) => x.text.includes('planted unreadable words')), fmt(planted));

    await audit('cards, prose, rail, status and editor chrome');
    await shot('cards');

    // Focus the code editor with real presses: first the Edit mode chip,
    // then the text. This is the editing state a user actually sees.
    await d.clickQuery(`[...document.querySelectorAll('.editmode')].find((e) => e.checkVisibility && e.checkVisibility())`);
    await d.waitFor(`__lit.mode === 'edit'`, { timeout: 5000, label: 'edit mode' }).catch(() => {});
    await d.clickQuery(`document.querySelector('.card-editor .cm-content')`, { through: true });
    await d.frames(2);
    await audit('focused code editor');
    await shot('editor');

    // Command menu, opened with a real click.
    await d.clickQuery(visibleButton('the menu'));
    await d.waitForEl('.cmdmenu', { timeout: 5000, visible: true });
    await audit('command menu');
    await shot('command-menu');
    await d.key('Escape');
    await d.waitForGone('.cmdmenu', { timeout: 5000 }).catch(() => {});

    // Page switcher, opened with a real click; its long placeholder is one
    // of the reported unreadable surfaces.
    await d.clickQuery(`[...document.querySelectorAll('.pgbtn')].find((e) => e.checkVisibility && e.checkVisibility())`);
    await d.waitForEl('.pagemenu', { timeout: 5000, visible: true });
    await audit('page menu and placeholders');
    await shot('page-menu');
    await d.key('Escape');
    await d.waitForGone('.pagemenu', { timeout: 5000 }).catch(() => {});

    // The reader chrome is a different surface from the editing rail.
    await ev(`(async () => { (await __lit.mod('ui')).ui.editChrome = false; })()`);
    await d.waitForEl('nav.readbar', { timeout: 5000, visible: true });
    await audit('reading bar');
    await shot('reading-bar');
    await ev(`(async () => { (await __lit.mod('ui')).ui.editChrome = true; })()`);

    // A flip must rebake existing bitmap widgets, not merely use themed
    // ink for cards mounted later. Go light and back, then audit again.
    await ev(`__lit.theme = 'light'; 1`);
    await d.frames(3);
    await ev(`__lit.theme = 'dark'; 1`);
    await eventually(() => ev(`!!document.querySelector('.cm-cmt canvas')`), { timeout: 10000, interval: 200 });
    await audit('after a light/dark theme flip');
} catch (e) {
    console.log(`  FAIL ${e.message}`);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'darkcontrast: all ok' : 'darkcontrast: FAILED');
process.exit(ok ? 0 : 1);
