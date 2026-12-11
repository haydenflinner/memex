// Theme boot, theme toggle, the phone menu and the film loops. It is a
// file and not an inline script so the site's CSP can keep script-src
// 'self'. It loads as a blocking script in <head>: the theme must be set
// before first paint or a dark reader gets a light flash. The handlers
// delegate, so the file works whether the buttons exist yet or not.
(function () {
    var root = document.documentElement;
    var qs = null;
    try { qs = new URLSearchParams(location.search); } catch (e) {}
    var t = qs && qs.get('theme');
    if (t !== 'light' && t !== 'dark') {
        try { t = localStorage.getItem('theme'); } catch (e) {}
    }
    if (t !== 'light' && t !== 'dark') t = matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
    root.dataset.theme = t;
    delete root.dataset.paper;

    // a page may show controls that need this file, such as a loop's pause button
    root.classList.add('js');

    document.addEventListener('click', function (e) {
        var el = e.target.closest ? e.target : null;
        if (!el) return;
        if (el.closest('.theme-toggle')) {
            root.dataset.theme = root.dataset.theme === 'dark' ? 'light' : 'dark';
            try { localStorage.setItem('theme', root.dataset.theme); } catch (err) {}
            return;
        }
        // the phone menu (a <details>) closes on a tap outside it
        var open = document.querySelector('details.menu[open]');
        if (open && !open.contains(el)) open.open = false;
    });
    document.addEventListener('keydown', function (e) {
        if (e.key !== 'Escape') return;
        var open = document.querySelector('details.menu[open]');
        if (!open) return;
        open.open = false;
        var s = open.querySelector('summary');
        if (s) s.focus();
    });

    // Film loops: each one plays only while it is on the screen, never
    // when the reader asks for less motion, and its button stops it.
    document.addEventListener('DOMContentLoaded', function () {
        var vids = [].slice.call(document.querySelectorAll('video[data-loop]'));
        if (!vids.length) return;
        var calm = matchMedia('(prefers-reduced-motion: reduce)');
        function sync(v) {
            if (v.dataset.near === '1' && !calm.matches && v.dataset.stopped !== '1') {
                var p = v.play();
                if (p && p.catch) p.catch(function (err) {
                    if (!err || err.name !== 'NotAllowedError') return;
                    v.dataset.stopped = '1';
                    var b = v.parentElement && v.parentElement.querySelector('.loop-toggle');
                    if (b) b.setAttribute('aria-pressed', 'true');
                });
            } else {
                v.pause();
            }
        }
        if ('IntersectionObserver' in window) {
            var io = new IntersectionObserver(function (entries) {
                entries.forEach(function (en) {
                    en.target.dataset.near = en.isIntersecting ? '1' : '0';
                    sync(en.target);
                });
            }, { rootMargin: '160px 0px' });
            vids.forEach(function (v) { io.observe(v); });
        } else {
            vids.forEach(function (v) { v.dataset.near = '1'; sync(v); });
        }
        if (calm.addEventListener) calm.addEventListener('change', function () { vids.forEach(sync); });
        document.addEventListener('click', function (e) {
            var b = e.target.closest ? e.target.closest('.loop-toggle') : null;
            if (!b) return;
            var v = b.parentElement && b.parentElement.querySelector('video[data-loop]');
            if (!v) return;
            var stop = b.getAttribute('aria-pressed') !== 'true';
            b.setAttribute('aria-pressed', String(stop));
            v.dataset.stopped = stop ? '1' : '0';
            sync(v);
        });
    });
})();
