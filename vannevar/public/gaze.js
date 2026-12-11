// The glance, for LIFE's opening picture on /as-we-may-think: Crimi's
// scientist looks down the page, and when a reader's pointer rests on
// him, or a finger taps him, his eyes turn up to the reader. The first
// time the picture is well in view he glances up once by himself, then
// back to his work.
//
// Knock on him in the old rhythm, "shave and a haircut, two bits", and
// the camera on his forehead takes your picture: a flash at the lens, a
// shutter, and an exposure count. Bush's walnut camera holds film for a
// hundred exposures (As We May Think, section 2, ¶24).
//
// The eyes are a strip of six frames warped from the scan itself
// (scripts/life-gaze.mjs), so nothing is drawn over Crimi's pencil.
// Sound plays only after a reader's own tap, follows the page's mute
// button (localStorage `foley`, the key foley.js keeps), and is silent
// under prefers-reduced-motion, which also turns off the motion and
// shows the last frame at once. Without this script the picture is the
// printed one.
(function () {
    var calm = matchMedia('(prefers-reduced-motion: reduce)');
    // shave(1) and(½) a(½) hair(1) cut(2, with the rest) two(1) bits
    var KNOCK = [1, 0.5, 0.5, 1, 2, 1];
    var ROLL = 100;

    function muted() {
        try { return localStorage.getItem('foley') === 'off'; } catch (e) { return false; }
    }

    var ctx = null;
    function audio() {
        if (ctx) return ctx;
        var AC = window.AudioContext || window.webkitAudioContext;
        if (!AC) return null;
        try { ctx = new AC(); } catch (e) { return null; }
        return ctx;
    }
    function noiseBurst(t, dur, type, freq, level) {
        var n = Math.ceil(ctx.sampleRate * dur);
        var buf = ctx.createBuffer(1, n, ctx.sampleRate);
        var d = buf.getChannelData(0);
        for (var i = 0; i < n; i++) d[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / n, 3);
        var s = ctx.createBufferSource();
        s.buffer = buf;
        var f = ctx.createBiquadFilter();
        f.type = type;
        f.frequency.value = freq;
        var g = ctx.createGain();
        g.gain.value = level;
        s.connect(f); f.connect(g); g.connect(ctx.destination);
        s.start(t);
    }
    // a knuckle on paper over a desk: a short dull thump
    function knock() {
        if (muted() || calm.matches || !audio()) return;
        var go = function () {
            var t = ctx.currentTime + 0.005;
            var o = ctx.createOscillator(), g = ctx.createGain();
            o.frequency.setValueAtTime(170, t);
            o.frequency.exponentialRampToValueAtTime(90, t + 0.07);
            g.gain.setValueAtTime(0.12, t);
            g.gain.exponentialRampToValueAtTime(0.0001, t + 0.09);
            o.connect(g); g.connect(ctx.destination);
            o.start(t); o.stop(t + 0.1);
            noiseBurst(t, 0.03, 'lowpass', 900, 0.08);
        };
        if (ctx.state === 'suspended') ctx.resume().then(go, function () {}); else go();
    }
    // a leaf shutter: two small clicks and the wind of the spring
    function shutter() {
        if (muted() || calm.matches || !audio()) return;
        var go = function () {
            var t = ctx.currentTime + 0.01;
            noiseBurst(t, 0.018, 'highpass', 2600, 0.35);
            noiseBurst(t + 0.016, 0.06, 'bandpass', 1400, 0.08);
            noiseBurst(t + 0.075, 0.016, 'highpass', 3200, 0.28);
        };
        if (ctx.state === 'suspended') ctx.resume().then(go, function () {}); else go();
    }

    function setup(el) {
        var eyes = el.querySelector('.gaze-eyes');
        var count = el.querySelector('.gaze-count');
        if (!eyes) return;
        var n = Number(el.getAttribute('data-frames')) || 6;
        var frame = 0, target = 0, timer = 0, release = 0, hideCount = 0;
        var taps = [], shots = 0, invited = false;

        // show the strip only once it has loaded; frame 0 is the printed picture
        var url = (getComputedStyle(eyes).backgroundImage.match(/url\(["']?(.*?)["']?\)/) || [])[1];
        if (!url) return;
        var img = new Image();
        img.onload = function () { el.classList.add('armed'); };
        img.src = url;

        function draw() { eyes.style.backgroundPosition = '0 ' + (frame / (n - 1)) * 100 + '%'; }
        function step() {
            timer = 0;
            if (frame === target) return;
            frame += frame < target ? 1 : -1;
            draw();
            // up quickly, back down more slowly, the way a reader's eyes go
            timer = setTimeout(step, target > 0 ? 42 : 70);
        }
        function look(on) {
            target = on ? n - 1 : 0;
            el.classList.toggle('looking', on);
            if (calm.matches) { frame = target; draw(); return; }
            if (!timer) step();
        }

        function matches(ts) {
            var gaps = [];
            for (var i = 1; i < ts.length; i++) gaps.push(ts[i] - ts[i - 1]);
            var beat = gaps.reduce(function (a, b) { return a + b; }, 0) / 6;
            if (beat < 90 || beat > 900) return false;
            for (var k = 0; k < 6; k++) {
                var want = KNOCK[k] * beat;
                if (Math.abs(gaps[k] - want) > 0.42 * want + 0.12 * beat) return false;
            }
            return true;
        }
        function fire() {
            shots += 1;
            shutter();
            look(true);
            el.classList.remove('flash');
            void el.offsetWidth; // restart the flash
            el.classList.add('flash');
            setTimeout(function () { el.classList.remove('flash'); }, 950);
            if (count) {
                count.textContent = shots <= ROLL ? 'EXPOSURE ' + shots + ' OF ' + ROLL : 'THE ROLL IS SPENT';
                count.classList.add('shown');
                clearTimeout(hideCount);
                hideCount = setTimeout(function () { count.classList.remove('shown'); }, 3200);
            }
            clearTimeout(release);
            release = setTimeout(function () { look(false); }, 3200);
        }

        el.addEventListener('pointerenter', function (e) {
            if (e.pointerType === 'mouse') { clearTimeout(release); look(true); }
        });
        el.addEventListener('pointerleave', function (e) {
            if (e.pointerType === 'mouse') look(false);
        });
        el.addEventListener('pointerdown', function (e) {
            if (e.button > 0) return;
            var now = e.timeStamp || performance.now();
            taps = taps.filter(function (t) { return now - t < 6000; });
            taps.push(now);
            knock();
            if (taps.length >= 7 && matches(taps.slice(-7))) { taps = []; fire(); return; }
            look(true);
            if (e.pointerType !== 'mouse') {
                clearTimeout(release);
                release = setTimeout(function () { look(false); }, 2600);
            }
        });

        // once, when the picture is first well in view, he glances up at the reader
        if ('IntersectionObserver' in window && !calm.matches) {
            var io = new IntersectionObserver(function (es) {
                if (invited || !es[0].isIntersecting) return;
                invited = true;
                io.disconnect();
                setTimeout(function () {
                    if (el.classList.contains('looking')) return;
                    look(true);
                    release = setTimeout(function () { look(false); }, 1400);
                }, 1600);
            }, { threshold: 0.6 });
            io.observe(el);
        }
    }

    function init() { document.querySelectorAll('.gaze').forEach(setup); }
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init); else init();
})();
