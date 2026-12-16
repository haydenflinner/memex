// Load a shared book nearby. A local book waits for the button.
(() => {
    const roots = document.querySelectorAll('[data-guestbook-embed]');
    if (!roots.length) return;

    const currentTheme = () => {
        const dt = document.documentElement.getAttribute('data-theme');
        if (dt === 'dark' || dt === 'light') return dt;
        return window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
    };

    const isLoopbackHost = (h) => h === '127.0.0.1' || h === 'localhost' || h === '[::1]';

    const resolveEmbedSrc = (baseSrc) => {
        let src = baseSrc;
        // Local testing hook: when previewing the homepage on loopback, allow
        // `?guestbook_src=http://127.0.0.1:...` to point at a local
        // devnet / keeper instance without touching production HTML.
        if (isLoopbackHost(location.hostname)) {
            const override = new URLSearchParams(location.search).get('guestbook_src');
            if (override) {
                try {
                    const u = new URL(override);
                    if ((u.protocol === 'http:' || u.protocol === 'https:') && isLoopbackHost(u.hostname)) {
                        src = u.href;
                    }
                } catch {
                    // Ignore malformed local override.
                }
            }
        }
        try {
            const u = new URL(src, location.href);
            if (!u.searchParams.has('embed')) u.searchParams.set('embed', 'guestbook');
            u.searchParams.set('theme', currentTheme());
            return u.href;
        } catch {
            return src;
        }
    };

    const shouldDeferAutoLoad = () => {
        if (typeof navigator !== 'undefined' && navigator.onLine === false) return true;
        const conn = typeof navigator !== 'undefined' ? navigator.connection : null;
        if (conn && conn.saveData) return true;
        if (window.matchMedia && window.matchMedia('(prefers-reduced-data: reduce)').matches) return true;
        return false;
    };

    const mountedFrames = [];

    const syncThemes = () => {
        const theme = currentTheme();
        for (const frame of mountedFrames) {
            try {
                const targetOrigin = new URL(frame.src).origin;
                frame.contentWindow?.postMessage({ type: 'vannevar:theme', theme }, targetOrigin);
            } catch {
                // Ignore cross-origin or detached frames.
            }
        }
    };

    const themeObs = new MutationObserver(syncThemes);
    themeObs.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    window.matchMedia?.('(prefers-color-scheme: dark)')?.addEventListener?.('change', syncThemes);

    for (const root of roots) {
        const stage = root.querySelector('[data-gb-stage]');
        const placeholder = root.querySelector('[data-gb-placeholder]');
        const enterBtn = root.querySelector('[data-gb-enter]');
        const statusEl = root.querySelector('[data-gb-status]');
        const baseSrc = root.getAttribute('data-gb-src') || 'https://app.vannevar.tech/?embed=guestbook#/guestbook';
        let mounted = false;

        const mount = () => {
            if (mounted || !stage) return;
            mounted = true;
            root.setAttribute('data-gb-state', 'loading');
            if (statusEl) statusEl.textContent = 'connecting…';

            const iframe = document.createElement('iframe');
            iframe.className = 'gb-frame';
            iframe.loading = 'lazy';
            iframe.title = 'Vannevar guestbook';
            iframe.src = resolveEmbedSrc(baseSrc);
            iframe.setAttribute('allow', 'clipboard-write');
            iframe.setAttribute('data-testid', 'guestbook-iframe');
            iframe.addEventListener('load', () => {
                root.setAttribute('data-gb-state', 'live');
                if (placeholder) placeholder.hidden = true;
                if (statusEl) statusEl.textContent = 'live';
                syncThemes();
            });
            stage.appendChild(iframe);
            mountedFrames.push(iframe);
        };

        enterBtn?.addEventListener('click', () => mount());

        if (resolveEmbedSrc(baseSrc).includes('#t=') && !shouldDeferAutoLoad() && typeof IntersectionObserver !== 'undefined') {
            const io = new IntersectionObserver(
                (entries) => {
                    for (const entry of entries) {
                        if (entry.isIntersecting) {
                            io.disconnect();
                            mount();
                            break;
                        }
                    }
                },
                { rootMargin: '180px 0px' },
            );
            io.observe(root);
        } else if (statusEl && shouldDeferAutoLoad()) {
            statusEl.textContent = 'not connected';
        }
    }
})();
