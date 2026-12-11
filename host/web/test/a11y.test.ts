// Accessibility helpers and the chrome's colour tokens.
//
// The tokens: theme.css declares each theme's palette once, and every
// text, glyph and focus-ring token must read on every chrome ground at
// WCAG AA (4.5:1 for text, 3:1 for UI glyphs and the focus ring).
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { contrastRatio, readingOrder, shortName, typstBlocks, untabSvgLinks } from '../src/a11y.ts';

let fail = 0;
const ok = (name: string, c: boolean, why = '') => {
    console.log(`${c ? 'ok' : 'FAIL'} ${name}${c || !why ? '' : ` — ${why}`}`);
    if (!c) fail++;
};

// ---- contrast maths ------------------------------------------------------

ok('black on white is 21:1', Math.abs(contrastRatio('#000', '#fff') - 21) < 1e-9);
ok('a colour on itself is 1:1', contrastRatio('#3970e9', 'rgb(57, 112, 233)') === 1);
ok('WCAG sample: #767676 on white is 4.54:1', Math.abs(contrastRatio('#767676', '#ffffff') - 4.54) < 0.01);

// ---- theme tokens --------------------------------------------------------

const here = dirname(fileURLToPath(import.meta.url));
const css = readFileSync(join(here, '../src/app/styles/theme.css'), 'utf8');
const block = (sel: string) => {
    const at = css.indexOf(sel);
    if (at < 0) throw new Error(`no ${sel} block in theme.css`);
    const body = css.slice(css.indexOf('{', at) + 1, css.indexOf('\n}', at));
    const vars: Record<string, string> = {};
    for (const m of body.matchAll(/--([\w-]+):\s*([^;]+);/g)) vars[m[1]] = m[2].trim();
    return vars;
};
const light = block(':global(:root) {');
const dark = { ...light, ...block(":global(:root[data-theme='dark'])") };
// `var(--x)` resolves inside the same theme
const val = (t: Record<string, string>, k: string): string => {
    const v = t[k];
    const m = /^var\(--([\w-]+)\)$/.exec(v ?? '');
    return m ? val(t, m[1]) : v;
};

const GROUNDS = ['bg', 'input', 'panel', 'panel2', 'paper', 'chrome-bg'];
const PANELS = ['panel', 'panel2', 'paper', 'chrome-bg'];
// r[verify app.a11y.contrast]
for (const [theme, t] of [['light', light], ['dark', dark]] as const) {
    const need = (ink: string, grounds: string[], min: number, what: string) => {
        for (const g of grounds) {
            const r = contrastRatio(val(t, ink), val(t, g));
            ok(`${theme}: --${ink} on --${g} ≥ ${min} (${what})`, r >= min, `${r.toFixed(2)}:1 (${val(t, ink)} on ${val(t, g)})`);
        }
    };
    need('text', GROUNDS, 4.5, 'body text');
    need('dim', GROUNDS, 4.5, 'secondary text');
    need('muted', GROUNDS, 4.5, 'secondary text (graph, history)');
    need('fail-text', GROUNDS, 4.5, 'error text');
    need('faint', GROUNDS, 4.5, 'tertiary text');
    for (const ink of ['accent', 'ok', 'fail']) {
        need(ink, PANELS, 4.5, 'text on a panel');
        need(ink, ['bg', 'input'], 3, 'glyph on the desk');
    }
    need('focus', GROUNDS, 3, 'focus ring');
    // r[verify app.chrome.palette] r[verify app.chrome.focus-on-accent]
    // The brand fills: the main button, a selected tool, the phone menu
    // button. Their ink reads at 4.5:1 at rest and pressed; the ring drawn
    // on a fill is that ink inside and the halo outside.
    need('on-accent', ['accent-fill', 'accent-hi'], 4.5, 'ink on a Redbud fill');
    need('focus-halo', GROUNDS, 3, 'focus halo around a fill');
    need('accent-fill', GROUNDS, 3, 'a Redbud fill against the ground');
}
// One hue does every job: the accent is Redbud by day and bloom at night.
ok('light: --accent is Redbud', val(light, 'accent').toLowerCase() === '#9f0f80', val(light, 'accent'));
ok('dark: --accent is bloom', val(dark, 'accent').toLowerCase() === '#f385d1', val(dark, 'accent'));
// Never beige: the light grounds are cool (blue at least as strong as red).
for (const g of GROUNDS.filter((k) => k !== 'paper')) {
    const hex = val(light, g).replace('#', '');
    const [r, , b] = [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16));
    ok(`light: --${g} is a cool neutral, not beige`, b >= r, val(light, g));
}
// the active lens tab: the panel's white on the accent fill
{
    const r = contrastRatio(val(light, 'panel2'), val(light, 'accent'));
    ok('light: --panel2 on --accent ≥ 4.5 (active tab label)', r >= 4.5, `${r.toFixed(2)}:1`);
    const d = contrastRatio(val(dark, 'panel2'), val(dark, 'accent'));
    ok('dark: --panel2 on --accent ≥ 4.5 (active tab label)', d >= 4.5, `${d.toFixed(2)}:1`);
}

// The dark editor palette is text, not decoration. Measure it on the
// lightest chrome ground and on CodeMirror's own oneDark ground; a role
// that passes both passes the darker panels too.
{
    const { MIMACS_DARK } = await import('../src/lina.ts');
    for (const [role, ink] of Object.entries(MIMACS_DARK)) {
        for (const [groundName, ground] of [['input', val(dark, 'input')], ['oneDark', '#282c34']] as const) {
            const r = contrastRatio(ink, ground);
            ok(`dark: editor ${role} on ${groundName} ≥ 4.5`, r >= 4.5, `${r.toFixed(2)}:1 (${ink} on ${ground})`);
        }
    }
    const r = contrastRatio('#9aa0a8', '#282c34');
    ok('dark: editor gutter ink on oneDark ≥ 4.5', r >= 4.5, `${r.toFixed(2)}:1`);
}

// ---- untabSvgLinks -------------------------------------------------------

// r[verify app.a11y.focus-once]
{
    const svg = '<svg><a href="lit-page:x"><rect/></a><a\nxlink:href="y"></a><abbr>q</abbr></svg>';
    const out = untabSvgLinks(svg);
    ok('every bake <a> leaves the Tab order', (out.match(/tabindex="-1"/g) ?? []).length === 2, out);
    ok('other tags starting with a stay as they were', out.includes('<abbr>q</abbr>'), out);
}

// ---- shortName -----------------------------------------------------------

// r[verify app.a11y.names]
ok('first clause before an em dash', shortName('new card — drag onto the page · a click') === 'new card');
ok('first clause before a middle dot', shortName('map · m · SPC f m') === 'map');
ok('leading glyphs drop', shortName('▶ run the game') === 'run the game');
ok('a title of glyphs only stays whole', shortName('✕') === '✕');
ok('a dash inside a word stays', shortName('read-only page') === 'read-only page');

// ---- typstBlocks ---------------------------------------------------------

// r[verify app.a11y.prose-text]
{
    const src = [
        '#set text(size: 14pt)',
        '#let x = 3',
        '= A heading',
        'Some *strong* and _emph_ text with #link("https://nina.family")[the commons].',
        'a second line of the same paragraph #v(1em)',
        '',
        '== Sub',
        'keep color_at and \\*stars\\* as written',
    ].join('\n');
    const b = typstBlocks(src);
    ok('rules and lets drop, headings and paragraphs split', b.length === 4, JSON.stringify(b));
    ok('= is a level-1 heading', b[0]?.level === 1 && b[0]?.text === 'A heading', JSON.stringify(b[0]));
    ok(
        'marks and calls read as their words',
        b[1]?.level === 0 && b[1]?.text === 'Some strong and emph text with the commons. a second line of the same paragraph',
        JSON.stringify(b[1]),
    );
    ok('== is level 2', b[2]?.level === 2 && b[2]?.text === 'Sub', JSON.stringify(b[2]));
    ok('an identifier keeps its underscore, escapes unescape', b[3]?.text === 'keep color_at and *stars* as written', JSON.stringify(b[3]));
    ok('an escaped = is no heading', typstBlocks('\\= not a heading')[0]?.level === 0, JSON.stringify(typstBlocks('\\= not a heading')));
    ok('plain text is one paragraph', JSON.stringify(typstBlocks('recorded session — creation tape card')) === JSON.stringify([{ level: 0, text: 'recorded session — creation tape card' }]));
}

// ---- readingOrder --------------------------------------------------------

// r[verify app.a11y.reading-order]
{
    const xs = [
        { id: 'c', x: 10, y: 300 },
        { id: 'b', x: 400, y: 101 },
        { id: 'a', x: 10, y: 98 },
        { id: 'd', x: 200, y: 300 },
    ];
    ok('rows top to bottom, a row left to right', readingOrder(xs).map((x) => x.id).join('') === 'abcd');
    ok('the input stays as it was', xs[0].id === 'c');
}

if (fail) {
    console.log(`${fail} failed`);
    process.exit(1);
}
console.log('a11y: all ok');
