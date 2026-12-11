// ⚡/typeset-module, measurement: how long a cold reader waits for the
// first typeset prose on a text page, with the standalone typeset module
// and with the old path (`?typeset=eval`: bakes wait for the full module).
// Fresh profile per run, HTTP cache off, service worker bypassed, phone
// viewport. The network is throttled for the page and for every worker
// (page-level throttling does not reach a dedicated worker, and the
// workers fetch the wasm). Each run boots `?demo` (no dev bundle mint,
// no front door, so nothing past the boot module is fetched), adds one
// prose card to a blank page, and times the card to its first SVG bake.
// Every .wasm transfer is printed.
//
//   LIT_BASE=http://127.0.0.1:5173/ ../../tools/build-lock node e2e/typeset_coldload_try.js [lessons/x.memex] [mbps] [module,eval] [runs]
//
// One mode per lock hold if a run is slow (the lock stops a job at 5 min).
//
// Prints one line per run and the medians. A measurement, not a pass/fail
// test (typeset_module_try.js is the test).
import { readFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

// The prose: a real chapter opening (Nina at Work's preface), or the
// `.memex` file named by the first argument.
const LIT = process.argv[2] ?? 'lessons/work/00-preface.memex';
const PROSE = readFileSync(new URL(`../${LIT}`, import.meta.url), 'utf8');
const PAGE = LIT;
const MBPS = Number(process.argv[3] ?? 40);
const MODES = (process.argv[4] ?? 'module,eval').split(',');
const RUNS = Number(process.argv[5] ?? 1);
const { base: BASE, close: closeVite } = await serve();

/// The page's own clock: a script that runs before the app polls every
/// 10 ms and stamps `performance.now()` when the app has booted and when
/// the first prose bake lands after the open (`__armed`). CDP polling
/// from outside is too coarse.
const STAMP = `(() => {
    const t = setInterval(() => {
        const L = window.__lit;
        if (L && L.cards !== undefined && window.__tBoot === undefined) window.__tBoot = performance.now();
        if (window.__armed && L && Object.values(L.proseBmp ?? {}).some((b) => b && b.svg)) {
            window.__tProse = performance.now();
            clearInterval(t);
        }
    }, 10);
})();`;

async function once(mode) {
    const d = await Driver.launch();
    try {
        const net = { offline: false, latency: 40, downloadThroughput: (MBPS * 1e6) / 8, uploadThroughput: (MBPS * 1e6) / 8 };
        // Workers fetch the wasm modules, and page-level throttling does not
        // reach them: attach to each worker as it starts (paused), throttle
        // it the same, then let it run.
        const workers = [];
        // Every .wasm transfer, page or worker: wire bytes and when it ended.
        const urls = new Map();
        const starts = new Map();
        const wasm = [];
        let tNav = 0;
        d.ws.addEventListener('message', (m) => {
            let msg;
            try { msg = JSON.parse(m.data); } catch { return; }
            const key = `${msg.sessionId ?? ''}:${msg.params?.requestId}`;
            if (msg.method === 'Network.requestWillBeSent') {
                urls.set(key, msg.params.request.url);
                starts.set(key, Date.now() - tNav);
            }
            if (msg.method === 'Network.loadingFinished') {
                const u = urls.get(key) ?? '';
                if (/\.wasm/.test(u)) wasm.push({ file: u.split('/').pop().split('?')[0], mb: +(msg.params.encodedDataLength / 1e6).toFixed(2), start: starts.get(key), end: Date.now() - tNav, worker: !!msg.sessionId });
            }
            if (msg.method !== 'Target.attachedToTarget') return;
            const { sessionId, targetInfo } = msg.params;
            workers.push(targetInfo.url.split('/').pop().split('?')[0]);
            (async () => {
                await d.send('Network.enable', {}, { sessionId }).catch(() => {});
                await d.send('Network.emulateNetworkConditions', net, { sessionId }).catch(() => {});
                await d.send('Runtime.runIfWaitingForDebugger', {}, { sessionId }).catch(() => {});
            })();
        });
        await d.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true });
        await d.send('Network.enable');
        await d.send('Network.setBypassServiceWorker', { bypass: true });
        await d.send('Network.setCacheDisabled', { cacheDisabled: true });
        // a phone: 390 x 844 CSS px at 3x, touch, mobile layout (the column)
        await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 3, mobile: true });
        await d.send('Emulation.setTouchEmulationEnabled', { enabled: true });
        await d.send('Network.emulateNetworkConditions', net);
        await d.send('Page.addScriptToEvaluateOnNewDocument', { source: STAMP });
        const q = mode === 'eval';
        tNav = Date.now();
        // `?demo` boots without the dev bundle mint and without the
        // front door, so no wasm beyond the boot module is fetched. Then a
        // blank page gets one prose card, the preface of Nina at Work: the
        // time is from adding the card to its first SVG bake, and it pays
        // for whichever module bakes prose (the typesetter alone, or the
        // full module before ⚡/typeset-module). Boot is the same either way.
        await d.navigate(`${BASE}?demo${q ? '&typeset=eval' : ''}`);
        await d.waitForApp();
        await d.openPage(`zz-coldload-${mode}`);
        const before = wasm.map((w) => w.file);
        const tCard = Date.now() - tNav;
        await d.eval(`(() => {
            window.__armed = true;
            window.__tOpen = performance.now();
            __lit.doc.addCard(120, 200, 520, 'prose', ${JSON.stringify(PROSE)});
            __lit.doc.dirty();
            __lit.syncCards();
            __lit.kick();
            return 0;
        })()`, true);
        await d.waitFor(`window.__tProse !== undefined`, { timeout: 240000, label: 'first prose bake', interval: 100 });
        const info = await d.eval(`(async () => { const m = await __lit.mod('typesetclient'); return { boot: Math.round(window.__tBoot), prose: Math.round(window.__tProse - window.__tOpen), down: m.typesetClient.down, nprose: __lit.cards.filter((c) => c.kind === 'prose').length }; })()`, true);
        await new Promise((r) => setTimeout(r, 500));
        return { ...info, workers: [...new Set(workers)].join(' '), wasm, before, tCard };
    } finally {
        await d.close();
    }
}

const med = (xs) => xs.slice().sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const res = { module: [], eval: [] };
for (let i = 0; i < RUNS; i++) {
    for (const mode of MODES) {
        const r = await once(mode);
        res[mode].push(r);
        console.log(`  ${mode.padEnd(6)} run ${i + 1}: boot ${r.boot} ms, card to first SVG bake ${r.prose} ms  (typeset worker down: ${r.down}; prose cards ${r.nprose}; workers ${r.workers})`);
        console.log(`      fetched before the card: ${r.before.join(' ') || 'nothing'}`);
        for (const w of r.wasm.filter((w) => w.mb > 1)) console.log(`      ${w.worker ? 'worker' : 'page  '} ${w.file} ${w.mb} MB, fetch ${w.start - r.tCard} .. ${w.end - r.tCard} ms from the card`);
    }
}
for (const mode of MODES)
    console.log(`median ${mode.padEnd(6)}: boot ${med(res[mode].map((r) => r.boot))} ms, card to first SVG bake ${med(res[mode].map((r) => r.prose))} ms  (${PAGE}, ${MBPS} Mbps)`);
await closeVite?.();
