// resprobe.js: a resource census installed before the app's own code
// (CDP Page.addScriptToEvaluateOnNewDocument). It wraps the browser
// constructors and schedulers a page can leave running, and keeps a
// live count of each, so a navigation test can ask "what is still
// alive" after it leaves a page.
//
//   window.__res.snap()        → plain counts (see below)
//   window.__res.rafRate(ms)   → rAF callbacks per frame over `ms`
//
// It counts on the main thread only. A worker that starts its own
// workers is not seen. nav_leak_try.lina reads it.
(() => {
    if (window.__res) return;
    const live = { workers: new Set(), ws: new Set(), rtc: new Set(), audio: new Set(), gl: [] };
    const intervals = new Map();
    const timeouts = new Set();
    const listeners = new Map(); // "window:type" / "document:type" → count
    let rafPending = new Map();
    let rafFired = 0;
    let blobs = 0;

    const W = window.Worker;
    if (W) {
        window.Worker = new Proxy(W, {
            construct(T, args) {
                const w = new T(...args);
                const url = String(args[0]).replace(/^.*\//, '').replace(/\?.*$/, '');
                const rec = { w, url, at: performance.now() };
                live.workers.add(rec);
                const term = w.terminate.bind(w);
                w.terminate = () => {
                    live.workers.delete(rec);
                    term();
                };
                return w;
            },
        });
    }
    const WS = window.WebSocket;
    if (WS) {
        window.WebSocket = new Proxy(WS, {
            construct(T, args) {
                const s = new T(...args);
                live.ws.add(s);
                s.addEventListener('close', () => live.ws.delete(s));
                return s;
            },
        });
    }
    const PC = window.RTCPeerConnection;
    if (PC) {
        window.RTCPeerConnection = new Proxy(PC, {
            construct(T, args) {
                const p = new T(...args);
                live.rtc.add(p);
                return p;
            },
        });
    }
    for (const k of ['AudioContext', 'webkitAudioContext', 'OfflineAudioContext']) {
        const A = window[k];
        if (!A) continue;
        window[k] = new Proxy(A, {
            construct(T, args) {
                const a = new T(...args);
                if (k !== 'OfflineAudioContext') live.audio.add(a);
                return a;
            },
        });
    }
    // The creating module, from the stack: the first frame outside this probe.
    const glBy = () => {
        const lines = (new Error().stack ?? '').split('\n').slice(3);
        const f = lines.find((l) => !/resprobe|three\.module|three\.core|node_modules/.test(l)) ?? lines[0] ?? '';
        return (f.match(/\/([\w.-]+\.(?:ts|js|svelte))/) ?? [])[1] ?? f.trim().slice(0, 60);
    };
    const wrapGetContext = (proto, kind) => {
        if (!proto?.getContext) return;
        const g = proto.getContext;
        proto.getContext = function (type, ...rest) {
            const c = g.call(this, type, ...rest);
            if (c && /webgl|webgpu/.test(String(type)) && !live.gl.some((r) => r.ref.deref() === c))
                live.gl.push({ ref: new WeakRef(c), canvas: new WeakRef(this), type: String(type), kind, by: glBy() });
            return c;
        };
    };
    // A WebGPU context holds GPU memory only while configured (its swap
    // chain); an unconfigured one on a detached canvas is free.
    const configured = new WeakSet();
    const GCC = window.GPUCanvasContext?.prototype;
    if (GCC?.configure) {
        const cfg = GCC.configure;
        const uncfg = GCC.unconfigure;
        GCC.configure = function (...a) {
            configured.add(this);
            return cfg.apply(this, a);
        };
        GCC.unconfigure = function (...a) {
            configured.delete(this);
            return uncfg.apply(this, a);
        };
    }
    wrapGetContext(window.HTMLCanvasElement?.prototype, 'dom');
    wrapGetContext(window.OffscreenCanvas?.prototype, 'offscreen');

    const rAF = window.requestAnimationFrame.bind(window);
    const cAF = window.cancelAnimationFrame.bind(window);
    window.requestAnimationFrame = (cb) => {
        const id = rAF((t) => {
            rafPending.delete(id);
            rafFired++;
            cb(t);
        });
        rafPending.set(id, cb);
        return id;
    };
    window.cancelAnimationFrame = (id) => {
        rafPending.delete(id);
        cAF(id);
    };
    const sI = window.setInterval.bind(window);
    const cI = window.clearInterval.bind(window);
    window.setInterval = (fn, ms, ...a) => {
        const id = sI(fn, ms, ...a);
        intervals.set(id, { ms: ms ?? 0, src: String(fn).slice(0, 80) });
        return id;
    };
    window.clearInterval = (id) => {
        intervals.delete(id);
        cI(id);
    };
    const sT = window.setTimeout.bind(window);
    const cT = window.clearTimeout.bind(window);
    window.setTimeout = (fn, ms, ...a) => {
        let id;
        id = sT((...b) => {
            timeouts.delete(id);
            if (typeof fn === 'function') fn(...b);
        }, ms, ...a);
        timeouts.add(id);
        return id;
    };
    window.clearTimeout = (id) => {
        timeouts.delete(id);
        cT(id);
    };
    const add = EventTarget.prototype.addEventListener;
    const rem = EventTarget.prototype.removeEventListener;
    const tname = (t) => (t === window ? 'window' : t === document ? 'document' : null);
    const seen = new WeakMap(); // target → Set of "type|fn|capture"
    const key = (type, fn, opt) => [type, typeof opt === 'boolean' ? opt : !!opt?.capture];
    EventTarget.prototype.addEventListener = function (type, fn, opt) {
        const n = tname(this);
        if (n && fn) {
            let m = seen.get(this);
            if (!m) seen.set(this, (m = new Map()));
            const [t, cap] = key(type, fn, opt);
            let byFn = m.get(fn);
            if (!byFn) m.set(fn, (byFn = new Set()));
            const k = t + '|' + cap;
            if (!byFn.has(k)) {
                byFn.add(k);
                listeners.set(n + ':' + t, (listeners.get(n + ':' + t) ?? 0) + 1);
                if (opt && typeof opt === 'object' && opt.signal)
                    opt.signal.addEventListener('abort', () => {
                        if (byFn.delete(k)) listeners.set(n + ':' + t, listeners.get(n + ':' + t) - 1);
                        if (!byFn.size) m.delete(fn);
                    });
            }
        }
        return add.call(this, type, fn, opt);
    };
    EventTarget.prototype.removeEventListener = function (type, fn, opt) {
        const n = tname(this);
        if (n && fn) {
            const m = seen.get(this);
            const byFn = m?.get(fn);
            const [t, cap] = key(type, fn, opt);
            if (byFn?.delete(t + '|' + cap)) listeners.set(n + ':' + t, listeners.get(n + ':' + t) - 1);
            // drop the function too, or this census itself would keep
            // every removed listener (and what it closes over) alive
            if (byFn && !byFn.size) m.delete(fn);
        }
        return rem.call(this, type, fn, opt);
    };
    const cOU = URL.createObjectURL;
    const rOU = URL.revokeObjectURL;
    URL.createObjectURL = (o) => {
        blobs++;
        return cOU(o);
    };
    URL.revokeObjectURL = (u) => {
        blobs--;
        return rOU(u);
    };

    const glLive = () =>
        live.gl.filter((r) => {
            const c = r.ref.deref();
            if (!c) return false;
            if (r.type === 'webgpu' && GCC?.configure && !configured.has(c)) return false;
            try {
                return !(c.isContextLost?.() ?? false);
            } catch {
                return true;
            }
        });
    window.__res = {
        snap() {
            const gl = glLive();
            const lc = {};
            let ltotal = 0;
            for (const [k, v] of listeners) if (v) { lc[k] = v; ltotal += v; }
            const wurls = {};
            for (const r of live.workers) wurls[r.url] = (wurls[r.url] ?? 0) + 1;
            return {
                workers: live.workers.size,
                workerUrls: wurls,
                rafPending: rafPending.size,
                intervals: intervals.size,
                intervalSrc: [...intervals.values()].map((v) => `${v.ms}:${v.src.replace(/\s+/g, ' ').slice(0, 60)}`),
                timeouts: timeouts.size,
                gl: gl.length,
                glDetached: gl.filter((r) => r.kind === 'dom' && !r.canvas.deref()?.isConnected).length,
                glTypes: gl.map((r) => `${r.type}@${r.by}` + (r.kind === 'dom' && !r.canvas.deref()?.isConnected ? '(detached)' : '')),
                audio: [...live.audio].filter((a) => a.state !== 'closed').length,
                audioRunning: [...live.audio].filter((a) => a.state === 'running').length,
                ws: [...live.ws].filter((s) => s.readyState < 2).length,
                rtc: [...live.rtc].filter((p) => p.connectionState !== 'closed' && p.signalingState !== 'closed').length,
                listeners: ltotal,
                listenerTypes: lc,
                blobs,
                canvases: document.querySelectorAll('canvas').length,
                domNodes: document.getElementsByTagName('*').length,
            };
        },
        rafRate(ms = 1000) {
            return new Promise((res) => {
                const f0 = rafFired;
                let frames = 0;
                const t0 = performance.now();
                const tick = () => {
                    frames++;
                    if (performance.now() - t0 < ms) rAF(tick);
                    else res(frames ? (rafFired - f0) / frames : 0);
                };
                rAF(tick);
            });
        },
    };
})();
