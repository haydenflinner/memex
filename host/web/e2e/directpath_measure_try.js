// Fast direct-path measurement probe: real browsers, keeper and relay.
// Proves parallel JSEP upgrade, records first-direct latency and the
// privacy-reduced ICE candidate classes. rtc_try.js remains the full
// repair/fallback matrix.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { livePair } from './livenet.js';

const WEBRTC_ARGS = ['--force-webrtc-ip-handling-policy=default'];
const relay = await startRelay();
const keeper = await startKeeper(relay.url, { webrtc: true });
process.env.LIT_E2E_TICKET = keeper.ticket;
const { base, close } = await serve();
const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
const net = { url };
const browsers = [];
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};

try {
    const A = await Driver.launch({ args: WEBRTC_ARGS });
    const B = await Driver.launch({ args: WEBRTC_ARGS });
    browsers.push(A, B);
    await livePair(net, A, B, 'directpath-measure');
    const bId = await B.eval('__lit.net().id');
    const aId = await A.eval('__lit.net().id');
    await A.waitFor(`(__lit.net().paths()[${JSON.stringify(bId)}] ?? '').startsWith('selected=custom:')`, { timeout: 20000, label: 'A peer path direct' });
    await B.waitFor(`(__lit.net().paths()[${JSON.stringify(aId)}] ?? '').startsWith('selected=custom:')`, { timeout: 20000, label: 'B peer path direct' });
    // Let the wasm getStats probe (700ms after attach) land.
    await new Promise((r) => setTimeout(r, 1200));
    for (const [label, page] of [['A', A], ['B', B]]) {
        const t = await page.eval('__lit.net().transport()');
        const reports = await page.eval('__lit.net().pathReports()');
        console.log(`[measure] transport ${label}: ${JSON.stringify(t)}`);
        console.log(`[measure] reports ${label}: ${JSON.stringify(reports)}`);
        ok(`${label}: direct paths measured`, t.direct >= 2, JSON.stringify(t));
        ok(`${label}: first direct within 10s`, t.directWithin10s >= 2, JSON.stringify(t));
        ok(`${label}: ICE path classified`, Object.keys(t.iceKinds ?? {}).length > 0, JSON.stringify(t));
    }
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 500));
}

for (const d of browsers) await d.close().catch(() => {});
await close();
keeper.stop();
relay.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
