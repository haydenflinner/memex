// node test/bigfile.test.ts, streamed files (src/bigfile.ts): a file is
// read a part at a time, whatever its size, and its card names the
// manifest and the parts.
// r[verify medium.file-stream]
import { createHash } from 'node:crypto';
import {
    FILE_PART, blobSource, cleanMime, cleanName, fileSize, manifestParts, partCount, planFile,
    streamFileBody, streamHash, streamPartRefs, urlSource, xferLine, type ByteSource,
} from '../src/bigfile.ts';
import { filePayload, fileName } from '../src/filecard.ts';
import { pageBlobRefs } from '../src/vfs.ts';

let failed = 0;
const check = (n: string, ok: boolean, detail = '') => {
    console.log(`${ok ? '✅' : '❌'} ${n}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};
// Any 64-hex digest stands in for blake3 here: the plan only needs a
// name for each part's bytes.
const hash = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');

// ---- a small file: parts, sizes, the manifest ------------------------
const PART = 1000;
const bytes = Uint8Array.from({ length: 3500 }, (_, i) => (i * 7 + 3) & 255);
let seen = 0;
const plan = await planFile(blobSource(new Blob([bytes])), hash, { part: PART, onPart: (_p, b, done) => void (seen = Math.max(seen, b.byteLength), done) });
check('a 3500-byte file at 1000 a part has 4 parts', plan.parts.length === 4 && partCount(3500, PART) === 4);
check('the last part is the short one', plan.parts[3].len === 500 && plan.parts[3].at === 3000);
check('no read is longer than a part', seen === PART);
check('each part is named by its bytes', plan.parts[1].hash === hash(bytes.subarray(1000, 2000)));
check('the manifest gives the size, the part size and the parts in order', plan.manifest.v === 1 && plan.manifest.size === 3500 && plan.manifest.part === PART && plan.manifest.parts.join() === plan.parts.map((p) => p.hash).join());
const back = manifestParts(plan.bytes);
check('the manifest reads back with the same ranges', !!back && back.parts.length === 4 && back.parts[3].at === 3000 && back.parts[3].len === 500);
check('bytes that are not a manifest are refused', manifestParts(bytes) === null && manifestParts(new TextEncoder().encode('{"v":1,"size":10,"part":4,"parts":[]}')) === null);

// ---- a file past 4 GiB: only the size and the offsets are big --------
// A source that reports a part's length without building its bytes, so
// the test walks 5 GiB of offsets and holds almost nothing.
const BIG = 5 * 2 ** 30 + 12345;
let reads = 0;
let maxLen = 0;
const sized: ByteSource = {
    size: BIG,
    read: async (at, len) => {
        reads++;
        maxLen = Math.max(maxLen, len);
        return new Proxy(new Uint8Array(16), { get: (t, k) => (k === 'byteLength' ? len : k === 'at' ? at : Reflect.get(t, k)) }) as Uint8Array;
    },
};
const bigPlan = await planFile(sized, (b) => hash(new TextEncoder().encode(`${(b as unknown as { at: number }).at}:${b.byteLength}`)));
check('5 GiB + 12345 bytes is 1281 parts of 4 MiB', bigPlan.parts.length === 1281 && reads === 1281, String(bigPlan.parts.length));
check('no read asks for more than 4 MiB', maxLen === FILE_PART);
const lastBig = bigPlan.parts[bigPlan.parts.length - 1];
check('offsets pass 2^32 exactly', lastBig.at === 1280 * FILE_PART && lastBig.at > 2 ** 32 && lastBig.len === 12345);
check('the manifest keeps the whole size', bigPlan.manifest.size === BIG && manifestParts(bigPlan.bytes)?.manifest.size === BIG);
check('a 5 GiB manifest is small', bigPlan.bytes.byteLength < 100_000, String(bigPlan.bytes.byteLength));

// ---- a read that comes back short stops the plan ---------------------
let threw = '';
await planFile({ size: 3000, read: async (_at, len) => new Uint8Array(len - 1) }, hash, { part: PART }).catch((e) => (threw = String(e.message)));
check('a short read says the file changed', /changed while it was read/.test(threw), threw);
threw = '';
await planFile({ size: 1.5, read: async () => new Uint8Array(1) }, hash).catch((e) => (threw = String(e.message)));
check('a size that is not whole is refused', /whole size/.test(threw), threw);
check('an empty file has no parts', (await planFile({ size: 0, read: async () => new Uint8Array(0) }, hash)).parts.length === 0);

// ---- a URL source reads ranges ---------------------------------------
const asked: string[] = [];
const fake = (async (_u: string, init?: RequestInit) => {
    const r = String((init?.headers as Record<string, string>).Range);
    asked.push(r);
    const [, a, b] = /bytes=(\d+)-(\d+)/.exec(r)!;
    return new Response(bytes.subarray(Number(a), Number(b) + 1), { status: 206 });
}) as typeof fetch;
const viaUrl = await planFile(urlSource('http://127.0.0.1/x', 3500, fake), hash, { part: PART });
check('a URL source asks for one range a part', asked.join() === 'bytes=0-999,bytes=1000-1999,bytes=2000-2999,bytes=3000-3499', asked.join());
check('a URL source names the same parts as the file', viaUrl.manifest.parts.join() === plan.manifest.parts.join());
threw = '';
await urlSource('http://127.0.0.1/x', 10, (async () => new Response('whole', { status: 200 })) as typeof fetch).read(4, 2).catch((e) => (threw = String(e.message)));
check('a server that ignores Range is refused', /answered 200/.test(threw), threw);

// ---- the card --------------------------------------------------------
const MH = 'ab'.repeat(32);
const body = streamFileBody('grh build.tar.zst', 'application/zstd', MH, plan);
check('the card keeps the name', fileName(body) === 'grh build.tar.zst');
check('the payload is the stream', filePayload(body)?.mime === 'application/zstd' && streamHash(filePayload(body)!.data) === MH);
check('the card says the size', fileSize(body) === 3500);
check('the page names the manifest and every part', pageBlobRefs([{ kind: 'file', text: body }]).length === 5 && pageBlobRefs([{ kind: 'file', text: body }])[0] === MH);
const partRefs = streamPartRefs([{ kind: 'file', text: body }, { kind: 'image', text: `x\nimage image/png blob:${'cd'.repeat(32)}\n` }]);
check('the parts, not the manifest, are the ones an export leaves as pointers', partRefs.size === 4 && !partRefs.has(MH) && !partRefs.has('cd'.repeat(32)));
check('a name with a line break stays on one line', cleanName('a\nfile x/y blob:z') === 'a file x/y blob:z' && fileName(streamFileBody('a\nb', 'x/y', MH, plan)) === 'a b');
check('a name shaped like a payload line is not a name', cleanName('file text/plain blob:abc') === 'file');
check('a MIME with a space falls back to the plain type', cleanMime('text/plain; charset=utf-8') === 'application/octet-stream' && cleanMime('') === 'application/octet-stream' && cleanMime('Video/MP4') === 'video/mp4');

// ---- the words -------------------------------------------------------
const G = 4.3 * 2 ** 30;
check('reading shows a percent', xferLine({ phase: 'reading', size: 200, done: 50 }, 200) === '200 bytes — reading 25%');
check('sending names the host', /^4\.3 GB — sending to the host 50%$/.test(xferLine({ phase: 'sending', size: G, done: G / 2 }, G)));
check('held says where it is', xferLine({ phase: 'held', size: G, done: G }, G) === '4.3 GB — on the host');
check('a full host says the file stays here and why', /on this device only \(your storage on the host is full: 1\.0 GB of 1 GB used\); keep this tab open/.test(xferLine({ phase: 'here', size: G, done: 0, why: 'your storage on the host is full: 1.0 GB of 1 GB used' }, G)));
check('a lost file says how to finish', /drop the file here again to finish/.test(xferLine({ phase: 'gone', size: G, done: 0, why: 'the file changed or moved on this device' }, G)));
check('a reader with no transfer sees the size', xferLine(undefined, 1536) === '1.5 KB' && xferLine(undefined, null) === '');

if (failed) {
    console.log(`\n${failed} failed`);
    process.exit(1);
}
