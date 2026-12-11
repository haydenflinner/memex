// 🧵/zine/print-rotation: a fliptop zine sheet prints whole — the four
// top-row panels turned 180°, the four bottom panels upright, and the
// grey fold / red cut guides drawn. Reads the PDF, not the DOM: the
// text of all eight panels extracts through each font's ToUnicode map,
// the top-row panels draw under a turned matrix, and the guide strokes
// are there by colour. Fails on the old path (Blink culls a card
// rotated about a far-away point under the psheet's overflow clip) and
// passes on the fixed one.
// r[verify page.paper.print]
// r[verify page.paper.fliptop]
import { writeFileSync } from 'fs';
import zlib from 'zlib';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

// --- tiny PDF reader --------------------------------------------------
// objects + flate streams, balanced << >> dicts, ToUnicode cmaps, and a
// graphics-state walk that follows /Xn Do form XObjects, so a card the
// print path turned reads as turned text.
function parsePdf(pdf) {
    const objs = new Map();
    for (const m of pdf.matchAll(/(\d+)\s+0\s+obj([\s\S]*?)endobj/g)) {
        const body = m[2];
        let stream = null;
        const sm = /stream\r?\n([\s\S]*?)endstream/.exec(body);
        if (sm) {
            try { stream = zlib.inflateSync(Buffer.from(sm[1], 'latin1')).toString('latin1'); }
            catch { /* image or font bytes we don't read */ }
        }
        objs.set(+m[1], { dict: body.slice(0, sm?.index ?? body.length), stream });
    }
    // the << ... >> block starting at `at` in `s` (nests balance)
    const block = (s, at) => {
        if (!s.startsWith('<<', at)) return null;
        let i = at, depth = 0;
        while (i < s.length) {
            if (s.startsWith('<<', i)) { depth++; i += 2; }
            else if (s.startsWith('>>', i)) { depth--; i += 2; if (!depth) return s.slice(at, i); }
            else i++;
        }
        return null;
    };
    // '/Key << /a 1 0 R /b 2 0 R >>' inside `dict` -> Map(name -> objNo)
    const refs = (dict, key) => {
        const at = dict.indexOf(`/${key}`);
        const out = new Map();
        if (at < 0) return out;
        const b = block(dict, dict.indexOf('<<', at));
        if (b) for (const p of b.matchAll(/\/(\w+)\s+(\d+)\s+0\s+R/g)) out.set(p[1], +p[2]);
        return out;
    };
    const cmapOf = (objNo) => {
        const s = objs.get(objNo)?.stream;
        const map = new Map();
        if (!s) return map;
        for (const m of s.matchAll(/beginbfchar\s*([\s\S]*?)endbfchar/g))
            for (const p of m[1].matchAll(/<([0-9A-Fa-f]+)>\s*<([0-9A-Fa-f]+)>/g))
                map.set(p[1].toUpperCase(), String.fromCodePoint(parseInt(p[2], 16)));
        for (const m of s.matchAll(/beginbfrange\s*([\s\S]*?)endbfrange/g))
            for (const p of m[1].matchAll(/<([0-9A-Fa-f]+)>\s*<([0-9A-Fa-f]+)>\s*<([0-9A-Fa-f]+)>/g)) {
                const a = parseInt(p[1], 16), b = parseInt(p[2], 16), c = parseInt(p[3], 16);
                for (let i = a; i <= b; i++)
                    map.set(i.toString(16).toUpperCase().padStart(p[1].length, '0'), String.fromCodePoint(c + i - a));
            }
        return map;
    };
    return { objs, refs, cmapOf };
}

function pdfRuns(pdf) {
    const { objs, refs, cmapOf } = parsePdf(pdf);
    const I = [1, 0, 0, 1, 0, 0];
    const mul = (A, B) => [
        A[0] * B[0] + A[2] * B[1], A[1] * B[0] + A[3] * B[1],
        A[0] * B[2] + A[2] * B[3], A[1] * B[2] + A[3] * B[3],
        A[0] * B[4] + A[2] * B[5] + A[4], A[1] * B[4] + A[3] * B[5] + A[5],
    ];
    const runs = [];
    const colors = [];
    const fontMaps = new Map(); // font objNo -> cmap
    const loadFont = (fo) => {
        if (fontMaps.has(fo)) return;
        const tu = /\/ToUnicode\s+(\d+)\s+0\s+R/.exec(objs.get(fo)?.dict ?? '');
        fontMaps.set(fo, tu ? cmapOf(+tu[1]) : new Map());
    };
    // 1=q/Q  2-7=matrix 8=cm|Tm  9=Tj hex  10=name 11=Tf size 12=Do  13-15=rgb 16=RG|rg
    const opRe = /\b(q|Q)\b|([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s+(cm|Tm)\b|<([0-9A-Fa-f]+)>\s+Tj\b|\/([FX]\w+)\s+(?:([\d.]+)\s+Tf\b|(Do)\b)|([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+(RG|rg)\b/g;
    function walk(ops, ctm, fonts, xobjs, depth) {
        if (!ops || depth > 4) return;
        const stack = [];
        let tm = I;
        let font = null;
        let cur = null; // glyphs of one text run merged while a/d and font hold
        const flush = () => { if (cur?.text) runs.push(cur); cur = null; };
        for (const m of ops.matchAll(opRe)) {
            if (m[1] === 'q') stack.push(ctm);
            else if (m[1] === 'Q') ctm = stack.pop() ?? I;
            else if (m[8] === 'cm') ctm = mul(ctm, m.slice(2, 8).map(Number));
            else if (m[8] === 'Tm') { tm = m.slice(2, 8).map(Number); flush(); }
            else if (m[9] !== undefined) {
                const hex = m[9].toUpperCase();
                let text = '';
                const cmap = font != null ? fontMaps.get(font) : null;
                for (let i = 0; i < hex.length;) {
                    // Type3 cmaps key on 1 byte (2 hex chars), CID fonts on 2 bytes
                    if (cmap?.has(hex.slice(i, i + 4))) { text += cmap.get(hex.slice(i, i + 4)); i += 4; }
                    else if (cmap?.has(hex.slice(i, i + 2))) { text += cmap.get(hex.slice(i, i + 2)); i += 2; }
                    else i += 2;
                }
                const eff = mul(ctm, tm);
                if (cur && cur.a === eff[0] && cur.d === eff[3]) cur.text += text;
                else { flush(); cur = { text, a: eff[0], d: eff[3], x: eff[4], y: eff[5] }; }
            } else if (m[12] !== undefined) {
                flush();
                const xo = xobjs.get(m[10]);
                if (xo) {
                    const xd = objs.get(xo)?.dict ?? '';
                    const xf = refs(xd, 'Font');
                    for (const [, fo] of xf) loadFont(fo);
                    walk(objs.get(xo)?.stream, ctm, xf.size ? xf : fonts, refs(xd, 'XObject'), depth + 1);
                }
            } else if (m[11] !== undefined) font = fonts.get(m[10]) ?? font;
            else if (m[16] !== undefined) colors.push([+m[13], +m[14], +m[15]]);
        }
        flush();
    }
    for (const [, o] of objs) {
        if (!/\/Type\s*\/Page[^s]/.test(o.dict)) continue;
        const fonts = refs(o.dict, 'Font');
        const xobjs = refs(o.dict, 'XObject');
        for (const [, fo] of fonts) loadFont(fo);
        const cm = /\/Contents\s+(\d+)\s+0\s+R/.exec(o.dict);
        if (cm) walk(objs.get(+cm[1])?.stream, I, fonts, xobjs, 0);
    }
    return { runs, colors };
}

try {
    await d.boot(BASE);
    await json(`await __lit.openPage("zine-print-e2e"); await new Promise(r => setTimeout(r, 1500));
        if (!__lit.cards.some((c) => c.kind === "paper")) {
            __lit.doc.addCard(2500, 200, 300, "paper", "landscape-fliptop");
            const xs = [32.4, 617.1, 1201.9, 1786.6];
            const tops = ["panel-six", "panel-five", "panel-four", "panel-three"];
            const bots = ["panel-back", "panel-front", "panel-one", "panel-two"];
            xs.forEach((x, i) => {
                __lit.doc.addCard(x, 39.4, 520, "markdown", "## " + tops[i]);
                __lit.doc.addCard(x, 866.4, 520, "markdown", "## " + bots[i]);
            });
            __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        }
        // the card bodies only mount as DOM in draw mode; an edit-mode
        // page prints the cm source for some kinds and a stub for others
        __lit.mode = "draw";
        await new Promise(r => setTimeout(r, 2500)); return true;`);

    const dom = await json(`window.dispatchEvent(new Event("afterprint"));
        window.dispatchEvent(new Event("beforeprint"));
        await new Promise(r => setTimeout(r, 800));
        const sh = document.getElementById("print-sheet");
        return { sheets: sh ? sh.querySelectorAll(".psheet").length : -1 };`);
    check('print sheet built', dom.sheets === 1, JSON.stringify(dom));

    const pdf = await d.send('Page.printToPDF', { printBackground: true, preferCSSPageSize: true }, { timeout: 120000 });
    const bytes = Buffer.from(pdf.data, 'base64');
    writeFileSync('/tmp/zine-print-e2e.pdf', bytes);
    const text = bytes.toString('latin1');
    const pages = (text.match(/\/Type\s*\/Page[^s]/g) ?? []).length;
    check('one A4-landscape page', pages === 1 && /\/MediaBox\s*\[\s*0\s+0\s+841\.9/.test(text), `pages=${pages}`);

    const { runs, colors } = pdfRuns(text);
    const labels = ["panel-six", "panel-five", "panel-four", "panel-three", "panel-back", "panel-front", "panel-one", "panel-two"];
    const found = labels.map((l) => [l, runs.find((r) => r.text.includes(l))]);
    for (const [l, r] of found)
        check(`text of ${l} in the PDF`, !!r, runs.map((r2) => r2.text).join(' | ').slice(0, 300));
    const turned = found.filter(([, r]) => r && r.a < 0 && r.d < 0).length;
    check('four panels drawn turned (flipped matrix)', turned >= 4, `turned=${turned}`);

    // guide strokes: grey folds #8b98a5, red cut #c0392b — Skia writes
    // `<r> <g> <b> RG`/`rg` when it paints a dash run, so a colour's
    // presence proves the guides painted; the op count is Skia's
    // batching, not the guide count.
    const near = (c, rgb) => Math.abs(c[0] - rgb[0]) < 0.02 && Math.abs(c[1] - rgb[1]) < 0.02 && Math.abs(c[2] - rgb[2]) < 0.02;
    const grey = colors.filter((c) => near(c, [0.545, 0.596, 0.647])).length;
    const red = colors.filter((c) => near(c, [0.753, 0.224, 0.169])).length;
    check('grey fold strokes in the PDF', grey >= 1, `grey ops=${grey}`);
    check('red cut stroke in the PDF', red >= 1, `red ops=${red}`);
} catch (e) {
    console.log('  FAIL threw', e?.stack ?? e);
    ok = false;
}
await close();
await d.close();
console.log(ok ? 'zine print: all ok' : 'zine print: FAILED');
process.exit(ok ? 0 : 1);
