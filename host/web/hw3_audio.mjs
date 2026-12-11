// Render dumped hw3 (AVL) exam paths to .wav — the audibility test.
//   node hw3_audio.mjs /tmp/hw3-dump/hw3-ta.json /tmp/hw3-dump/hw3-gus.json [N.json ...] [outdir]
// More than two files: A/B zooms compare every file against the first.
//
// The dumps carry `ips` — the expanded op list per frame — so this
// skips path decoding entirely and uses the real Sonifier only as the
// ip → site → pitch oracle (the same lookup pathOut does). The WAV
// writer replicates the worklet's track voice sample for sample:
// `total` ops laid over `dur`, phase-continuous sine, 6ms edge fades.
//
// Real-time frames are 16.7ms — ~1400 ops is a chirp, not a melody.
// Each frame is stretched (default 1.5s) so op order is hearable; the
// single-frame zooms stretch further. Write WAVs to outdir (default
// /tmp/hw2-audio), print the frame-op/seg table alongside.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { join, basename } from 'node:path';
import { Sonifier } from './src/sonify.ts';

const STUDENT = new Set([
    'put', 'rip', 'leftmost', 'walk_in', 'walk_pre', 'walk_post',
    'into_in', 'into_pre', 'into_post', 'hn', 'hh', 'fix', 'rebalance',
    'rot_left', 'rot_right', 'get_h',
]);
// siteMult(ord) from sonify.ts: five pentatonic degrees per octave —
// [0,3,5,7,10, 12,15,17,19,22, 24,...], distinct pitch per line.
const PENTA = [0, 3, 5, 7, 10];
const siteMult = (ord) => Math.pow(2, (PENTA[ord % 5] + 12 * Math.floor(ord / 5)) / 12);
const PATH_NEUTRAL = 55 * 0.75;
const SR = 44100;

function wav(samples, path) {
    const buf = Buffer.alloc(44 + samples.length * 2);
    buf.write('RIFF', 0); buf.writeUInt32LE(36 + samples.length * 2, 4);
    buf.write('WAVEfmt ', 8); buf.writeUInt32LE(16, 16);
    buf.writeUInt16LE(1, 20); buf.writeUInt16LE(1, 22);
    buf.writeUInt32LE(SR, 24); buf.writeUInt32LE(SR * 2, 28);
    buf.writeUInt16LE(2, 32); buf.writeUInt16LE(16, 34);
    buf.write('data', 36); buf.writeUInt32LE(samples.length * 2, 40);
    for (let i = 0; i < samples.length; i++)
        buf.writeInt16LE(Math.max(-32768, Math.min(32767, Math.round(samples[i] * 32767))), 44 + i * 2);
    writeFileSync(path, buf);
}

// samples = interleaved L,R pairs.
function writeStereo(samples, path) {
    const buf = Buffer.alloc(44 + samples.length * 2);
    buf.write('RIFF', 0); buf.writeUInt32LE(36 + samples.length * 2, 4);
    buf.write('WAVEfmt ', 8); buf.writeUInt32LE(16, 16);
    buf.writeUInt16LE(1, 20); buf.writeUInt16LE(2, 22);
    buf.writeUInt32LE(SR, 24); buf.writeUInt32LE(SR * 4, 28);
    buf.writeUInt16LE(4, 32); buf.writeUInt16LE(16, 34);
    buf.write('data', 36); buf.writeUInt32LE(samples.length * 2, 40);
    for (let i = 0; i < samples.length; i++)
        buf.writeInt16LE(Math.max(-32768, Math.min(32767, Math.round(samples[i] * 32767))), 44 + i * 2);
    writeFileSync(path, buf);
}

// Replicates the worklet's track voice: `total` ops over `dur` s, each
// seg's pitch held for its op count, phase-continuous, 6ms edge fades.
function render(segs, total, durSec) {
    const n = Math.round(durSec * SR);
    const out = new Float32Array(n);
    let ph = 0, si = 0, segEnd = segs[0]?.[1] ?? 0;
    for (let i = 0; i < n; i++) {
        const u = i / SR;
        const oi = Math.min(total - 1, Math.floor((u * total) / durSec));
        while (si + 1 < segs.length && oi >= segEnd) segEnd += segs[++si][1];
        const f = segs[si]?.[0] ?? 0;
        if (f > 0) {
            ph += (2 * Math.PI * f) / SR;
            out[i] += 0.16 * Math.min(1, Math.min(u, durSec - u) * 160) * Math.sin(ph);
        }
    }
    return out;
}

// ips → [freq, ops] runs — the emit() walk from pathOut, without the
// expansion step (dumps carry the already-expanded list). `norm`
// normalizes pitch to 220 × SITE_MULTS[ord] — cross-page A/Bs compare
// structure only, since fn pitches hash per-body and would differ
// everywhere otherwise.
function segsOf(son, ips, norm = false) {
    const segs = [];
    const cache = new Map();
    for (const ip of ips) {
        let s = cache.get(ip);
        if (s === undefined) { s = son.siteAt(ip); cache.set(ip, s); }
        const on = s !== null && son.inScope(s.fn) && !son.siteMuted(s);
        const f = s === null ? PATH_NEUTRAL
            : !on ? 0
            : norm ? 220 * siteMult(s.ord)
            : son.fns[s.fn].freq * siteMult(s.ord);
        const last = segs[segs.length - 1];
        if (last && last[0] === f) last[1]++;
        else segs.push([f, 1]);
    }
    return segs;
}

const argv = process.argv.slice(2);
const outdir = argv.at(-1).endsWith('.json') ? '/tmp/hw3-audio' : argv.pop();
mkdirSync(outdir, { recursive: true });
const docs = argv.map((f) => JSON.parse(readFileSync(f, 'utf8')));

for (const doc of docs) {
    const son = new Sonifier(doc.map);
    son.redepth();
    const names = doc.map.chunks.map((c) => c.name);
    const tag = doc.name.replace(/\W+/g, '-');

    // Per-frame structure table + the first frame whose shape differs
    // from the other's (compared after both render below).
    const rows = doc.frames.map((fr) => {
        const segs = segsOf(son, fr.ips);
        const freqs = new Set(segs.map((s) => s[0]).filter((f) => f > 0));
        return { i: fr.i, ops: fr.ips.length, segs, nSegs: segs.length, nFreqs: freqs.size, v: fr.v, fault: fr.fault };
    });
    doc._rows = rows;
    doc._son = son;
    doc._student = names.filter((n) => STUDENT.has(n) || STUDENT.has(n.split('::').pop()));
    console.log(`\n===== ${doc.name} — ${doc.outcome?.slice(0, 80)}`);
    for (const r of rows)
        if (r.ops > 0 || r.v || r.fault)
            console.log(` f${String(r.i).padStart(2)} ops=${String(r.ops).padStart(5)} segs=${String(r.nSegs).padStart(3)} freqs=${r.nFreqs} ${r.fault ? 'FAULT ' + String(r.fault).slice(0, 50) : ''}${r.v ? 'VERDICT' : ''}`);

    // Whole run, frames stretched to 1.5s with a 100ms gap — what the
    // ordered stream sounds like slowed ~90x.
    const run = [];
    for (const r of rows) {
        run.push(...render(r.segs, r.ops, 1.5), ...new Float32Array(Math.round(0.1 * SR)));
    }
    wav(run, join(outdir, `${tag}-run.wav`));

    // Student-scoped variant: scoped-out code is silence with duration.
    son.setScope(doc._student);
    const runS = [];
    for (const fr of doc.frames) {
        const segs = segsOf(son, fr.ips);
        runS.push(...render(segs, fr.ips.length, 1.5), ...new Float32Array(Math.round(0.1 * SR)));
    }
    wav(runS, join(outdir, `${tag}-run-student.wav`));
    son.setScope(null);
}

// Zoom on the first frame whose op count or seg structure diverges.
for (const B of docs.slice(1)) {
const A = docs[0];
let diff = -1;
for (let k = 0; k < Math.min(A._rows.length, B._rows.length); k++) {
    const a = A._rows[k], b = B._rows[k];
    if (a.ops !== b.ops || a.nSegs !== b.nSegs || a.nFreqs !== b.nFreqs) { diff = k; break; }
}
if (diff < 0) diff = A._rows.findIndex((r, k) => r.ops !== B._rows[k]?.ops);
console.log(`\nfirst structurally-different frame: ${diff < 0 ? 'none' : `f${A._rows[diff].i} (A: ${A._rows[diff].ops}ops/${A._rows[diff].nSegs}segs, B: ${B._rows[diff].ops}ops/${B._rows[diff].nSegs}segs)`}`);
if (diff >= 0) {
    for (const [doc] of [[A], [B]]) {
        const r = doc._rows[diff];
        wav(render(r.segs, r.ops, 5), join(outdir, `${doc.name.replace(/\W+/g, '-')}-f${r.i}-5s.wav`));
        // Neighbourhood too — ±2 frames so the difference has context.
        const ctx = [];
        for (let k = Math.max(0, diff - 2); k <= Math.min(doc._rows.length - 1, diff + 2); k++) {
            const rr = doc._rows[k];
            ctx.push(...render(rr.segs, rr.ops, 1.2), ...new Float32Array(Math.round(0.15 * SR)));
        }
        wav(ctx, join(outdir, `${doc.name.replace(/\W+/g, '-')}-around-f${r.i}.wav`));
    }
    // Stereo A/B: same frame, A left / B right. The harness drives
    // identical op counts, so any drift is the code — you hear it as
    // the channels separating.
    const ra = A._rows[diff], rb = B._rows[diff];
    const la = render(ra.segs, ra.ops, 5), lb = render(rb.segs, rb.ops, 5);
    const stereo = new Float32Array(Math.max(la.length, lb.length) * 2);
    for (let i = 0; i < la.length; i++) stereo[i * 2] = la[i];
    for (let i = 0; i < lb.length; i++) stereo[i * 2 + 1] = lb[i];
    writeStereo(stereo, join(outdir, `ab-${A.name.replace(/\W+/g,'-')}-vs-${B.name.replace(/\W+/g,'-')}-f${ra.i}-stereo.wav`));
    // Normalized A/B: both sides on one pitch ladder — only op-level
    // structure differs, so the drift IS the missing visit.
    const na = render(segsOf(A._son, A.frames[diff].ips, true), ra.ops, 5);
    const nb = render(segsOf(B._son, B.frames[diff].ips, true), rb.ops, 5);
    const nst = new Float32Array(Math.max(na.length, nb.length) * 2);
    for (let i = 0; i < na.length; i++) nst[i * 2] = na[i];
    for (let i = 0; i < nb.length; i++) nst[i * 2 + 1] = nb[i];
    writeStereo(nst, join(outdir, `ab-${A.name.replace(/\W+/g,'-')}-vs-${B.name.replace(/\W+/g,'-')}-f${ra.i}-stereo-normalized.wav`));
    }
}
console.log(`\nwavs in ${outdir}`);
