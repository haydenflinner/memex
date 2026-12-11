// node scripts/print-chapter.ts lessons/book/04-pacts-and-laws.memex [out-dir] [--answers] [--no-compile]
//
// Writes `<name>.body.typ` (the chapter, for a book to include) and
// `<name>.typ` (the chapter alone), next to `print.typ`, the shared style.
// `--no-compile` stops there: scripts/print-book.ts compiles the book.
//
// The first cut of the print medium (docs/medium.md, M1): pre-run a
// chapter, then write one Typst document and compile it to PDF.
//
// 1. Read the chapter and turn its ```protocol fences into tables.
// 2. Assemble its code cards with their includes, a marker comment at the
//    top of each card so result lines map back to the card.
// 3. Run the program in the real engine (the wasm package): the echoes,
//    the pictures of `let` bindings, and every check with its verdict.
// 4. Write the Typst: prose as written, each code card as a code block
//    followed by a table of its results, each picture as an SVG.
// 5. Run `typst compile`.
import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { join, basename, dirname } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter, solvedText, exerciseChecks, figureSpec, type ChapterCard } from '../src/chapter.ts';
import { expandProtocols } from '../src/protocolkit.ts';
import { assembleSource } from '../src/assemble.ts';
import { parseTable, tableSource, groupedAnswer } from '../src/tablekit.ts';
import { queryUnitTables, shownUnit } from '../src/frameunits.ts';
import { widgetSpec } from '../src/widgetkit.ts';
import { sheetCells, sheetNameOf, sheetNames, evalSheets } from '../src/sheetkit.ts';
import { fmtVal, addrToColRow, colName } from '../src/sheetfx.ts';
import { primsToSvg } from '../src/chartsvg.ts';
import { indexMarksToTypst } from '../src/indexkit.ts';
import { highlightLines } from '../src/linahl.ts';
import { shownValue, NULL_GLYPH } from '../src/codeglyphs.ts';
import { MIMACS_LIGHT } from '../src/lina.ts';
import { compilePdf } from './print-pdf.ts';
import { createHash } from 'node:crypto';

const web = join(dirname(new URL(import.meta.url).pathname), '..');
// `--answers` adds the answer to each exercise at the end (a teacher's copy)
const answers = process.argv.includes('--answers');
const compile = !process.argv.includes('--no-compile');
const args = process.argv.slice(2).filter((a) => !a.startsWith('--'));
const litPath = args[0];
if (!litPath) {
    console.error('usage: node scripts/print-chapter.ts <chapter.memex> [out-dir]');
    process.exit(2);
}
const outDir = args[1] ?? join(web, 'build', 'print', basename(litPath, '.memex') + (answers ? '-answers' : ''));
mkdirSync(outDir, { recursive: true });

/// A page or kit named in `use "name"`, from the shipped corpus.
const resolve = (name: string): string | null => {
    for (const dir of ['games', 'lessons', 'story', 'mel']) {
        const p = join(web, dir, `${name}.lina`);
        if (existsSync(p)) return readFileSync(p, 'utf8');
    }
    return null;
};

// ---- 1. the chapter ---------------------------------------------------
const kits: Record<string, string> = {};
const lit0 = readFileSync(join(web, litPath), 'utf8');
// `from std` is std's own Nina source, the pacts it ships (`approx.lina`)
const stdSource = () => readFileSync(join(web, '../../lina/crates/library/src/approx.lina'), 'utf8');
for (const m of lit0.matchAll(/^```protocol\n\s*\w+\s+from\s+([\w-]+)/gm))
    kits[m[1]] = m[1] === 'std' ? stdSource() : (resolve(m[1]) ?? '');
const cards: ChapterCard[] = parseChapter(expandProtocols(lit0, kits));

// ---- 2. the program, with a marker per code card ----------------------
const MARK = (i: number) => `// @@print-card ${i}`;
const own = cards
    // an exercise runs its answer, so the printed book proves each one solvable
    .map((c, i) => (c.kind === 'code' ? `${MARK(i)}\n${solvedText(c)}` : ''))
    .filter(Boolean)
    // two newlines between cards, as assembleSource's cardCuts counts them
    .join('\n\n');
const { src, missing } = assembleSource(
    // the same text `own` holds, marker included, so includes splice at the
    // card they're written in
    cards.map((c, i) => ({ id: `c${i}`, kind: c.kind, text: c.kind === 'code' ? `${MARK(i)}\n${solvedText(c)}` : solvedText(c) })),
    own,
    resolve,
);
if (missing.length) throw new Error(`missing includes: ${missing.join(', ')}`);
const srcLines = src.split('\n');
// card index → [first, last] line of the assembled source (1-based)
const spans = new Map<number, [number, number]>();
srcLines.forEach((l, i) => {
    const m = /^\/\/ @@print-card (\d+)$/.exec(l);
    if (m) spans.set(+m[1], [i + 2, i + 1 + solvedText(cards[+m[1]]).split('\n').length]);
});
const cardOfLine = (line: number) => [...spans].find(([, [a, b]]) => line >= a && line <= b)?.[0];

// ---- 3. run it ----------------------------------------------------------
await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
const page = new PageHandle();
const live = JSON.parse(page.liveDrawsSource(src, '#1b1b1b', false, true));
if (live.compileError) throw new Error(`compile error:\n${live.compileError}`);
const checks = JSON.parse(page.runChecksSource(src));
if (checks.compileError) throw new Error(`compile error:\n${checks.compileError}`);

// What the editor shows beside each line of a code card, so print shows it
// too (app.print.as-shown): a verdict in the gutter (✓ or ✗), and at the end
// of the line the value (`= 30 px`), what it printed (`→ hi`) or why a check
// failed. Card index → line within the card → the line's marks.
interface LineMarks {
    ok?: boolean;
    notes: string[];
}
const marks = new Map<number, Map<number, LineMarks>>();
const mark = (srcLine: number) => {
    const card = cardOfLine(srcLine);
    if (card === undefined) return undefined;
    const lines = marks.get(card) ?? new Map<number, LineMarks>();
    marks.set(card, lines);
    const at = srcLine - spans.get(card)![0];
    const m = lines.get(at) ?? { notes: [] };
    lines.set(at, m);
    return m;
};
/// a note as the editor clips it: the first line, at most 60 characters
const clip = (t: string) => {
    const first = shownValue(String(t).split('\n')[0]);
    return first.length > 60 ? `${first.slice(0, 60)}…` : first;
};
const tstr = (s: string) => `"${s.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`;
/// A frame's echo (polars' box table) as its header, dtype row and rows,
/// or null. The dtype row is each column's unit as the frame stores it;
/// where a table on the page declares a unit (`kwh (kWh)`), the printed
/// row says that instead.
const frameTable = (text: string): { header: string[]; units: string[]; rows: string[][]; more: boolean } | null => {
    if (!/^shape: \(\d+, \d+\)/.test(text)) return null;
    const cells = text
        .split('\n')
        .filter((l) => l.startsWith('│'))
        .map((l) => l.replace(/^│|│$/g, '').split('┆').map((c) => c.trim()));
    if (cells.length < 3) return null;
    // header, `---`, dtype, then rows; `…` marks rows polars left out
    const rows = cells.slice(3);
    return { header: cells[0], units: cells[2], rows: rows.filter((r) => !r.every((c) => c === '…')), more: rows.some((r) => r.every((c) => c === '…')) };
};
/// a column name → its declared unit, from the page's `data` cards'
/// `col (unit)` headers. A name declared with two different units is
/// ambiguous and keeps the frame's dtype.
const colUnits = new Map<string, string | null>();
/// each named table → its columns' declared units, the seed a `query`'s
/// derived columns propagate from
const tableUnits = new Map<string, Map<string, string | null>>();
for (const c of cards.filter((c) => c.kind === 'data')) {
    const m = parseTable(c.text);
    if (m.name && m.cols.length) tableUnits.set(m.name, new Map(m.cols.map((col) => [col.name, col.unit])));
    for (const col of m.cols) {
        if (!col.unit) continue;
        if (!colUnits.has(col.name)) colUnits.set(col.name, col.unit);
        else if (colUnits.get(col.name) !== col.unit) colUnits.set(col.name, null);
    }
}
/// binding name → its columns' units, as the pipeline computes them:
/// `derive cost = want * price` on `lb` and `usd/lb` columns makes `cost`
/// `usd`, a `count` drops it — the same arithmetic the dims checker runs
const frameUnits = queryUnitTables(src, tableUnits);
/// card index → the frames its lines echo, printed under the card
const frames = new Map<number, string[]>();
let rowCount = 0;
for (const e of live.echoes ?? []) {
    // a `let` echoes only when its value is short (the live pass decides)
    const f = frameTable(String(e.text));
    const card = cardOfLine(e.line);
    if (f && card !== undefined) {
        // a frame prints as the table it is, not its first line
        const head = f.header.map(tstr).join(', ');
        // r[impl app.print.as-shown] — each column's unit: the unit its
        // pipeline computes when it has one (a declared `col (unit)`, or
        // a derived column's arithmetic), else the frame's dtype
        const name = /^\s*(?:let\s+)?(\w+)/.exec(srcLines[e.line - 1] ?? '')?.[1] ?? null;
        const qb = (name ? frameUnits.get(name) : undefined) ?? (e.binding ? frameUnits.get(e.binding) : undefined);
        const units = f.header.map((h, i) => shownUnit((qb?.has(h) ? qb.get(h) : colUnits.get(h)) ?? f.units[i] ?? ''));
        const rows = f.rows.map((r) => `(${r.map(tstr).join(', ')})`).join(', ');
        frames.set(card, [...(frames.get(card) ?? []), `#data-card(${name ? tstr(name) : 'none'}, (${head},), (${units.map(tstr).join(', ')},), (${rows}${f.rows.length === 1 ? ',' : ''}), ())`]);
        mark(e.line)?.notes.push(`= the table below`);
    } else mark(e.line)?.notes.push(`= ${clip(e.text)}`);
    rowCount++;
}
for (const p of live.prints ?? []) mark(p.line)?.notes.push(`${p.warn ? '⚠' : '→'} ${clip(p.text)}`);
let failed = 0;
for (const r of checks.results ?? []) {
    if (!r.ok) failed++;
    const m = mark(r.line);
    if (!m) continue;
    m.ok = (m.ok ?? true) && r.ok;
    const law = String(r.name).startsWith('law ');
    if (!r.ok) m.notes.push(clip(String(r.message).replace(/^runtime: panic: /, '')));
    else if (law) m.notes.push(`${String(r.name).replace(/^law /, '')} holds`);
}

// a data card's answers, as the card shows them beside each question line:
// card index → question line in the card → the answer (app.print.as-shown)
const tableAnswers = new Map<number, Map<number, string>>();
{
    const ts = tableSource(cards.map((c, i) => ({ id: `c${i}`, kind: c.kind, text: solvedText(c) })), own);
    const start = ts.src ? srcLines.indexOf(ts.src.split('\n')[0]) : -1;
    if (start >= 0)
        for (const p of [...(live.echoes ?? []), ...(live.prints ?? [])]) {
            const ask = ts.asks.find((a) => a.line === p.line - 1 - start);
            if (!ask) continue;
            const card = +ask.cardId.slice(1);
            const answers = tableAnswers.get(card) ?? new Map<number, string>();
            // a grouped answer reads as its groups, as the card's small table does
            const v = (p as { value?: unknown }).value;
            const g = !p.warn && v && typeof v === 'object' && !Array.isArray(v) ? groupedAnswer(p.text, Object.keys(v)) : null;
            const shown = g ? `${g.rows.map(([k, n]) => `${k} ${n}`).join(' · ')}${g.unit ? ` ${g.unit}` : ''}` : clip(p.text);
            answers.set(ask.askLine, `${p.warn ? '⚠ ' : '= '}${shown}`);
            tableAnswers.set(card, answers);
        }
}

// a value that fills a struct field without naming it prints with the field's
// name, the long form the editor shows too: `V(x = 0, y = -1)` (app.field-names)
const fieldNames = new Map<number, { line: number; col: number; name: string }[]>();
for (const f of live.fieldNames ?? []) {
    const card = cardOfLine(f.line);
    if (card === undefined) continue;
    const at = { line: f.line - spans.get(card)![0], col: f.col, name: f.name };
    fieldNames.set(card, [...(fieldNames.get(card) ?? []), at]);
}
const withFieldNames = (card: number, text: string) => {
    const lines = text.split('\n');
    const hints = [...(fieldNames.get(card) ?? [])].sort((a, b) => b.line - a.line || b.col - a.col);
    for (const h of hints) {
        const l = lines[h.line];
        if (l === undefined) continue;
        lines[h.line] = l.slice(0, h.col - 1) + `${h.name} = ` + l.slice(h.col - 1);
    }
    return lines.join('\n');
};

// the pictures: every binding whose value draws, in the card of its `let`
/// each picture: its file, the name it is bound to, its printed width in
/// pt, and its alt text
const pictures = new Map<number, { file: string; name: string; wpt: number; alt: string }[]>();
// a figure for each value with its own `draw`, and for each table or grid
// the canvas shows unasked (`envDrawAuto`). The box diagram the canvas
// draws for a plain struct stays on screen: in print, the result rows say
// the same thing.
const shown = new Set<string>(live.envDrawAuto ?? []);
const drawTypes = new Set([...src.matchAll(/impl\s+Draw\s+for\s+(\w+)/g)].map((m) => m[1]));
// the type of a binding's value, from its value text: `Pic { w: … }` is a `Pic`
const typeOfLet = (name: string) => /^(\w+)\s*\{/.exec(String(live.envText?.[name] ?? ''))?.[1];
const figure = (name: string) => {
    const v = live.env?.[name];
    if (v && typeof v === 'object' && !Array.isArray(v)) return drawTypes.has(typeOfLet(name) ?? '');
    return shown.has(name) && Array.isArray(v) && v.every((r: unknown) => Array.isArray(r));
};
const letLine = (name: string) => srcLines.findIndex((l) => new RegExp(`^\\s*let\\s+${name}\\b`).test(l));
const drawn = Object.entries<any>(live.envDraw ?? {}).sort(([a], [b]) => letLine(a) - letLine(b));
for (const [name, prims] of drawn) {
    if (!figure(name)) continue;
    const at = letLine(name);
    const card = cardOfLine(at + 1);
    if (card === undefined || !Array.isArray(prims) || !prims.length) continue;
    const box = primsToSvg(prims, 640);
    // the chapter's name in front, so a book's chapters can share a directory
    const file = `${basename(litPath, '.memex')}-${name}.svg`;
    writeFileSync(
        join(outDir, file),
        // a font list with the arrow blocks, so labels like `⤡` don't print as boxes
        box.svg.replace('<svg ', '<svg font-family="DejaVu Sans Mono" '),
    );
    if (!pictures.has(card)) pictures.set(card, []);
    // the alt text is the value as the env shows it, with a trailing
    // `parts: […]` collapsed (`block = Pic { w: 50.0, h: 50.0, parts: […] }`)
    const envText = String(live.envText?.[name] ?? '').replace(/\s+/g, ' ').trim();
    const shown = envText.replace(/parts: \[.*\] *\}$/, 'parts: […] }');
    const alt = shown ? `${name} = ${shown.slice(0, 200)}${shown.length > 200 ? '…' : ''}` : `the drawn value of ${name}`;
    // natural size (1px prints as 0.75pt, as CSS does), never wider than the text
    pictures.get(card)!.push({ file, name, wpt: Math.min(box.w * 0.75, 430), alt });
}

// Remote figures are print media too. Fetch only the images in the chapter
// being printed, into the shared output directory a whole book already uses;
// the cache is build output, never a committed asset. A failed fetch prints a
// red absence rather than silently dropping the figure.
const imagePrints = new Map<number, { file?: string; alt: string; url: string; error?: string }>();
for (const [i, c] of cards.entries()) {
    if (c.kind !== 'image') continue;
    const spec = figureSpec(c.text);
    if (!spec.url) continue;
    const ext = (/\.(png|jpe?g|gif|webp|svg)(?:\?|$)/i.exec(new URL(spec.url).pathname)?.[1] ?? 'img').toLowerCase();
    const file = `omt-${createHash('sha256').update(spec.url).digest('hex').slice(0, 16)}.${ext === 'jpeg' ? 'jpg' : ext}`;
    const rec = { file, alt: spec.alt ?? spec.name, url: spec.url } as { file?: string; alt: string; url: string; error?: string };
    imagePrints.set(i, rec);
    try {
        if (!existsSync(join(outDir, file))) {
            const res = await fetch(spec.url);
            if (!res.ok) throw new Error(`${res.status}`);
            writeFileSync(join(outDir, file), new Uint8Array(await res.arrayBuffer()));
        }
    } catch (e) {
        rec.error = e instanceof Error ? e.message : String(e);
        delete rec.file;
    }
}

// ---- 4. the Typst document ----------------------------------------------
// Highlighting: the code card's own tokenizer and light palette (src/mimashl.ts).
const codeBlock = (code: string, lineMarks?: Map<number, LineMarks>) =>
    `#mimas-card((\n${highlightLines(code)
        .map((l, i) => {
            const m = lineMarks?.get(i);
            const verdict = m?.ok === undefined ? 'none' : m.ok ? 'true' : 'false';
            const note = m?.notes.length ? noteTypst(m.notes.join('   ')) : 'none';
            return `  (${verdict}, ${l}, ${note}),`;
        })
        .join('\n')}\n))`;
/// a line-end note as Typst: gray, with each `∅` in the keyword color, as
/// the editor shows it (codeglyphs.ts)
const noteTypst = (s: string) =>
    s
        .split(NULL_GLYPH)
        .map((part) => (part ? tstr(part) : ''))
        .flatMap((part, i) => (i > 0 ? [`text(fill: rgb("${MIMACS_LIGHT.keyword}"), "${NULL_GLYPH}")`, part] : [part]))
        .filter(Boolean)
        .join(' + ') || '""';
const codeInline = (code: string) => `#mimas-inline(${highlightLines(code)[0] ?? '""'})`;

const esc = (s: string) => s.replace(/([\\#*_$@<>\[\]~`])/g, '\\$1');
/// a code fragment as Typst raw text, safe for any backticks inside
const raw = (s: string) => {
    let fence = '`';
    while (s.includes(fence)) fence += '`';
    return fence.length > 1 ? `${fence} ${s} ${fence}` : `\`${s}\``;
};
const picturesOf = (i: number) => {
    const pics = pictures.get(i) ?? [];
    const tables = frames.get(i) ?? [];
    return [...tables, ...picturesOf2(pics)];
};
const picturesOf2 = (pics: { file: string; name: string; wpt: number; alt: string }[]) => {
    return pics.length
        ? [`#pics(\n${pics.map((f) => `  (name: ${JSON.stringify(f.name)}, img: image("${f.file}", width: ${f.wpt.toFixed(1)}pt, alt: ${tstr(f.alt)})),`).join('\n')}\n)`]
        : [];
};
/// the exercise a prose card introduces last: `*3. A target.*` → "3. A target"
const exerciseTitle = (upTo: number) => {
    for (let j = upTo - 1; j >= 0; j--) {
        const all = [...cards[j].text.matchAll(/\*(\d+\.\s[^*]+?)\.?\*/g)];
        if (cards[j].kind === 'prose' && all.length) return all[all.length - 1][1];
    }
    return 'Exercise';
};
const answerBody: string[] = [];
/// A chapter's title block, `#align(center)[#text(size: 20pt…)[Title] …
/// #text(size: 13pt)[sub]] … #rect(…)`, as the print style's chapter opener.
/// The number comes from the file name: `01-pictures.memex` is chapter 1.
const titled = (text: string) => {
    const m = /^#align\(center\)\[\s*#text\(size: 20pt[^)]*\)\[([^\]]*)\](?:[\s\S]*?#text\(size: 13pt\)\[([^\]]*)\])?[\s\S]*?\]\s*(?:#v\([^)]*\)\s*)?#rect\([^\n]*\)\n?/.exec(text);
    if (!m) return text;
    const num = /^(\d+)-/.exec(basename(litPath))?.[1];
    const q = (s: string | undefined) => (s === undefined ? 'none' : `[${s}]`);
    return `#chapter-title(${num && +num > 0 ? `[${+num}]` : "none"}, ${q(m[1])}, ${q(m[2])})\n` + text.slice(m[0].length);
};
const body: string[] = [];
cards.forEach((c, i) => {
    if (c.kind === 'prose') body.push(indexMarksToTypst(i === 0 ? titled(c.text) : c.text));
    else if (c.answer !== undefined) {
        // the reader sees the checks to pass; the answer waits for the answers section
        body.push(codeBlock(exerciseChecks(c)));
        answerBody.push(`=== ${esc(exerciseTitle(i))}`, codeBlock(withFieldNames(i, c.answer), marks.get(i)), ...picturesOf(i));
    } else if (c.kind === 'code') {
        body.push(codeBlock(withFieldNames(i, c.text), marks.get(i)));
        body.push(...picturesOf(i));
    } else if (c.kind === 'data') {
        // the table as recorded, then each question with its answer at the end
        const m = parseTable(c.text);
        const cell = (t: string) => `[${esc(t)}]`;
        const answers = tableAnswers.get(i) ?? new Map<number, string>();
        const asks = m.asks.map((a) => {
            const note = answers.get(a.line);
            return `  (none, ${highlightLines(a.text)[0]}, ${note ? noteTypst(note) : 'none'}),`;
        });
        body.push(
            // the header labels already carry `col (unit)` — no units row
            `#data-card(${m.name ? `[${esc(m.name)}]` : 'none'}, (${m.cols.map((c) => cell(c.label)).join(', ')},), (), (\n${m.rows
                .map((r) => `  (${r.map(cell).join(', ')},),`)
                .join('\n')}\n), (\n${asks.join('\n')}\n))`,
        );
    } else if (c.kind === 'chart') {
        // the chart as the canvas draws it: its generated `show_chart_<n>` scene
        const n = cards.slice(0, i).filter((x) => x.kind === 'chart').length;
        const scene = (live.scenes ?? []).find((sc: { name: string }) => sc.name === `show_chart_${n}`);
        if (scene?.prims?.length) {
            const box = primsToSvg(scene.prims, 640);
            const file = `${basename(litPath, '.memex')}-chart-${n}.svg`;
            writeFileSync(join(outDir, file), box.svg.replace('<svg ', '<svg font-family="DejaVu Sans Mono" '));
            // the spec as typed, then the chart it draws
            const spec = c.text.split('\n').map((l) => `raw(${tstr(l)})`).join(', ');
            body.push(`#spec-card("chart", (${spec},))`);
            // the alt text is the chart's own words: its title, else its
            // mark and axes
            const fields: Record<string, string> = {};
            for (const l of c.text.split('\n')) {
                const m = /^(\w+)\s+(\S.*)$/.exec(l.trim());
                if (m) fields[m[1]] = m[2];
            }
            const alt = fields.title
                ? `${fields.mark ?? 'line'} chart: ${fields.title}`
                : `${fields.mark ?? 'line'} chart${fields.y ? ` of ${fields.y}` : ''}${fields.x ? ` by ${fields.x}` : ''}`;
            body.push(`#figure(image("${file}", width: ${Math.min(box.w * 0.75, 430).toFixed(1)}pt, alt: ${tstr(alt)}))`);
        } else body.push(`#text(fill: red)[chart ${n} drew nothing${scene?.error ? `: ${esc(scene.error)}` : ''}]`);
    } else if (c.kind === 'widget') {
        // a control prints as its name and current value
        const w = widgetSpec(c.text);
        const fields = w ? (w.kind === 'form' ? w.fields : w.field ? [w.field] : []) : [];
        const rows = fields.map((f) => `(${tstr(f.name || w!.name)}, ${tstr(f.kind)}, ${tstr(f.value)})`).join(', ');
        body.push(`#widget-card(${tstr(w?.name ?? '?')}, (${rows}${fields.length === 1 ? ',' : ''}))`);
    } else if (c.kind === 'sheet') {
        // a sheet prints its computed grid, formula cells in italics
        const name = sheetNameOf(c.text);
        const cells = sheetCells(c.text);
        const ev = evalSheets([{ name, cells, names: sheetNames(c.text) }]);
        let maxC = 0, maxR = 0;
        for (const addr of cells.keys()) {
            const [col, row] = addrToColRow(addr);
            maxC = Math.max(maxC, col);
            maxR = Math.max(maxR, row);
        }
        const grid: string[] = [];
        for (let r = 0; r <= maxR; r++) {
            const line = [tstr(String(r + 1))];
            for (let col = 0; col <= maxC; col++) {
                const raw = cells.get(`${colName(col)}${r + 1}`);
                const shown = raw === undefined ? '' : fmtVal(ev.wb.cell(name, col, r));
                line.push(raw?.startsWith('=') ? `emph(${tstr(shown)})` : tstr(shown));
            }
            grid.push(`(${line.join(', ')})`);
        }
        const head = ['""', ...Array.from({ length: maxC + 1 }, (_, k) => tstr(colName(k)))];
        body.push(`#sheet-card(${tstr(name)}, (${head.join(', ')}), (${grid.join(', ')}${grid.length === 1 ? ',' : ''}))`);
    } else if (c.kind === 'image') {
        const spec = figureSpec(c.text);
        const rec = imagePrints.get(i);
        if (rec?.file) body.push(`#figure(image(${tstr(rec.file)}, alt: ${tstr(rec.alt)}), caption: [${esc(spec.alt ?? spec.name)}])`);
        else body.push(`#text(fill: red)[image ${esc(spec.name)} could not be fetched for print${rec?.error ? `: ${esc(rec.error)}` : ''}. #link(${tstr(rec?.url ?? spec.url ?? '')})[source]]`);
    } else if (c.kind === 'audio') {
        const lines2 = c.text.split('\n').map((l) => `raw(${tstr(l)})`).join(', ');
        body.push(`#spec-card("audio — not audible in print", (${lines2},))`);
    } else body.push(`#text(fill: red)[no print form for a \`${esc(c.kind)}\` card]`);
});

/// the running head: the book a chapter's directory belongs to
const bookTitle = litPath.includes('/htc/') ? 'How to Code' : litPath.includes('/omt/') ? 'Open Music Theory' : 'the Nina book';
const stem = basename(litPath, '.memex');
writeFileSync(join(outDir, 'print.typ'), readFileSync(join(web, 'scripts/print.typ'), 'utf8'));
writeFileSync(
    join(outDir, `${stem}.body.typ`),
    `// generated by scripts/print-chapter.ts from ${litPath}: do not edit
#import "print.typ": *

${body.join('\n\n')}
${answers && answerBody.length ? `\n#pagebreak()\n== Answers\n\n${answerBody.join('\n\n')}` : ''}
`,
);
const typPath = join(outDir, `${stem}.typ`);
writeFileSync(typPath, `#import "print.typ": *\n#show: book-style.with("${bookTitle}")\n#include "${stem}.body.typ"\n`);

// ---- 5. compile ---------------------------------------------------------
const pdf = typPath.replace(/\.typ$/, '.pdf');
if (compile) compilePdf(typPath, pdf);
console.log(`${compile ? `wrote ${pdf}` : `wrote ${stem}.body.typ`} (${rowCount} values, ${[...pictures.values()].flat().length} pictures, ${checks.results?.length ?? 0} checks, ${failed} failed)`);
process.exit(failed ? 1 : 0);
