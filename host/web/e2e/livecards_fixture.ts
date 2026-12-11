// Synthetic camera clip for the live-cards e2e. It is honest fixture
// imagery, not a claim about a physical printer: the exact printed fiducial
// matrices and card geometry are rasterized, then perspectivized, compressed
// through a flip, lit unevenly, and noise-added before the Y4M camera round
// trip. Chrome's fake camera plays the file through the real getUserMedia
// pipeline.
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { CARD_H_IN, CARD_W_IN, MARKER_SIZE_IN, MARKER_X_IN, MARKER_TOP_Y_IN, MARKER_BOTTOM_Y_IN, markerId, markerMatrix } from '../src/livecards.ts';

export const LIVE_W = 640;
export const LIVE_H = 360;
const FPS = 30;
const FRAMES = 150;
const SCALE = 85; // fixture px per card inch
const CW = Math.round(CARD_W_IN * SCALE);
const CH = Math.round(CARD_H_IN * SCALE);

const FONT: Record<string, string[]> = {
    B: ['11110', '10001', '10001', '11110', '10001', '10001', '11110'],
    I: ['11111', '00100', '00100', '00100', '00100', '00100', '11111'],
    G: ['01110', '10001', '10000', '10111', '10001', '10001', '01110'],
    A: ['01110', '10001', '10001', '11111', '10001', '10001', '10001'],
    N: ['10001', '11001', '10101', '10011', '10001', '10001', '10001'],
    S: ['01111', '10000', '10000', '01110', '00001', '00001', '11110'],
    W: ['10001', '10001', '10001', '10101', '10101', '11011', '10001'],
    E: ['11111', '10000', '10000', '11110', '10000', '10000', '11111'],
    R: ['11110', '10001', '10001', '11110', '10100', '10010', '10001'],
    D: ['11110', '10001', '10001', '10001', '10001', '10001', '11110'],
};

function put(img: Uint8Array, w: number, x: number, y: number, c: number[]) {
    x = Math.round(x);
    y = Math.round(y);
    if (x < 0 || y < 0 || x >= w) return;
    const h = img.length / (w * 3);
    if (y >= h) return;
    const i = (y * w + x) * 3;
    img[i] = c[0];
    img[i + 1] = c[1];
    img[i + 2] = c[2];
}

function rect(img: Uint8Array, w: number, x: number, y: number, rw: number, rh: number, c: number[]) {
    for (let yy = Math.max(0, Math.floor(y)); yy < y + rh; yy++) for (let xx = Math.max(0, Math.floor(x)); xx < x + rw; xx++) put(img, w, xx, yy, c);
}

function text(img: Uint8Array, w: number, s: string, x: number, y: number, cell: number, c: number[]) {
    let xx = x;
    for (const ch of s.toUpperCase()) {
        if (ch === ' ') {
            xx += cell * 4;
            continue;
        }
        const rows = FONT[ch];
        if (!rows) continue;
        for (let yy = 0; yy < 7; yy++) for (let col = 0; col < 5; col++) if (rows[yy][col] === '1') rect(img, w, xx + col * cell, y + yy * cell, cell, cell, c);
        xx += cell * 6;
    }
}

function drawMarker(img: Uint8Array, id: number, xIn: number, yIn: number) {
    const mat = markerMatrix(id);
    const cell = (MARKER_SIZE_IN * SCALE) / 7;
    const x0 = xIn * SCALE;
    const y0 = yIn * SCALE;
    // white quiet zone, then the matrix; black is matrix zero
    rect(img, CW, x0 - cell, y0 - cell, MARKER_SIZE_IN * SCALE + cell * 2, MARKER_SIZE_IN * SCALE + cell * 2, [255, 255, 255]);
    rect(img, CW, x0, y0, MARKER_SIZE_IN * SCALE, MARKER_SIZE_IN * SCALE, [5, 5, 5]);
    for (let y = 0; y < 7; y++) for (let x = 0; x < 7; x++) if (mat[y][x]) rect(img, CW, x0 + x * cell, y0 + y * cell, Math.ceil(cell), Math.ceil(cell), [255, 255, 255]);
}

function drawCard(face: 'front' | 'back'): Uint8Array {
    const img = new Uint8Array(CW * CH * 3);
    rect(img, CW, 0, 0, CW, CH, [252, 251, 246]);
    // blue rule
    for (let k = 0; k < 3; k++) {
        rect(img, CW, k, k, CW - 2 * k, 1, [49, 95, 168]);
        rect(img, CW, k, CH - 1 - k, CW - 2 * k, 1, [49, 95, 168]);
        rect(img, CW, k, k, 1, CH - 2 * k, [49, 95, 168]);
        rect(img, CW, CW - 1 - k, k, 1, CH - 2 * k, [49, 95, 168]);
    }
    const rank = 4;
    drawMarker(img, markerId(rank, face, 'top'), MARKER_X_IN, MARKER_TOP_Y_IN);
    drawMarker(img, markerId(rank, face, 'bottom'), MARKER_X_IN, MARKER_BOTTOM_Y_IN);
    if (face === 'front') {
        text(img, CW, 'BIG', 42, 38, 7, [30, 32, 35]);
        rect(img, CW, 35, 93, 112, 2, [35, 35, 35]);
    } else {
        text(img, CW, 'ANSWER', 27, 28, 3, [105, 110, 116]);
        text(img, CW, 'BIG', 47, 55, 5, [30, 32, 35]);
    }
    return img;
}

const FRONT = drawCard('front');
const BACK = drawCard('back');

export function renderLiveFixtureFrame(n: number): Uint8Array {
    const out = new Uint8Array(LIVE_W * LIVE_H * 3);
    // warm tabletop with grain and a light falloff
    for (let y = 0; y < LIVE_H; y++) for (let x = 0; x < LIVE_W; x++) {
        const grain = ((x * 19 + y * 37 + n * 5 + ((x * y) % 23)) % 13) - 6;
        const v = 78 + Math.round((y / LIVE_H) * 18) + grain;
        const i = (y * LIVE_W + x) * 3;
        out[i] = v + 8;
        out[i + 1] = v + 2;
        out[i + 2] = Math.max(0, v - 10);
    }

    let phase: 'front-hold' | 'turning-out' | 'back-hold' | 'turning-in' = 'front-hold';
    let t = 0;
    if (n < 36) phase = 'front-hold';
    else if (n < 52) {
        phase = 'turning-out';
        t = (n - 36) / 15;
    } else if (n < 102) phase = 'back-hold';
    else if (n < 118) {
        phase = 'turning-in';
        t = (n - 102) / 15;
    } else phase = 'front-hold';
    const turning = phase === 'turning-out' || phase === 'turning-in';
    const face = phase === 'back-hold' || (phase === 'turning-out' && t >= 0.5) || (phase === 'turning-in' && t < 0.5) ? 'back' : 'front';
    const squeeze = turning ? Math.max(0.035, Math.abs(Math.cos(t * Math.PI))) : 1;
    const cx = 292 + Math.sin(n / 18) * 4;
    const cy = 181 + Math.cos(n / 23) * 2;
    const angle = (-5 + Math.sin(n / 31) * 1.5) * (Math.PI / 180);
    const src = face === 'front' ? FRONT : BACK;

    // Inverse affine sample the card. During the turn the horizontal scale
    // collapses through zero, so neither face is readable edge-on.
    const ca = Math.cos(angle);
    const sa = Math.sin(angle);
    const halfW = (CW * squeeze) / 2;
    const halfH = CH / 2;
    const boundW = Math.ceil(Math.abs(ca) * halfW + Math.abs(sa) * halfH) + 2;
    const boundH = Math.ceil(Math.abs(sa) * halfW + Math.abs(ca) * halfH) + 2;
    for (let y = Math.floor(cy - boundH); y <= cy + boundH; y++) {
        for (let x = Math.floor(cx - boundW); x <= cx + boundW; x++) {
            const dx = x - cx;
            const dy = y - cy;
            const lx = (ca * dx + sa * dy) / squeeze;
            const ly = -sa * dx + ca * dy;
            const fx = lx + CW / 2;
            const fy = ly + CH / 2;
            if (fx < 0 || fy < 0 || fx >= CW - 1 || fy >= CH - 1) continue;
            // Bilinear sampling is the camera's optical smoothing; nearest
            // pixels would invent stairstep artifacts no lens produces.
            const x0 = Math.floor(fx), y0 = Math.floor(fy);
            const ax = fx - x0, ay = fy - y0;
            const di = (y * LIVE_W + x) * 3;
            if (di < 0 || di >= out.length) continue;
            const shade = 1 - (fx / CW) * 0.045 - (fy / CH) * 0.025;
            for (let ch = 0; ch < 3; ch++) {
                const i00 = (y0 * CW + x0) * 3 + ch;
                const i10 = (y0 * CW + x0 + 1) * 3 + ch;
                const i01 = ((y0 + 1) * CW + x0) * 3 + ch;
                const i11 = ((y0 + 1) * CW + x0 + 1) * 3 + ch;
                const v = (src[i00] * (1 - ax) + src[i10] * ax) * (1 - ay) + (src[i01] * (1 - ax) + src[i11] * ax) * ay;
                out[di + ch] = Math.max(0, Math.min(255, v * shade));
            }
        }
    }
    // soft contact shadow to the lower right, painted after for a imperfect edge
    for (let k = 0; k < 4; k++) rect(out, LIVE_W, cx - halfW + 8 + k, cy + halfH - 2 + k, halfW * 2 - 8, 1, [28, 25, 22]);
    return out;
}

function yuvFrame(rgb: Uint8Array) {
    const yPlane = Buffer.alloc(LIVE_W * LIVE_H);
    const uPlane = Buffer.alloc((LIVE_W / 2) * (LIVE_H / 2));
    const vPlane = Buffer.alloc((LIVE_W / 2) * (LIVE_H / 2));
    for (let i = 0; i < LIVE_W * LIVE_H; i++) {
        const r = rgb[i * 3], g = rgb[i * 3 + 1], b = rgb[i * 3 + 2];
        yPlane[i] = Math.round(16 + (65.481 * r + 128.553 * g + 24.966 * b) / 255);
    }
    for (let y = 0; y < LIVE_H / 2; y++) for (let x = 0; x < LIVE_W / 2; x++) {
        let cb = 0, cr = 0;
        for (const [dx, dy] of [[0, 0], [1, 0], [0, 1], [1, 1]]) {
            const i = (y * 2 + dy) * LIVE_W + x * 2 + dx;
            const r = rgb[i * 3], g = rgb[i * 3 + 1], b = rgb[i * 3 + 2];
            cb += 128 + (-37.797 * r - 74.203 * g + 112 * b) / 255;
            cr += 128 + (112 * r - 93.786 * g - 18.214 * b) / 255;
        }
        uPlane[y * (LIVE_W / 2) + x] = Math.round(cb / 4);
        vPlane[y * (LIVE_W / 2) + x] = Math.round(cr / 4);
    }
    return Buffer.concat([Buffer.from('FRAME\n', 'ascii'), yPlane, uPlane, vPlane]);
}

export function makeLiveCardsY4m(path: string) {
    const frames: Buffer[] = [];
    for (let n = 0; n < FRAMES; n++) frames.push(yuvFrame(renderLiveFixtureFrame(n)));
    const y4m = Buffer.concat([Buffer.from(`YUV4MPEG2 W${LIVE_W} H${LIVE_H} F${FPS}:1 Ip A1:1 C420jpeg\n`, 'ascii'), ...frames]);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, y4m);
    return { path, bytes: y4m.length, width: LIVE_W, height: LIVE_H, frames: FRAMES, fps: FPS, rank: 4, word: 'big' };
}

if (import.meta.url === `file://${process.argv[1]}`) {
    console.log(JSON.stringify(makeLiveCardsY4m(process.argv[2] ?? '/tmp/livecards-fixture.y4m')));
}
