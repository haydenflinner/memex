// node test/gif.test.ts. GIF89a encoder round-trip: structure, palette,
// loop extension, delays and a full LZW decode of every frame.
import { encodeGif } from '../src/gif.ts';

let failed = 0;
const ok = (name: string, cond: boolean, extra = '') => {
    if (!cond) {
        failed++;
        console.log(`❌ ${name} ${extra}`);
    } else console.log(`ok   ${name}`);
};
const eq = (name: string, got: unknown, want: unknown) => ok(name, JSON.stringify(got) === JSON.stringify(want), `${JSON.stringify(got)} != ${JSON.stringify(want)}`);

const frame = (w: number, h: number, fill: (x: number, y: number) => [number, number, number, number]) => {
    const rgba = new Uint8Array(w * h * 4);
    for (let y = 0; y < h; y++)
        for (let x = 0; x < w; x++) {
            const [r, g, b, a] = fill(x, y);
            const i = (y * w + x) * 4;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = a;
        }
    return { w, h, rgba };
};

// ---- a minimal GIF89a decoder: structure walk + LZW ----

interface Decoded {
    w: number;
    h: number;
    gct: number[];
    loops: boolean;
    frames: { delay: number; trans: number; pixels: Uint8Array }[];
}

function lzwDecode(data: Uint8Array, minCode: number, count: number): Uint8Array {
    const clear = 1 << minCode;
    const eoi = clear + 1;
    let dict: number[][] = [];
    let next = eoi + 1;
    let width = minCode + 1;
    const reset = () => {
        dict = [];
        for (let i = 0; i < clear; i++) dict[i] = [i];
        dict[clear] = [];
        dict[eoi] = [];
        next = eoi + 1;
        width = minCode + 1;
    };
    reset();
    const out: number[] = [];
    let bit = 0;
    let prev: number[] | null = null;
    const read = () => {
        let v = 0;
        for (let i = 0; i < width; i++) {
            const byte = data[bit >> 3];
            if (byte === undefined) return -1;
            v |= ((byte >> (bit & 7)) & 1) << i;
            bit++;
        }
        return v;
    };
    while (out.length < count) {
        const code = read();
        if (code < 0) break;
        if (code === clear) {
            reset();
            prev = null;
            continue;
        }
        if (code === eoi) break;
        let entry: number[];
        if (code < next && dict[code]?.length) {
            entry = dict[code];
        } else if (code === next && prev) {
            entry = [...prev, prev[0]];
        } else {
            throw new Error(`bad code ${code} (next ${next}) at bit ${bit}`);
        }
        out.push(...entry);
        if (prev) {
            dict[next++] = [...prev, entry[0]];
            if (next === 1 << width && width < 12) width++;
        }
        prev = entry;
    }
    return Uint8Array.from(out.slice(0, count));
}

function decodeGif(buf: Uint8Array): Decoded {
    const u16 = (i: number) => buf[i] | (buf[i + 1] << 8);
    const head = String.fromCharCode(...buf.slice(0, 6));
    if (head !== 'GIF89a') throw new Error(`bad header ${head}`);
    const w = u16(6);
    const h = u16(8);
    const packed = buf[10];
    const gctSize = packed & 0x80 ? 1 << ((packed & 7) + 1) : 0;
    const gct: number[] = [];
    let p = 13;
    for (let i = 0; i < gctSize; i++) {
        gct.push((buf[p] << 16) | (buf[p + 1] << 8) | buf[p + 2]);
        p += 3;
    }
    const d: Decoded = { w, h, gct, loops: false, frames: [] };
    let delay = 0;
    let trans = -1;
    while (p < buf.length) {
        const b = buf[p];
        if (b === 0x3b) break;
        if (b === 0x21) {
            const label = buf[p + 1];
            if (label === 0xf9) {
                const gpacked = buf[p + 3];
                delay = u16(p + 4);
                trans = gpacked & 1 ? buf[p + 6] : -1;
                p += 8;
            } else {
                if (label === 0xff && buf[p + 2] === 11 && String.fromCharCode(...buf.slice(p + 3, p + 14)) === 'NETSCAPE2.0') d.loops = true;
                p += 2;
                while (buf[p]) p += 1 + buf[p];
                p++;
            }
            continue;
        }
        if (b !== 0x2c) throw new Error(`unexpected byte ${b.toString(16)} at ${p}`);
        const iw = u16(p + 5);
        const ih = u16(p + 7);
        const ipacked = buf[p + 9];
        p += 10;
        if (ipacked & 0x80) p += 3 * (1 << ((ipacked & 7) + 1)); // local table (we never write one)
        const minCode = buf[p++];
        const chunks: number[] = [];
        while (buf[p]) {
            const n = buf[p];
            for (let i = 0; i < n; i++) chunks.push(buf[p + 1 + i]);
            p += 1 + n;
        }
        p++;
        const pixels = lzwDecode(Uint8Array.from(chunks), minCode, iw * ih);
        d.frames.push({ delay, trans, pixels });
        delay = 0;
        trans = -1;
    }
    return d;
}

// ---- tests ----

const A = [216, 83, 79] as const; // a red
const B = [74, 111, 165] as const; // a blue

// r[verify media.flip-gif]
{
    const frames = Array.from({ length: 12 }, (_, i) =>
        frame(16, 16, (x, y) => (((x + i) % 8 < 4 ? A : B) as unknown as [number, number, number, number]).concat(255) as [number, number, number, number]),
    );
    const gif = encodeGif(frames, 25); // 4 fps
    const d = decodeGif(gif);
    eq('12-frame flip exports 12 image frames', d.frames.length, 12);
    ok('every frame carries the card delay (25cs)', d.frames.every((f) => f.delay === 25));
    ok('the file loops (NETSCAPE2.0)', d.loops);
    // the two-colour card's palette: exactly its two colours (+ a spare index at most)
    const used = new Set<number>();
    for (const f of d.frames) for (const px of f.pixels) used.add(px);
    const colours = [...used].map((i) => d.gct[i]).sort();
    eq('a two-colour card keeps exactly its two colours', colours, [(B[0] << 16) | (B[1] << 8) | B[2], (A[0] << 16) | (A[1] << 8) | A[2]].sort());
    ok('a two-colour card adds at most one transparent index', d.gct.length <= 4);
    // round-trip: decoded indices match the drawn pattern
    const want0 = frames[0].rgba;
    let same = true;
    for (let px = 0; px < 256; px++) {
        const i = d.frames[0].pixels[px];
        const c = d.gct[i];
        const [r, g, b] = [(c >> 16) & 255, (c >> 8) & 255, c & 255];
        if (r !== want0[px * 4] || g !== want0[px * 4 + 1] || b !== want0[px * 4 + 2]) same = false;
    }
    ok('frame 0 decodes to the pixels drawn', same);
    let sameN = true;
    for (let px = 0; px < 256; px++) {
        const i = d.frames[11].pixels[px];
        const c = d.gct[i];
        const [r, g, b] = [(c >> 16) & 255, (c >> 8) & 255, c & 255];
        if (r !== frames[11].rgba[px * 4] || g !== frames[11].rgba[px * 4 + 1] || b !== frames[11].rgba[px * 4 + 2]) sameN = false;
    }
    ok('frame 11 decodes to the pixels drawn', sameN);
    ok('no transparency flag when nothing is translucent', d.frames.every((f) => f.trans < 0));
}

// transparency: a clear corner marks the transparent index and decodes to it
{
    const frames = [frame(8, 8, (x, y) => (x < 4 ? [0, 0, 0, 0] : [...A, 255]) as [number, number, number, number])];
    const d = decodeGif(encodeGif(frames, 10));
    ok('a translucent pixel sets the GCE transparent flag', d.frames[0].trans >= 0);
    const t = d.frames[0].trans;
    let cornerClear = true;
    let bodySolid = true;
    for (let y = 0; y < 8; y++)
        for (let x = 0; x < 8; x++) {
            const i = d.frames[0].pixels[y * 8 + x];
            if (x < 4) cornerClear &&= i === t;
            else bodySolid &&= d.gct[i] === ((A[0] << 16) | (A[1] << 8) | A[2]);
        }
    ok('clear corner decodes as the transparent index', cornerClear);
    ok('opaque body decodes as its colour', bodySolid);
}

// the median-cut path: >256 colours still encodes and decodes
{
    const frames = [frame(32, 32, (x, y) => [x * 8, y * 8, (x * y) % 256, 255] as [number, number, number, number])];
    const d = decodeGif(encodeGif(frames, 10));
    ok('a many-coloured frame stays inside 256 palette entries', d.gct.length <= 256);
    eq('a many-coloured frame still decodes every pixel', d.frames[0].pixels.length, 32 * 32);
}

// delay clamp: sub-frame delays still write a playable value
{
    const d = decodeGif(encodeGif([frame(4, 4, () => [...A, 255] as [number, number, number, number])], 1));
    ok('a sub-2cs delay clamps to a playable 2cs', d.frames[0].delay >= 2);
}

if (failed) {
    console.log(`\n${failed} failure(s)`);
    process.exit(1);
}
console.log('\nall gif tests ok');
