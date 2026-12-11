// Sound kernels' audio-thread side (gpusound.ts drives it). Loaded by
// AudioWorklet via a same-origin `?url`, like voice-worklet.js.
//
// 'gpu-sound'. A stereo ring of rendered samples indexed by absolute
// sample number. The main thread renders ~1 s ahead (a sound kernel's
// chunks, read back from the GPU) and posts them with their start
// index; this plays them in order and posts its playhead back. A chunk
// written over audio already queued (a recompile re-rendering from just
// past the playhead) crossfades over its first `fade` samples, so an
// edit never clicks. Underruns play silence.
const SECONDS = 4;

class GpuSound extends AudioWorkletProcessor {
    constructor() {
        super();
        this.size = Math.ceil(SECONDS * sampleRate);
        this.l = new Float32Array(this.size);
        this.r = new Float32Array(this.size);
        this.pos = 0; // next absolute sample to play
        this.sinceReport = 0;
        this.port.onmessage = (e) => {
            const m = e.data;
            if (m.type === 'write') {
                const { start, l, r, fade } = m;
                for (let k = 0; k < l.length; k++) {
                    const at = start + k;
                    if (at < this.pos || at >= this.pos + this.size) continue;
                    const i = at % this.size;
                    const a = k < fade ? k / fade : 1;
                    this.l[i] = this.l[i] * (1 - a) + l[k] * a;
                    this.r[i] = this.r[i] * (1 - a) + r[k] * a;
                }
            } else if (m.type === 'clear') {
                this.l.fill(0);
                this.r.fill(0);
            }
        };
    }

    process(_inputs, outputs) {
        const out = outputs[0];
        const n = out[0].length;
        for (let k = 0; k < n; k++) {
            const i = (this.pos + k) % this.size;
            out[0][k] = this.l[i];
            if (out[1]) out[1][k] = this.r[i];
            this.l[i] = 0;
            this.r[i] = 0;
        }
        this.pos += n;
        this.sinceReport += n;
        if (this.sinceReport >= 1024) {
            this.sinceReport = 0;
            this.port.postMessage({ pos: this.pos });
        }
        return true;
    }
}

registerProcessor('gpu-sound', GpuSound);
