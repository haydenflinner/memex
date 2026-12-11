// Ordered-path sonification, end to end in a real browser.
// Opens n2t-seq (a free-running `use game` page), starts its session,
// turns ♪ on, then proves:
//   - the slot's recorder came on (pathOn)
//   - {t:'track'} messages reach the worklet — every op in order, not
//     the channel mix
//   - the track carries real structure (several distinct pitches,
//     ops counts > 0)
//   - the AudioWorklet actually renders: an AnalyserNode tapped on the
//     sonifier node reads RMS > 0
// Run: node e2e/probes/sonify_path_probe.mjs
// Needs the bundled-dev imports built: net, cppwasm, darkly,
// seal-wasm, nu and py wasm pkgs (`npm run wasm:net` …). A fresh
// worktree's page never boots without them — /__build-health names
// the missing pkg.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
// The AudioContext starts running without a click.
const d = await Driver.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
const ev = (e) => d.eval(e, true);
let failed = 0;
const check = (name, ok, detail = '') => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok ? '' : ` — ${detail}`}`);
    if (!ok) failed++;
};

try {
    await d.navigate(BASE);
    // Rolldown bundledDev pays the whole app bundle once per vite —
    // minutes on a contended box; the fallback page auto-reloads. A
    // failed FIRST bundle makes poll throw early via __litBuildHealth.
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 900000 });
    // Shipped lessons aren't in `__lit.pages` (local pages) — the
    // bundled catalog resolves the name; mounting just takes a while
    // under the debug wasm.
    await ev(`__lit.openPage('n2t-seq')`);
    try {
        await d.waitFor(`__lit.doc.name() === 'nina/n2t/n2t-seq'`, { timeout: 120000 });
    } catch (e) {
        console.log('on page:', await ev(`__lit.doc && __lit.doc.name()`));
        throw e;
    }
    await sleep(1000);

    // The page's game session may need an explicit start.
    await ev(`__lit.game?.start?.()`);
    await d.waitFor(
        `(async () => { const m = await __lit.mod('sonif'); return m.sonifBySlot.size > 0; })()`,
        { timeout: 30000, label: 'a game slot registered with the sonifier' },
    );

    // Toggle listen on; the worklet node exists after sonifEnsure.
    await ev(`(async () => (await __lit.mod('sonif')).listenToggle())()`);
    await d.waitFor(
        `(async () => { const m = await __lit.mod('sonif'); return !!m.sonifNode; })()`,
        { timeout: 10000, label: 'sonif worklet node up' },
    );

    const audio = await ev(`(async () => {
        const m = await __lit.mod('sonif');
        const node = m.sonifNode;
        const slots = [...m.sonifBySlot.entries()].map(([slot, e]) => ({ slot, pathOn: e.pathOn }));
        // Tap the node's output with our own analyser — proves samples
        // flow, not just that messages posted.
        const an = node.context.createAnalyser();
        an.fftSize = 2048;
        node.connect(an);
        // Collect the messages the sonifier posts from here on.
        const seen = { tracks: [], chans: 0, pings: 0 };
        const orig = node.port.postMessage.bind(node.port);
        node.port.postMessage = (msg) => {
            if (msg.t === 'track') seen.tracks.push(msg);
            else if (msg.t === 'chan') seen.chans++;
            else if (msg.t === 'ping') seen.pings++;
            return orig(msg);
        };
        window.__sonifProbe = { an, seen, buf: new Float32Array(an.fftSize) };
        return { ctxState: node.context.state, slots };
    })()`);
    console.log('audio ctx:', audio.ctxState, '| slots:', JSON.stringify(audio.slots));
    check('audio context running', audio.ctxState === 'running', audio.ctxState);
    check('the slot recorder is on (pathOn)', audio.slots.length > 0 && audio.slots.every((s) => s.pathOn));

    // Let the machine run a couple of seconds — the clock ticks at
    // 2Hz, the draw loop every frame.
    await sleep(2500);
    const obs = await ev(`(() => {
        const p = window.__sonifProbe;
        p.an.getFloatTimeDomainData(p.buf);
        let rms = 0, peak = 0;
        for (const v of p.buf) { rms += v * v; peak = Math.max(peak, Math.abs(v)); }
        rms = Math.sqrt(rms / p.buf.length);
        const tracks = p.seen.tracks.map((t) => ({
            segs: t.segs.length / 2, total: t.total, dur: t.dur,
            freqs: [...new Set(t.segs.filter((_, i) => i % 2 === 0).filter((f) => f > 0))].length,
            silentShare: t.segs.filter((_, i) => i % 2 === 0)
                .reduce((a, f, i) => a + (f === 0 ? t.segs[i + 1] : 0), 0) / t.total,
        }));
        return { nTracks: p.seen.tracks.length, nChans: p.seen.chans, nPings: p.seen.pings, rms, peak, tracks: tracks.slice(0, 6) };
    })()`);
    console.log(JSON.stringify(obs, null, 1));

    check('track messages reach the worklet', obs.nTracks > 0, `${obs.nTracks} tracks`);
    check('the channel mix is replaced, not layered', obs.nChans === 0, `${obs.nChans} chan msgs`);
    check('tracks carry ops', obs.tracks.every((t) => t.total > 0 && t.segs > 0));
    check('tracks have ordered structure (>1 pitch)', obs.tracks.some((t) => t.freqs > 1),
        JSON.stringify(obs.tracks.map((t) => t.freqs)));
    check('the worklet renders audio (rms > 0)', obs.rms > 0.0005, `rms=${obs.rms}`);
} finally {
    await d.close();
    await closeVite();
}
console.log(failed ? `${failed} FAILED` : 'all ok');
process.exit(failed ? 1 : 0);
