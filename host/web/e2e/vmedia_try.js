// Verified streaming end to end (docs/medium.md): a pinned file plays
// through the media worker with ranges and seeks, a changed byte ends
// the stream at its group, a wrong pin and an off-site http file are
// refused, and a large clip stored as streamed parts plays back from
// its parts. The fixtures are generated here (public/media is not in git).
// r[verify medium.verified-stream] r[verify medium.stream-parts]
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { blake3, outboard } from '../public/vmedia/b3stream.js';

const fix = join(dirname(fileURLToPath(import.meta.url)), '..', 'public', 'e2e-fixtures', 'vmedia');
mkdirSync(fix, { recursive: true });
let seed = 7;
const file = Uint8Array.from({ length: 3 * 65536 + 777 }, () => ((seed = (seed * 1103515245 + 12345) >>> 0) >>> 24));
writeFileSync(join(fix, 'clip.bin'), file);
writeFileSync(join(fix, 'clip.bin.b3o'), outboard(file));
const bad = file.slice();
bad[2 * 65536 + 5] ^= 1;
writeFileSync(join(fix, 'bad.bin'), bad);
writeFileSync(join(fix, 'bad.bin.b3o'), outboard(file));
const root = blake3(file);

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
try {
    await d.boot(BASE);
    // the worker registers on first use and takes the page
    await ev(`navigator.serviceWorker.register(new URL('/vmedia-sw.js', location.origin).href, { type: 'module' })`);
    await d.waitFor(`!!navigator.serviceWorker.controller`, { timeout: 30000, label: 'media worker controls the page' });
    const r = JSON.parse(await ev(`(async () => {
        const b = location.origin + '/';
        const q = (src, b3) => new URL('__vmedia/v1?' + new URLSearchParams({ src: new URL(src, b).href, b3, type: 'video/mp4' }), b).href;
        const read = async (url, range) => {
            const r = await fetch(url, { headers: range ? { Range: range } : {} });
            try { const x = new Uint8Array(await r.arrayBuffer()); return { status: r.status, len: x.length, first: x[0], cr: r.headers.get('content-range') }; }
            catch (e) { return { status: r.status, error: String(e) }; }
        };
        return JSON.stringify({
            whole: await read(q('e2e-fixtures/vmedia/clip.bin', '${root}')),
            mid: await read(q('e2e-fixtures/vmedia/clip.bin', '${root}'), 'bytes=140000-140009'),
            tail: await read(q('e2e-fixtures/vmedia/clip.bin', '${root}'), 'bytes=-10'),
            badEarly: await read(q('e2e-fixtures/vmedia/bad.bin', '${root}'), 'bytes=0-65535'),
            badAll: await read(q('e2e-fixtures/vmedia/bad.bin', '${root}'), 'bytes=0-'),
            wrongPin: await read(q('e2e-fixtures/vmedia/clip.bin', '${'0'.repeat(64)}'), 'bytes=0-9'),
            offSite: await read(new URL('__vmedia/v1?src=' + encodeURIComponent('http://example.com/x') + '&b3=${root}&type=video/mp4', b).href, 'bytes=0-9'),
        });
    })()`));
    check('a pinned file streams whole', r.whole.status === 200 && r.whole.len === file.length, JSON.stringify(r.whole));
    check('a seek reads the right bytes', r.mid.status === 206 && r.mid.len === 10 && r.mid.first === file[140000] && r.mid.cr === `bytes 140000-140009/${file.length}`, JSON.stringify(r.mid));
    check('a suffix range reads the end', r.tail.status === 206 && r.tail.len === 10, JSON.stringify(r.tail));
    check('groups before a changed byte still play', r.badEarly.status === 206 && r.badEarly.len === 65536, JSON.stringify(r.badEarly));
    check('the changed group ends the stream', !!r.badAll.error, JSON.stringify(r.badAll));
    check('a wrong pin is refused', r.wrongPin.status === 502, JSON.stringify(r.wrongPin));
    check('an off-site http file is refused', r.offSite.status === 400, JSON.stringify(r.offSite));

    // a large clip as streamed parts: stored through the app's own path
    const s = JSON.parse(await ev(`(async () => {
        await __lit.openPage('vmedia-e2e');
        let x = 1;
        const big = Uint8Array.from({ length: 5 * 1048576 + 333 }, () => ((x = (x * 1103515245 + 12345) >>> 0) >>> 24));
        const data = __lit.storeMedia(big);
        const parts = __lit.streamPartsLine(data);
        const url = new URL('__vmedia/v1/stream?' + new URLSearchParams({ m: data.slice(7), type: 'video/mp4' }), location.origin + '/').href;
        const r = await fetch(url, { headers: { Range: 'bytes=3145720-3145735' } });
        const got = new Uint8Array(await r.arrayBuffer());
        return JSON.stringify({ data: data.slice(0, 7), parts: parts.split(' ').length - 1, status: r.status, same: got.join() === big.subarray(3145720, 3145736).join() });
    })()`));
    check('a large clip is stored as a stream', s.data === 'stream:', JSON.stringify(s));
    check('its card names the manifest and every part', s.parts === 7, JSON.stringify(s));
    check('a range across parts reads the right bytes', s.status === 206 && s.same, JSON.stringify(s));
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    ok = false;
}
await d.close();
await close();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
