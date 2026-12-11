// Voice audio-thread side (voice.ts drives it). Loaded by AudioWorklet
// via a same-origin `?url`, like grain-worklet.js; also imported by
// test/voice.test.ts for `Jitter`, which is pure and clock-injected.
//
// 'voice-tap'. Mic → 20 ms 48 kHz mono frames, posted to the encoder
//   worker over a MessagePort handed in on `port` ({port}).
// 'voice-rx'. One per remote speaker: packets in on `port`, decoded
//   audio out. Holds the peer's adaptive jitter buffer and libopus
//   decoder (host/voice wasm, compiled once on the main thread and passed
//   in processorOptions.module).
//
// Packet flags (call.ts datagram header byte 1):
//   END     last packet of a talk spurt. Play it, then go idle
//   PREROLL sent late on purpose (audio from just before the gate
//           opened), not a timing sample
export const FRAME = 960; // 20 ms @ 48 kHz
export const FRAME_MS = 20;
export const END = 2;
export const PREROLL = 4;

const QUANTUM = 128;
/// Transit samples kept for the jitter estimate (~3 s of packets).
const WINDOW = 150;
/// Floor/ceiling for the playout delay target, ms over minimum transit.
const TARGET_MIN = 20;
const TARGET_MAX = 400;
/// Headroom over the measured jitter. Covers port-message hops and
/// the 128-sample quantum the arrival clock ticks in.
const MARGIN = 10;
/// A stalled stream (missing frame, nothing newer queued) is concealed
/// this long before the buffer gives up and goes idle.
const STALL_MAX_MS = 200;
/// Playout running this far past target gets a frame dropped. In a
/// quiet frame, unless it's past DROP_ANY.
const DROP_OVER = 20;
const DROP_ANY = 120;
const QUIET = 0.01; // -40 dBFS
/// Sequence jumps past this (either way) mean a restarted or rejoined
/// sender. Start over rather than wait or discard.
const RESYNC = 250;
const XFADE = 96;

const rms = (a, n = a.length) => {
    let s = 0;
    for (let i = 0; i < n; i++) s += a[i] * a[i];
    return Math.sqrt(s / Math.max(1, n));
};

/// One speaker's jitter buffer. `codec` decodes into a Float32Array:
///   decode(bytes | null, fec). Null conceals a lost frame (PLC); fec
///   rebuilds the frame *before* `bytes` from its in-band FEC.
///   reset(). Forget stream state.
/// Times are milliseconds on any monotonic clock (the worklet's
/// currentTime, a test's simulated one). Only differences matter.
export class Jitter {
    constructor(codec) {
        this.codec = codec;
        this.pkts = new Map(); // seq → { data, flags }
        this.mode = 'idle'; // idle → wait → play → idle
        this.next = 0;
        this.maxSeq = -1;
        /// Last seq played before going idle, stragglers from an ended
        /// spurt are late, not a new spurt.
        this.lastSeq = -1;
        this.startAt = 0;
        this.pcm = new Float32Array(FRAME * 2);
        this.pcmLen = 0;
        this.pcmPos = 0;
        this.trans = new Float64Array(WINDOW);
        this.transN = 0;
        this.sinceEstimate = 0;
        this.base = Infinity; // min transit in the window
        this.jitter = 0;
        this.target = 40;
        this.offAvg = 0; // smoothed playout delay over base
        this.stall = 0;
        this.sinceDrop = 0;
        this.level = 0; // EMA of decoded rms, for talking
        this.lastReal = -1e9; // time of the last real (not concealed) frame
        this.c = { frames: 0, plc: 0, fec: 0, late: 0, expand: 0, drop: 0, spurts: 0 };
    }

    push(seq, flags, data, now) {
        if (this.mode !== 'idle' && (seq + RESYNC < this.next || seq > this.next + RESYNC)) this.idle(true);
        if (this.mode === 'idle' && this.lastSeq >= 0 && seq + RESYNC < this.lastSeq) this.lastSeq = -1;
        if (!(flags & PREROLL)) this.sample(now - seq * FRAME_MS);
        if (this.mode === 'idle' ? seq <= this.lastSeq : seq < this.next) {
            this.c.late++;
            return;
        }
        if (this.pkts.size > RESYNC) this.pkts.delete(Math.min(...this.pkts.keys()));
        this.pkts.set(seq, { data, flags });
        if (seq > this.maxSeq) this.maxSeq = seq;
        if (this.mode === 'idle') {
            // A new spurt, play it `target` past the earliest this seq
            // could have arrived, or now if it came in later than that.
            this.mode = 'wait';
            this.next = seq;
            this.codec.reset();
            const due = Number.isFinite(this.base) ? seq * FRAME_MS + this.base + this.target : now + this.target;
            this.startAt = Math.min(Math.max(due, now), now + this.target);
            this.c.spurts++;
        } else if (this.mode === 'wait' && seq < this.next) {
            this.next = seq; // reordered head of the spurt
        }
    }

    /// Fill `out` (one render quantum) at time `now`.
    pull(out, now) {
        let i = 0;
        while (i < out.length) {
            if (this.pcmPos >= this.pcmLen) this.produce(now);
            const n = Math.min(out.length - i, this.pcmLen - this.pcmPos);
            out.set(this.pcm.subarray(this.pcmPos, this.pcmPos + n), i);
            this.pcmPos += n;
            i += n;
        }
    }

    /// Whether a talking indicator should show for this speaker.
    talking(now) {
        return this.mode === 'play' && now - this.lastReal < 300 && this.level > 0.003;
    }

    stats() {
        const lost = this.c.plc + this.c.fec;
        const heard = this.c.frames + lost;
        return {
            ...this.c,
            loss: heard ? lost / heard : 0,
            jitter: this.jitter,
            target: this.target,
            delay: Number.isFinite(this.offAvg) ? this.offAvg : 0,
            mode: this.mode,
        };
    }

    sample(d) {
        this.trans[this.transN % WINDOW] = d;
        this.transN++;
        if (d < this.base) this.base = d;
        if (++this.sinceEstimate >= 10 || this.transN <= 10) this.estimate();
    }

    /// Jitter = p95 − min of transit over the window; the target rises
    /// at once and decays over ~10 s.
    estimate() {
        this.sinceEstimate = 0;
        const n = Math.min(this.transN, WINDOW);
        const xs = Array.from(this.trans.subarray(0, n)).sort((a, b) => a - b);
        this.base = xs[0];
        this.jitter = xs[Math.min(n - 1, Math.floor(n * 0.95))] - xs[0];
        const want = Math.min(TARGET_MAX, Math.max(TARGET_MIN, this.jitter + MARGIN));
        this.target = want > this.target ? want : this.target + (want - this.target) * 0.05;
    }

    silence(n) {
        this.pcm.fill(0, 0, n);
        this.pcmLen = n;
        this.pcmPos = 0;
    }

    emit(frame, n) {
        this.pcm.set(frame.subarray(0, n), 0);
        this.pcmLen = n;
        this.pcmPos = 0;
    }

    idle(reset) {
        this.lastSeq = reset ? -1 : this.next - 1;
        this.mode = 'idle';
        this.pkts.clear();
        this.maxSeq = -1;
        this.stall = 0;
    }

    produce(now) {
        if (this.mode === 'wait' && now >= this.startAt) {
            this.mode = 'play';
            this.stall = 0;
            this.offAvg = Number.isFinite(this.base) ? now - this.next * FRAME_MS - this.base : this.target;
        }
        if (this.mode !== 'play') return this.silence(QUANTUM);
        const p = this.pkts.get(this.next);
        if (p) return this.play(p, now);
        if (this.maxSeq > this.next) {
            // Lost (something newer is here): rebuild from the next
            // packet's FEC when it has arrived, else conceal.
            const q = this.pkts.get(this.next + 1);
            const f = q ? this.codec.decode(q.data, true) : this.codec.decode(null, false);
            if (q) this.c.fec++;
            else this.c.plc++;
            this.next++;
            this.stall = 0;
            return f ? this.emit(f, FRAME) : this.silence(FRAME);
        }
        // Stalled, the packet is late, or the spurt ended with its END
        // lost. Conceal in place (next isn't consumed: a late packet
        // still plays) until it's clearly over.
        if ((this.stall + 1) * FRAME_MS > STALL_MAX_MS) {
            this.idle(false);
            return this.silence(QUANTUM);
        }
        this.stall++;
        this.c.expand++;
        const f = this.codec.decode(null, false);
        return f ? this.emit(f, FRAME) : this.silence(FRAME);
    }

    play(p, now) {
        this.pkts.delete(this.next);
        let f = this.codec.decode(p.data, false);
        if (!f) {
            this.next++;
            return this.silence(FRAME);
        }
        const n = Math.min(f.length, this.pcm.length);
        this.c.frames++;
        this.stall = 0;
        this.lastReal = now;
        this.sinceDrop++;
        const off = now - this.next * FRAME_MS - this.base;
        if (Number.isFinite(off)) this.offAvg += (off - this.offAvg) * 0.1;
        let level = rms(f, n);
        // Running late (a burst after a stall, clock drift, a pre-roll
        // head): skip this frame, crossfading into the one after.
        const over = this.offAvg - this.target;
        const q = this.pkts.get(this.next + 1);
        if (q && !(p.flags & END) && this.sinceDrop > 5 && over > DROP_OVER && (level < QUIET || over > DROP_ANY)) {
            const a = f.slice(0, XFADE);
            this.pkts.delete(this.next + 1);
            this.next++;
            const g = this.codec.decode(q.data, false);
            if (g) {
                f = g;
                for (let i = 0; i < XFADE; i++) {
                    const w = i / XFADE;
                    f[i] = a[i] * (1 - w) + f[i] * w;
                }
                level = rms(f, n);
                this.c.drop++;
                this.offAvg -= FRAME_MS;
                this.sinceDrop = 0;
                p = q;
            }
        }
        this.level += (level - this.level) * 0.3;
        this.next++;
        this.emit(f, n);
        if (p.flags & END) {
            // Fade the tail so a spurt never ends on a click.
            const fade = Math.min(240, n);
            for (let i = 0; i < fade; i++) this.pcm[n - fade + i] *= 1 - i / fade;
            this.idle(false);
        }
    }
}

/// The voice wasm, instantiated once per worklet scope; every rx
/// processor allocates its own decoder state inside it.
let wasm = null;
function voiceWasm(module) {
    wasm ??= new WebAssembly.Instance(module, {}).exports;
    return wasm;
}

/// `Jitter`'s codec over one wasm decoder. Views are re-taken per call,
/// memory growth detaches old ones.
export class WasmDecoder {
    constructor(w) {
        this.w = w;
        this.d = w.voice_dec_new();
    }
    decode(bytes, fec) {
        const w = this.w;
        let len = 0;
        if (bytes) {
            len = Math.min(bytes.length, 1275);
            new Uint8Array(w.memory.buffer, w.voice_dec_in(this.d), len).set(bytes.subarray(0, len));
        }
        const n = w.voice_dec_decode(this.d, len, fec ? 1 : 0);
        if (n <= 0) return null;
        return new Float32Array(w.memory.buffer, w.voice_dec_pcm(this.d), n);
    }
    reset() {
        this.w.voice_dec_reset(this.d);
    }
    free() {
        this.w.voice_dec_free(this.d);
    }
}

const Base = globalThis.AudioWorkletProcessor ?? class {};

/// Port in: {t:'pkt', seq, flags, data} | {t:'stop'}.
/// Port out: {t:'talk', on} on change, {t:'st', ...Jitter.stats()} ~2/s.
class VoiceRx extends Base {
    constructor(opts) {
        super();
        this.dec = new WasmDecoder(voiceWasm(opts.processorOptions.module));
        this.jb = new Jitter(this.dec);
        this.alive = true;
        this.wasTalking = false;
        this.n = 0;
        this.port.onmessage = (e) => {
            const m = e.data;
            if (m.t === 'pkt') this.jb.push(m.seq, m.flags, m.data, currentTime * 1000);
            else if (m.t === 'stop') {
                this.alive = false;
                this.dec.free();
            }
        };
    }
    process(_inputs, outputs) {
        if (!this.alive) return false;
        const out = outputs[0][0];
        const now = currentTime * 1000;
        this.jb.pull(out, now);
        const talking = this.jb.talking(now);
        if (talking !== this.wasTalking) {
            this.wasTalking = talking;
            this.port.postMessage({ t: 'talk', on: talking });
        }
        if (++this.n % 188 === 0) this.port.postMessage({ t: 'st', ...this.jb.stats() });
        return true;
    }
}

/// Mic in → 960-sample 48 kHz frames out over the port handed in
/// ({port}). Resamples linearly when the context isn't at 48 kHz.
class VoiceTap extends Base {
    constructor() {
        super();
        this.out = null;
        this.buf = new Float32Array(FRAME);
        this.n = 0;
        this.step = sampleRate / 48000; // input samples per output sample
        this.pos = 0; // fractional read position into the current block
        this.prev = 0;
        this.port.onmessage = (e) => {
            if (e.data?.port) this.out = e.data.port;
            if (e.data?.t === 'stop') this.out = null;
        };
    }
    process(inputs) {
        const ch = inputs[0]?.[0];
        if (!ch || !this.out) return true;
        if (this.step === 1) {
            for (let i = 0; i < ch.length; i++) this.put(ch[i]);
        } else {
            // Linear interpolation across block edges (`prev` is the
            // last sample of the block before).
            while (this.pos < ch.length) {
                const i = Math.floor(this.pos);
                const t = this.pos - i;
                const a = i === 0 ? this.prev : ch[i - 1];
                this.put(a + (ch[i] - a) * t);
                this.pos += this.step;
            }
            this.pos -= ch.length;
            this.prev = ch[ch.length - 1];
        }
        return true;
    }
    put(s) {
        this.buf[this.n++] = s;
        if (this.n === FRAME) {
            this.out.postMessage(this.buf, [this.buf.buffer]);
            this.buf = new Float32Array(FRAME);
            this.n = 0;
        }
    }
}

if (typeof registerProcessor === 'function') {
    registerProcessor('voice-rx', VoiceRx);
    registerProcessor('voice-tap', VoiceTap);
}
