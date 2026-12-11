// node test/exportkit.test.ts. The pure parts of "export everything"
// (src/exportkit.ts): the zip writer and reader, the file names in the
// archive, the settings filter, the readable copy and the README.
// r[verify app.export.all.stream]
// r[verify app.export.all.names]
// r[verify app.export.all.no-secrets]
// r[verify app.export.all.readable]
// r[verify app.export.all.readme]
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { zipSync, strToU8 } from 'fflate';
import {
    ZipTooBig,
    ZipWriter,
    crc32,
    extOfName,
    pageLit,
    pickSettings,
    readmeText,
    safeFileName,
    settingKeyOk,
    sniffExt,
    zipEntries,
    zipEntryBytes,
    type ZipRead,
} from '../src/exportkit.ts';
import { SETTINGS } from '../src/app/settings.ts';

const enc = new TextEncoder();

async function write(entries: [string, Uint8Array][]): Promise<Uint8Array> {
    const chunks: Uint8Array[] = [];
    const z = new ZipWriter((c) => void chunks.push(c.slice()));
    for (const [n, b] of entries) await z.add(n, b, new Date(2026, 10, 28, 12, 30, 10));
    const total = await z.end();
    const out = new Uint8Array(total);
    let at = 0;
    for (const c of chunks) {
        out.set(c, at);
        at += c.length;
    }
    assert.equal(at, total);
    return out;
}

const reader = (buf: Uint8Array): ZipRead => async (at, len) => buf.slice(at, at + len);

function rand(n: number, seed: number): Uint8Array {
    const b = new Uint8Array(n);
    let x = seed >>> 0 || 1;
    for (let i = 0; i < n; i++) {
        x ^= x << 13;
        x ^= x >>> 17;
        x ^= x << 5;
        b[i] = x & 0xff;
    }
    return b;
}

test('crc32 matches the standard check value and continues over chunks', () => {
    const data = enc.encode('123456789');
    assert.equal(crc32(data), 0xcbf43926);
    assert.equal(crc32(data.subarray(4), crc32(data.subarray(0, 4))), 0xcbf43926);
    assert.equal(crc32(new Uint8Array(0)), 0);
});

test('many entries and non-ASCII names round-trip through the reader', async () => {
    const entries: [string, Uint8Array][] = [
        ['pages/日本語のページ.loro', rand(5000, 7)],
        ['pages/émoji 🎨.memex', enc.encode('= Héllo\n')],
        ['files/empty', new Uint8Array(0)],
    ];
    for (let i = 0; i < 400; i++) entries.push([`files/${i.toString(16).padStart(64, '0')}.bin`, rand(i * 3, i + 1)]);
    const zip = await write(entries);
    const listed = await zipEntries(reader(zip), zip.length);
    assert.equal(listed.length, entries.length);
    for (const [i, e] of listed.entries()) {
        assert.equal(e.name, entries[i][0]);
        assert.equal(e.method, 0);
        assert.deepEqual(await zipEntryBytes(reader(zip), e), entries[i][1]);
    }
});

test('unzip -t accepts the archive', async (t) => {
    if (spawnSync('unzip', ['-v'], { stdio: 'ignore' }).status !== 0) return t.skip('no unzip on PATH');
    const zip = await write([
        ['README.txt', enc.encode('hello\n')],
        ['pages/ページ.loro', rand(70_000, 3)],
        ['files/a.png', rand(10, 9)],
    ]);
    const dir = mkdtempSync(join(tmpdir(), 'exportkit-'));
    try {
        const p = join(dir, 'everything.zip');
        writeFileSync(p, zip);
        const r = spawnSync('unzip', ['-t', p], { encoding: 'utf8' });
        assert.equal(r.status, 0, r.stdout + r.stderr);
        assert.match(r.stdout, /No errors detected/);
    } finally {
        rmSync(dir, { recursive: true, force: true });
    }
});

test('the reader takes a zip made again with deflate', async () => {
    const big = enc.encode('a page '.repeat(5000));
    const zip = zipSync({ 'pages/again.loro': big, 'shelf.json': strToU8('{"order":[]}') }, { level: 6 });
    const listed = await zipEntries(reader(zip), zip.length);
    const e = listed.find((x) => x.name === 'pages/again.loro')!;
    assert.equal(e.method, 8);
    assert.deepEqual(await zipEntryBytes(reader(zip), e), big);
});

test('a damaged entry fails its CRC', async () => {
    const zip = await write([['a.bin', rand(100, 5)]]);
    const listed = await zipEntries(reader(zip), zip.length);
    const bad = zip.slice();
    bad[30 + 'a.bin'.length + 10] ^= 0xff;
    await assert.rejects(zipEntryBytes(reader(bad), listed[0]), /CRC/);
    await assert.rejects(zipEntries(reader(rand(100, 2)), 100), /not a zip/);
});

test('the writer refuses an entry past its limit, it never wraps', async () => {
    const z = new ZipWriter(() => {}, 400);
    assert.ok(z.fits('a', 100));
    assert.ok(!z.fits('a', 100, 300));
    await z.add('a', new Uint8Array(100));
    assert.ok(!z.fits('b', 300));
    await assert.rejects(z.add('b', new Uint8Array(300)), ZipTooBig);
    assert.equal(z.count, 1);
});

test('page names become safe, unique file names', () => {
    const used = new Set<string>();
    assert.equal(safeFileName('notes/2026: plans?', used, 'id1'), 'notes-2026- plans-');
    assert.equal(safeFileName('Café 日記', used, 'id2'), 'Café 日記');
    assert.equal(safeFileName('café 日記', used, 'id3'), 'café 日記-2');
    assert.equal(safeFileName('', used, 'first-page'), 'first-page');
    assert.equal(safeFileName('...hidden', used, 'x'), 'hidden');
    assert.equal(safeFileName('CON', used, 'x'), 'CON_');
    assert.equal(safeFileName('a\u0000b\nc', used, 'x'), 'a-b-c');
    const long = safeFileName('x'.repeat(200), used, 'x');
    assert.equal(long.length, 80);
    assert.ok(!/[\\/:*?"<>|]/.test([...used].join('')));
});

test('file extensions come from the name a page gives, else the bytes', () => {
    assert.equal(extOfName('data.CSV'), 'csv');
    assert.equal(extOfName('no-ext'), '');
    assert.equal(sniffExt(new Uint8Array([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10])), 'png');
    assert.equal(sniffExt(new Uint8Array([0xff, 0xd8, 0xff, 0xe0])), 'jpg');
    assert.equal(sniffExt(enc.encode('%PDF-1.7')), 'pdf');
    assert.equal(sniffExt(enc.encode('plain words, ünïcode')), 'txt');
    assert.equal(sniffExt(new Uint8Array([0, 1, 2, 3, 0, 0])), '');
});

test('a secret-looking key is never exported', () => {
    const known = new Set(Object.values(SETTINGS).map((d) => d.key));
    const secrets = [
        'nina:device',
        'nina:person',
        'nina:keycard',
        'lit:device',
        'lit:peern:0123abcd',
        'nina:caps',
        'nina:read-ok',
        'nina:agent-self',
        'nina:secret-notes',
        'nina:pair-ticket',
        'lit:ticket',
        'nina:token',
        'nina:session',
        'lit:seed',
        'nina:private-key',
        'nina::wasm::stale-pkg',
    ];
    for (const k of secrets) assert.ok(!settingKeyOk(k, known), k);
    // a schema that listed one by mistake still does not let it out
    assert.ok(!settingKeyOk('nina:keycard', new Set(['nina:keycard'])));
    const ls: [string, string | null][] = [...secrets.map((k): [string, string] => [k, 'x']), ['literate:theme', 'dark'], ['nina:voice-mode', 'ptt'], ['lit:simw', '3'], ['other:thing', 'y'], ['nina:gone', null]];
    assert.deepEqual(pickSettings(ls, known), { 'lit:simw': '3', 'literate:theme': 'dark', 'nina:voice-mode': 'ptt' });
});

test('every preference in the settings schema is exported', () => {
    const known = new Set(Object.values(SETTINGS).map((d) => d.key));
    for (const k of known) assert.ok(settingKeyOk(k, known), k);
    assert.ok(!settingKeyOk('literate:unlisted', known));
});

test('the readable copy keeps reading order and leaves internal cards out', () => {
    const lit = pageLit([
        { kind: 'code', text: 'let b = 2', x: 0, y: 400 },
        { kind: 'prose', text: '= Title', x: 0, y: 0 },
        { kind: 'prose', text: 'author note', x: 0, y: 200, internal: true },
        { kind: 'data', text: 'scores\nname,n', x: 500, y: 0 },
        { kind: 'image', text: '', x: 0, y: 600 },
    ]);
    assert.equal(lit, '= Title\n\n```data\nscores\nname,n\n```\n\n```lina\nlet b = 2\n```\n');
});

test('the README says what is inside, what is left out and how to import', () => {
    const t = readmeText({ date: new Date('2026-11-28T10:00:00Z'), pages: 3, files: 1, skipped: ['Page "x": could not read it.'], missing: ['abc (used by y)'], settings: 4 });
    assert.match(t, /2026-11-28/);
    assert.match(t, /3 pages/);
    assert.match(t, /1 file that/);
    assert.match(t, /keycard is the backup of your person\. It is never exported/);
    assert.match(t, /Page "x": could not read it\./);
    assert.match(t, /abc \(used by y\)/);
    assert.match(t, /How to import it back/);
    assert.match(t, /import everything/);
});
