// node test/widgetkit.test.ts. Widget-card specs: parse, `let` emit,
// the `= v` write-back, and the form-row projection.
import {
    widgetSpec,
    widgetSource,
    widgetSet,
    widgetFormRow,
    escArea,
    unescArea,
} from '../src/widgetkit.ts';
import { rowsToCsv } from '../src/datakit.ts';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { web } from '../scripts/pagesrc.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

// ---- parse ----------------------------------------------------------
const dd = widgetSpec('status\ndropdown [open, doing, done] = doing');
check('dropdown kind', dd?.kind === 'dropdown');
check('dropdown name', dd?.name === 'status');
check('dropdown options', dd?.field?.options.join('|') === 'open|doing|done');
check('dropdown value', dd?.field?.value === 'doing');

check('number slider', (() => {
    const s = widgetSpec('qty\nnumber 0..10 step 0.5 = 3');
    return s?.field?.min === 0 && s.field.max === 10 && s.field.step === 0.5 && s.field.value === '3';
})());
check('plain number', widgetSpec('n\nnumber = 3')?.field?.min === undefined);
check('date', widgetSpec('due\ndate = 2026-03-01')?.field?.value === '2026-03-01');
check('check', widgetSpec('dark\ncheck = true')?.field?.value === 'true');
check('text keeps spaces', widgetSpec('lbl\ntext = some words')?.field?.value === 'some words');
check('quoted value unquotes', widgetSpec('lbl\ntext = "a b"')?.field?.value === 'a b');
check('value may contain =', widgetSpec('lbl\ntext = a = b')?.field?.value === 'a = b');
check('non-widget line → null', widgetSpec('x\nhello library') === null);
check('empty spec → null', widgetSpec('x') === null);

check('radio kind+options+value', (() => {
    const s = widgetSpec('size\nradio [S, M, L] = M');
    return s?.kind === 'radio' && s.field?.options.join('|') === 'S|M|L' && s.field.value === 'M';
})());
check('multi kind+value', (() => {
    const s = widgetSpec('tops\nmulti [a, b, c] = a, c');
    return s?.kind === 'multi' && s.field?.options.length === 3 && s.field.value === 'a, c';
})());
check('area keeps \n escapes raw', widgetSpec('bio\narea = one\\ntwo')?.field?.value === 'one\\ntwo');
check('required flag on scalar', widgetSpec('who\ntext required = x')?.field?.required === true);
check('required flag on form field', widgetSpec('d\nform\n  item: text required = "pen"')?.fields[0]?.required === true);
check('required after options', widgetSpec('s\nradio [a, b] required = a')?.field?.required === true);
check('required after range', widgetSpec('q\nnumber 0..9 required = 3')?.field?.required === true);
check('absent when not written', widgetSpec('who\ntext = x')?.field?.required === undefined);
check('value may be the word required', widgetSpec('who\ntext = required')?.field?.value === 'required');

const form = widgetSpec('draft\nform → orders\n  item: text = "pen"\n  qty: number = 2\n  done: check = false');
check('form kind', form?.kind === 'form');
check('form target', form?.target === 'orders');
check('form fields', form?.fields.map((f) => f.name).join('|') === 'item|qty|done');
check('form field kind', form?.fields[1]?.kind === 'number');
check('form no target', widgetSpec('d\nform\n  a: text = x')?.target === null);

// ---- source ----------------------------------------------------------
const cards = [
    { id: 'a', kind: 'widget', text: 'status\ndropdown [open, done] = done' },
    { id: 'b', kind: 'widget', text: 'qty\nnumber = 3' },
    { id: 'c', kind: 'widget', text: 'due\ndate = 2026-03-01' },
    { id: 'd', kind: 'widget', text: 'dark\ncheck = true' },
    { id: 'e', kind: 'widget', text: 'lbl\ntext = hi' },
    { id: 'f', kind: 'widget', text: 'draft\nform → orders\n  item: text = "pen"\n  qty: number = 2' },
    { id: 'g', kind: 'widget', text: 'bad\nnonsense here' },
];
const wsrc = widgetSource(cards, '');
check('emit dropdown', wsrc.includes('let status = "done"'));
check('emit number', wsrc.includes('let qty = 3'));
check('emit date', wsrc.includes('let due = "2026-03-01"'));
check('emit check', wsrc.includes('let dark = true'));
check('emit text', wsrc.includes('let lbl = "hi"'));
check('emit form struct', wsrc.includes('struct __wgt_draft { item: str, qty: int }') && wsrc.includes('let draft = __wgt_draft { item = "pen", qty = 2 }'));
check('bad spec skipped', !wsrc.includes('bad'));
check('own let wins', !widgetSource([{ id: 'x', kind: 'widget', text: 's\ndropdown [a] = a' }], 'let s = 1').includes('let s = "a"'));
check('reserved name skipped', !widgetSource([{ id: 'x', kind: 'widget', text: 'data\ntext = x' }], '').length);
check('dup widget name skipped', widgetSource([
    { id: 'x', kind: 'widget', text: 's\ntext = one' },
    { id: 'y', kind: 'widget', text: 's\ntext = two' },
], '').split('\n').length === 1);
check('empty value → null', widgetSource([{ id: 'x', kind: 'widget', text: 'n\nnumber =' }], '').includes('let n = null'));
check('emit radio as str', widgetSource([{ id: 'x', kind: 'widget', text: 'size\nradio [S, M] = M' }], '').includes('let size = "M"'));
check('emit multi as list', widgetSource([{ id: 'x', kind: 'widget', text: 'tops\nmulti [a, b] = a, b' }], '').includes('let tops: [str] = ["a", "b"]'));
check('emit empty multi annotated', widgetSource([{ id: 'x', kind: 'widget', text: 'tops\nmulti [a, b] =' }], '').includes('let tops: [str] = []'));
check('emit area decodes newline', widgetSource([{ id: 'x', kind: 'widget', text: 'bio\narea = one\\ntwo' }], '').includes('let bio = "one\\ntwo"'));
check('form multi field type', widgetSource([{ id: 'x', kind: 'widget', text: 'd\nform\n  tops: multi [a, b] = a' }], '').includes('tops: [str]'));

// ---- write-back -------------------------------------------------------
const ddTxt = 'status\ndropdown [open, done] = open';
check('set scalar', widgetSet(ddTxt, widgetSpec(ddTxt)!.field!, 'done') === 'status\ndropdown [open, done] = done');
check('set keeps range', widgetSet('q\nnumber 0..10 = 1', widgetSpec('q\nnumber 0..10 = 1')!.field!, '7') === 'q\nnumber 0..10 = 7');
check('set form field', widgetSet('draft\nform → orders\n  item: text = "pen"\n  qty: number = 2', form!.fields[0]!, 'pencil') === 'draft\nform → orders\n  item: text = pencil\n  qty: number = 2');
check('set form field keeps indent', widgetSet('d\nform\n    x: check = false', widgetSpec('d\nform\n    x: check = false')!.fields[0]!, 'true').startsWith('d\nform\n    x: check = true'));
check('stale field is a no-op', widgetSet('d\nform\n  y: text = a', { ...form!.fields[0]!, line: 2 }, 'b') === 'd\nform\n  y: text = a');
check('set radio keeps options', widgetSet('s\nradio [a, b] = a', widgetSpec('s\nradio [a, b] = a')!.field!, 'b') === 's\nradio [a, b] = b');
check('set multi keeps options', widgetSet('t\nmulti [a, b] = a', widgetSpec('t\nmulti [a, b] = a')!.field!, 'a, b') === 't\nmulti [a, b] = a, b');
check('set keeps required', widgetSet('d\nform\n  x: text required = a', widgetSpec('d\nform\n  x: text required = a')!.fields[0]!, 'b') === 'd\nform\n  x: text required = b');
check('set keeps required+options', widgetSet('s\nradio [a, b] required = a', widgetSpec('s\nradio [a, b] required = a')!.field!, 'b') === 's\nradio [a, b] required = b');

// ---- area escaping --------------------------------------------------------
check('area roundtrip plain', unescArea(escArea('line one\nline two')) === 'line one\nline two');
check('area roundtrip literal \\n', unescArea(escArea('a\\nb')) === 'a\\nb');

// ---- form row ---------------------------------------------------------
const row = widgetFormRow(form!, ['qty', 'item', 'note']);
check('row follows header order', row.join('|') === '2|pen|');
const escForm = widgetSpec('f\nform\n  a: text = x, y\n  b: text = he said "hi"')!;
check('row csv-escapes', rowsToCsv([widgetFormRow(escForm, ['a', 'b'])]) === '"x, y","he said ""hi"""');

// ---- end-to-end through the real eval ----------------------------------
// `compileSourceFor` prepends `widgetSource` ahead of own source. Emulate
// that concat shape and prove the env pass sees widget + derived lets.
const src = 'let status = "done"\nlet qty = 3\nlet picks: [str] = ["a", "b"]\nstruct __wgt_draft { item: str, qty: int, done: bool }\nlet draft = __wgt_draft { item = "pen", qty = 5, done = false }\n\nlet total = qty * 2\nlet got = draft.qty * 2\nlet npicks = picks.len()';
const rep = JSON.parse(new PageHandle().liveDrawsSource(src, undefined, undefined, true));
check('widget lets reach env', rep.env?.status === 'done' && rep.env?.qty === 3, JSON.stringify(rep.env ?? {}));
check('top-level derives from widget', rep.env?.total === 6);
check('form struct fields work', rep.env?.got === 10 && rep.env?.draft?.item === 'pen', JSON.stringify(rep.env ?? {}));
check('multi list reaches env', rep.env?.npicks === 2, JSON.stringify(rep.env ?? {}));

console.log(failed ? `\n${failed} failed` : '\nall passed');
process.exit(failed ? 1 : 0);
