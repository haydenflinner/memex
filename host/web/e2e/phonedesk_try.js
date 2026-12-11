// The phone desk: a call is page work, so the page keeps the log.
// Two persons on one page (e2e/livenet.js) with Chrome's fake media.
// A calls; both sides' `☎ call log` markdown card records the call —
// started, who's on the line, hangup — as ordinary page text that
// syncs like anything else. A hangup logs the far side leaving.
//
//     node e2e/phonedesk_try.js
//
import { elapse } from './drive.js';
import { startNet, livePair } from './livenet.js';

const net = await startNet();

const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    '--mute-audio',
];
const [A, B] = await net.browsers(2, { args: MEDIA_ARGS });
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

const LOG = '☎ call log';
const logText = (d) =>
    d.eval(`__lit.cards.filter((c) => c.kind === 'markdown' && c.text.startsWith(${JSON.stringify(LOG)})).map((c) => c.text).join('\\n')`, true);

try {
    await livePair(net, A, B, 'front desk');
    ok('two persons live on the desk page', true);

    // A dials. Open mic so the fake device's tone ships as speech.
    await A.eval(`__lit.net().voiceMode('open')`, true);
    await A.eval(`__lit.net().call()`, true);
    await A.waitFor(`__lit.net().media().calling`, { timeout: 20000, label: 'A capturing' });
    ok('the call is up', true);

    // A's log card opens with the start line.
    await A.waitFor(`__lit.cards.some((c) => c.text.startsWith(${JSON.stringify(LOG)}) && c.text.includes('call started'))`, {
        timeout: 20000,
        label: 'A log card',
    });
    ok('the call started lands in a page card', true);

    // Voice flows A → B (fake mic, open mode).
    await B.waitFor(`__lit.net().media().peers[0]?.audioChunks > 25`, { timeout: 30000, label: 'B hearing A' });
    ok('voice flows into the call', true);

    // B's own log card records the far end coming on the line — the
    // ring written down, though B never pressed call.
    await B.waitFor(`__lit.cards.some((c) => c.text.startsWith(${JSON.stringify(LOG)}) && c.text.includes('on the line'))`, {
        timeout: 20000,
        label: 'B log card',
    });
    ok('the answering side logs who is on the line', true);

    // The line names the caller by presence name, not the 'peer'
    // placeholder the conn shows before its hello lands.
    const NAMED = `__lit.cards.some((c) => c.text.split('\\n').some((l) => l.includes('on the line') && !l.includes('peer on the line')))`;
    await B.waitFor(NAMED, { timeout: 20000, label: 'B names the caller' });
    ok('the log names the caller', true);

    // B calls back; voice flows both ways. B's own log writes
    // 'call started' — every device keeps its own honest stream.
    await B.eval(`__lit.net().voiceMode('open')`, true);
    await B.eval(`__lit.net().call()`, true);
    await B.waitFor(`__lit.net().media().calling`, { timeout: 20000, label: 'B capturing' });
    await A.waitFor(`__lit.net().media().peers[0]?.audioChunks > 25`, { timeout: 30000, label: 'A hearing B' });
    ok('voice flows both ways', true);

    // The desk holds both devices' streams: A's page shows two
    // '☎ call log' cards — its own and the one B synced over.
    await A.waitFor(`__lit.cards.filter((c) => c.text.startsWith(${JSON.stringify(LOG)})).length >= 2`, {
        timeout: 30000,
        label: 'two log cards synced',
    });
    ok('both sides’ call logs land on the shared page', true);

    // The dial plan executes. A is the desk: a `☎ dial plan` card on
    // the shared page maps extensions — 0 the operator, 2 a page
    // transfer to 'agent-page'. B presses digits on the live call;
    // they arrive as ctl events (the telephone-event equivalent), the
    // desk logs the press, resolves the card, and routes the caller.
    await A.eval(`(() => {
        const d = __lit.doc;
        d.addCard(40, 40, 320, 'markdown',
            '☎ dial plan\\n\\n0 → operator\\n2 → page:agent-page the website agent\\n');
        d.dirty();
        return true;
    })()`, true);

    // An unmapped extension is refused in the desk's log, not silently
    // dropped.
    await B.eval(`__lit.net().dtmf('9')`, true);
    await B.eval(`__lit.net().dtmf('#')`, true);
    await A.waitFor(`__lit.cards.some((c) => c.text.includes('ext 9 — no route'))`, {
        timeout: 20000,
        label: 'unmapped ext refused',
    });
    ok('an unmapped extension is refused in the log', true);

    // A records the call — the clip lands as a video card (existing
    // path) and the log notes the recording honestly.
    const peerId = await A.eval(`__lit.net().media().peers[0].id`, true);
    await A.eval(`__lit.net().record('${peerId}')`, true);
    await elapse(1600, 'a recording needs real seconds of media');
    await A.eval(`__lit.net().record('${peerId}')`, true);
    await A.waitFor(`__lit.cards.some((c) => c.kind === 'video')`, { timeout: 20000, label: 'video card' });
    await A.waitFor(`__lit.cards.some((c) => c.text.includes('recording ●'))`, { timeout: 10000, label: 'log recording' });
    ok('a call recording lands as a video card and in the log', true);

    // Now the transfer: B dials 2. The press is logged, the plan
    // resolves, and the caller's page navigates to where the plan sent
    // them. A page transfer moves the caller's presence, so the desk
    // leg honestly ends there — the transfer is the call's last act.
    await B.eval(`__lit.net().dtmf('2')`, true);
    await B.eval(`__lit.net().dtmf('#')`, true);
    await A.waitFor(`__lit.cards.some((c) => c.text.includes("pressed '2'"))`, {
        timeout: 20000,
        label: 'desk logs the press',
    });
    await A.waitFor(`__lit.cards.some((c) => c.text.includes('ext 2 → the website agent'))`, {
        timeout: 20000,
        label: 'dial plan resolves',
    });
    ok('a dialed digit follows the dial-plan card', true);
    await B.waitFor(`__lit.doc.name() === 'agent-page'`, { timeout: 20000, label: 'caller transferred' });
    ok('the caller reaches the extension the card names', true);
    // B's own call-log card records the transfer, and it syncs back to
    // the desk page where A can read it.
    await A.waitFor(`__lit.cards.some((c) => c.text.startsWith(${JSON.stringify(LOG)}) && c.text.includes('transferred to the website agent'))`, {
        timeout: 20000,
        label: 'caller logs the transfer',
    });
    ok('the transfer is logged on the caller side', true);
    // And the caller can walk back to the desk *by name*: a page they
    // joined answers its bare name, no ghost namesake is minted.
    await B.eval(`__lit.openPage('front desk')`, true);
    await B.waitFor(`__lit.doc.name() === 'front desk'`, { timeout: 20000, label: 'back at the desk' });
    await B.waitFor(`__lit.cards.some((c) => c.text.includes('transferred to the website agent'))`, {
        timeout: 20000,
        label: 'caller reads its own log back at the desk',
    });
    ok('a shared page answers its own name', true);

    // Hang up the desk side: A's log closes the call.
    await A.eval(`__lit.net().hangup()`, true);
    await A.waitFor(`__lit.cards.some((c) => c.text.includes('call ended'))`, { timeout: 15000, label: 'A ended' });
    ok('hangups land in the log', true);

    // SpeechRecognition cannot run under the fake device here; where it
    // exists (a real browser, Android Chrome) `heard "…"` lines join the
    // same card. The 'ears on' marker is written only when it runs, so
    // its absence here is honest.
    const aLog = await logText(A);
    console.log('  [log card A]\n' + aLog.split('\n').map((l) => `    ${l}`).join('\n'));
} catch (e) {
    ok('run', false, String(e).slice(0, 400));
    for (const [n, d] of [['A', A], ['B', B]]) {
        const m = await d.eval(`JSON.stringify(__lit?.net?.().media?.() ?? null)`, true).catch(() => '');
        console.log(`  [${n} media] ${m}`);
        console.log(`  [${n} log] ${await logText(d).catch(() => '(none)')}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 8)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
