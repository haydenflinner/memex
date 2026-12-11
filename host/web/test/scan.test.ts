// node test/scan.test.ts — `scan` model-card directives (the photo
// set a MapAnything companion resolves), the `geo` line an image
// card carries, and exifGps reading a camera's own EXIF position
// and compass bearing — the prior a scan ships beside each geo.
// r[verify scan.directives]
// r[verify geo.line]
// r[verify geo.exif]
// r[verify scan.prior]
import { scanNames, scanUrl, scanMax, geoLine } from '../src/scankit.ts';
import { exifGps } from '../src/exifkit.ts';
import { mapanyScan } from '../src/mapanykit.ts';

let fails = 0;
const ok = (name: string, cond: boolean, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};

// ---- scan directives ----

const CARD = `yard-walk\nscan\nmodel glb blob:${'a'.repeat(64)}\n`;

ok('bare scan resolves to the whole page', scanNames(CARD)?.length === 0);
ok('named views parse', scanNames('x\nscan photo-1 photo-2\n')!.join(',') === 'photo-1,photo-2');
ok('no scan line → null', scanNames('x\nmodel glb blob:x\n') === null);
ok('scan-ish name line is not a directive… is', scanNames('scanset\nmodel glb blob:x\n') === null);
ok('scan-url parses', scanUrl('x\nscan\nscan-url http://192.168.1.40:8769\n') === 'http://192.168.1.40:8769');
ok('scan-url rejects non-http', scanUrl('x\nscan-url file:///etc/passwd\n') === null);
ok('no scan-url → null', scanUrl(CARD) === null);
ok('scan-max parses + clamps', scanMax('x\nscan-max 99999\n') === 2000 && scanMax('x\nscan-max 40\n') === 40);
ok('no scan-max → null', scanMax(CARD) === null);

// ---- geo line ----

ok('geo parses lat lon', geoLine('x\ngeo 39.5 -82.98\n')?.lat === 39.5 && geoLine('x\ngeo 39.5 -82.98\n')?.lon === -82.98);
ok('geo parses alt', geoLine('x\ngeo 39.5 -82.98 250\n')?.alt === 250);
ok('geo range-checks', geoLine('x\ngeo 95 0\n') === null && geoLine('x\ngeo 0 200\n') === null);
ok('no geo line → null', geoLine(CARD) === null);

// ---- exifGps ----

/// Build a minimal JPEG carrying an EXIF GPS IFD. Little-endian TIFF,
/// IFD0 → GPS pointer → lat/lon/alt rationals.
function jpegWithGps(
    latDms: number[],
    latRef: string,
    lonDms: number[],
    lonRef: string,
    alt?: number,
    dir?: number,
): Uint8Array {
    // GPS IFD entries after IFD0: 8 (ifd0 off) + 2 + 1*12 + 4 = 26.
    const GPS_IFD = 26;
    const nTags = 4 + (alt !== undefined ? 2 : 0) + (dir !== undefined ? 2 : 0);
    const RAT = 2 + nTags * 12 + 4 + GPS_IFD; // rationals live after the GPS IFD
    const b: number[] = [];
    const u16 = (v: number) => b.push(v & 0xff, (v >> 8) & 0xff);
    const u32 = (v: number) => b.push(v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff, (v >> 24) & 0xff);
    const ascii2 = (s: string) => b.push(s.charCodeAt(0), 0, 0, 0);
    // TIFF header
    b.push(0x49, 0x49); // II
    u16(42);
    u32(8);
    // IFD0: one entry, the GPS pointer
    u16(1);
    u16(0x8825); u16(4); u32(1); u32(GPS_IFD);
    u32(0); // next ifd
    // GPS IFD
    u16(nTags);
    const rat = (tag: number, count: number, off: number) => { u16(tag); u16(5); u32(count); u32(off); };
    u16(1); u16(2); u32(2); ascii2(latRef);
    rat(2, 3, RAT);
    u16(3); u16(2); u32(2); ascii2(lonRef);
    rat(4, 3, RAT + 24);
    let off = RAT + 48;
    if (alt !== undefined) {
        u16(5); u16(1); u32(1); u32(0); // alt ref: byte, above sea
        rat(6, 1, off);
        off += 8;
    }
    if (dir !== undefined) {
        u16(16); u16(2); u32(2); ascii2('T'); // dir ref: true north
        rat(17, 1, off);
        off += 8;
    }
    u32(0);
    for (const v of [...latDms, ...lonDms]) { u32(v); u32(1); }
    if (alt !== undefined) { u32(alt); u32(1); }
    if (dir !== undefined) { u32(Math.round(dir * 100)); u32(100); }
    // wrap in JPEG SOI + APP1
    const app1 = new Uint8Array(6 + b.length);
    app1.set([0x45, 0x78, 0x69, 0x66, 0, 0], 0);
    app1.set(b, 6);
    const jpg = new Uint8Array(2 + 4 + app1.length);
    jpg.set([0xff, 0xd8, 0xff, 0xe1, (app1.length + 2) >> 8, (app1.length + 2) & 0xff]);
    jpg.set(app1, 6);
    return jpg;
}

const jpg = jpegWithGps([39, 30, 0], 'N', [82, 59, 0], 'W', 250);
const g = exifGps(jpg);
ok('exif lat/lon decode', g !== null && Math.abs(g.lat - 39.5) < 1e-6 && Math.abs(g.lon - -(82 + 59 / 60)) < 1e-6, JSON.stringify(g));
ok('exif alt decode', g?.alt === 250);
const sw = exifGps(jpegWithGps([33, 0, 0], 'S', [70, 0, 0], 'W'));
ok('S/W refs negate', sw?.lat === -33 && sw?.lon === -70, JSON.stringify(sw));
const dd = exifGps(jpegWithGps([20, 52, 0], 'N', [105, 26, 0], 'W', undefined, 243.5));
ok('exif dir decode', dd?.dir === 243.5, JSON.stringify(dd));
ok('no dir tag → no dir', g?.dir === undefined && sw?.dir === undefined);
ok('no-exif jpeg → null', exifGps(new Uint8Array([0xff, 0xd8, 0xff, 0xd9])) === null);
ok('png → null', exifGps(new Uint8Array([0x89, 0x50, 0x4e, 0x47])) === null);

// ---- scan wire ----

/// Capture the POSTed body — geos marshal [lat, lon, alt|null, dir?].
{
    let posted: { geos?: unknown[] } = {};
    const real = globalThis.fetch;
    globalThis.fetch = ((_url: string, init: { body?: string }) => {
        posted = JSON.parse(init.body ?? '{}');
        return Promise.resolve(new Response('{"ok":true,"job":"j_t"}', { status: 200 }));
    }) as typeof fetch;
    const tiny = new Uint8Array([0xff, 0xd8, 0xff, 0xd9]);
    const r = await mapanyScan('http://127.0.0.1:9', {
        images: [tiny, tiny, tiny],
        geos: [
            { lat: 20.87, lon: -105.44, alt: 31, dir: 90 },
            { lat: 20.871, lon: -105.441, dir: 270 },
            null,
        ],
    });
    globalThis.fetch = real;
    const rows = posted.geos as ((number | null)[] | null)[];
    ok('scan posts ok', r.ok === true && r.job === 'j_t', JSON.stringify(r));
    ok('wire row keeps all four', JSON.stringify(rows?.[0]) === '[20.87,-105.44,31,90]', JSON.stringify(rows?.[0]));
    ok('null alt slot frees dir', JSON.stringify(rows?.[1]) === '[20.871,-105.441,null,270]', JSON.stringify(rows?.[1]));
    ok('geo-less view stays null', rows?.[2] === null && rows?.length === 3, JSON.stringify(rows));
}

process.exit(fails ? 1 : 0);
