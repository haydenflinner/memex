// node test/zarr.test.ts. The `zarr-url` card convention: a Zarr v3
// array pulled through the page's blob CAS, the card carrying `zarr
// <key> blob:<hash>` manifest lines, a `zarr-meta` record and the
// decoded slice as the usual `data blob:` payload.
import { zarrCardRef, zarrFrag, zarrFragOf, zarrManifest, zarrMetaOf, zarrSlice, dataPayload, dataSource, dataName } from '../src/datakit.ts';
import { CasStore, contentRangeOf, pickFrag, rangeHeader, sliceRows, type ZarrRange } from '../src/zarrkit.ts';
import { registerPage } from '../src/media.ts';
let failed = 0;
const check = (n: string, ok: boolean) => { console.log(`${ok ? '✅' : '❌'} ${n}`); if (!ok) failed++; };

const H1 = 'a'.repeat(64);
const H2 = 'b'.repeat(64);
const CARD = `temp
zarr-url https://data.example.org/store.zarr /temp 0:4,:
zarr-meta {"path":"/temp","shape":[8,3],"dtype":"float32","chunks":[4,3]}
zarr /temp/zarr.json blob:${H1} 412
zarr /temp/c/0/0 blob:${H2} 48
data blob:${'c'.repeat(64)}`;

// ---- zarrCardRef -----------------------------------------------------
check('url + path + slice', zarrCardRef(CARD)?.url === 'https://data.example.org/store.zarr' && zarrCardRef(CARD)?.path === '/temp' && zarrCardRef(CARD)?.slice === '0:4,:');
check('url alone defaults path', zarrCardRef('t\nzarr-url https://x/z\n')?.path === '/');
check('url + path, no slice', zarrCardRef('t\nzarr-url https://x/z /a\n')?.slice === '');
check('csv has none', zarrCardRef('bills\nmonth,kwh\njan,31') === null);
check('data-url is not zarr', zarrCardRef('t\ndata-url https://x\n') === null);
check('name still reads', dataName(CARD) === 'temp');

// ---- manifest + meta --------------------------------------------------
check('manifest names both objects', zarrManifest(CARD).whole.size === 2);
check('manifest hash', zarrManifest(CARD).whole.get('/temp/c/0/0')?.hash === H2);
check('manifest size', zarrManifest(CARD).whole.get('/temp/zarr.json')?.size === 412);
check('meta json', JSON.parse(zarrMetaOf(CARD) ?? '').shape.join('x') === '8x3');
check('no meta reads null', zarrMetaOf('t\nzarr-url https://x/z\n') === null);

// ---- fragment manifest lines (`key@off+len` + optional total) ----------
// r[verify zarr.cas]. A byte-range of a store object is itself a
// content-addressed blob: the card names it so peers can serve it.
const FCARD = `sh
zarr-url https://data.example.org/s.zarr /sh :
zarr /sh/c/0/0@96+64 blob:${H1} 64 160
zarr /sh/c/0/0@0+24 blob:${H2} 24 160`;
check('fragments parse', zarrManifest(FCARD).frags.get('/sh/c/0/0')?.length === 2);
check('fragment total carried', zarrManifest(FCARD).frags.get('/sh/c/0/0')?.[0].total === 160);
check('whole stays empty', zarrManifest(FCARD).whole.size === 0);
check('frag mkey round-trips', zarrFragOf(zarrFrag('/a/c/1/2', 96, 64))?.off === 96 && zarrFragOf('/a/c/1/2') === null);
const fragPick = pickFrag([{ off: 96, len: 64, total: 160, hash: 'x' }], { suffixLength: 32 });
check('suffix request hits the tail fragment', fragPick?.off === 128 && fragPick?.len === 32);
const fragMiss = pickFrag([{ off: 96, len: 64 }], { suffixLength: 32 });
check('suffix without total misses', fragMiss === null);
const fragIn = pickFrag([{ off: 0, len: 96, total: 160 }], { offset: 24, length: 24 });
check('offset request inside a fragment hits', fragIn?.off === 24 && fragIn?.frag.off === 0);
check('rangeHeader offset form', rangeHeader({ offset: 96, length: 64 }) === 'bytes=96-159');
check('rangeHeader suffix form', rangeHeader({ suffixLength: 64 }) === 'bytes=-64');
check('contentRange parses', contentRangeOf('bytes 96-159/160')?.total === 160 && contentRangeOf('bytes 0-23/160')?.len === 24);
check('contentRange star total', contentRangeOf('bytes 0-9/*')?.total === undefined);
check('contentRange junk misses', contentRangeOf(null) === null);

// ---- dataPayload over a zarr card ------------------------------------
// manifest lines sit between the marker and the `data blob:` line.
registerPage({
    blob: (t: string) => (t === `blob:${'c'.repeat(64)}` ? new TextEncoder().encode('[{"0":1}]') : undefined),
} as Parameters<typeof registerPage>[0]);
check('payload past the manifest', dataPayload(CARD) === '[{"0":1}]');
check('unpulled zarr reads empty', dataPayload('t\nzarr-url https://x/z\n') === '');

// ---- dataSource -------------------------------------------------------
const gen = dataSource([{ id: 'c1', kind: 'data', text: CARD }], '');
check('zarr card parses through from_json', gen.includes('std::polars::from_json(__card_data_text(name)!)'));
check('zarr card carries the rows', gen.includes('return "[{\\"0\\":1}]"'));
const genEmpty = dataSource([{ id: 'c2', kind: 'data', text: 't\nzarr-url https://x/z\n' }], '');
check('unpulled zarr compiles empty', genEmpty.includes('return "[]"'));

// ---- zarrSlice ---------------------------------------------------------
const sel = zarrSlice('0:4,:,2', [8, 3, 5]);
check('range stays a slice', Array.isArray(sel) && typeof sel[0] === 'object' && sel[0] !== null && (sel[0] as { start: number }).start === 0 && (sel[0] as { stop: number }).stop === 4);
check('colon reads all', Array.isArray(sel) && sel[1] === null);
check('index drops the dim', Array.isArray(sel) && sel[2] === 2);
check('dim count mismatch', typeof zarrSlice('0:4', [8, 3]) === 'string');
check('negative bounds from shape', Array.isArray(zarrSlice('-4:,0', [8, 3]) as object[]) && (zarrSlice('-4:,0', [8, 3]) as { start: number }[])[0].start === 4);
check('out of bounds', typeof zarrSlice('9:,0', [8, 3]) === 'string');
check('bad element', typeof zarrSlice('x,0', [8, 3]) === 'string');

// ---- CasStore ----------------------------------------------------------
// r[verify zarr.cas]. Held hits never reach the origin; a miss pulls
// once and every later read is held.
{
    const store = new Map([['/a/zarr.json', new Uint8Array([1, 2])]]);
    let pulls = 0;
    const io = {
        held: async (k: string, range?: ZarrRange) => {
            const b = store.get(k);
            if (!b || !range) return b ?? null;
            const off = 'suffixLength' in range ? Math.max(0, b.byteLength - range.suffixLength) : range.offset;
            return b.subarray(off, 'suffixLength' in range ? b.byteLength : off + range.length);
        },
        pull: async (k: string) => {
            pulls++;
            const b = new Uint8Array([k.length]);
            store.set(k, b);
            return b;
        },
    };
    const s = new CasStore('https://data.example.org/z/', io);
    const hit = await s.get('/a/zarr.json' as never);
    check('held bytes served', hit?.join(',') === '1,2');
    const miss = await s.get('/b/c/0' as never);
    check('miss pulls the origin', pulls === 1 && miss?.join(',') === '6');
    await s.get('/b/c/0' as never);
    check('second read is held', pulls === 1);
    const tail = await s.getRange('/a/zarr.json' as never, { offset: 1, length: 1 });
    check('range reads from the held whole', tail?.join(',') === '2');
    const suffix = await s.getRange('/a/zarr.json' as never, { suffixLength: 1 });
    check('suffix range reads', suffix?.join(',') === '2');
}

// ---- sliceRows ---------------------------------------------------------
// r[verify zarr.cas]
{
    const f32 = (v: number[]) => ({ data: new Float32Array(v) });
    const v2 = { ...f32([1, 2, 3, 4, 5, 6]), shape: [2, 3], stride: [3, 1] };
    const rows = sliceRows(v2, undefined);
    check('2-d rows', Array.isArray(rows) && rows.length === 2 && (rows[0] as Record<string, number>)['0'] === 1 && (rows[1] as Record<string, number>)['2'] === 6);
    const v1 = { ...f32([7, 8]), shape: [2], stride: [1] };
    const r1 = sliceRows(v1, ['x']);
    check('1-d indexed rows', Array.isArray(r1) && (r1[1] as Record<string, number>).x === 1 && (r1[1] as Record<string, number>)._v === 8);
    const v3 = { ...f32([1, 2, 3, 4]), shape: [1, 2, 2], stride: [4, 2, 1] };
    const r3 = sliceRows(v3, ['time', 'lat', null]);
    check('n-d leading coords', Array.isArray(r3) && r3.length === 2 && (r3[1] as Record<string, number>).lat === 1 && (r3[1] as Record<string, number>)['1'] === 4);
    check('scalar refused', typeof sliceRows({ data: new Float32Array([1]), shape: [], stride: [] }, undefined) === 'string');
    check('bigint refused', typeof sliceRows({ data: new BigInt64Array([1n]), shape: [1], stride: [1] }, undefined) === 'string');
    check('non-view refused', typeof sliceRows({ data: { get: () => 1 }, shape: [1], stride: [1] }, undefined) === 'string');
}

// ---- shared CAS io -----------------------------------------------------
// The same resolution refetchZarr wires: whole keys and `key@off+len`
// fragment entries in one content-addressed map; a range miss pulls
// exactly those bytes with an HTTP Range request and names the
// fragment in the CAS, a whole miss pulls the object.
const casIo = (cas: Map<string, { bytes: Uint8Array; total?: number }>) => ({
    held: async (k: string, range?: ZarrRange) => {
        const w = cas.get(k);
        if (w) {
            if (!range) return w.bytes;
            const off = 'suffixLength' in range ? Math.max(0, w.bytes.byteLength - range.suffixLength) : range.offset;
            return w.bytes.subarray(off, 'suffixLength' in range ? w.bytes.byteLength : off + range.length);
        }
        if (!range) return null;
        const frags = [...cas.entries()].flatMap(([mkey, v]) => {
            const f = zarrFragOf(mkey);
            return f && f.key === k ? [{ ...f, total: v.total }] : [];
        });
        const pick = pickFrag(frags, range, cas.get(k)?.bytes.byteLength);
        if (!pick) return null;
        const fb = cas.get(zarrFrag(k, pick.frag.off, pick.frag.len))!.bytes;
        return fb.subarray(pick.off - pick.frag.off, pick.off - pick.frag.off + pick.len);
    },
    pull: async (k: string, u: string, range?: ZarrRange) => {
        const res = await fetch(u, range ? { headers: { Range: rangeHeader(range) } } : undefined);
        if (res.status !== 200 && res.status !== 206) return null;
        const b = new Uint8Array(await res.arrayBuffer());
        if (res.status === 206) {
            const cr = contentRangeOf(res.headers.get('content-range'));
            if (!cr) return b;
            cas.set(zarrFrag(k, cr.off, cr.len), { bytes: b, total: cr.total });
            if ('suffixLength' in range) return b.subarray(Math.max(0, b.byteLength - range.suffixLength));
            return b.subarray(range.offset - cr.off, range.offset - cr.off + range.length);
        }
        cas.set(k, { bytes: b });
        if (!range) return b;
        const off = 'suffixLength' in range ? Math.max(0, b.byteLength - range.suffixLength) : range.offset;
        return b.subarray(off, 'suffixLength' in range ? b.byteLength : off + range.length);
    },
});

// ---- real pull: zarrita over an HTTP origin through the CAS -----------
// r[verify zarr.cas]. A v3 `bytes`-codec array on a local server. Reader
// A fetches each store object once; reader B's manifest hits serve every
// read. B never reaches the origin, the room's pattern in miniature.
{
    const { createServer } = await import('node:http');
    const { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync } = await import('node:fs');
    const { tmpdir } = await import('node:os');
    const { join } = await import('node:path');
    const zarr = await import('zarrita');
    const dir = mkdtempSync(join(tmpdir(), 'zarr-'));
    mkdirSync(join(dir, 'temp/c/0'), { recursive: true });
    mkdirSync(join(dir, 'temp/c/1'), { recursive: true });
    writeFileSync(
        join(dir, 'temp/zarr.json'),
        JSON.stringify({
            zarr_format: 3,
            node_type: 'array',
            shape: [4, 3],
            data_type: 'float32',
            chunk_grid: { name: 'regular', configuration: { chunk_shape: [2, 3] } },
            chunk_key_encoding: { name: 'default', configuration: { separator: '/' } },
            fill_value: 0,
            codecs: [{ name: 'bytes', configuration: { endian: 'little' } }],
            attributes: {},
        }),
    );
    const f32 = (v: number[]) => new Uint8Array(new Float32Array(v).buffer.slice());
    writeFileSync(join(dir, 'temp/c/0/0'), f32([1, 2, 3, 4, 5, 6]));
    writeFileSync(join(dir, 'temp/c/1/0'), f32([7, 8, 9, 10, 11, 12]));
    const hits: string[] = [];
    const srv = createServer((req, res) => {
        const f = join(dir, decodeURIComponent((req.url ?? '/').split('?')[0]));
        hits.push(`${req.headers.range ? `r:${req.headers.range}` : 'w'} ${req.url ?? '/'}`);
        if (!existsSync(f)) {
            res.writeHead(404);
            res.end();
            return;
        }
        const buf = readFileSync(f);
        const rm = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '');
        if (rm && (rm[1] !== '' || rm[2] !== '')) {
            const s = rm[1] === '' ? Math.max(0, buf.length - parseInt(rm[2], 10)) : parseInt(rm[1], 10);
            const e = rm[2] === '' || rm[1] === '' ? buf.length - 1 : Math.min(buf.length - 1, parseInt(rm[2], 10));
            res.writeHead(206, { 'content-type': 'application/octet-stream', 'content-range': `bytes ${s}-${e}/${buf.length}` });
            res.end(buf.subarray(s, e + 1));
            return;
        }
        res.writeHead(200, { 'content-type': 'application/octet-stream' });
        res.end(buf);
    });
    await new Promise((r) => srv.listen(0, r));
    const base = `http://127.0.0.1:${(srv.address() as { port: number }).port}`;
    try {
        // The CAS both readers share, manifest-named store keys and
        // `key@off+len` fragment entries, resolved the way refetchZarr
        // wires it (whole → containing fragment → origin Range pull).
        const cas = new Map<string, { bytes: Uint8Array; total?: number }>();
        const io = casIo(cas);
        const store = new CasStore(base, io);
        const arr = await zarr.open.v3(zarr.root(store).resolve('temp'), { kind: 'array' });
        check('opens the v3 array', arr.shape.join('x') === '4x3' && arr.dtype === 'float32');
        const sel = zarrSlice('0:4,:', arr.shape);
        const view = await zarr.get(arr, Array.isArray(sel) ? sel : null);
        const rows = view && typeof view === 'object' && 'data' in view ? sliceRows(view as { data: unknown; shape: number[]; stride: number[] }, arr.dimensionNames) : [];
        check('slice decodes to rows', Array.isArray(rows) && rows.length === 4 && (rows[3] as Record<string, number>)['2'] === 12);
        check('origin saw each object once', hits.length === 3 && hits.some((h) => h.endsWith(' /temp/zarr.json')) && hits.some((h) => h.endsWith(' /temp/c/0/0')) && hits.some((h) => h.endsWith(' /temp/c/1/0')), hits.join(','));

        // Reader B: same CAS, own zarrita open, every read is a held
        // hit, so the origin sees nothing new.
        const hitsBefore = hits.length;
        const bStore = new CasStore(base, io);
        const bArr = await zarr.open.v3(zarr.root(bStore).resolve('temp'), { kind: 'array' });
        const bView = await zarr.get(bArr, Array.isArray(sel) ? sel : null);
        check('second reader gets the same slice', bView && typeof bView === 'object' && (bView as { shape: number[] }).shape.join('x') === '4x3');
        check('second reader never hit the origin', hits.length === hitsBefore, hits.slice(hitsBefore).join(','));
    } finally {
        srv.close();
    }
}

// ---- sharded array: getRange rides Range requests + fragment CAS ------
// r[verify zarr.range], `sharding_indexed` (the codec real v3 stores use
// for big arrays) reads its index as a *suffix range* and each cell as
// an offset range. The shard itself is never pulled whole: fragments
// land in the CAS as `key@off+len` entries, and reader B resolves the
// same ranges from them without a single origin hit.
{
    const { createServer } = await import('node:http');
    const { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync } = await import('node:fs');
    const { tmpdir } = await import('node:os');
    const { join } = await import('node:path');
    const zarr = await import('zarrita');
    const dir = mkdtempSync(join(tmpdir(), 'zarr-sh-'));
    mkdirSync(join(dir, 'sh/c/0'), { recursive: true });
    writeFileSync(
        join(dir, 'sh/zarr.json'),
        JSON.stringify({
            zarr_format: 3,
            node_type: 'array',
            shape: [4, 6],
            data_type: 'float32',
            chunk_grid: { name: 'regular', configuration: { chunk_shape: [4, 6] } },
            chunk_key_encoding: { name: 'default', configuration: { separator: '/' } },
            fill_value: 0,
            codecs: [
                {
                    name: 'sharding_indexed',
                    configuration: {
                        chunk_shape: [2, 3],
                        codecs: [{ name: 'bytes', configuration: { endian: 'little' } }],
                        index_codecs: [{ name: 'bytes', configuration: { endian: 'little' } }],
                        index_location: 'end',
                    },
                },
            ],
            attributes: {},
        }),
    );
    // One shard covering the whole 4x6 array: four 2x3 float32 inner
    // chunks laid end to end, then the [2,2,2] uint64 LE index.
    const cells = [
        [1, 2, 3, 4, 5, 6], // rows 0-1, cols 0-2
        [7, 8, 9, 10, 11, 12], // rows 0-1, cols 3-5
        [13, 14, 15, 16, 17, 18], // rows 2-3, cols 0-2
        [19, 20, 21, 22, 23, 24], // rows 2-3, cols 3-5
    ];
    const body = Buffer.concat(cells.map((c) => Buffer.from(new Float32Array(c).buffer)));
    const index = Buffer.alloc(64);
    for (let i = 0; i < 4; i++) {
        index.writeBigUInt64LE(BigInt(i * 24), i * 16);
        index.writeBigUInt64LE(24n, i * 16 + 8);
    }
    writeFileSync(join(dir, 'sh/c/0/0'), Buffer.concat([body, index]));
    const hits: string[] = [];
    const srv = createServer((req, res) => {
        const f = join(dir, decodeURIComponent((req.url ?? '/').split('?')[0]));
        hits.push(`${req.headers.range ? `r:${req.headers.range}` : 'w'} ${req.url ?? '/'}`);
        if (!existsSync(f)) {
            res.writeHead(404);
            res.end();
            return;
        }
        const buf = readFileSync(f);
        const rm = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '');
        if (rm && (rm[1] !== '' || rm[2] !== '')) {
            const s = rm[1] === '' ? Math.max(0, buf.length - parseInt(rm[2], 10)) : parseInt(rm[1], 10);
            const e = rm[2] === '' || rm[1] === '' ? buf.length - 1 : Math.min(buf.length - 1, parseInt(rm[2], 10));
            res.writeHead(206, { 'content-type': 'application/octet-stream', 'content-range': `bytes ${s}-${e}/${buf.length}` });
            res.end(buf.subarray(s, e + 1));
            return;
        }
        res.writeHead(200, { 'content-type': 'application/octet-stream' });
        res.end(buf);
    });
    await new Promise((r) => srv.listen(0, r));
    const base = `http://127.0.0.1:${(srv.address() as { port: number }).port}`;
    try {
        const cas = new Map<string, { bytes: Uint8Array; total?: number }>();
        const store = new CasStore(base, casIo(cas));
        const arr = await zarr.open.v3(zarr.root(store).resolve('sh'), { kind: 'array' });
        check('sharded array opens', arr.shape.join('x') === '4x6');
        const view = await zarr.get(arr, null);
        const rows = view && typeof view === 'object' && 'data' in view ? sliceRows(view as { data: unknown; shape: number[]; stride: number[] }, arr.dimensionNames) : [];
        check('sharded slice decodes', Array.isArray(rows) && rows.length === 4 && (rows[3] as Record<string, number>)['5'] === 24);
        // The origin served the index as a suffix range and each cell
        // as an offset range, never the whole shard.
        const shardHits = hits.filter((h) => h.endsWith(' /sh/c/0/0'));
        check('index read is a suffix range', shardHits.some((h) => h.startsWith('r:bytes=-64')), shardHits.join(','));
        check('cells read as offset ranges', shardHits.filter((h) => h.startsWith('r:bytes=') && !h.startsWith('r:bytes=-')).length === 4, shardHits.join(','));
        check('whole shard never pulled', !shardHits.some((h) => h.startsWith('w ')), shardHits.join(','));
        check('fragments named in the CAS', [...cas.keys()].filter((k) => k.startsWith('/sh/c/0/0@')).length === 5, [...cas.keys()].join(','));

        // Reader B resolves the same ranges from shared fragments.
        const hitsBefore = hits.length;
        const bStore = new CasStore(base, casIo(cas));
        const bArr = await zarr.open.v3(zarr.root(bStore).resolve('sh'), { kind: 'array' });
        const bView = await zarr.get(bArr, null);
        check('reader B decodes the same slice', bView && typeof bView === 'object' && (bView as { shape: number[] }).shape.join('x') === '4x6');
        check('reader B never hit the origin', hits.length === hitsBefore, hits.slice(hitsBefore).join(','));
    } finally {
        srv.close();
    }
}

console.log(failed ? `${failed} FAIL` : 'all ok');
process.exit(failed ? 1 : 0);
