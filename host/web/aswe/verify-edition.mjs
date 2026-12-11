#!/usr/bin/env node
// Acceptance verification for the Bush edition: source-PDF hash, a fresh run
// of the baseline-rhythm extractor, token fidelity against pdftotext, the
// baked asset's exact payload sequence, direct essay-token fidelity in the
// baked asset, and the cluster's authored cross-links.
//   node host/web/aswe/verify-edition.mjs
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
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const wordRe = /[A-Za-z0-9]+(?:'[A-Za-z]+)?/g;
const words = (s) => s.toLowerCase().match(wordRe) ?? [];
const leaves = ['as-we-may-think', 'memex-trails', 'storage-density', 'selection-speed', 'army-of-typewriters', 'speech-to-the-record', 'dry-photography', 'symbolic-logic-machines', 'new-encyclopedias'];

function subsequence(needle, haystack) {
    let i = 0;
    const skipped = [];
    for (const t of haystack) {
        if (i < needle.length && needle[i] === t) i++;
        else skipped.push(t);
    }
    return { matched: i, complete: i === needle.length, skipped };
}
function cardsOf(file, bytes) {
    const h = PageHandle.load(new Uint8Array(bytes));
    const cards = JSON.parse(h.cardsJson());
    const name = h.name();
    h.free?.();
    return { name, cards };
}
function plainEssay(text) {
    let s = text
        .split('\n')
        .filter((line) => !/^(== |#secno\(|¶type|#set|#show|#let)/.test(line))
        .join('\n');
    for (;;) {
        const t = s.replace(/\[\[([^\[\]|]+)\|([^\[\]]+)\]\]/g, '$2');
        if (t === s) break;
        s = t;
    }
    return s.replace(/\\([#$@])/g, '$1');
}

const pdf = fs.readFileSync(join(here, 'think.pdf'));
const pdfSha = sha256(pdf);
const tmp = fs.mkdtempSync(join(os.tmpdir(), 'aswe-verify-'));
const outJson = join(tmp, 'paragraphs.json');
execFileSync(process.execPath, [join(here, 'extract-pdf-paragraphs.mjs'), join(here, 'think.pdf'), outJson], { stdio: ['ignore', 'pipe', 'inherit'] });
const extracted = JSON.parse(fs.readFileSync(outJson, 'utf8'));
const raw = execFileSync('pdftotext', ['-raw', join(here, 'think.pdf'), '-'], { encoding: 'utf8', maxBuffer: 8 << 20 });
const rawBody = raw.slice(raw.indexOf('This has not been a scientist'));

// Essay body: extraction paragraphs 7..90 (1-based), with the PDF's eight
// standalone section numerals present in the source. The edition typesets
// those numerals as headings, so its direct token stream is the source stream
// minus exactly ['1'..'8'].
const extractionTokens = words(extracted.paragraphs.slice(6).map((p) => p.text).join(' '));
const pdfTokens = words(rawBody);

await init({ module_or_path: fs.readFileSync(join(host, 'wasm/pkg-lite/literate_wasm_bg.wasm')) });
const payload = JSON.parse(fs.readFileSync(join(here, 'payload/cards.json'), 'utf8'));
const assetBytes = fs.readFileSync(join(web, 'src/assets/as-we-may-think.loro'));
const main = cardsOf('as-we-may-think', assetBytes);
const assetRows = main.cards.map((c) => `${c.kind}\0${c.text}`);
const payloadRows = payload.main.map((c) => `${c.kind}\0${c.text}`);
const exactPayload = JSON.stringify(assetRows) === JSON.stringify(payloadRows);
const texts = main.cards.map((c) => c.text);
const assetEssayTokens = words(main.cards.slice(5, 30).map((c) => plainEssay(c.text)).join('\n\n'));
const assetMinusNumerals = subsequence(assetEssayTokens, extractionTokens);
const extractionInPdf = subsequence(extractionTokens, pdfTokens);

const cluster = {};
for (const leaf of leaves) {
    const bytes = fs.readFileSync(join(web, `src/assets/${leaf}.loro`));
    const got = cardsOf(leaf, bytes);
    const text = got.cards.map((c) => c.text).join('\n');
    cluster[leaf] = { bytes: bytes.length, cards: got.cards.length, text };
}
const mainLinks = Object.fromEntries(leaves.slice(1).map((leaf) => [leaf, cluster['as-we-may-think'].text.includes(`[[${leaf}|`)]));
const backLinks = Object.fromEntries(leaves.slice(1).map((leaf) => [leaf, cluster[leaf].text.includes('[[as-we-may-think|')]));
const nestedLinkMarkers = Object.fromEntries(leaves.map((leaf) => [leaf, (cluster[leaf].text.match(/\[\[\[\[/g) ?? []).length]));

const report = {
    at: new Date().toISOString(),
    pdf: {
        sha256: pdfSha,
        sha256MatchesEditionCard: pdfSha === '90a39f10224b35c5cadddbe5c5722fd1d109f813c6059d10d9de2b817eeadcf4',
        pages: extracted.pages,
        paragraphs: extracted.paragraphs.length,
    },
    tokenFidelity: {
        extractionTokens: extractionTokens.length,
        pdftotextTokens: pdfTokens.length,
        extractionExact: JSON.stringify(extractionTokens) === JSON.stringify(pdfTokens),
        extractionInPdf,
        assetEssayTokens: assetEssayTokens.length,
        assetMinusNumerals,
        expectedSkippedNumerals: ['1', '2', '3', '4', '5', '6', '7', '8'],
    },
    mainAsset: {
        bytes: assetBytes.length,
        sha256: sha256(assetBytes),
        docName: main.name,
        cards: main.cards.length,
        payloadCards: payload.main.length,
        exactPayloadSequence: exactPayload,
        duplicateExactTexts: texts.length - new Set(texts).size,
        emptyCodeCards: main.cards.filter((c) => c.kind === 'code' && !c.text.trim()).length,
    },
    links: { mainLinks, backLinks, nestedLinkMarkers },
};
const checks = [
    report.pdf.sha256MatchesEditionCard,
    report.tokenFidelity.extractionExact || report.tokenFidelity.extractionInPdf.complete,
    assetMinusNumerals.complete && JSON.stringify(assetMinusNumerals.skipped) === JSON.stringify(report.tokenFidelity.expectedSkippedNumerals),
    exactPayload,
    report.mainAsset.cards === payload.main.length,
    report.mainAsset.duplicateExactTexts === 0,
    report.mainAsset.emptyCodeCards === 0,
    Object.values(mainLinks).every(Boolean),
    Object.values(backLinks).every(Boolean),
    Object.values(nestedLinkMarkers).every((n) => n === 0),
];
report.ok = checks.every(Boolean);
fs.writeFileSync(join(here, 'verification-report.json'), JSON.stringify(report, null, 1) + '\n');
console.log(JSON.stringify(report, null, 1));
process.exit(report.ok ? 0 : 1);
