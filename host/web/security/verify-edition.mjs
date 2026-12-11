#!/usr/bin/env node
// Verify the baked security-posture artifact against its authored payload.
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
const bytes = fs.readFileSync(join(web, 'src/assets/security-posture.loro'));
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
    at: new Date().toISOString(), bytes: bytes.length, sha256: sha256(bytes), docName: name,
    cards: cards.length, payloadCards: payload.main.length,
    exactPayloadSequence: JSON.stringify(rows) === JSON.stringify(want),
    duplicateExactTexts: texts.length - new Set(texts).size,
    emptyCodeCards: cards.filter((c) => c.kind === 'code' && !c.text.trim()).length,
    overlapPairsOver8: overlaps,
    keyFacts: {
        notPQ: whole.includes('not post-quantum secure today'),
        blind: whole.includes('keeper is designed to be blind'),
        localPlaintext: whole.includes('raw local page replicas'),
        audit: whole.includes('docs/devlog/pqc-audit-2026-12-03.md'),
        compositionBoundary: whole.includes('Composition has the same boundary'),
        xwingMigration: whole.includes('X-Wing draft-06 hybrid wraps'),
        mldsaMigration: whole.includes('ML-DSA-44 batch signatures'),
        migrationUnfinished: whole.includes('not a finished post-quantum mode'),
        nsaContext: whole.includes('P-384 and P-521') && whole.includes('not proof that those curves are broken'),
        comparison: whole.includes('Where others are stronger'),
    },
};
report.ok = [report.exactPayloadSequence, report.cards === report.payloadCards, report.duplicateExactTexts === 0, report.emptyCodeCards === 0, overlaps.length === 0, ...Object.values(report.keyFacts)].every(Boolean);
fs.writeFileSync(join(here, 'verification-report.json'), JSON.stringify(report, null, 1) + '\n');
console.log(JSON.stringify(report, null, 1));
process.exit(report.ok ? 0 : 1);
