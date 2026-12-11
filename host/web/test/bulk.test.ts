// node test/bulk.test.ts. Bulk feeds (`src/bulk.ts`, host/eval/src/bulk.rs)
// against the text wire, on the real wasm: the same call answered both
// ways must describe the same picture and the same values.
// r[verify page.bulk]
// r[verify page.bulk.opt-in]
// r[verify page.bulk.elem]
// r[verify page.bulk.list]
// r[verify page.bulk.text]
// r[verify page.bulk.frame]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { web } from '../scripts/pagesrc.ts';
import { BulkBytes, bulkAttach, bulkCall, bulkFeed, bulkListBacking, bulkParse, sameReportValue, bulkText, bulkTransfer, type BulkHost } from '../src/bulk.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};
const unb64 = (s: string) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));
const same = (a: ArrayLike<number>, b: ArrayLike<number>) => a.length === b.length && Array.prototype.every.call(a, (x: number, i: number) => x === b[i]);

// 40 by 40: 1,600 pixels, so the list is over the 1,024 a bulk feed starts at
const SRC = `
fn ramp(n: int) -> [int] {
    let out = []
    for j in 0 .. n {
        for i in 0 .. n {
            out.push(((i * 6) << 16) | ((j * 6) << 8) | 64)
        }
    }
    out
}
let px = ramp(40)
let pic = [Img::Raster { x = 0.0px, y = 0.0px, w = 80.0px, h = 80.0px, cols = 40, pixels = px }]
let again = [Img::Raster { x = 0.0px, y = 0.0px, w = 40.0px, h = 40.0px, cols = 40, pixels = px }]
let halves = [i.to_float() / 2.0 for i in 0 .. 1500]
let small = [1, 2, 3]
fn live_twice() -> [Img] {
    [
        Img::Raster { x = 0.0px, y = 0.0px, w = 8.0px, h = 8.0px, cols = 2, pixels = [1, 2, 3, 4] },
        Img::Raster { x = 9.0px, y = 0.0px, w = 8.0px, h = 8.0px, cols = 2, pixels = [5, 6, 7, 8] },
    ]
}
`;
type Spec = { kind: string; data?: string; bytes?: BulkBytes; bin?: number; px_w: number; px_h: number; w: number };
type Rep = {
    compileError?: string;
    scenes: { name: string; prims: Spec[] }[];
    env: Record<string, any>;
    envText: Record<string, string>;
    envDraw: Record<string, Spec[]>;
};
const host = new PageHandle();
const h = host as unknown as BulkHost;
const live = () => host.liveDrawsSource(SRC, '#1b1b1b', false, true, undefined);

// ---- the same pass on both wires ---------------------------------------
const text = JSON.parse(live()) as Rep;
check('the page compiles', !text.compileError, text.compileError);
const reply = bulkCall(h, live);
const bulk = bulkParse<Rep>(reply);
const tPic = text.envDraw.pic[0], bPic = bulk.envDraw.pic[0];
check('text wire: base64 in `data`, no buffer', typeof tPic.data === 'string' && tPic.bytes === undefined && tPic.bin === undefined);
check('feed: a buffer on the spec, no `data`', bPic.bytes instanceof BulkBytes && bPic.data === undefined && typeof bPic.bin === 'number');
check('the buffer is a Uint8Array of w * h * 4 bytes', bPic.bytes!.u8 instanceof Uint8Array && bPic.bytes!.u8.length === 40 * 40 * 4);
check('the buffer holds the bytes the base64 holds', same(bPic.bytes!.u8, unb64(tPic.data!)));
const rest = (o: object) => JSON.stringify(Object.entries(o).filter(([k]) => !['data', 'bin', 'bytes'].includes(k)).sort());
check('every other key of the spec is the same', rest(tPic) === rest(bPic), `${rest(tPic)} vs ${rest(bPic)}`);
check('the JSON on the feed is half of the text or less', reply.json.length < JSON.stringify(text).length / 2, `${reply.json.length} vs ${JSON.stringify(text).length}`);

// ---- a long list in a value is the same plain list ---------------------
check('a 1,600-int list is a plain array on both wires', Array.isArray(text.env.px) && Array.isArray(bulk.env.px) && same(text.env.px, bulk.env.px) && bulk.env.px.length === 1600);
check('a 1,500-float list keeps its fractions', Array.isArray(bulk.env.halves) && same(text.env.halves, bulk.env.halves) && bulk.env.halves[3] === 1.5);
check('a raster\'s pixels in its value are the same list', same(text.env.pic[0].pixels, bulk.env.pic[0].pixels));
check('a short list is text on both wires', JSON.stringify(bulk.env.small) === '[1,2,3]' && reply.json.includes('"small":[1,2,3]'));
check('a fed list keeps its byte backing beside the plain array', bulkListBacking(bulk.env.px) instanceof Float64Array && bulkListBacking(bulk.env.px)!.length === 1600);
const nested = (last: number) => {
    const backing = new Float64Array(1024);
    backing[1023] = last;
    return bulkAttach({ pic: [{ pixels: { $bulk: 0 } }] }, [backing]);
};
check('a nested fed list compares through its backing', sameReportValue(nested(0), nested(0)) && !sameReportValue(nested(0), nested(1)));
check('the value text is the same on both wires', JSON.stringify(text.envText) === JSON.stringify(bulk.envText));
check('a long list\'s text is its head, the count left and a digest', /^\[64, 393280, 786496, .* more, digest [0-9a-f]{8}\]$/.test(bulk.envText.px) && bulk.envText.px.length < 700, bulk.envText.px.slice(0, 80));
check('a short list\'s text is whole', bulk.envText.small === '[1, 2, 3]');
check('each feed is the typed array of its element', reply.bufs.some((b) => b instanceof Float64Array) && reply.bufs.some((b) => b instanceof Uint8Array));

// ---- every spec gets its buffer, and each buffer transfers once ---------
const twice = bulk.scenes.find((s) => s.name === 'live_twice')!.prims.filter((p) => p.kind === 'image');
check('two rasters in a `live_*` scene each have a buffer of their own', twice.length === 2 && twice.every((p) => p.bytes instanceof BulkBytes && p.bytes.u8.length === 16) && twice[0].bin !== twice[1].bin && twice[0].bytes!.u8[2] === 3 && twice[1].bytes!.u8[2] === 7, JSON.stringify(twice.map((p) => [p.bin, [...(p.bytes?.u8 ?? [])].slice(0, 4)])));
check('the transfer list names each ArrayBuffer once', new Set(bulkTransfer(reply.bufs)).size === bulkTransfer(reply.bufs).length);

// ---- the sink closes after the call -------------------------------------
check('a plain call after a bulk call is text again', typeof (JSON.parse(live()) as Rep).envDraw.pic[0].data === 'string');
let threw = false;
try {
    bulkCall(h, () => { host.liveDrawsSource(SRC, '#1b1b1b', false, true, undefined); throw new Error('boom'); });
} catch {
    threw = true;
}
check('a call that throws closes the sink too', threw && typeof (JSON.parse(live()) as Rep).envDraw.pic[0].data === 'string');
bulkFeed.on = false;
const off = bulkCall(h, live);
check('with the switch off the wire is text', off.bufs.length === 0 && typeof (JSON.parse(off.json) as Rep).envDraw.pic[0].data === 'string');
bulkFeed.on = true;
const stale = bulkCall({} as BulkHost, live);
check('a module with no sink answers text', stale.bufs.length === 0 && typeof (JSON.parse(stale.json) as Rep).envDraw.pic[0].data === 'string');

// ---- the buffer hides from a walk, and goes back to text on request ------
check('a walk over the spec does not meet the pixels', Object.keys(bPic.bytes!).length === 0 && JSON.stringify(bPic).length < 300, String(JSON.stringify(bPic).length));
check('a spread keeps the buffer', ({ ...bPic }).bytes === bPic.bytes);
const back = bulkText(bPic);
check('`bulkText` gives the text wire\'s spec', back.data === tPic.data && back.bytes === undefined && back.bin === undefined && bPic.bytes instanceof BulkBytes);
check('`bulkText` leaves a text spec alone', bulkText(tPic) === tPic);

// ---- a game frame ----------------------------------------------------
const GAME = `
let px = [0x204080]
while px.len() < 1024 { px = px + px }
let t = 0
while !game::quitting() {
    px[0] = t
    game::draw([Img::Raster { x = 0.0px, y = 0.0px, w = 64.0px, h = 64.0px, cols = 32, pixels = px }]);
    t += 1
    game::yield_frame();
}
`;
host.gameStartAt(7, GAME, undefined);
const input = JSON.stringify({ dt: '16.7ms', held: [] });
const frame = (viaFeed: boolean) => {
    const r = viaFeed ? bulkCall(h, () => host.gameFrameAt(7, input, undefined)) : { json: host.gameFrameAt(7, input, undefined), bufs: [] };
    return (bulkParse<{ prims: Spec[]; error?: string }>(r).prims ?? []).find((p) => p.kind === 'image')!;
};
const f0 = frame(true), f1 = frame(false), f2 = frame(true);
check('a game frame\'s raster is a buffer on the feed', f0.bytes instanceof BulkBytes && f0.bytes.u8.length === 32 * 32 * 4 && f0.data === undefined);
check('and base64 without it', typeof f1.data === 'string' && f1.bytes === undefined);
// pixel 0 is row 0, the bottom row: the last row of the bytes. Its blue is the frame count.
const blue0 = (b: Uint8Array) => b[31 * 32 * 4 + 2];
check('each frame has its own pixels', blue0(f0.bytes!.u8) === 0 && blue0(unb64(f1.data!)) === 1 && blue0(f2.bytes!.u8) === 2, `${blue0(f0.bytes!.u8)} ${blue0(unb64(f1.data!))} ${blue0(f2.bytes!.u8)}`);
check('an earlier frame keeps its buffer', blue0(f0.bytes!.u8) === 0);
host.gameStopAt(7);

console.log(failed ? `\n${failed} FAILED` : '\nall ok');
process.exit(failed ? 1 : 0);
