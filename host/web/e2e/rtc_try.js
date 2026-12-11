// The WebRTC direct path end to end (host/net/src/webrtc.rs): real
// browsers, a real keeper run with --webrtc, a dev relay — no mocked
// channels.
//   r[verify model.live]
//
//   A and B boot against a keeper whose served ticket advertises the
//   `irohwebr` custom addr: connect() runs JSEP before the lit dial
//   and the keeper link selects `custom:` — the relay only remains as
//   a backup path. On a shared page their live link does the same.
//   C and D run with RTCPeerConnection stubbed out: every offer fails
//   in `new_pc`, the same flows still land over the relay. Finally the
//   A↔B datachannel is dropped mid-session (dropDirect): the link
//   falls back to the relay without dying, carries edits again, and
//   the surviving side's ICE repair timer rebuilds the direct path on
//   its own — no refreshDirect.
//
//     node e2e/rtc_try.js
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and `npm run wasm:net` so the pkg has dropDirect/directAdvertised.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { livePair } from './livenet.js';

// Two headless profiles on one machine: host candidates land as
// mDNS-obfuscated `*.local` names no other profile can resolve —
// real-IP candidates only with this flag (docs/multiplayer.md).
const WEBRTC_ARGS = ['--force-webrtc-ip-handling-policy=default'];
// What a browser with no WebRTC stack looks like to the wasm
// transport: every JSEP offer dies in `new_pc` and costs only a
// failed relayed handshake before the lit dial goes ahead.
const NO_RTC = `try { delete window.RTCPeerConnection } catch {}
window.RTCPeerConnection = class { constructor() { throw new Error('rtc stubbed for e2e') } };\nwindow.__litNoRtc = true;`;

const relay = await startRelay();
const keeper = await startKeeper(relay.url, { webrtc: true });
// The vite noLibrary middleware serves this as library.json `ticket`,
// so the visit dials the keeper's full endpoint addr — the way a
// deployment's baked ticket arrives (a --webrtc keeper's carries the
// custom addr, so connect() runs JSEP before the lit dial).
process.env.LIT_E2E_TICKET = keeper.ticket;
const { base, close } = await serve();
const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
const net = { url }; // livePair's surface: boots on `n.url`
console.log(`[rtc] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)} (webrtc)`);

const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const browsers = [];
const launch = async (label, args = []) => {
    const b = await Driver.launch({ args });
    browsers.push(b);
    b.label = label;
    return b;
};
const paths = (b) => b.eval(`__lit.net().paths()`, true);
const pathTo = async (b, id) => (await paths(b))[id] ?? '';
// DC-open latency read back out of [rtc] lines: the wasm logs
// `offer_to <id> dialing jsep at +Nms` and
// `jsep offer ok <id> — channel attached at +Mms`, both page-relative
// performance.now(). Returns ms dial→attach, or null.
const dcOpenMs = (b, remoteId) => {
    const all = b.consoleAll ?? [];
    const ls = all.filter((l) => l.includes(remoteId.slice(0, 16)));
    const src = ls.length ? ls : all;
    const num = (re) => src.map((l) => l.match(re)).filter(Boolean).map((m) => +m[1]);
    const dials = num(/dialing jsep at \+(\d+)ms/);
    const opens = num(/channel attached at \+(\d+)ms/);
    if (!dials.length || !opens.length) return null;
    return Math.max(...opens) - Math.min(...dials);
};

try {
    const A = await launch('A', WEBRTC_ARGS);
    const B = await launch('B', WEBRTC_ARGS);

    // ── browser↔keeper: the host link itself upgrades ────────────────
    await livePair(net, A, B, 'rtc-room');
    ok('two devices linked live on rtc-room', true);
    const kSel = await A.waitFor(
        `(() => { const p = __lit.net().paths()[${JSON.stringify(keeper.id)}] ?? ''; return p.includes('custom:') ? p : false })()`,
        { timeout: 60000, label: 'keeper link opens a datachannel path' },
    );
    ok(`keeper link carries a datachannel path (${kSel.slice(0, 80)})`, true);
    const kDc = dcOpenMs(A, keeper.id);
    console.log(`[timing] keeper-link JSEP dial→dc-open: ${kDc ?? '?'}ms`);
    ok(
        'keeper link rides the datachannel',
        await A.holds(`(__lit.net().paths()[${JSON.stringify(keeper.id)}] ?? '').startsWith('selected=custom:')`, { timeout: 30000 }),
        await pathTo(A, keeper.id),
    );

    // ── browser↔browser: the live link upgrades ─────────────────────
    const bId = await B.eval(`__lit.net().id`);
    const aId = await A.eval(`__lit.net().id`);
    const aSel = await A.waitFor(
        `(() => { const p = __lit.net().paths()[${JSON.stringify(bId)}] ?? ''; return p.startsWith('selected=custom:') ? p : false })()`,
        { timeout: 60000, label: 'A: live link selected the datachannel' },
    );
    ok(`A→B live link is direct (${aSel.slice(0, 80)})`, true);
    const pDc = dcOpenMs(A, bId) ?? dcOpenMs(B, aId);
    console.log(`[timing] peer-link JSEP dial→dc-open: ${pDc ?? '?'}ms`);
    ok(
        'B→A live link is direct',
        await B.holds(`(__lit.net().paths()[${JSON.stringify(aId)}] ?? '').startsWith('selected=custom:')`, { timeout: 60000 }),
        await pathTo(B, aId),
    );

    // Measurement evidence: path class, first-direct latency and ICE
    // candidate kinds. Timings vary; the assertions are directness and
    // upgrade inside the same 60s envelope the pathInfo proofs use.
    for (const [label, page] of [['A', A], ['B', B]]) {
        const t = await page.eval(`__lit.net().transport()`);
        console.log(`[measure] transport ${label}: ${JSON.stringify(t)}`);
        ok(`${label}: measured a direct path`, t.direct >= 1, JSON.stringify(t));
        ok(`${label}: measured first direct within 60s`, t.directWithin60s >= 1, JSON.stringify(t));
    }

    // Edits still cross — on the direct path, not just "a conn".
    await A.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn over_dc() { 1 }'); __lit.syncCards()`, true);
    await B.waitFor(`__lit.cards.some(c => c.text && c.text.includes('fn over_dc() { 1 }'))`, {
        timeout: 20000,
        label: 'card synced A→B over the direct path',
    });
    ok('edit synced over the direct path', (await B.eval('__lit.net().liveRx')) > 0);

    // ── mid-session channel death: the link survives on the relay ───
    await A.eval(`__lit.net().dropDirect(${JSON.stringify(bId)})`, true);
    ok(
        'dropped channel falls back to relay, no relink',
        await A.holds(`(__lit.net().paths()[${JSON.stringify(bId)}] ?? '').startsWith('selected=relay:')`, { timeout: 30000 }),
        await pathTo(A, bId),
    );
    await B.eval(`__lit.doc.addCard(40, 200, 400, 'code', 'fn after_drop() { 2 }'); __lit.syncCards()`, true);
    await A.waitFor(`__lit.cards.some(c => c.text && c.text.includes('fn after_drop() { 2 }'))`, {
        timeout: 20000,
        label: 'card synced B→A after channel drop',
    });
    ok('link still carries edits on the relay path', true);

    // Repair is ICE-state driven — no refreshDirect here. The surviving
    // side's `failed` timer re-offers on its own (offerer ~0.5s,
    // answerer ~4.5s), the other side answers, and the datachannel
    // reattaches. Edits in the gap ride the relay.
    await B.eval(`__lit.doc.addCard(40, 360, 400, 'code', 'fn during_repair() { 3 }'); __lit.syncCards()`, true);
    await A.waitFor(`__lit.cards.some(c => c.text && c.text.includes('fn during_repair() { 3 }'))`, {
        timeout: 20000,
        label: 'card synced B→A while the channel is down',
    });
    ok('edits flow on relay while repair is pending', true);
    const repSel = await A.waitFor(
        `(() => { const p = __lit.net().paths()[${JSON.stringify(bId)}] ?? ''; return p.startsWith('selected=custom:') ? p : false })()`,
        { timeout: 60000, label: 'ICE repair re-opens the datachannel' },
    );
    ok(`channel restored by ICE repair, no refreshDirect (${repSel.slice(0, 60)})`, true);
    ok(
        'peer re-offered on its ICE timer',
        (B.consoleAll ?? []).some((l) => l.includes('repair: re-offering')) ||
            (A.consoleAll ?? []).some((l) => l.includes('jsep conn inbound')),
        'no repair re-offer in [rtc] logs',
    );
    await B.eval(`__lit.doc.addCard(40, 520, 400, 'code', 'fn post_repair() { 4 }'); __lit.syncCards()`, true);
    await A.waitFor(`__lit.cards.some(c => c.text && c.text.includes('fn post_repair() { 4 }'))`, {
        timeout: 20000,
        label: 'card synced B→A after repair',
    });
    ok('edits flow after repair', true);

    // ── WebRTC unavailable: same flows, relay-only ──────────────────
    const C = await launch('C', WEBRTC_ARGS);
    const D = await launch('D', WEBRTC_ARGS);
    for (const d of [C, D])
        await d.send('Page.addScriptToEvaluateOnNewDocument', { source: NO_RTC });
    await livePair(net, C, D, 'rtc-room');
    ok('rtc-stubbed devices still link live', true);
    const cId = await C.eval(`__lit.net().id`);
    const dId = await D.eval(`__lit.net().id`);
    // The live link exists, so every offer already had its chance:
    // connect-time JSEP died in new_pc and the +3s refreshDirect ran.
    // Nothing left to wait on — a `custom:` path can never appear.
    await C.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn no_rtc() { 3 }'); __lit.syncCards()`, true);
    await D.waitFor(`__lit.cards.some(c => c.text && c.text.includes('fn no_rtc() { 3 }'))`, {
        timeout: 20000,
        label: 'card synced C→D over relay',
    });
    ok('edits still sync with WebRTC stubbed', (await D.eval('__lit.net().liveRx')) > 0);
    const cPaths = await paths(C);
    ok('peer link is relay-only without WebRTC', !(cPaths[dId] ?? '').includes('custom:'), cPaths[dId]);
    ok('keeper link is relay-only without WebRTC', !(cPaths[keeper.id] ?? '').includes('custom:'), cPaths[keeper.id]);
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 500));
    for (const d of browsers)
        for (const line of (d.consoleAll ?? []).filter((l) => l.includes('[rtc]')).slice(-8)) console.log(`  [${d.label}] ${line}`);
}

for (const r of results) console.log(r);
for (const d of browsers) await d.close().catch(() => {});
await close();
keeper.stop();
relay.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
