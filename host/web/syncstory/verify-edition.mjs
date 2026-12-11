#!/usr/bin/env node
// Verify the baked sync-story artifact against its authored payload.
import fs from 'node:fs';
import { createHash } from 'node:crypto';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import init, { PageHandle } from '../../wasm/pkg-lite/literate_wasm.js';

const here = dirname(fileURLToPath(import.meta.url));
const web = join(here, '..');
const host = join(web, '..');
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
await init({ module_or_path: fs.readFileSync(join(host, 'wasm/pkg-lite/literate_wasm_bg.wasm')) });
const payload = JSON.parse(fs.readFileSync(join(here, 'payload/cards.json'), 'utf8'));
const bytes = fs.readFileSync(join(web, 'src/assets/sync-story.loro'));
const h = PageHandle.load(new Uint8Array(bytes));
const cards = JSON.parse(h.cardsJson());
const name = h.name();
h.free?.();
const rows = cards.map((c) => `${c.kind}\0${c.text}`);
const want = payload.main.map((c) => `${c.kind}\0${c.text}`);
const texts = cards.map((c) => c.text);
const whole = texts.join('\n');
const overlaps = [];
for (let i = 0; i < cards.length; i++) for (let j = i + 1; j < cards.length; j++) {
    const a = cards[i], b = cards[j];
    const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
    const oy = Math.min(a.y + (a.h || 0), b.y + (b.h || 0)) - Math.max(a.y, b.y);
    if (ox > 8 && oy > 8) overlaps.push([i, j, Math.round(ox), Math.round(oy)]);
}
const report = {
    at: new Date().toISOString(),
    bytes: bytes.length,
    sha256: sha256(bytes),
    docName: name,
    cards: cards.length,
    payloadCards: payload.main.length,
    exactPayloadSequence: JSON.stringify(rows) === JSON.stringify(want),
    duplicateExactTexts: texts.length - new Set(texts).size,
    emptyCodeCards: cards.filter((c) => c.kind === 'code' && !c.text.trim()).length,
    overlapPairsOver8: overlaps,
    links: {
        asWeMayThink: whole.includes('[[as-we-may-think|'),
        nestedLinkMarkers: (whole.match(/\[\[\[\[/g) ?? []).length,
        externalLinks: (whole.match(/#link\("/g) ?? []).length,
    },
    keyFacts: {
        localFirst: whole.includes('the cloud is not the source of truth'),
        home: whole.includes('always-on local hub'),
        bootstrap: whole.includes('cold-start path'),
        machines: whole.includes('Your person is not an account on a server'),
        publish: whole.includes('client that holds a page carries it across'),
        honest: whole.includes('What is not true yet'),
    },
};
const checks = [
    report.exactPayloadSequence,
    report.cards === report.payloadCards,
    report.duplicateExactTexts === 0,
    report.emptyCodeCards === 0,
    overlaps.length === 0,
    report.links.asWeMayThink,
    whole.includes('[[multics-timesharing|'),
    report.links.nestedLinkMarkers === 0,
    Object.values(report.keyFacts).every(Boolean),
];
report.ok = checks.every(Boolean);
fs.writeFileSync(join(here, 'verification-report.json'), JSON.stringify(report, null, 1) + '\n');
console.log(JSON.stringify(report, null, 1));
process.exit(report.ok ? 0 : 1);
