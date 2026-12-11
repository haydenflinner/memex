// The execution-soundscape grain engine. Loaded by App.svelte via a
// same-origin `?url` (blob: URLs are flaky in Firefox addModule).
// Messages on port:
//   {t:'chan', id, freq, pan, amp, rate, partials[8], multipliers[]}
//   {t:'ping', freq, pan, amp, at}. At = ms from arrival
//   {t:'track', id, segs[f,ops…], total, dur} — the ordered path as a
//     pitch track: `total` ops laid over `dur` ms, each op's site
//     partial as its note (0 = silence, muted/scoped-out code).
//   {t:'kill', id}   {t:'flush'}
// Grains are half-sine-windowed sines; each channel Poisson-schedules at
// its `rate` and picks a weighted site index per grain, sounding
// `freq × multipliers[i]`. A scale degree of the fn's root, so each
// channel's stream is a little melody of the arms it executed.
class LitGrain extends AudioWorkletProcessor {
    constructor() {
        super();
        this.chans = new Map();
        this.tracks = new Map();
        this.grains = [];
        this.pending = [];
        this.port.onmessage = (e) => {
            const m = e.data;
            if (m.t === 'chan') {
                let c = this.chans.get(m.id);
                if (!c) {
                    c = { next: -1 };
                    this.chans.set(m.id, c);
                }
                c.freq = m.freq; c.pan = m.pan; c.amp = m.amp;
                c.rate = m.rate; c.partials = m.partials;
                c.multipliers = m.multipliers;
            } else if (m.t === 'ping') {
                this.pending.push(m);
            } else if (m.t === 'track') {
                // One voice per id (a game slot, or the dbg session).
                // `at` is resolved at the next quantum like pings.
                this.tracks.set(m.id, {
                    segs: m.segs, total: m.total, dur: m.dur / 1000,
                    at: -1, ph: 0,
                });
            } else if (m.t === 'kill') {
                this.chans.delete(m.id);
                this.tracks.delete(m.id);
            } else if (m.t === 'flush') {
                this.chans.clear();
                this.tracks.clear();
                this.grains.length = 0;
                this.pending.length = 0;
            }
        };
    }
    pickIdx(ps) {
        let tot = 0;
        for (let i = 0; i < ps.length; i++) tot += ps[i];
        if (tot <= 0) return 0;
        let r = Math.random() * tot;
        for (let i = 0; i < ps.length; i++) {
            r -= ps[i];
            if (r <= 0) return i;
        }
        return 0;
    }
    spawn(t, freq, pan, amp) {
        // Half-sine envelope, a clean Hann-ish window; duration jitters
        // so successive grains don't phase-lock into a buzz.
        const dur = 0.028 + Math.random() * 0.03;
        const th = (pan + 1) * Math.PI / 4;
        const cl = Math.cos(th), cr = Math.sin(th);
        this.grains.push({
            t0: t, dur,
            dphi: 2 * Math.PI * freq * (1 + (Math.random() - 0.5) * 0.006) / sampleRate,
            ph: Math.random() * 6.2832,
            amp, cl, cr,
        });
        if (this.grains.length > 96) this.grains.splice(0, this.grains.length - 96);
    }
    process(inputs, outputs) {
        const sr = sampleRate;
        const chans = outputs[0];
        const n = chans[0].length;
        const t0 = currentFrame / sr;
        const tend = t0 + n / sr;
        // Land pending pings (at = ms from message arrival, approximated
        // against this quantum's start).
        for (const p of this.pending)
            this.spawn(t0 + p.at / 1000, p.freq, p.pan, p.amp * 0.5);
        this.pending.length = 0;
        // Poisson grain clocks.
        for (const [, c] of this.chans) {
            if (!(c.rate > 0) || !(c.amp > 0)) continue;
            if (c.next < 0) c.next = t0 + Math.random() / c.rate;
            let guard = 8;
            while (c.next < tend && guard-- > 0) {
                const i = this.pickIdx(c.partials);
                const mult = c.multipliers && c.multipliers[i] ? c.multipliers[i] : i + 1;
                // A gentle taper down the ladder keeps high arms tasteful.
                this.spawn(c.next, c.freq * mult, c.pan, c.amp / (1 + 0.12 * i));
                c.next += -Math.log(1 - Math.random()) / c.rate;
            }
            if (c.next < tend) c.next = tend;
        }
        // Render.
        const L = chans[0], R = chans[1] || chans[0];
        let alive = 0;
        for (let gi = 0; gi < this.grains.length; gi++) {
            const g = this.grains[gi];
            const i0 = Math.max(0, Math.round((g.t0 - t0) * sr));
            const i1 = Math.min(n, Math.ceil((g.t0 + g.dur - t0) * sr));
            if (i1 <= 0) continue;
            let ph = g.ph + g.dphi * Math.max(0, i0 - (g.t0 - t0) * sr);
            const a = g.amp;
            for (let i = i0; i < i1; i++) {
                const u = (t0 + i / sr - g.t0) / g.dur;
                const s = a * Math.sin(Math.PI * Math.min(1, u)) * Math.sin(ph);
                L[i] += s * g.cl;
                R[i] += s * g.cr;
                ph += g.dphi;
            }
            if (g.t0 + g.dur > tend) this.grains[alive++] = g;
        }
        this.grains.length = alive;
        // Ordered-path tracks: a phase-continuous sine stepping through
        // each site's pitch in run order, `total` ops over `dur` s —
        // a period-P op pattern is a tone at (total/dur)/P Hz, a runaway
        // is the tone that doesn't stop. Overflows shorten every op's
        // slice rather than dropping any.
        for (const [id, v] of this.tracks) {
            if (v.at < 0) v.at = t0;
            const vend = v.at + v.dur;
            if (vend <= t0) {
                this.tracks.delete(id);
                continue;
            }
            // Walk `si`/`segEnd` to the op this quantum starts at.
            let si = 0;
            let segEnd = v.segs[1] ?? 0;
            let oi = Math.min(v.total - 1, Math.floor(((t0 - v.at) / v.dur) * v.total));
            while (si + 2 < v.segs.length && oi >= segEnd) {
                si += 2;
                segEnd += v.segs[si + 1];
            }
            let ph = v.ph;
            for (let i = 0; i < n; i++) {
                const u = t0 + i / sr - v.at;
                if (u >= v.dur) break;
                oi = Math.min(v.total - 1, Math.floor((u * v.total) / v.dur));
                while (si + 2 < v.segs.length && oi >= segEnd) {
                    si += 2;
                    segEnd += v.segs[si + 1];
                }
                const f = v.segs[si];
                if (f > 0) {
                    ph += (2 * Math.PI * f) / sr;
                    // ~6 ms raised-cosine edge fades, no click at the
                    // start or the cut.
                    const env = Math.min(1, Math.min(u, v.dur - u) * 160);
                    L[i] += 0.16 * env * Math.sin(ph);
                    R[i] += 0.16 * env * Math.sin(ph);
                }
            }
            v.ph = ph;
        }
        return true;
    }
}
registerProcessor('lit-grain', LitGrain);
