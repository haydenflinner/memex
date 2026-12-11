// node scripts/print-pages.ts [--shots <dir>] [out-dir]
//
// The eval-world book as one PDF: each page of `evalworld/` as a
// chapter, its code colored as the editor colors it, with a ✓ beside
// each `check` line when the page's checks pass.
//
// The print medium's style is `scripts/print.typ` (docs/medium.md).
// `print-chapter.ts` prints a `.memex` chapter with its results; this
// prints plain `.lina` pages, for reading the code.
//
// A page's checks are run with `host/target/debug/examples/page`
// (`cargo build -p literate-eval --example page`). Without that
// binary the code prints with no verdicts.
import { readFileSync, writeFileSync, mkdirSync, existsSync, copyFileSync, readdirSync } from 'node:fs';
import { join, dirname, basename } from 'node:path';
import { spawnSync } from 'node:child_process';
import { highlightLines } from '../src/linahl.ts';
import { compilePdf } from './print-pdf.ts';

const web = join(dirname(new URL(import.meta.url).pathname), '..');
const argv = process.argv.slice(2);
const shotsAt = argv.indexOf('--shots');
const shotsDir = shotsAt >= 0 ? argv.splice(shotsAt, 2)[1] : null;
const outDir = argv[0] ?? join(web, 'build', 'print', 'evalworld');
mkdirSync(outDir, { recursive: true });
copyFileSync(join(web, 'scripts', 'print.typ'), join(outDir, 'print.typ'));

/// The pages in reading order: the game page, then each kit after the
/// kits it includes.
const ORDER = ['eval-world', 'chips', 'eval-kit', 'take-kit', 'machine-kit', 'build-kit', 'pedal-kit', 'place-kit', 'module-kit', 'tune-kit', 'stage-kit'];
const dir = join(web, 'evalworld');
const leaves = [
    ...ORDER.filter((l) => existsSync(join(dir, `${l}.lina`))),
    ...readdirSync(dir)
        .filter((f) => f.endsWith('.lina'))
        .map((f) => f.slice(0, -'.lina'.length))
        .filter((l) => !ORDER.includes(l))
        .sort(),
];

const esc = (s: string) => s.replace(/([\\#*_$@<>\[\]~`])/g, '\\$1');
const q = (s: string) => `[${esc(s)}]`;

/// Whether a page's checks pass, or null when the runner is not built.
const runner = join(web, '..', 'target', 'debug', 'examples', 'page');
function checksPass(leaf: string): boolean | null {
    if (!existsSync(runner)) return null;
    return spawnSync(runner, [`evalworld/${leaf}.lina`], { stdio: 'ignore' }).status === 0;
}

/// The page's first comment paragraph, without the slashes: what the
/// page says it is.
function lead(src: string): string {
    const out: string[] = [];
    for (const line of src.split('\n')) {
        if (line.startsWith('use ') || (line.trim() === '' && !out.length)) continue;
        if (!line.startsWith('//')) break;
        const t = line.replace(/^\/\/ ?/, '');
        if (t.trim() === '' && out.length) break;
        if (t.trim()) out.push(t.trim());
    }
    return out.join(' ');
}

const body: string[] = [];
let lines = 0;
let checks = 0;
for (const leaf of leaves) {
    const src = readFileSync(join(dir, `${leaf}.lina`), 'utf8').replace(/\n+$/, '');
    const ok = checksPass(leaf);
    const rows = highlightLines(src).map((l, i) => {
        const isCheck = /^\s*check\b/.test(src.split('\n')[i] ?? '');
        if (isCheck) checks++;
        return `  (${isCheck && ok !== null ? String(ok) : 'none'}, ${l}, none),`;
    });
    lines += rows.length;
    body.push(`#chapter-title(none, ${q(leaf)}, ${q(`${rows.length} lines`)})`);
    const about = lead(src);
    if (about) body.push(esc(about));
    // one card per stretch of the page, cut at its section rules, so a
    // long page breaks across sheets between sections
    let from = 0;
    const cut = (to: number) => {
        if (to > from) body.push(`#mimas-card((\n${rows.slice(from, to).join('\n')}\n))`);
        from = to;
    };
    src.split('\n').forEach((line, i) => {
        if (i > 0 && /^\/\/ ---- /.test(line)) cut(i);
    });
    cut(rows.length);
}

const shots = shotsDir && existsSync(shotsDir) ? readdirSync(shotsDir).filter((f) => f.endsWith('.png')).sort() : [];
for (const f of shots) copyFileSync(join(shotsDir!, f), join(outDir, f));
const front = [
    '#align(center)[',
    '#v(1.6in)',
    '#text(size: 34pt, weight: "bold")[eval world]',
    '#v(6pt)',
    '#text(size: 13pt, style: "italic")[values are balls, functions are machines, a recorded hand is the program]',
    '#v(18pt)',
    `#text(size: 10pt, fill: luma(90))[${leaves.length} pages of Nina · ${lines} lines · ${checks} checks]`,
    ']',
    '#v(24pt)',
    ...shots.map((f) => `#align(center, image("${f}", width: 88%, alt: ${JSON.stringify(`rendered page ${basename(f, '.png')}`)}))\n#v(8pt)`),
    '#pagebreak()',
    '#outline(title: [The pages], depth: 1)',
];
const typPath = join(outDir, 'evalworld.typ');
writeFileSync(
    typPath,
    `#import "print.typ": *\n#show: book-style.with("eval world")\n${front.join('\n')}\n${body.join('\n\n')}\n`,
);
compilePdf(typPath, join(outDir, 'evalworld.pdf'));
console.log(`wrote ${join(outDir, 'evalworld.pdf')}  (${leaves.length} pages, ${lines} lines, ${checks} checks)`);
