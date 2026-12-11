// The microfiche reader's foley, for the LIFE pages of /as-we-may-think.
// A note that opens plays a film carrier sliding in and landing; a note
// that closes plays a lever's two clicks and the carrier sliding out.
// Each sound is under half a second and quiet. They are made here with
// Web Audio, from white noise and one sine, so no recording and no
// licence is involved.
//
// Sound plays only after a reader's own press or key, never on load. It
// is silent under prefers-reduced-motion and when the reader mutes it
// (the page's mute button, kept in localStorage `foley`). The script
// also keeps an opened advertisement note on the screen: CSS sets the
// note in the advertisement's place, and when the advertisement's top
// was above the screen, the script scrolls the note into view.
//
// The page loads this file with `defer`. Without it, the notes open and
// close as plain <details>, with no sound, and the mute button stays
// hidden.
(function () {
    var KEY = 'foley';
    var calm = matchMedia('(prefers-reduced-motion: reduce)');
    var muted = false;
    try { muted = localStorage.getItem(KEY) === 'off'; } catch (e) {}

    // the last press or key, so that only a reader's toggle makes a sound
    var acted = 0;
    function act() { acted = Date.now(); }
    document.addEventListener('pointerdown', act, true);
    document.addEventListener('keydown', act, true);

    var ctx = null, noise = null, out = null;
    function audio() {
        if (ctx) return ctx;
        var AC = window.AudioContext || window.webkitAudioContext;
        if (!AC) return null;
        try { ctx = new AC(); } catch (e) { return null; }
        // one second of white noise: the hiss of the film and the grit of a click
        var n = ctx.sampleRate;
        noise = ctx.createBuffer(1, n, n);
        var d = noise.getChannelData(0);
        for (var i = 0; i < n; i++) d[i] = Math.random() * 2 - 1;
        // quiet, and a little dull, as through a desk's metal case
        var soft = ctx.createBiquadFilter();
        soft.type = 'lowpass';
        soft.frequency.value = 5200;
        out = ctx.createGain();
        out.gain.value = 0.22;
        out.connect(soft);
        soft.connect(ctx.destination);
        return ctx;
    }

    function burst(t, dur) {
        var s = ctx.createBufferSource();
        s.buffer = noise;
        s.loop = true;
        s.start(t, Math.random() * 0.5);
        s.stop(t + dur + 0.02);
        return s;
    }

    // the film carrier on its rails: band-passed noise that sweeps from f0
    // to f1, with a slight flutter from the rollers
    function slide(t, dur, f0, f1, level) {
        var bp = ctx.createBiquadFilter();
        bp.type = 'bandpass';
        bp.Q.value = 1.3;
        bp.frequency.setValueAtTime(f0, t);
        bp.frequency.exponentialRampToValueAtTime(f1, t + dur);
        var env = ctx.createGain();
        env.gain.setValueAtTime(0.0001, t);
        env.gain.linearRampToValueAtTime(level, t + 0.03);
        env.gain.setValueAtTime(level, t + dur - 0.06);
        env.gain.exponentialRampToValueAtTime(0.0001, t + dur);
        var flutter = ctx.createGain();
        flutter.gain.value = 1;
        var lfo = ctx.createOscillator();
        lfo.frequency.value = 26 + Math.random() * 6;
        var depth = ctx.createGain();
        depth.gain.value = 0.3;
        lfo.connect(depth);
        depth.connect(flutter.gain);
        lfo.start(t);
        lfo.stop(t + dur + 0.02);
        burst(t, dur).connect(bp);
        bp.connect(env);
        env.connect(flutter);
        flutter.connect(out);
    }

    // a click: a few milliseconds of noise through a narrow band
    function click(t, freq, q, level, decay) {
        var bp = ctx.createBiquadFilter();
        bp.type = 'bandpass';
        bp.frequency.value = freq;
        bp.Q.value = q;
        var env = ctx.createGain();
        env.gain.setValueAtTime(level, t);
        env.gain.exponentialRampToValueAtTime(0.0001, t + decay);
        burst(t, decay).connect(bp);
        bp.connect(env);
        env.connect(out);
    }

    // the body of the stop: a low sine that drops as it dies
    function thump(t, freq, level, decay) {
        var o = ctx.createOscillator();
        o.frequency.setValueAtTime(freq, t);
        o.frequency.exponentialRampToValueAtTime(freq * 0.6, t + decay);
        var env = ctx.createGain();
        env.gain.setValueAtTime(level, t);
        env.gain.exponentialRampToValueAtTime(0.0001, t + decay);
        o.connect(env);
        env.connect(out);
        o.start(t);
        o.stop(t + decay + 0.02);
    }

    function play(open) {
        if (muted || calm.matches || !audio()) return;
        var go = function () {
            var t = ctx.currentTime + 0.01;
            var v = 0.95 + Math.random() * 0.1; // no two presses quite alike
            if (open) {
                slide(t, 0.24, 700 * v, 1900 * v, 0.5);
                click(t + 0.24, 2600 * v, 6, 0.9, 0.035);
                thump(t + 0.24, 150 * v, 0.5, 0.08);
            } else {
                click(t, 3200 * v, 5, 0.8, 0.02);
                click(t + 0.05, 1400 * v, 8, 0.9, 0.05);
                thump(t + 0.05, 110 * v, 0.45, 0.09);
                slide(t + 0.09, 0.2, 1700 * v, 600 * v, 0.35);
            }
        };
        if (ctx.state === 'suspended') ctx.resume().then(go, function () {});
        else go();
    }

    var navH = function () {
        var n = document.querySelector('header.top');
        return n ? n.getBoundingClientRect().height : 0;
    };
    // an opened advertisement note stays where the reader looks; a closed
    // one leaves its advertisement on the screen
    function keepInView(d) {
        requestAnimationFrame(function () {
            var top = navH();
            var el = d.open ? d.querySelector('.then') : d.querySelector('summary');
            if (!el) return;
            var r = el.getBoundingClientRect();
            if (r.top >= top && r.bottom <= innerHeight) return;
            if (!d.open && r.bottom > top + 40 && r.top < innerHeight) return;
            el.scrollIntoView({ block: d.open && r.height > innerHeight - top ? 'start' : 'nearest', behavior: calm.matches ? 'auto' : 'smooth' });
        });
    }

    // toggle does not bubble, so listen as it passes down
    document.addEventListener('toggle', function (e) {
        var d = e.target;
        if (!d || d.tagName !== 'DETAILS' || !d.matches('details.ad, details.note')) return;
        if (Date.now() - acted < 1500) play(d.open);
        if (d.classList.contains('ad')) keepInView(d);
    }, true);

    // Escape closes the advertisement note that holds the focus
    document.addEventListener('keydown', function (e) {
        if (e.key !== 'Escape' || !document.activeElement || !document.activeElement.closest) return;
        var d = document.activeElement.closest('details.ad[open]');
        if (!d) return;
        d.open = false;
        var s = d.querySelector('summary');
        if (s) s.focus();
    });

    var b = document.querySelector('.foley-mute');
    if (b) {
        b.setAttribute('aria-pressed', String(muted));
        b.hidden = false;
        b.addEventListener('click', function () {
            muted = !muted;
            b.setAttribute('aria-pressed', String(muted));
            try { localStorage.setItem(KEY, muted ? 'off' : 'on'); } catch (e) {}
        });
    }
})();
