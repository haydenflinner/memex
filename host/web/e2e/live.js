// A long-lived app session to poke at: vite + one Chrome, booted once,
// driven over a tiny HTTP API instead of re-running a script per try.
//
//   node e2e/live.js [--show] [--port 7399] [--size 1600x1000] [--freeze]
//                    [--agent 4391] [--profile DIR]
//
// `--agent PORT` opens the app with `?agent=PORT`, attached to the
// agent bridge on that port (start `literate-agent-mcp --port PORT`).
// `--profile DIR` keeps the Chrome profile in DIR between sessions,
// with the vite port it used, so a restart reopens the same origin and
// every page in its IndexedDB is still there. Without it the profile is
// a temporary one, and a restart loses every page not exported.
//
//   curl -s localhost:7399/eval -d '__lit.doc.name()'        → {"value": …}
//   curl -s localhost:7399/eval -d 'await __lit.openPage("pong")'
//   curl -s 'localhost:7399/shot?out=/tmp/a.png'             → writes a PNG
//   curl -s localhost:7399/mouse -d '{"type":"mousePressed","x":10,"y":20}'
//   curl -s localhost:7399/key -d 'Enter'
//   curl -s localhost:7399/cdp -d '{"method":"Page.reload"}'
//   curl -s 'localhost:7399/cast?dir=/tmp/c&ms=2000'         → real-time frames for 2s,
//                                                            [{file, t}] (t in seconds)
//   curl -s 'localhost:7399/rec/start?dir=/tmp/r&quality=85' → one screencast that runs
//                                                            until /rec/stop: JPEG frames
//                                                            with timestamps (film/lib/realtime.mjs)
//   curl -s localhost:7399/rec/pause | /rec/resume           → stop and start writing frames
//   curl -s localhost:7399/rec/stop                          → {frames: [{file, t, rx}], ...}
//   curl -s localhost:7399/errors                            → console errors
//   curl -s localhost:7399/stack                             → debugger pause + callFrames
//   curl -s 'localhost:7399/stack?hold'                      → stay paused (probe frames via
//                                                            /cdp Debugger.evaluateOnCallFrame),
//                                                            /cdp Debugger.resume to continue
//   curl -s localhost:7399/quit
//
// Interrogating a HUNG page (verified): CDP commands on a page target are
// main-thread tasks. During a hard spin (one task that never yields) even
// Debugger.pause queues behind it, so /stack only answers once the wedge
// ends. What works mid-wedge:
//   * `ps -eo pid,%cpu,command | grep 'type=renderer'` (the spin is the
//     one at ~99% CPU) then `sample <pid> 2` for a full call graph
//     (native + JIT/wasm frames; needs no cooperation from the page).
//   * /cdp Runtime.terminateExecution. A real isolate interrupt, kills
//     the running task and frees the page (but loses the stack).
// A %CPU≈0 wedge means blocked-on-lock/GPU, not spinning. Sample shows
// mach_msg/semaphore waits instead.
//
// `/eval` bodies run as an async function body when they contain
// `await` or `return`, else as an expression. The app's base URL is
// printed at start. `LIT_BASE=<it> node e2e/<script>.mjs` reuses this
// vite too.
import { Driver, closeOnFail, parseChromeArgs } from './drive.js';
import { freePort, portFree, serve } from './serve.js';
import { createServer } from 'node:http';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const arg = (name, dflt) => {
    const i = process.argv.indexOf(name);
    if (i >= 0) return process.argv[i + 1];
    const eq = process.argv.find((a) => a.startsWith(`${name}=`));
    return eq ? eq.slice(name.length + 1) : dflt;
};
const PORT = Number(arg('--port', 7399));
const [W, H] = arg('--size', '1600x1000').split('x').map(Number);
const headless = !process.argv.includes('--show');
const AGENT = arg('--agent', null);
const KEEP = arg('--profile', null) ? resolve(arg('--profile')) : null;

// A kept profile is only useful at the same origin: IndexedDB is per
// origin, and the origin carries vite's port. The profile remembers it.
let vitePort = null;
if (KEEP) {
    mkdirSync(KEEP, { recursive: true });
    const file = join(KEEP, 'lit-vite-port');
    let last = null;
    try {
        last = Number(readFileSync(file, 'utf8').trim()) || null;
    } catch {}
    if (last && (await portFree(last))) vitePort = last;
    else {
        if (last) console.warn(`[live] vite port ${last} is taken: a new origin, so this profile's pages from before are not visible`);
        vitePort = await freePort();
    }
    writeFileSync(file, String(vitePort));
}

const { base, close } = await serve({ port: vitePort });
// Headless reserves ~140px of window chrome; pad so screencasts see
// the whole emulated viewport.
// Extra Chrome flags via env, e.g. WebRTC e2e needs real IPs instead of
// mDNS-hidden candidates (headless mDNS doesn't resolve across profiles):
//   LIT_CHROME_ARGS='--force-webrtc-ip-handling-policy=default' node e2e/live.js
const chromeArgs = parseChromeArgs(process.env.LIT_CHROME_ARGS ?? '');
const driver = await Driver.launch({ headless, profile: KEEP, args: [`--window-size=${W},${H + 200}`, ...chromeArgs] });
// Stopping the session any way but /quit (Ctrl-C, a SIGTERM from a task
// runner) closes Chrome and vite too. Before, only /quit did, and each
// stopped session left both running (docs/devlog/themepolish-2026-12-01.md).
// serve.js also kills vite on exit and polls for a SIGKILL'd parent; this
// handler adds Chrome and its profile directory.
let stopping = false;
for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.on(sig, () => {
        if (stopping) return;
        stopping = true;
        const hard = setTimeout(() => process.exit(1), 3000);
        hard.unref();
        void driver
            .close()
            .catch(() => {})
            .finally(() => {
                close();
                process.exit(0);
            });
    });
}
const appUrl = AGENT ? `${base}${base.includes('?') ? '&' : '?'}agent=${Number(AGENT)}` : base;
// A boot that fails (the app never sets __lit in 240 s, a CDP call
// refused) closes Chrome and vite before node exits. It used to exit
// with Chrome still running, and the next session met the orphan.
await closeOnFail(driver, async () => {
    await driver.send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 1, mobile: false });
    // --freeze: the page ignores the dev server's reloads and hot updates.
    // A film take needs one app that holds still for minutes, and on a
    // shared dev server another agent's edit reloads the page (a full
    // reload drops the take). The vite client keeps its socket, but never
    // hears `full-reload`, `update` or `prune`, nor the socket closing (a
    // restarted server would make it reload when it comes back).
    if (process.argv.includes('--freeze')) {
        await driver.send('Page.addScriptToEvaluateOnNewDocument', { source: `(() => {
            const W = window.WebSocket;
            const drop = (e) => {
                if (e.type === 'close' || e.type === 'error') return true;
                try { return ['full-reload', 'update', 'prune'].includes(JSON.parse(e.data).type); } catch { return false; }
            };
            window.WebSocket = new Proxy(W, { construct(T, args) {
                const ws = new T(...args);
                const p = args[1];
                if (p === 'vite-hmr' || (Array.isArray(p) && p.includes('vite-hmr'))) {
                    const add = ws.addEventListener.bind(ws);
                    ws.addEventListener = (type, fn, o) => add(type, (e) => { if (!drop(e)) fn.call(ws, e); }, o);
                    for (const k of ['onmessage', 'onclose', 'onerror'])
                        Object.defineProperty(ws, k, { set(fn) { add(k.slice(2), (e) => { if (!drop(e)) fn.call(ws, e); }); }, get() { return null; } });
                    window.__frozenHmr = (window.__frozenHmr ?? 0) + 1;
                }
                return ws;
            } });
        })();` });
    }
    await driver.navigate(appUrl);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
}, close).catch((e) => {
    console.error(`[live] boot failed, so Chrome and vite are stopped: ${e?.message ?? e}`);
    process.exit(1);
});
// With `--agent`, "live on" means the tab has attached to the bridge, so
// a caller's first tool call does not race the app's first poll.
if (AGENT)
    await driver
        .waitFor(`window.__lit?.agent === 'live'`, { timeout: 60000, label: 'agent bridge attached' })
        .catch(() => console.warn(`[live] the app has not attached to the agent bridge on ${AGENT}: is literate-agent-mcp --port ${AGENT} running?`));

async function evaluate(src) {
    const body = /\bawait\b|\breturn\b/.test(src) ? `(async () => { ${src} })()` : src;
    const r = await driver.send('Runtime.evaluate', {
        expression: body, awaitPromise: true, returnByValue: true,
    }, { timeout: 120000 });
    if (r.exceptionDetails)
        return { error: r.exceptionDetails.exception?.description ?? r.exceptionDetails.text };
    return { value: r.result.value };
}

// One continuous screencast for a real-time film take. Chrome sends a
// frame only when the page repaints, so a still page sends nothing; the
// recording opens with a screenshot. The Driver acks every frame itself.
// While paused, frames are not written, but the newest one is kept, so
// a resume can write the picture that is on screen at that moment.
let rec = null;
async function recStart(dir, { quality = 85, nth = 2 } = {}) {
    if (rec) await recStop();
    mkdirSync(dir, { recursive: true });
    rec = { dir, frames: [], paused: false, pauseAt: 0, held: null, seen: 0, on: true };
    const r = rec;
    const write = (data, t) => {
        const file = `${dir}/f${String(r.frames.length).padStart(6, '0')}.jpg`;
        writeFileSync(file, Buffer.from(data, 'base64'));
        r.frames.push({ file, t, rx: Date.now() / 1000 });
    };
    r.write = write;
    const first = await driver.send('Page.captureScreenshot', { format: 'jpeg', quality });
    write(first.data, Date.now() / 1000);
    // one-shot waits, re-armed before the next socket message can land
    r.loop = (async () => {
        while (r.on) {
            let ev;
            try {
                ev = await driver.waitEvent('Page.screencastFrame', { timeout: 2000 });
            } catch {
                continue; // a still page
            }
            if (!r.on) break;
            const { data, metadata } = ev.params;
            const t = Math.max(metadata.timestamp ?? Date.now() / 1000, r.frames.at(-1)?.t ?? 0);
            r.seen++;
            // a short grace after a pause: frames swapped before it arrive late
            if (r.paused && Date.now() / 1000 > r.pauseAt + 0.15) r.held = { data, t };
            else write(data, t);
        }
    })();
    await driver.send('Page.startScreencast', { format: 'jpeg', quality, everyNthFrame: nth, maxWidth: W, maxHeight: H });
    return { dir, t0: r.frames[0].t };
}
async function recStop() {
    const r = rec;
    if (!r) return { frames: [] };
    rec = null;
    r.on = false;
    await driver.send('Page.stopScreencast').catch(() => {});
    await r.loop.catch(() => {});
    const out = { dir: r.dir, frames: r.frames, seen: r.seen };
    // a take that failed may have cleared its folder since
    mkdirSync(r.dir, { recursive: true });
    writeFileSync(`${r.dir}/frames.json`, JSON.stringify(out));
    return out;
}

const read = (req) => new Promise((res) => {
    let s = '';
    req.on('data', (c) => (s += c));
    req.on('end', () => res(s));
});

createServer(async (req, res) => {
    const url = new URL(req.url, 'http://x');
    const reply = (obj) => {
        res.setHeader('content-type', 'application/json');
        res.end(JSON.stringify(obj) + '\n');
    };
    try {
        switch (url.pathname) {
            case '/eval':
                return reply(await evaluate(await read(req)));
            case '/shot': {
                const out = url.searchParams.get('out') ?? '/tmp/live.png';
                const clip = url.searchParams.get('clip')?.split(',').map(Number);
                const s = await driver.send('Page.captureScreenshot', {
                    format: 'png',
                    ...(clip ? { clip: { x: clip[0], y: clip[1], width: clip[2], height: clip[3], scale: 1 } } : {}),
                });
                writeFileSync(out, Buffer.from(s.data, 'base64'));
                return reply({ out });
            }
            case '/cast': {
                // Real time: the page's own animations (the error pulse,
                // drips, sparks) as they play. Chrome sends the next
                // screencast frame only after the last one is acked, so
                // a one-shot wait per frame drops nothing.
                const dir = url.searchParams.get('dir') ?? '/tmp/live-cast';
                const ms = Number(url.searchParams.get('ms') ?? 1000);
                const prefix = url.searchParams.get('prefix') ?? 'c';
                mkdirSync(dir, { recursive: true });
                const frames = [];
                const until = Date.now() + ms;
                // a still page repaints nothing and sends no frames, so the
                // cast opens with a screenshot and a quiet wait just ends it
                const first = await driver.send('Page.captureScreenshot', { format: 'png' });
                const file0 = `${dir}/${prefix}00000.png`;
                writeFileSync(file0, Buffer.from(first.data, 'base64'));
                frames.push({ file: file0, t: Date.now() / 1000 });
                const wait = () => driver.waitEvent('Page.screencastFrame', { timeout: Math.max(50, until - Date.now()) });
                let next = wait();
                // every other frame: 30 a second on a 60 Hz feed, half the PNG writes
                const nth = Number(url.searchParams.get('nth') ?? 2);
                await driver.send('Page.startScreencast', { format: 'png', everyNthFrame: nth });
                try {
                    while (Date.now() < until) {
                        let ev;
                        try {
                            ev = await next;
                        } catch {
                            break; // nothing moved before the end
                        }
                        const { data, sessionId, metadata } = ev.params;
                        next = wait();
                        const file = `${dir}/${prefix}${String(frames.length).padStart(5, '0')}.png`;
                        writeFileSync(file, Buffer.from(data, 'base64'));
                        frames.push({ file, t: Math.max(metadata.timestamp, frames.at(-1).t) });
                        await driver.send('Page.screencastFrameAck', { sessionId });
                    }
                } finally {
                    await driver.send('Page.stopScreencast').catch(() => {});
                    next.catch(() => {});
                }
                return reply({ value: frames });
            }
            case '/rec/start':
                return reply({ value: await recStart(url.searchParams.get('dir') ?? '/tmp/live-rec', {
                    quality: Number(url.searchParams.get('quality') ?? 85),
                    nth: Number(url.searchParams.get('nth') ?? 2),
                }) });
            case '/rec/pause':
                if (rec && !rec.paused) { rec.paused = true; rec.pauseAt = Date.now() / 1000; }
                return reply({ value: Date.now() / 1000 });
            case '/rec/resume': {
                const now = Date.now() / 1000;
                if (rec?.paused) {
                    rec.paused = false;
                    if (rec.held) rec.write(rec.held.data, rec.held.t);
                    rec.held = null;
                }
                return reply({ value: now });
            }
            case '/rec/stop':
                return reply({ value: await recStop() });
            case '/mouse': {
                const { type, x, y, ...opts } = JSON.parse(await read(req));
                await driver.mouse(type, x, y, opts);
                return reply({ ok: true });
            }
            case '/key':
                await driver.key((await read(req)).trim());
                return reply({ ok: true });
            case '/cdp': {
                const { method, params, sessionId } = JSON.parse(await read(req));
                return reply({ value: await driver.send(method, params ?? {}, { sessionId }) });
            }
            case '/stack': {
                // Interrogates a wedged page: Debugger.pause interrupts
                // running JS at the bytecode level, so this answers even
                // when /eval can't. Frames carry callFrameIds. `?hold`
                // keeps it paused so /cdp Debugger.evaluateOnCallFrame
                // can read locals off any frame.
                await driver.send('Debugger.enable');
                const paused = driver.waitEvent('Debugger.paused', { timeout: 8000 });
                await driver.send('Debugger.pause');
                const ev = await paused;
                const frames = ev.params.callFrames.map((f) => ({
                    fn: f.functionName || '(anon)',
                    url: f.url?.split('/').pop(),
                    line: f.location.lineNumber,
                    col: f.location.columnNumber,
                    callFrameId: f.callFrameId,
                }));
                if (!url.searchParams.has('hold'))
                    await driver.send('Debugger.resume').catch(() => {});
                return reply({ value: { reason: ev.params.reason, frames } });
            }
            case '/errors':
                return reply({ value: driver.consoleErrors.splice(0) });
            case '/quit':
                reply({ ok: true });
                await driver.close();
                close();
                process.exit(0);
            default:
                res.statusCode = 404;
                return reply({ error: `no ${url.pathname}` });
        }
    } catch (e) {
        return reply({ error: String(e?.message ?? e) });
    }
}).listen(PORT, '127.0.0.1', () => {
    // The ready line answers for the next step: with no kept profile the
    // pages made here go when the session stops (a harness time limit
    // stopped one mid-drawing and the page went with it).
    console.log(`live on http://127.0.0.1:${PORT} — app at ${appUrl}${KEEP ? ` — profile ${KEEP}` : " — temporary profile: pages made here are lost when this session stops (--profile DIR keeps them)"}`);
});
