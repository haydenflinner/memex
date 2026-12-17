// node test/pair.test.ts. The headless `pair` surface: chapter parse/
// serialize round-trip, assemble ordering, sibling `use` resolution,
// and the CLI ops (read/env/check/write/typeset) over a fixture page.
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, writeFileSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { parseChapter, serializeChapter } from '../src/chapter.ts';
import { assembleSource } from '../src/assemble.ts';
import { litResolver, ownSource, web } from '../scripts/pagesrc.ts';

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

// ---- fixture: prose + widgets + code + data + a sibling include ------
const dir = mkdtempSync(join(tmpdir(), 'litpair-'));
writeFileSync(join(dir, 'kit.lina'), 'fn twice(x: int) -> int { x * 2 }');
const page = `= Order book

Prose reads the bindings: #m.status, #m.total.

\`\`\`widget
status
dropdown [open, doing, done] = doing
\`\`\`

\`\`\`widget
qty
number 0..10 = 3
\`\`\`

\`\`\`mimas
use "kit";
let total = qty * 2

fn double(x: int) -> int { x * 2 }
check double(3) == 6, twice(2) == 4
\`\`\`

\`\`\`data
orders
item,qty,done
pencil,2,false
ruler,1,true
\`\`\`

\`\`\`pack
{"fps":30}
\`\`\`

\`\`\`save
draft
[]
\`\`\`
`;
const lit = join(dir, 'orders.memex');
writeFileSync(lit, page);

const pair = (args: string[]) =>
    execFileSync(process.execPath, ['--experimental-strip-types', 'scripts/pair.ts', lit, ...args], {
        cwd: web,
        maxBuffer: 16 * 1024 * 1024, // a typeset bake is ~1MB of base64
    }).toString();
const pairJson = (args: string[]) => JSON.parse(pair(args));

// ---- chapter round-trip ----------------------------------------------
const cards = parseChapter(page);
check('parse: kinds', cards.map((c) => c.kind).join(',') === 'prose,widget,widget,code,data,pack,save');
const round = parseChapter(serializeChapter(cards));
check('round-trip: same shape', JSON.stringify(round) === JSON.stringify(cards));

// ---- assembly ----------------------------------------------------------
const { src, missing } = assembleSource(cards, ownSource(cards), litResolver([dir]));
check('assemble: nothing missing', missing.length === 0, missing.join(','));
check('assemble: widget let precedes code', src.indexOf('let status = "doing"') < src.indexOf('let total = qty * 2'));
check('assemble: sibling include spliced', src.includes('fn twice('));
check('assemble: data accessor emitted', src.includes('orders'));

// ---- CLI ops -----------------------------------------------------------
const rd = pairJson(['read']);
check('read: 7 cards', rd.cards.length === 7);
check('read: widget text', rd.cards[1].text.startsWith('status\ndropdown'));
check('round-trip: pack and save kinds', round.map((c) => c.kind).slice(-2).join(',') === 'pack,save');

const env = pairJson(['env']);
check('env: widgets bound', env.status === 'doing' && env.qty === 3);
check('env: derived', env.total === 6);

const rep = pairJson(['check']);
check('check: no compile error', !rep.compileError, String(rep.compileError));
check('check: 2/2', rep.summary.includes('2/2'), rep.summary);

const failingCli = (file: string, ...args: string[]) => spawnSync(
    process.execPath, ['scripts/pair.ts', file, ...args], { cwd: web, encoding: 'utf8' },
);
const wrong = join(dir, 'wrong.memex');
writeFileSync(wrong, page.replace('double(3) == 6', 'double(3) == 7'));
const wrongRun = failingCli(wrong, 'check');
check('check: a failed check exits 1 and keeps the JSON report',
    wrongRun.status === 1 && JSON.parse(wrongRun.stdout).results.some((r: { ok: boolean }) => !r.ok));
const typo = failingCli(lit, 'checksrc', 'let total = nosuch');
check('checksrc: a compile error exits 1 and keeps the diagnostic',
    typo.status === 1 && JSON.parse(typo.stdout).compileError?.includes('nosuch'));

// a widget write lands in the file and in the env
pair(['write', '1', 'status\ndropdown [open, doing, done] = done']);
check('write: file updated', readFileSync(lit, 'utf8').includes('= done'));
check('write: env follows', pairJson(['env']).status === 'done');

// `#m.` prose bakes; an unknown binding reports the Typst error
const bake = pairJson(['typeset', '--card', '0']);
check('typeset: pixels', bake.data?.length > 100 && !bake.error, bake.error ?? '');
const bad = failingCli(lit, 'typeset', '--markup', 'nope #m.nosuch');
check('typeset: bad #m exits 1 and keeps the diagnostic',
    bad.status === 1 && /nosuch/.test(JSON.parse(bad.stdout).error ?? ''), bad.stdout);

// A fresh checkout can pick up an older installed compiler with the same version.
const fakeRepo = join(dir, 'fresh');
const fakeBin = join(dir, 'bin');
mkdirSync(join(fakeRepo, 'tools'), { recursive: true });
mkdirSync(fakeBin);
// tools/nina forwards to tools/memex, which probes the `lina` on PATH.
copyFileSync(join(web, '../../tools/nina'), join(fakeRepo, 'tools/nina'));
copyFileSync(join(web, '../../tools/memex'), join(fakeRepo, 'tools/memex'));
writeFileSync(join(fakeBin, 'lina'), '#!/bin/sh\nprintf "old parser\\n" >&2\nexit 1\n', { mode: 0o755 });
const stale = spawnSync('sh', ['tools/nina', '--help'], {
    cwd: fakeRepo, env: { ...process.env, PATH: `${fakeBin}:${process.env.PATH}` }, encoding: 'utf8',
});
check('nina: stale PATH compiler gives a rebuild command before assembly',
    stale.status === 1 && stale.stderr.includes('cargo build --locked -p lina-cli') && !stale.stderr.includes('old parser'),
    stale.stderr);

// ---- docs: the generated std reference ------------------------------------
const allDocs = pair(['docs']); // FILE is ignored for this op
check('docs: real param names', /fn dbg\(val: T\) -> T/.test(allDocs));
check('docs: doc comments', /wrap any expression/.test(allDocs));
check('docs: no internal ty markers', !allDocs.includes('?mimas<'));

// bare `pair docs <filter>`, no file at all
const filtered = execFileSync(
    process.execPath,
    ['--experimental-strip-types', 'scripts/pair.ts', 'docs', 'join'],
    { cwd: web, maxBuffer: 16 * 1024 * 1024 },
).toString();
check('docs: filter keeps match', /\[str\]\.join\(sep: str\)/.test(filtered), filtered.slice(0, 200));
check('docs: filter drops rest', !/fn dbg\(/.test(filtered));

// insert + delete round-trip the file
pair(['insert', '-1', 'mimas', 'let extra = 1']);
const after = pairJson(['read']);
check('insert: appended', after.cards.length === 8 && after.cards[7].kind === 'code');
check('insert: bound', pairJson(['env']).extra === 1);
pair(['delete', '7']);
check('delete: gone', pairJson(['read']).cards.length === 7);

console.log(failed ? `\n${failed} failed` : '\nall ok');
process.exit(failed ? 1 : 0);
