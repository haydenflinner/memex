// node test/voice.test.ts. The voice jitter buffer (voice-worklet.js
// `Jitter`) against a simulated network: a fake codec stamps each frame
// with its seq so playback order is checkable, a sender emits a packet
// every 20 ms on its own clock, and the network adds jitter, loss,
// stalls and drift. Time advances one 128-sample render quantum at a
// time, as the AudioWorklet calls it.
import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
// @ts-expect-error. Plain-JS worklet module
import { Jitter, WasmDecoder, FRAME, FRAME_MS, END, PREROLL } from '../src/voice-worklet.js';
import { VoiceGate, HOLD_FRAMES, PTT_TAIL, applyGain, gainDb, clampGain, levelDb, meterPos, SENS_MIN, SENS_MAX } from '../src/voicegate.ts';

const QUANTUM = 128;
const Q_MS = (QUANTUM / 48000) * 1000;

/// Frames carry their seq in every sample: 1000 + seq, or (1000 + seq) /
/// 1e7 for every tenth. The quiet frames between words that drops
/// prefer. Fades only shrink a sample, so anything below a stamp's range
/// is a blend, never misread as an earlier seq. PLC yields -1s, FEC
/// -(1000 + seq) of the packet whose FEC rebuilt the frame before it.
class FakeCodec {
    resets = 0;
    decode(bytes: Uint8Array | null, fec: boolean) {
        const f = new Float32Array(FRAME);
        if (!bytes) return f.fill(-1);
        const seq = new DataView(bytes.buffer, bytes.byteOffset).getUint32(0);
        if (fec) return f.fill(-(1000 + seq));
        return f.fill(seq % 10 === 9 ? (1000 + seq) / 1e7 : 1000 + seq);
    }
    reset() {
        this.resets++;
    }
}

const pkt = (seq: number) => {
    const b = new Uint8Array(4);
    new DataView(b.buffer).setUint32(0, seq);
    return b;
};

interface Net {
    /// Extra one-way delay for this packet, ms (≥ 0).
    delay?: (seq: number, sentAt: number) => number;
    lose?: (seq: number) => boolean;
    /// Sender clock rate vs receiver (1.005 = 0.5% fast).
    rate?: number;
    flags?: (seq: number) => number;
    /// Seqs actually sent (default: all).
    send?: (seq: number) => boolean;
}

/// Run `secs` of simulated call; returns per-quantum first-sample
/// values and the buffer.
function run(secs: number, net: Net = {}, jb = new Jitter(new FakeCodec())) {
    const arrivals: { at: number; seq: number }[] = [];
    const n = Math.floor((secs * 1000) / FRAME_MS);
    const rate = net.rate ?? 1;
    for (let seq = 0; seq < n; seq++) {
        if (net.send && !net.send(seq)) continue;
        if (net.lose?.(seq)) continue;
        const sentAt = (seq * FRAME_MS) / rate;
        arrivals.push({ at: sentAt + 30 + (net.delay?.(seq, sentAt) ?? 0), seq });
    }
    arrivals.sort((a, b) => a.at - b.at);
    const out = new Float32Array(QUANTUM);
    const played: number[] = [];
    const delays: number[] = [];
    let k = 0;
    for (let t = 0; t < secs * 1000 + 1000; t += Q_MS) {
        while (k < arrivals.length && arrivals[k].at <= t) {
            const a = arrivals[k++];
            jb.push(a.seq, net.flags?.(a.seq) ?? 0, pkt(a.seq), a.at);
        }
        jb.pull(out, t);
        played.push(out[0]);
        if (jb.mode === 'play') delays.push(jb.offAvg);
    }
    return { jb, played, delays };
}

/// Distinct real frames in play order (collapses the quanta each frame spans).
/// A sample's seq, or -1 when it's PLC/FEC/silence or a faded or
/// crossfaded blend (not an exact stamp).
const seqOf = (v: number) => {
    if (v >= 1000) return Number.isInteger(v) ? v - 1000 : -1;
    const q = v * 1e7;
    return q >= 1000 && q < 1e5 && Math.abs(q - Math.round(q)) < 1e-2 ? Math.round(q) - 1000 : -1;
};
const order = (played: number[]) => {
    const seqs: number[] = [];
    for (const v of played) {
        const s = seqOf(v);
        if (s >= 0 && seqs[seqs.length - 1] !== s) seqs.push(s);
    }
    return seqs;
};

/// Deterministic noise.
const rng = (seed: number) => () => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff);

test('a clean stream plays every frame in order, at low delay', () => {
    const { jb, played, delays } = run(5, { flags: (s) => (s === 249 ? END : 0) });
    const seqs = order(played);
    assert.equal(seqs.length, 250);
    assert.ok(seqs.every((s, i) => s === i), 'out of order');
    const st = jb.stats();
    assert.equal(st.plc + st.fec + st.expand + st.drop, 0, JSON.stringify(st));
    assert.ok(st.target <= 25, `target ${st.target}`);
    assert.ok(delays[delays.length - 1] <= st.target + 20, `delay ${delays[delays.length - 1]}`);
});

test('jitter raises the target to cover it, so nothing is concealed', () => {
    const r = rng(7);
    const { jb, played } = run(20, { delay: () => r() * 60 });
    const st = jb.stats();
    assert.ok(st.target >= 55 && st.target <= 90, `target ${st.target}`);
    // Only the warm-up (before the window has seen the spread) may
    // conceal; afterwards every frame is real.
    const seqs = order(played);
    assert.ok(seqs.length >= 990, `played ${seqs.length}`);
    assert.ok(st.plc + st.expand < 15, JSON.stringify(st));
});

test('a lost packet is rebuilt from the next one\'s FEC', () => {
    const { jb, played } = run(4, { lose: (s) => s % 25 === 10 });
    const st = jb.stats();
    assert.equal(st.fec, 8, JSON.stringify(st));
    assert.equal(st.plc, 0);
    // FEC frames sit exactly where the lost ones were.
    assert.ok(played.includes(-1011) && played.includes(-1036));
});

test('two in a row: PLC for the first, FEC for the second', () => {
    const { jb } = run(2, { lose: (s) => s === 40 || s === 41 });
    const st = jb.stats();
    assert.equal(st.plc, 1, JSON.stringify(st));
    assert.equal(st.fec, 1);
});

test('a stall conceals in place, then the burst plays and latency recovers', () => {
    // 300 ms network freeze at 2 s: everything sent during it lands at once.
    const { jb, played, delays } = run(10, {
        delay: (_s, at) => (at >= 2000 && at < 2300 ? 2300 - at : 0),
    });
    const st = jb.stats();
    assert.ok(st.expand >= 9, JSON.stringify(st)); // ~200 ms of PLC, then gave up
    const seqs = order(played);
    // Nothing skipped before the stall; after it, the buffer either played
    // the late frames or (past STALL_MAX) restarted, never reordered.
    const bad = seqs.findIndex((s, i) => i > 0 && s <= seqs[i - 1]);
    assert.equal(bad, -1, `reordered at ${bad}: ${seqs.slice(Math.max(0, bad - 5), bad + 5)}`);
    // Latency comes back down: the last second's playout delay is near target.
    const tail = delays.slice(-300);
    const worst = Math.max(...tail);
    assert.ok(worst < st.target + 45, `tail delay ${worst} vs target ${st.target}`);
});

test('a fast sender clock never builds unbounded latency', () => {
    // 0.5% fast. 300 ms of extra audio per minute.
    const { jb, delays } = run(60, { rate: 1.005 });
    const st = jb.stats();
    assert.ok(st.drop >= 8, JSON.stringify(st));
    const tail = delays.slice(-500);
    assert.ok(Math.max(...tail) < st.target + 45, `delay ${Math.max(...tail)} target ${st.target}`);
});

test('a slow sender clock is absorbed by concealment, not silence', () => {
    const { jb, played } = run(30, { rate: 0.995 });
    const st = jb.stats();
    assert.ok(st.expand > 0, JSON.stringify(st));
    // Silence quanta only before the first frame and after the last.
    const first = played.findIndex((v) => v !== 0);
    const last = played.length - 1 - [...played].reverse().findIndex((v) => v !== 0);
    const gaps = played.slice(first, last).filter((v) => v === 0).length;
    assert.equal(gaps, 0, `silent quanta mid-stream: ${gaps}`);
});

test('talk spurts: END goes idle, the next spurt resets the decoder', () => {
    const codec = new FakeCodec();
    // Talk 0–1 s (END on 49), silence, talk 2–3 s (END on 149).
    const { jb, played } = run(
        4,
        {
            send: (s) => s < 50 || (s >= 100 && s < 150),
            flags: (s) => (s === 49 || s === 149 ? END : 0),
        },
        new Jitter(codec),
    );
    const st = jb.stats();
    assert.equal(st.spurts, 2);
    assert.equal(st.plc + st.expand, 0, JSON.stringify(st));
    assert.equal(codec.resets, 2);
    assert.equal(jb.mode, 'idle');
    assert.deepEqual(order(played), [...Array(50).keys(), ...Array.from({ length: 50 }, (_, i) => 100 + i)]);
});

test('a late straggler after END does not start a new spurt', () => {
    const jb = new Jitter(new FakeCodec());
    run(2, { send: (s) => s < 50, flags: (s) => (s === 49 ? END : 0), delay: (s) => (s === 48 ? 900 : 0) }, jb);
    assert.equal(jb.stats().spurts, 1);
    assert.ok(jb.stats().late >= 1);
});

test('pre-roll packets play but are not timing samples', () => {
    const jb = new Jitter(new FakeCodec());
    // Spurt start: seqs 100–101 are pre-roll, sent 40 ms late with 102.
    run(3, {
        send: (s) => s >= 100,
        flags: (s) => (s < 102 ? PREROLL : 0),
        delay: (s) => (s < 102 ? (102 - s) * FRAME_MS : 0),
    }, jb);
    const st = jb.stats();
    assert.ok(st.jitter < 5, `pre-roll counted as jitter: ${st.jitter}`);
    assert.equal(st.frames + st.drop, 50, JSON.stringify(st));
});

test('a restarted sender (seq back near 0) resyncs instead of discarding', () => {
    const jb = new Jitter(new FakeCodec());
    const out = new Float32Array(QUANTUM);
    let t = 0;
    for (let s = 1000; s < 1050; s++) {
        jb.push(s, 0, pkt(s), t);
        for (let q = 0; q < 8; q++) jb.pull(out, (t += Q_MS));
    }
    const before = jb.stats().frames;
    for (let s = 0; s < 50; s++) {
        jb.push(s, 0, pkt(s), t);
        for (let q = 0; q < 8; q++) jb.pull(out, (t += Q_MS));
    }
    assert.ok(jb.stats().frames - before >= 40, JSON.stringify(jb.stats()));
});

// ----- the transmit gate -----

/// Drive a gate through (prob, dB) frames; returns open/closed per frame.
const drive = (g: VoiceGate, frames: [number, number][]) => frames.map(([p, db]) => g.decide(p, db));
const quiet = (n: number): [number, number][] => Array(n).fill([0.02, -70]);
const speech = (n: number): [number, number][] => Array(n).fill([0.95, -25]);

test('voice activation opens on speech and holds ~260 ms after it', () => {
    const g = new VoiceGate();
    const open = drive(g, [...quiet(50), ...speech(20), ...quiet(30)]);
    assert.ok(open.slice(0, 50).every((o) => !o), 'opened on silence');
    assert.ok(open.slice(50, 70).every(Boolean), 'closed mid-speech');
    const tail = open.slice(70).filter(Boolean).length;
    assert.equal(tail, HOLD_FRAMES - 1);
});

test('voice activation ignores a single click but opens on sustained loudness', () => {
    const g = new VoiceGate();
    drive(g, quiet(50));
    // A keyboard clack: loud, not speech, one frame.
    assert.ok(drive(g, [[0.05, -20], ...quiet(5)]).every((o) => !o));
    // Shouting/singing RNNoise underrates: loud for 3+ frames opens.
    assert.ok(drive(g, Array(5).fill([0.1, -18])).some(Boolean));
});

test('the noise floor rises with a loud room, so its hum never opens the gate', () => {
    const g = new VoiceGate();
    // A steady fan at -40 dBFS (not speech) for a minute.
    const open = drive(g, Array(3000).fill([0.05, -40]));
    assert.ok(open.slice(-2000).every((o) => !o), `floor ${g.floor}`);
    assert.ok(g.floor > -45);
});

test('push-to-talk: sends while held plus a short tail, nothing otherwise', () => {
    const g = new VoiceGate();
    g.mode = 'ptt';
    assert.ok(drive(g, speech(10)).every((o) => !o), 'speech without the key leaked');
    g.ptt = true;
    assert.ok(drive(g, quiet(10)).every(Boolean));
    g.ptt = false;
    const after = drive(g, quiet(20));
    assert.equal(after.filter(Boolean).length, PTT_TAIL - 1);
});

test('open mic always sends; mute never does', () => {
    const g = new VoiceGate();
    g.mode = 'open';
    assert.ok(drive(g, quiet(10)).every(Boolean));
    g.mode = 'mute';
    assert.ok(drive(g, speech(10)).every((o) => !o));
});

// r[verify app.voice.sensitivity]
test('a set input sensitivity opens on level alone, at the line the meter shows', () => {
    const g = new VoiceGate();
    g.threshold = -40;
    // Quiet speech under the line never opens, however speech-like.
    assert.ok(drive(g, Array(30).fill([0.99, -45])).every((o) => !o), 'opened under the threshold');
    // Exactly at the line opens on the first frame (no 3-frame run).
    assert.equal(drive(g, [[0.0, -40]])[0], true, 'did not open at the threshold');
    // Loud non-speech over the line opens too: the user set the line.
    const g2 = new VoiceGate();
    g2.threshold = -40;
    assert.equal(drive(g2, [[0.01, -30]])[0], true);
    // It holds HOLD_FRAMES past the last loud frame, then closes.
    const tail = drive(g2, Array(30).fill([0.99, -60]));
    assert.equal(tail.filter(Boolean).length, HOLD_FRAMES - 1);
});

test('a high threshold keeps a loud room out; a low one lets a quiet voice in', () => {
    const keyboard: [number, number][] = Array(200).fill([0.4, -35]);
    const hi = new VoiceGate();
    hi.threshold = -30;
    assert.ok(drive(hi, keyboard).every((o) => !o));
    const lo = new VoiceGate();
    lo.threshold = -70;
    assert.ok(drive(lo, Array(10).fill([0.1, -65])).every(Boolean));
});

// r[verify app.voice.sensitivity-auto]
test('automatic again (threshold null) is the adaptive gate', () => {
    const g = new VoiceGate();
    g.threshold = -80;
    assert.ok(drive(g, Array(5).fill([0.02, -70])).every(Boolean), 'manual -80 should open at -70');
    g.threshold = null;
    // The hold drains, then quiet non-speech stays shut as in automatic.
    const open = drive(g, Array(40).fill([0.02, -70]));
    assert.ok(open.slice(HOLD_FRAMES).every((o) => !o));
    assert.ok(drive(g, speech(5)).every(Boolean), 'speech should open automatic');
});

test('the threshold only matters in voice activation', () => {
    const g = new VoiceGate();
    g.threshold = 0;
    g.mode = 'open';
    assert.ok(drive(g, quiet(5)).every(Boolean));
    g.mode = 'ptt';
    g.ptt = true;
    assert.ok(drive(g, quiet(5)).every(Boolean));
    g.mode = 'mute';
    assert.ok(drive(g, Array(5).fill([1, -1])).every((o) => !o));
});

// r[verify app.voice.mic-gain]
test('mic volume scales samples, shifts the level by 20·log10(g), clips at full scale', () => {
    const tone = () => Float32Array.from({ length: 960 }, (_, i) => 0.25 * Math.sin((2 * Math.PI * 440 * i) / 48000));
    const base = levelDb(tone());
    for (const g of [0.5, 1.5, 2]) {
        const f = tone();
        assert.equal(applyGain(f, g), 0, `no clipping at ${g}`);
        assert.ok(Math.abs(levelDb(f) - base - gainDb(g)) < 0.01, `level at ${g}: ${levelDb(f) - base} vs ${gainDb(g)}`);
    }
    assert.ok(Math.abs(gainDb(2) - 6.0206) < 1e-3);
    assert.equal(gainDb(1), 0);
    assert.equal(gainDb(0), -Infinity);
    // 1 leaves the frame alone (the same samples, not a copy).
    const same = tone();
    applyGain(same, 1);
    assert.deepEqual(same, tone());
    // 0 is silence, below every threshold.
    const mute = tone();
    applyGain(mute, 0);
    assert.ok(mute.every((v) => v === 0) && levelDb(mute) <= -99);
    // A loud frame doubled clips at ±1 and counts the clipped samples.
    const loud = Float32Array.from([0.4, 0.6, -0.7, 0.1]);
    assert.equal(applyGain(loud, 2), 2);
    assert.deepEqual([...loud].map((v) => +v.toFixed(3)), [0.8, 1, -1, 0.2]);
    // Out of range clamps; NaN reads as 1.
    assert.equal(clampGain(5), 2);
    assert.equal(clampGain(-1), 0);
    assert.equal(clampGain(NaN), 1);
});

test('mic volume before the gate: a quiet mic turned up crosses the line', () => {
    const quietVoice = () => Float32Array.from({ length: 960 }, (_, i) => 0.006 * Math.sin((2 * Math.PI * 200 * i) / 48000));
    const g = new VoiceGate();
    g.threshold = -40;
    const f = quietVoice();
    assert.equal(g.decide(0.9, levelDb(f)), false, 'quiet mic should stay under -40');
    applyGain(f, 2);
    // About -47 dB, +6 dB at 200%: still under. A louder mic at 200% crosses.
    assert.equal(g.decide(0.9, levelDb(f)), false);
    const f2 = Float32Array.from({ length: 960 }, (_, i) => 0.012 * Math.sin((2 * Math.PI * 200 * i) / 48000));
    assert.equal(g.decide(0.9, levelDb(f2)), false, `${levelDb(f2)}`);
    applyGain(f2, 2);
    assert.equal(g.decide(0.9, levelDb(f2)), true, `${levelDb(f2)}`);
});

test('the meter maps the slider range onto 0..1', () => {
    assert.equal(meterPos(SENS_MIN), 0);
    assert.equal(meterPos(SENS_MAX), 1);
    assert.equal(meterPos(-40), 0.5);
    assert.equal(meterPos(-200), 0);
    assert.equal(meterPos(-Infinity), 0);
    assert.equal(meterPos(6), 1);
});

// ----- the real codec (host/voice wasm) through the jitter buffer -----

const WASM = new URL('../../voice/pkg/voice.wasm', import.meta.url);
test('libopus wasm: 10% loss with FEC planned plays back continuous speech', { skip: !existsSync(WASM) && 'npm run wasm:voice first' }, () => {
    const mod = new WebAssembly.Module(readFileSync(WASM));
    const w = new WebAssembly.Instance(mod, {}).exports as any;
    const enc = w.voice_enc_new(32000, 9);
    w.voice_enc_tune(enc, 32000, 12, 1, 1);
    const voiced = (k: number) =>
        Float32Array.from({ length: FRAME }, (_, i) => {
            const t = (k * FRAME + i) / 48000;
            let v = 0;
            for (let h = 1; h < 12; h++) v += Math.exp(-Math.pow((140 * h - 700) / 300, 2)) * Math.sin(2 * Math.PI * 140 * h * t);
            return 0.2 * v * (0.5 + 0.5 * Math.abs(Math.sin(2 * Math.PI * 4 * t)));
        });
    const pkts: Uint8Array[] = [];
    for (let k = 0; k < 250; k++) {
        new Float32Array(w.memory.buffer, w.voice_enc_pcm(enc), FRAME).set(voiced(k));
        const n = w.voice_enc_encode(enc);
        assert.ok(n > 0);
        pkts.push(new Uint8Array(w.memory.buffer, w.voice_enc_out(enc), n).slice());
    }
    const jb = new Jitter(new WasmDecoder(w));
    const r = rng(3);
    const lost = new Set<number>();
    for (let s = 20; s < 250; s++) if (r() < 0.1) lost.add(s);
    const out = new Float32Array(QUANTUM);
    const audio: number[] = [];
    let k = 0;
    for (let t = 0; t < 6000; t += Q_MS) {
        while (k < 250 && k * FRAME_MS + 30 <= t) {
            if (!lost.has(k)) jb.push(k, 0, pkts[k], k * FRAME_MS + 30);
            k++;
        }
        jb.pull(out, t);
        for (const v of out) audio.push(v);
    }
    const st = jb.stats();
    assert.ok(audio.every(Number.isFinite), 'NaN in output');
    assert.ok(st.fec > lost.size / 3, `FEC rebuilt ${st.fec} of ${lost.size} lost: ${JSON.stringify(st)}`);
    assert.equal(st.fec + st.plc, lost.size);
    // Continuous: no 20 ms window of silence between first and last sound.
    const first = audio.findIndex((v) => Math.abs(v) > 1e-3);
    let worst = 0;
    for (let i = first; i + 960 < audio.length - 48000; i += 480) {
        let e = 0;
        for (let j = i; j < i + 960; j++) e += audio[j] * audio[j];
        if (Math.sqrt(e / 960) < 0.005) worst++;
    }
    assert.equal(worst, 0, 'silent holes mid-stream');
    w.voice_enc_free(enc);
});
