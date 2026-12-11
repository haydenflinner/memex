import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { parseChapter } from '../src/chapter.ts';
import { tableSource } from '../src/tablekit.ts';

// r[verify data.table.columns]
const fixture = parseChapter(readFileSync(new URL('../lessons/devlog-papercuts.memex', import.meta.url), 'utf8'));
const table = tableSource(
    fixture.map((card, index) => ({ ...card, id: String(index) })),
    fixture.filter((card) => card.kind === 'code').map((card) => card.text).join('\n\n'),
);
assert.deepEqual(table.notes, []);
// The ledger is live: seven events since 2026-12-07; blanks stay null.
assert.match(table.src, /let __tb0_cycles: \[int\?\] = \[null, 1, 1, 1, 2, 1, 1\];/);
assert.match(table.src, /let __tb0_elapsed_seconds: \[float\?\] = \[null, null, 108\.0, 113\.60, null, null, null\];/);
console.log('papercut columns keep unknown values without warnings');

const units = tableSource([{ id: 't', kind: 'data', text: 'timings\nname,elapsed (s)\nA,\nB,12\nC,0' }], '');
assert.deepEqual(units.notes, []);
assert.match(units.src, /let __tb0_elapsed: \[s\?\] = \[null, 12\.0s, 0\.0s\];/);
console.log('sparse quantities preserve their unit and distinguish blank from zero');

const mixed = tableSource([{ id: 't', kind: 'data', text: 'timings\nname,elapsed (s)\nA,\nB,12\nC,unknown\nD,0' }], '');
assert.deepEqual(mixed.notes.map(n => n.msg), ['elapsed: row 3 "unknown" isn\'t a number, so elapsed is text']);
console.log('mixed values still warn and identify the conflicting row');
