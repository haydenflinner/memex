#!/usr/bin/env node
// Extract the Penn State two-up Modest Proposal PDF into logical leaves,
// reflowed paragraphs, and page footnotes. The panel rotation, folio
// ordering, indentation and hyphen joining use the shared importer contract
// in src/app/importpdf.ts; this CLI keeps the extracted evidence inspectable.
import fs from 'node:fs';
import * as pdfjs from '../node_modules/pdfjs-dist/legacy/build/pdf.mjs';
import { linesOf, orderImposedLines } from '../src/app/importpdf.ts';

const [file, outJson, outTxt] = process.argv.slice(2);
if (!file) throw new Error('usage: extract.mjs input.pdf [out.json out.txt]');
const bytes = new Uint8Array(fs.readFileSync(file));
const doc = await pdfjs.getDocument({ data: bytes, useWorkerFetch: false, isEvalSupported: false, disableFontFace: true }).promise;
let lines = [];
for (let p = 1; p <= doc.numPages; p++) {
    const pg = await doc.getPage(p);
    const tc = await pg.getTextContent();
    lines.push(...linesOf(tc.items, p));
}
lines = orderImposedLines(lines);
const leaves = new Map();
for (const l of lines) {
    if (!l.folio || l.folio < 5 || l.folio > 12) continue;
    const key = l.leaf ?? l.folio;
    if (!leaves.has(key)) leaves.set(key, []);
    leaves.get(key).push(l);
}
const terminal = /[.!?…:;]["'”’)\]]*$/;
const pages = [];
const notes = [];
for (const [leaf, ls0] of [...leaves.entries()].sort((a, b) => a[0] - b[0])) {
    const folio = ls0[0].folio;
    let ls = ls0.filter((l) => !['Jonathan Swift', 'A Modest Proposal'].includes(l.text));
    if (folio === 5) ls = ls.filter((l) => l.y < -280); // body, not the display title block
    const widths = ls.filter((l) => l.text.length > 40).map((l) => l.x);
    const base = widths.length ? Math.min(...widths) : Math.min(...ls.map((l) => l.x));
    const noteAt = ls.findIndex((l) => /^\*\*?\s/.test(l.text));
    const body = noteAt >= 0 ? ls.slice(0, noteAt) : ls;
    const noteLines = noteAt >= 0 ? ls.slice(noteAt) : [];
    if (noteLines.length) {
        const text = noteLines.map((l) => l.text).join(' ').replace(/\s+/g, ' ').trim();
        notes.push({ folio, text });
    }
    pages.push({ folio, leaf, base, lines: body.map((l) => ({ text: l.text, x: l.x, y: l.y })) });
}
const paragraphs = [];
let cur = null;
const flush = () => { if (cur?.text.trim()) paragraphs.push({ ...cur, text: cur.text.trim() }); cur = null; };
for (const p of pages) {
    for (const l of p.lines) {
        const indented = l.x - p.base > 4;
        const para = !cur || (indented && terminal.test(cur.text));
        if (para) flush();
        if (!cur) cur = { text: l.text, folio: p.folio, endFolio: p.folio, lines: 1 };
        else {
            const m = /(\S+)-$/.exec(cur.text.trim());
            const first = (l.text.match(/^\S+/)?.[0] ?? '').replace(/[,.;:)\]]+$/, '');
            const keep = new Set(['school-boys']);
            const hyph = !!m;
            if (hyph && m && !keep.has(`${m[1]}-${first}`)) cur.text = cur.text.slice(0, cur.text.length - 1);
            cur.text += (hyph ? '' : ' ') + l.text;
            cur.endFolio = p.folio;
            cur.lines++;
        }
    }
}
flush();
const out = { file, sha256: null, physicalPages: doc.numPages, logicalPages: pages.length, pages, notes, paragraphs };
if (outJson) fs.writeFileSync(outJson, JSON.stringify(out, null, 1));
if (outTxt) fs.writeFileSync(outTxt, paragraphs.map((p, i) => `[${i + 1}@${p.folio}${p.endFolio === p.folio ? '' : '-' + p.endFolio}] ${p.text}`).join('\n\n') + '\n');
console.log(JSON.stringify({ logicalPages: pages.length, paragraphs: paragraphs.length, notes: notes.length, chars: paragraphs.reduce((n, p) => n + p.text.length, 0) }));
