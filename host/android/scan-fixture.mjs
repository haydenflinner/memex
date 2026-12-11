#!/usr/bin/env node
// Make the synthetic camera frame used by the scan checks. Pure node, no
// image dependency: a dark table, one perspective white sheet, printed
// rows and two hand-coloured annotations. The emulator check reads it as
// a PNG; the web check (host/web/e2e/scan_web_try.js) plays it through
// Chrome's fake camera as a .y4m.
import { deflateSync } from 'node:zlib';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';

const W = 1280;
const H = 960;
const corners = [
    [270, 105],
    [1015, 164],
    [955, 845],
    [205, 760],
];

function crc32(buf) {
    let table = crc32.table;
    if (!table) {
        table = crc32.table = Array.from({ length: 256 }, (_, n) => {
            let c = n;
            for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
            return c >>> 0;
        });
    }
    let c = 0xffffffff;
    for (const b of buf) c = table[(c ^ b) & 255] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
    const t = Buffer.from(type, 'ascii');
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([t, data])));
    return Buffer.concat([len, t, data, crc]);
}

function writePng(path, w, h, rgb) {
    const rows = Buffer.alloc((w * 3 + 1) * h);
    for (let y = 0; y < h; y++) {
        const at = y * (w * 3 + 1);
        rows[at] = 0;
        rows.set(rgb.subarray(y * w * 3, (y + 1) * w * 3), at + 1);
    }
    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(w, 0);
    ihdr.writeUInt32BE(h, 4);
    ihdr[8] = 8;
    ihdr[9] = 2;
    const png = Buffer.concat([
        Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
        chunk('IHDR', ihdr),
        chunk('IDAT', deflateSync(rows, { level: 9 })),
        chunk('IEND', Buffer.alloc(0)),
    ]);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, png);
    return { path, bytes: png.length, width: w, height: h };
}

function inside(x, y, poly = corners) {
    let on = false;
    for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
        const [ax, ay] = poly[i];
        const [bx, by] = poly[j];
        if (ay > y !== by > y && x < ((bx - ax) * (y - ay)) / (by - ay) + ax) on = !on;
    }
    return on;
}

function lerp(a, b, t) {
    return a + (b - a) * t;
}

function uv(u, v) {
    const tx = lerp(corners[0][0], corners[1][0], u);
    const ty = lerp(corners[0][1], corners[1][1], u);
    const bx = lerp(corners[3][0], corners[2][0], u);
    const by = lerp(corners[3][1], corners[2][1], u);
    return [lerp(tx, bx, v), lerp(ty, by, v)];
}

function px(rgb, x, y, c) {
    x = Math.round(x);
    y = Math.round(y);
    if (x < 0 || y < 0 || x >= W || y >= H) return;
    const i = (y * W + x) * 3;
    rgb[i] = c[0];
    rgb[i + 1] = c[1];
    rgb[i + 2] = c[2];
}

function line(rgb, a, b, c, width = 2) {
    const n = Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) * 2);
    for (let i = 0; i <= n; i++) {
        const t = i / n;
        const x = lerp(a[0], b[0], t);
        const y = lerp(a[1], b[1], t);
        for (let dy = -width; dy <= width; dy++) for (let dx = -width; dx <= width; dx++) if (dx * dx + dy * dy <= width * width) px(rgb, x + dx, y + dy, c);
    }
}

/// The frame's pixels, RGB, row by row, and the sheet's true corners.
export function drawScanFixture() {
    const rgb = new Uint8Array(W * H * 3);
    for (let y = 0; y < H; y++) {
        for (let x = 0; x < W; x++) {
            const grain = ((x * 19 + y * 37 + ((x * y) % 23)) % 17) - 8;
            const v = 48 + Math.round((y / H) * 18) + grain;
            const i = (y * W + x) * 3;
            rgb[i] = v + 8;
            rgb[i + 1] = v;
            rgb[i + 2] = Math.max(0, v - 8);
        }
    }
    for (let y = 0; y < H; y++) {
        for (let x = 0; x < W; x++) {
            if (!inside(x + 0.5, y + 0.5)) continue;
            const shade = ((x * 7 + y * 11) % 9) - 4;
            px(rgb, x, y, [226 + shade, 222 + shade, 209 + shade]);
        }
    }
    // Print-like rows in the sheet's coordinate frame.
    for (let row = 0; row < 16; row++) {
        const v = 0.16 + row * 0.043;
        const inset = row % 4 === 0 ? 0.16 : 0.11;
        line(rgb, uv(inset, v), uv(0.86 - (row % 3) * 0.06, v), [38, 38, 38], row % 4 === 0 ? 2 : 1);
    }
    // Hand annotation after printing: the loop this scanner is for.
    line(rgb, uv(0.18, 0.5), uv(0.36, 0.43), [32, 76, 170], 3);
    line(rgb, uv(0.36, 0.43), uv(0.58, 0.55), [32, 76, 170], 3);
    line(rgb, uv(0.23, 0.68), uv(0.35, 0.75), [180, 34, 38], 3);
    line(rgb, uv(0.35, 0.75), uv(0.48, 0.68), [180, 34, 38], 3);
    // Slight edge shadow outside the sheet makes the bright contour honest.
    for (const [x, y] of corners) line(rgb, [x + 9, y + 10], [x + 28, y + 22], [20, 18, 16], 3);
    return { width: W, height: H, rgb, corners };
}

export function makeScanFixture(path) {
    const { rgb } = drawScanFixture();
    return { ...writePng(path, W, H, rgb), corners };
}

/// The same frame as a YUV4MPEG2 file, for Chrome's
/// `--use-file-for-fake-video-capture`. Chrome reads a camera's I420
/// frames as BT.601 limited range, so the colours go through that
/// matrix, with each chroma sample the mean of a 2×2 block (`C420jpeg`).
/// Chrome loops the file, so one frame is a still camera.
export function makeScanFixtureY4m(path, frames = 1) {
    const { rgb } = drawScanFixture();
    const yPlane = Buffer.alloc(W * H);
    const uPlane = Buffer.alloc((W / 2) * (H / 2));
    const vPlane = Buffer.alloc((W / 2) * (H / 2));
    for (let i = 0; i < W * H; i++) {
        const r = rgb[i * 3], g = rgb[i * 3 + 1], b = rgb[i * 3 + 2];
        yPlane[i] = Math.round(16 + (65.481 * r + 128.553 * g + 24.966 * b) / 255);
    }
    for (let y = 0; y < H / 2; y++) {
        for (let x = 0; x < W / 2; x++) {
            let cb = 0;
            let cr = 0;
            for (const [dx, dy] of [[0, 0], [1, 0], [0, 1], [1, 1]]) {
                const i = (y * 2 + dy) * W + x * 2 + dx;
                const r = rgb[i * 3], g = rgb[i * 3 + 1], b = rgb[i * 3 + 2];
                cb += 128 + (-37.797 * r - 74.203 * g + 112 * b) / 255;
                cr += 128 + (112 * r - 93.786 * g - 18.214 * b) / 255;
            }
            uPlane[y * (W / 2) + x] = Math.round(cb / 4);
            vPlane[y * (W / 2) + x] = Math.round(cr / 4);
        }
    }
    const frame = Buffer.concat([Buffer.from('FRAME\n', 'ascii'), yPlane, uPlane, vPlane]);
    const y4m = Buffer.concat([Buffer.from(`YUV4MPEG2 W${W} H${H} F30:1 Ip A1:1 C420jpeg\n`, 'ascii'), ...Array(frames).fill(frame)]);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, y4m);
    return { path, bytes: y4m.length, width: W, height: H, corners };
}

if (import.meta.url === `file://${process.argv[1]}`) {
    const out = process.argv[2] ?? new URL('./out/scan-fixture.png', import.meta.url).pathname;
    console.log(JSON.stringify(makeScanFixture(out)));
}
