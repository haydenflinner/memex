#!/usr/bin/env node
// Acceptance evidence for the Swift edition: source hash, a fresh imposed-page
// extraction, exact corrected-token fidelity, exact baked payload sequence,
// the original long title, and the in-document printing-history answer.
import fs from 'node:fs';
import os from 'node:os';
import { execFileSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import init, { PageHandle } from '../../wasm/pkg-lite/literate_wasm.js';
const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');
const host = join(web, '..');
const sha256 = (b) => createHash('sha256').update(b).digest('hex');
const words = (s) => s.toLowerCase().match(/[a-z0-9]+(?:'[a-z]+)?/g) ?? [];
const pdf = fs.readFileSync(join(here, 'swift-a-modest-proposal-2x1pp.pdf'));
const tmp = fs.mkdtempSync(join(os.tmpdir(), 'modest-verify-'));
execFileSync(process.execPath, [join(here, 'extract.mjs'), join(here, 'swift-a-modest-proposal-2x1pp.pdf'), join(tmp, 'x.json')], { stdio: ['ignore', 'pipe', 'inherit'] });
const extracted = JSON.parse(fs.readFileSync(join(tmp, 'x.json'), 'utf8'));
const source = extracted.paragraphs.map((p) => p.text);
const repairs = JSON.parse(fs.readFileSync(join(here, 'repairs.json'), 'utf8')).pairs;
const edited = source.map((t) => { for (const [a,b] of repairs) t = t.replace(a,b); return t; });
const corrected = fs.readFileSync(join(here, 'corrected.paragraphs.txt'), 'utf8').split('\n\n').filter(Boolean).map((s) => s.trim().replace(/^\[\d+\] /, ''));
const payload = JSON.parse(fs.readFileSync(join(here, 'payload/cards.json'), 'utf8'));
await init({ module_or_path: fs.readFileSync(join(host, 'wasm/pkg-lite/literate_wasm_bg.wasm')) });
const assetBytes = fs.readFileSync(join(web, 'src/assets/a-modest-proposal.loro'));
const h = PageHandle.load(new Uint8Array(assetBytes));
const cards = JSON.parse(h.cardsJson());
const name = h.name(); h.free?.();
const exactPayload = JSON.stringify(cards.map((c) => `${c.kind}\0${c.text}`)) === JSON.stringify(payload.main.map((c) => `${c.kind}\0${c.text}`));
const allText = payload.main.map((c) => c.text).join('\n');
const longTitle = 'For preventing the CHILDREN of POOR PEOPLE';
const checks = {
 pdfHash: sha256(pdf) === 'e1fdaa7df4d503e92484dc2782fe6ae1f1dd1777c19a017f231339aff6bce1da',
 logicalPages: extracted.logicalPages === 8,
 extractedParagraphs: extracted.paragraphs.length === 32,
 notes: extracted.notes.length === 6,
 correctedExact: JSON.stringify(edited) === JSON.stringify(corrected),
 assetExactPayload: exactPayload,
 cardCount: cards.length === payload.main.length,
 title: allText.includes('For preventing the') && allText.includes('CHILDREN') && allText.includes('POOR PEOPLE') && allText.includes('PUBLICK'),
 colophon: allText.includes('signatures A⁸') && allText.includes('Sarah Harding') && allText.includes('not a reconstruction of Harding'),
 tokenCount: words(edited.join(' ')).length,
 sourceTokenCount: words(source.join(' ')).length,
};
checks.ok = Object.values(checks).every((v) => v === true || typeof v === 'number');
const report = { at: new Date().toISOString(), pdfSha256: sha256(pdf), assetBytes: assetBytes.length, assetSha256: sha256(assetBytes), docName: name, checks };
fs.writeFileSync(join(here, 'verification-report.json'), JSON.stringify(report, null, 1) + '\n');
console.log(JSON.stringify(report, null, 1));
process.exit(checks.ok ? 0 : 1);
