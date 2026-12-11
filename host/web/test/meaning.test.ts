// The meaning palette holds its promises: every color reads against its
// surfaces (WCAG contrast), every pair it calls distinguishable stays
// apart under simulated protanopia, deuteranopia and tritanopia, the CSS
// vars repeat the tokens, and the text passes find what they claim to.
//
// Simulation: Machado, Oliveira & Fernandes (2009), severity 1.0, applied
// in linear sRGB. Distance: CIEDE2000 between the simulated colors.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
    MEANING,
    SURFACES,
    INKS,
    meaningVars,
    nameHueIndex,
    atomHueIndex,
    ATOM_RE,
    axisSpans,
    identitySpans,
    frameSignSpans,
    meaningSpans,
    type Theme,
} from '../src/meaning.ts';

let fail = 0;
const ok = (name: string, c: boolean, why = '') => {
    console.log(`${c ? 'ok' : 'FAIL'} ${name}${c || !why ? '' : ` — ${why}`}`);
    if (!c) fail++;
};

// ---- color science -------------------------------------------------------

type RGB = [number, number, number];
const hex = (h: string): RGB => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255) as RGB;
const toLin = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const lum = (h: string) => {
    const [r, g, b] = hex(h).map(toLin);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
/// WCAG 2 contrast ratio.
const contrast = (a: string, b: string) => {
    const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
    return (x + 0.05) / (y + 0.05);
};

const MACHADO: Record<string, number[][]> = {
    protanopia: [
        [0.152286, 1.052583, -0.204868],
        [0.114503, 0.786281, 0.099216],
        [-0.003882, -0.048116, 1.051998],
    ],
    deuteranopia: [
        [0.367322, 0.860646, -0.227968],
        [0.280085, 0.672501, 0.047413],
        [-0.01182, 0.04294, 0.968881],
    ],
    tritanopia: [
        [1.255528, -0.076749, -0.178779],
        [-0.078411, 0.930809, 0.147602],
        [0.004733, 0.691367, 0.3039],
    ],
};
const VISIONS = ['normal', ...Object.keys(MACHADO)];

const simulate = (h: string, vision: string): RGB => {
    const c = hex(h).map(toLin) as RGB;
    const m = MACHADO[vision];
    if (!m) return c;
    return m.map((r) => Math.min(1, Math.max(0, r[0] * c[0] + r[1] * c[1] + r[2] * c[2]))) as RGB;
};

const lab = ([r, g, b]: RGB): RGB => {
    const X = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    const Y = 0.2126729 * r + 0.7151522 * g + 0.072175 * b;
    const Z = (0.0193339 * r + 0.119192 * g + 0.9503041 * b) / 1.08883;
    const f = (t: number) => (t > 216 / 24389 ? Math.cbrt(t) : ((24389 / 27) * t + 16) / 116);
    const [fx, fy, fz] = [f(X), f(Y), f(Z)];
    return [116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)];
};

/// CIEDE2000 (Sharma, Wu & Dalal 2005).
function de2000([L1, a1, b1]: RGB, [L2, a2, b2]: RGB): number {
    const rad = Math.PI / 180;
    const C1 = Math.hypot(a1, b1);
    const C2 = Math.hypot(a2, b2);
    const Cb = (C1 + C2) / 2;
    const G = 0.5 * (1 - Math.sqrt(Cb ** 7 / (Cb ** 7 + 25 ** 7)));
    const a1p = (1 + G) * a1;
    const a2p = (1 + G) * a2;
    const C1p = Math.hypot(a1p, b1);
    const C2p = Math.hypot(a2p, b2);
    const hue = (a: number, b: number) => {
        if (a === 0 && b === 0) return 0;
        const x = Math.atan2(b, a) / rad;
        return x < 0 ? x + 360 : x;
    };
    const h1p = hue(a1p, b1);
    const h2p = hue(a2p, b2);
    const dL = L2 - L1;
    const dC = C2p - C1p;
    let dh = 0;
    if (C1p * C2p !== 0) {
        dh = h2p - h1p;
        if (dh > 180) dh -= 360;
        else if (dh < -180) dh += 360;
    }
    const dH = 2 * Math.sqrt(C1p * C2p) * Math.sin((dh / 2) * rad);
    const Lb = (L1 + L2) / 2;
    const Cbp = (C1p + C2p) / 2;
    let hb = h1p + h2p;
    if (C1p * C2p !== 0) {
        if (Math.abs(h1p - h2p) > 180) hb += hb < 360 ? 360 : -360;
        hb /= 2;
    }
    const T =
        1 -
        0.17 * Math.cos((hb - 30) * rad) +
        0.24 * Math.cos(2 * hb * rad) +
        0.32 * Math.cos((3 * hb + 6) * rad) -
        0.2 * Math.cos((4 * hb - 63) * rad);
    const dth = 30 * Math.exp(-(((hb - 275) / 25) ** 2));
    const RC = 2 * Math.sqrt(Cbp ** 7 / (Cbp ** 7 + 25 ** 7));
    const SL = 1 + (0.015 * (Lb - 50) ** 2) / Math.sqrt(20 + (Lb - 50) ** 2);
    const SC = 1 + 0.045 * Cbp;
    const SH = 1 + 0.015 * Cbp * T;
    const RT = -Math.sin(2 * dth * rad) * RC;
    return Math.sqrt((dL / SL) ** 2 + (dC / SC) ** 2 + (dH / SH) ** 2 + RT * (dC / SC) * (dH / SH));
}

const distance = (a: string, b: string, vision: string) => de2000(lab(simulate(a, vision)), lab(simulate(b, vision)));

/// Text-sized marks need more than a just-noticeable step: 12 ΔE00 keeps
/// a tinted word apart from its neighbour at reading size.
const MIN_DE = 12;
/// WCAG AA for normal text.
const MIN_CONTRAST = 4.5;

// ---- the checker catches a collapse --------------------------------------

// r[verify app.meaning.check]
{
    // classic red/green: apart for normal vision, collapsed for deutans
    const r = '#d03030';
    const g = '#5a8a00';
    ok('checker: red/green apart for normal vision', distance(r, g, 'normal') >= MIN_DE);
    ok('checker: red/green collapse under deuteranopia', distance(r, g, 'deuteranopia') < MIN_DE);
    // blue/green under tritanopia
    ok('checker: teal/blue collapse under tritanopia', distance('#2a8c6e', '#2f6fb5', 'tritanopia') < MIN_DE);
    ok('checker: WCAG black on white is 21', Math.abs(contrast('#000000', '#ffffff') - 21) < 1e-9);
}

// ---- contrast ------------------------------------------------------------

const themes: Theme[] = ['light', 'dark'];
const tokens: [string, { light: string; dark: string }][] = [
    ['sign.neg', MEANING.sign.neg],
    ['sign.pos', MEANING.sign.pos],
    ['axis.x', MEANING.axis.x],
    ['axis.y', MEANING.axis.y],
    ['axis.z', MEANING.axis.z],
    ...MEANING.identity.map((t, i): [string, typeof t] => [`identity.${i}`, t]),
    ...MEANING.nameHue.map((t, i): [string, typeof t] => [`nameHue.${i}`, t]),
];

// r[verify app.meaning.check]
for (const th of themes)
    for (const [name, tone] of tokens) {
        const worst = Math.min(...SURFACES[th].map((s) => contrast(tone[th], s)));
        ok(`contrast ${th} ${name} ${tone[th]} ≥ ${MIN_CONTRAST}`, worst >= MIN_CONTRAST, `worst ${worst.toFixed(2)}`);
        ok(`hex ${th} ${name}`, /^#[0-9a-f]{6}$/.test(tone[th]));
    }

// ---- distinguishable pairs -----------------------------------------------

/// Every pair the palette claims apart, and for whom.
const pairs: { name: string; a: string; b: string; visions: string[] }[] = [];
for (const th of themes) {
    const t = (x: { light: string; dark: string }) => x[th];
    for (const ink of INKS[th]) {
        pairs.push({ name: `${th} sign.neg ~ ink ${ink}`, a: t(MEANING.sign.neg), b: ink, visions: VISIONS });
        pairs.push({ name: `${th} sign.pos ~ ink ${ink}`, a: t(MEANING.sign.pos), b: ink, visions: VISIONS });
    }
    pairs.push({ name: `${th} sign.neg ~ sign.pos`, a: t(MEANING.sign.neg), b: t(MEANING.sign.pos), visions: VISIONS });
    const ax = Object.entries(MEANING.axis);
    for (let i = 0; i < ax.length; i++)
        for (let j = i + 1; j < ax.length; j++)
            pairs.push({ name: `${th} axis.${ax[i][0]} ~ axis.${ax[j][0]}`, a: t(ax[i][1]), b: t(ax[j][1]), visions: VISIONS });
    const id = MEANING.identity;
    for (let i = 0; i < id.length; i++)
        for (let j = i + 1; j < id.length; j++)
            pairs.push({ name: `${th} identity.${i} ~ identity.${j}`, a: t(id[i]), b: t(id[j]), visions: VISIONS });
    const nh = MEANING.nameHue;
    for (let i = 0; i < nh.length; i++)
        for (let j = i + 1; j < nh.length; j++)
            pairs.push({ name: `${th} nameHue.${i} ~ nameHue.${j}`, a: t(nh[i]), b: t(nh[j]), visions: ['normal'] });
}

// r[verify app.meaning.check]
const table: string[] = [];
for (const p of pairs) {
    const ds = p.visions.map((v) => distance(p.a, p.b, v));
    const worst = Math.min(...ds);
    table.push(`  ${p.name.padEnd(36)} ${ds.map((d) => d.toFixed(1).padStart(5)).join(' ')}`);
    ok(`apart ${p.name}`, worst >= MIN_DE, `ΔE00 ${p.visions.map((v, i) => `${v} ${ds[i].toFixed(1)}`).join(', ')}`);
}
console.log(`ΔE00 by vision (${VISIONS.join(' ')}):\n${table.join('\n')}`);

// ---- the CSS repeats the tokens ------------------------------------------

// r[verify app.meaning.palette]
{
    const here = dirname(fileURLToPath(import.meta.url));
    const css = readFileSync(join(here, '../src/app/styles/theme.css'), 'utf8');
    const block = (sel: string) => {
        const at = css.indexOf(sel);
        return at < 0 ? '' : css.slice(at, css.indexOf('}', at));
    };
    const blocks: Record<Theme, string> = {
        light: block(":global(:root) {"),
        dark: block(":global(:root[data-theme='dark']) {"),
    };
    for (const th of themes)
        for (const [k, v] of Object.entries(meaningVars(th))) {
            const m = new RegExp(`${k}:\\s*(#[0-9a-fA-F]{6})`).exec(blocks[th]);
            ok(`theme.css ${th} ${k} = ${v}`, m?.[1].toLowerCase() === v, m ? `found ${m[1]}` : 'missing');
        }
    // the always-dark log surfaces take the dark tokens
    const mcss = readFileSync(join(here, '../src/app/styles/meaning.css'), 'utf8');
    for (const [k, v] of Object.entries(meaningVars('dark')))
        ok(`meaning.css dark surface ${k}`, mcss.includes(`${k}: ${v}`));
    // the table markup in host/eval repeats the sign pair
    const rs = readFileSync(join(here, '../../eval/src/lib.rs'), 'utf8');
    // (inside a Rust string literal, so the quotes are escaped)
    ok('eval table markup: sign.neg light', rs.includes(`rgb(\\"${MEANING.sign.neg.light}\\")`));
    ok('eval table markup: sign.neg dark', rs.includes(`rgb(\\"${MEANING.sign.neg.dark}\\")`));
}

// r[verify app.meaning.channels]
{
    ok('channels: sign has two hues', Object.keys(MEANING.sign).length === 2);
    ok('channels: axis has three hues', Object.keys(MEANING.axis).length === 3);
    ok('channels: identity has at most six hues', MEANING.identity.length <= 6);
    ok('channels: name hue has at most six hues', MEANING.nameHue.length <= 6);
    // one hue, one meaning: no token repeats inside its channel
    for (const [name, ch] of Object.entries(MEANING)) {
        const tones = Object.values(ch) as { light: string; dark: string }[];
        for (const th of themes) ok(`channels: ${name} ${th} hues unique`, new Set(tones.map((t) => t[th])).size === tones.length);
    }
}

// ---- name hue ------------------------------------------------------------

{
    ok('name hue: stable', nameHueIndex('Circle') === nameHueIndex('Circle'));
    const seen = new Set(['Red', 'Green', 'Blue', 'Some', 'None', 'Ok', 'Err', 'Circle', 'Rect', 'Tri'].map(nameHueIndex));
    ok('name hue: spreads over the wheel', seen.size >= 4, `${seen.size} steps`);
}

// r[verify app.meaning.atom]
{
    ok('atom: `#EmptyList` lexes as an atom', ATOM_RE.exec('#EmptyList(x)')?.[0] === '#EmptyList');
    ok('atom: `#1.10` is an exact literal, not an atom', ATOM_RE.exec('#1.10') === null);
    ok('atom: `#[test]` is an attribute, not an atom', ATOM_RE.exec('#[test]') === null);
    ok('atom: `# heading` is a comment, not an atom', ATOM_RE.exec('# heading') === null);
    ok('atom: the hue is the name\'s', atomHueIndex('#Circle') === nameHueIndex('Circle'));
}

// ---- text passes ---------------------------------------------------------

// r[verify app.meaning.axis]
{
    const s = 'let p = (3.0px↔, 4.0px↑) and v↓ and (a + b)→ but  → plain';
    const got = axisSpans(s).map(([a, b, ax]) => `${s.slice(a, b)}${ax}`);
    ok('axis: glyphs after a value', got.join(' ') === '↔x ↑y ↓y →x', got.join(' '));
    ok('axis: z glyphs', axisSpans('5.0px⊙ 2.0px⊗').map((x) => x[2]).join('') === 'zz');
    ok('axis: a spaced arrow stays plain', axisSpans('a → b').length === 0);
}

// r[verify app.meaning.identity]
{
    const s = 'List { Node { 1, null, Node { 2, Node 1 ↺, Node { 3, Node 2 ↺, null } } }, Node 3 ↺, 3 }';
    const sp = identitySpans(s).map(([a, b, i]) => `${s.slice(a, b)}#${i}`);
    ok(
        'identity: each ref tints with the node it names',
        sp.join(' | ') === 'Node {#0 | Node {#1 | Node 1 ↺#0 | Node {#2 | Node 2 ↺#1 | Node 3 ↺#2',
        sp.join(' | '),
    );
    // inspect text names its fields
    const t = 'Node { val: 7, prev: null, next: Node { val: 8, prev: Node 7 ↺, next: null } }';
    ok('identity: named fields', identitySpans(t).length === 2);
    // a string label
    const u = 'Pt { "a", Pt { "b", Pt "a" ↺ } }';
    ok('identity: string labels', identitySpans(u).length === 2);
    // no target in view (clipped) — nothing claimed
    ok('identity: a ref with no target is left plain', identitySpans('… Node 9 ↺ }').length === 0);
}

// r[verify app.meaning.sign.text]
{
    const frame = [
        'shape: (3, 2)',
        '┌───────┬─────┐',
        '│ item  ┆ w   │',
        '│ ---   ┆ --- │',
        '│ str   ┆ i64 │',
        '╞═══════╪═════╡',
        '│ apple ┆ 1   │',
        '│ bread ┆ -1  │',
        '│ fig   ┆ 2   │',
        '└───────┴─────┘',
    ].join('\n');
    const sp = frameSignSpans(frame).map(([a, b, s]) => `${frame.slice(a, b).trim()}:${s}`);
    ok('sign: removed row and added weights', sp.join(' | ') === '1:pos | bread ┆ -1:neg | 2:pos', sp.join(' | '));
    const plain = frame.replace('┆ w   │', '┆ n   │');
    ok('sign: no w column, no sign', frameSignSpans(plain).length === 0);
    const f = frame.replace('-1  ', '-1.5');
    ok('sign: float weights', frameSignSpans(f).some((x) => x[2] === 'neg'));
    // meaningSpans keeps every character, in order: color is laid over
    // the text, never in place of it
    // r[verify app.meaning.redundant]
    const all = meaningSpans(frame);
    ok('spans: lossless', all.map((x) => x.text).join('') === frame);
    ok('spans: classes', all.filter((x) => x.cls).map((x) => x.cls).join(' ') === 'mp-pos mp-neg mp-pos');
}

process.exit(fail ? 1 : 0);
