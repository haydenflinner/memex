// Draw camera frames of printed tags for tests: a tag is laid on a grey
// table through a homography, with supersampling, blur, noise and a lamp to
// one side. `checks/tagdetect.test.lina` reads these frames back.
import { tagCellWhite, squareToQuad, type Pt } from '../src/tagdetect.ts';

// a small repeatable random source, so a failure repeats
let seed = 12345;
export const reseed = (n: number) => {
    seed = n >>> 0;
};
export const rnd = () => {
    seed = (seed * 1664525 + 1013904223) >>> 0;
    return seed / 4294967296;
};

export type Placed = { id: number; quad: [Pt, Pt, Pt, Pt] };

/// The grey value of the paper at tag cell coordinates (u, v), where the
/// black square is 0..8 and one white cell of quiet zone lies around it.
/// null outside the paper.
function tagInk(id: number, u: number, v: number): number | null {
    if (u < -1.5 || v < -1.5 || u > 9.5 || v > 9.5) return null;
    if (u < 0 || v < 0 || u >= 8 || v >= 8) return 232;
    const c = Math.floor(u),
        r = Math.floor(v);
    if (c === 0 || r === 0 || c === 7 || r === 7) return 28;
    return tagCellWhite(id, r - 1, c - 1) ? 232 : 28;
}

/// The inverse of a 3x3 homography.
function inv3(m: number[]): number[] {
    const [a, b, c, d, e, f, g, h, i] = m;
    const A = e * i - f * h,
        B = -(d * i - f * g),
        C = d * h - e * g;
    const det = a * A + b * B + c * C;
    return [A / det, (c * h - b * i) / det, (b * f - c * e) / det, B / det, (a * i - c * g) / det, (c * d - a * f) / det, C / det, (b * g - a * h) / det, (a * e - b * d) / det];
}

export function render(w: number, h: number, tags: Placed[], opts: { blur?: number; noise?: number; shade?: number } = {}): Uint8Array {
    const img = new Float32Array(w * h);
    const invs = tags.map((t) => inv3(squareToQuad(t.quad)));
    const SS = 4;
    for (let y = 0; y < h; y++)
        for (let x = 0; x < w; x++) {
            let sum = 0;
            for (let sy = 0; sy < SS; sy++)
                for (let sx = 0; sx < SS; sx++) {
                    const px = x - 0.5 + (sx + 0.5) / SS,
                        py = y - 0.5 + (sy + 0.5) / SS;
                    let v = 120; // the table
                    for (let k = 0; k < tags.length; k++) {
                        const m = invs[k];
                        const d = m[6] * px + m[7] * py + m[8];
                        const u = ((m[0] * px + m[1] * py + m[2]) / d) * 8,
                            vv = ((m[3] * px + m[4] * py + m[5]) / d) * 8;
                        const ink = tagInk(tags[k].id, u, vv);
                        if (ink !== null) v = ink;
                    }
                    sum += v;
                }
            img[y * w + x] = sum / (SS * SS);
        }
    // a lamp to one side: the light slopes across the frame
    if (opts.shade) for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) img[y * w + x] *= 1 - opts.shade * (x / w);
    // box blur, `blur` passes of 3x3: defocus
    for (let pass = 0; pass < (opts.blur ?? 0); pass++) {
        const src = img.slice();
        for (let y = 1; y < h - 1; y++)
            for (let x = 1; x < w - 1; x++) {
                let s = 0;
                for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) s += src[(y + dy) * w + x + dx];
                img[y * w + x] = s / 9;
            }
    }
    const out = new Uint8Array(w * h);
    const n = opts.noise ?? 0;
    for (let i = 0; i < out.length; i++) out[i] = Math.max(0, Math.min(255, Math.round(img[i] + (rnd() + rnd() + rnd() - 1.5) * 2 * n)));
    return out;
}

/// A square tag of `side` px at (`cx`, `cy`), turned `deg` clockwise and
/// leaned so the far edge is `lean` times the near one.
export function place(id: number, cx: number, cy: number, side: number, deg: number, lean = 1): Placed {
    const a = (deg * Math.PI) / 180;
    const hs = side / 2;
    const base: Pt[] = [
        { x: -hs * lean, y: -hs },
        { x: hs * lean, y: -hs },
        { x: hs, y: hs },
        { x: -hs, y: hs },
    ];
    const quad = base.map((p) => ({ x: cx + p.x * Math.cos(a) - p.y * Math.sin(a), y: cy + p.x * Math.sin(a) + p.y * Math.cos(a) })) as [Pt, Pt, Pt, Pt];
    return { id, quad };
}
