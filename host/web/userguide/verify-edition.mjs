#!/usr/bin/env node
// Verify the baked user-guide artifact against its authored payload.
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
const bytes = fs.readFileSync(join(web, 'src/assets/user-guide.loro'));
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
    links: {
        multics: whole.includes('[[multics-timesharing|'),
        sync: whole.includes('[[sync-story|'),
        security: whole.includes('[[security-posture|'),
        nestedLinkMarkers: (whole.match(/\[\[\[\[/g) ?? []).length,
    },
    keyFacts: {
        mentalModel: whole.includes('Your documents live on your machines'),
        quick: whole.includes('Press Option-Space'),
        attachBoundary: whole.includes('Pressing Enter or *Capture* is the boundary'),
        home: whole.includes('your own always-on relay plus keeper'),
        shareLinks: whole.includes('copy write link') && whole.includes('no expiry or use limit'),
        publicBoundary: whole.includes('publicly readable when you set its general access'),
        pinned: whole.includes('A pinned permalink names one exact version'),
        pq: whole.includes('classical X25519, P-256 ECDH'),
        local: whole.includes("Anyone who can open your machine's user session"),
        multics: whole.includes('metered every CPU second'),
    },
};
report.ok = [
    report.exactPayloadSequence,
    report.cards === report.payloadCards,
    report.duplicateExactTexts === 0,
    report.emptyCodeCards === 0,
    overlaps.length === 0,
    report.links.multics,
    report.links.sync,
    report.links.security,
    report.links.nestedLinkMarkers === 0,
    ...Object.values(report.keyFacts),
].every(Boolean);
fs.writeFileSync(join(here, 'verification-report.json'), JSON.stringify(report, null, 1) + '\n');
console.log(JSON.stringify(report, null, 1));
process.exit(report.ok ? 0 : 1);
