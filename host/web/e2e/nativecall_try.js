// Native WebRTC person-to-person call: two browser persons, a real ring,
// SDP/ICE over Nina live links, RTP audio+video both ways. Chrome's fake
// camera/mic supply media; UI presses are real input where the surface is
// the thing under test.
//
//     node e2e/nativecall_try.js
//
// r[verify model.live]

import { elapse } from './drive.js';
import { startNet } from './livenet.js';

const net = await startNet();
const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    '--mute-audio',
    // Separate browser profiles otherwise see only mDNS-obfuscated
    // host candidates they cannot resolve (rtc_try.lina documents this).
    '--force-webrtc-ip-handling-policy=default',
];
const [A, B] = await net.browsers(2, { args: MEDIA_ARGS });
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const so = (expr) => `__lit.social()${expr}`;
const rtc = (expr) => `(() => { const r = __lit.net().rtc(); return ${expr || 'r'}; })()`;
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const sum = (xs) => xs.reduce((a, b) => a + b, 0);

try {
    for (const d of [A, B]) await d.boot(net.url);
    for (const d of [A, B]) await until(d, `__lit.network().connected`, 'linked to the host', 120000);
    for (const [d, name] of [[A, 'alice'], [B, 'bob']]) {
        await d.eval(`__lit.network().create(${js(name)})`, true);
        const err = await d.eval(`__lit.network().claim(${js(name)})`, true);
        if (err) throw new Error(`claim ${name}: ${err}`);
    }
    for (const d of [A, B]) await until(d, so('.ready'), 'social page made', 60000);
    const [pa, pb] = await Promise.all([A, B].map((d) => d.eval(`__lit.network().person`)));
    ok('two persons with social pages', !!(pa && pb));

    // Friend them first: this slice calls by Nina identity, not by a
    // public meeting-link capability.
    await A.eval(so(`.add('@bob')`), true);
    await until(B, so(`.toasts().some((t) => t.kind === 'request' && t.person === ${js(pa)})`), 'B friend request');
    const acceptErr = await B.eval(so(`.actOn('request', 'accept')`), true);
    await until(A, so(`.state(${js(pb)}) === 'friend'`), 'A sees friendship');
    ok('friendship established', !acceptErr, acceptErr);

    // The outgoing surface is real input: open Bob's profile in the
    // social guide and press its native WebRTC button.
    await A.eval(so(`.open({ person: ${js(pb)} })`));
    await until(A, `[...document.querySelectorAll('button')].some((b) => b.textContent.includes('WebRTC'))`, 'webRTC button visible', 15000);
    await A.clickQuery(`[...document.querySelectorAll('button')].find((b) => b.textContent.includes('WebRTC'))`);
    await until(A, rtc(`r.localAudioTracks === 1 && r.localVideoTracks === 1`), 'A native capture up', 20000);
    ok('caller captures mic and camera', true);
    await A.eval(so(`.open(null)`));
    const party = await A.eval(so('.party'));
    const callId = await A.eval(rtc('r.callId'));
    const recRtc = await A.eval(so(`.threads().find((t) => t.roster === ${js(party)})?.rtc`));
    ok('party thread carries the native call id', !!(party && callId && recRtc === callId), JSON.stringify({ party, callId, recRtc }));

    // The callee gets Nina's ordinary sealed ring surface, now marked as
    // native WebRTC, and answers with a real click.
    await until(B, so(`.toasts().some((t) => t.kind === 'ring' && /native WebRTC/.test(t.body ?? ''))`), 'B native ring', 30000);
    ok('incoming native call rings', true);
    await until(B, `document.querySelector('.toast.ring .acts button.go')`, 'answer button', 10000);
    await B.clickEl('.toast.ring .acts button.go');
    await until(B, so(`.party === ${js(party)}`), 'B joined the call party', 20000);
    await until(B, rtc(`r.localAudioTracks === 1 && r.localVideoTracks === 1`), 'B native capture up', 20000);
    ok('answer joins and captures', true);

    // ICE/DTLS connect peer-to-peer. The counters are the proof that JSEP
    // signaling crossed Nina live links in both directions; there is no
    // separate signaling server in this harness.
    await until(A, rtc(`r.peers.length === 1 && r.peers[0].connection === 'connected'`), 'A RTCPeerConnection connected', 45000);
    await until(B, rtc(`r.peers.length === 1 && r.peers[0].connection === 'connected'`), 'B RTCPeerConnection connected', 45000);
    ok('both RTCPeerConnections connected', true);
    const sigA = await A.eval(`JSON.stringify({ sent: ${rtc('r.signalsSent')}, got: ${rtc('r.signalsReceived')} })`, true);
    const sigB = await B.eval(`JSON.stringify({ sent: ${rtc('r.signalsSent')}, got: ${rtc('r.signalsReceived')} })`, true);
    const sa = JSON.parse(sigA);
    const sb = JSON.parse(sigB);
    ok('signaling crossed Nina both ways', sa.sent > 0 && sa.got > 0 && sb.sent > 0 && sb.got > 0, `${sigA} / ${sigB}`);

    // RTP measurements: decoded video frames and inbound audio RTP packets
    // increase on both sides. These are browser WebRTC stats, not the
    // legacy WebCodecs/datagram counters.
    await until(A, rtc(`r.peers[0].videoFrames > 3 && r.peers[0].audioPackets > 20`), 'A receives B RTP', 45000);
    await until(B, rtc(`r.peers[0].videoFrames > 3 && r.peers[0].audioPackets > 20`), 'B receives A RTP', 45000);
    ok('audio and video RTP flow both ways', true);
    const measureA = JSON.parse(await A.eval(`JSON.stringify(__lit.net().rtc())`, true));
    const measureB = JSON.parse(await B.eval(`JSON.stringify(__lit.net().rtc())`, true));
    console.log(`[measure] A inbound ${JSON.stringify(measureA.peers[0])} signals ${measureA.signalsSent}/${measureA.signalsReceived}`);
    console.log(`[measure] B inbound ${JSON.stringify(measureB.peers[0])} signals ${measureB.signalsSent}/${measureB.signalsReceived}`);
    ok(
        'RTP byte measurements are non-trivial',
        measureA.peers[0].audioBytes > 1000 && measureA.peers[0].videoBytes > 10000 && measureB.peers[0].audioBytes > 1000 && measureB.peers[0].videoBytes > 10000,
        JSON.stringify({ a: measureA.peers[0], b: measureB.peers[0] }),
    );

    // Pixel proof for video: the fake camera pattern reaches the remote
    // MediaStream and paints as a non-black, non-flat frame.
    const keyOnB = await B.eval(rtc(`r.peers[0].key`));
    const pix = await B.eval(`__lit.net().rtcPixels(${js(keyOnB)})`, true);
    const range = pix ? Math.max(...pix) - Math.min(...pix) : -1;
    ok('remote video pixels decoded', !!pix && sum(pix) > 0 && range > 5, `sum=${pix ? sum(pix) : 'null'} range=${range}`);

    // The in-call seed controls are real buttons. Track state flips in the
    // mesh; media stats are not asserted to stop because RTP mute behavior
    // is browser-dependent (muted tracks can still carry black/silence).
    const capture = (mic, cam, border) => `(() => {
        const buttons = [...document.querySelectorAll('.rtcme button')];
        return buttons.some((b) => b.textContent.trim() === '${mic}') &&
            buttons.some((b) => b.textContent.trim() === '${cam}') &&
            !!document.querySelector('.call-capture-border') === ${border};
    })()`;
    await until(A, capture('Mic live', 'Camera live', true), 'camera and mic live indicator', 10000);
    const laidOut = await A.eval(`(() => {
        const buttons = [...document.querySelectorAll('.rtcme .callcontrols button')];
        return buttons.length === 3 && new Set(buttons.map((b) => b.offsetTop)).size === 1 &&
            buttons.every((b) => b.offsetHeight >= 24 && b.querySelector('svg'));
    })()`);
    ok('local controls are drawn, at least 24px high, and in one row', laidOut);
    await A.clickQuery(`[...document.querySelectorAll('.rtcme button')].find((b) => b.title === 'mic on/off')`);
    await until(A, rtc(`r.micOn === false`), 'A mic muted', 10000);
    await until(A, capture('Mic off', 'Camera live', true), 'camera alone keeps border on', 10000);
    await A.clickQuery(`[...document.querySelectorAll('.rtcme button')].find((b) => b.title === 'camera on/off')`);
    await until(A, rtc(`r.camOn === false`), 'A camera off', 10000);
    await until(A, capture('Mic off', 'Camera off', false), 'no border when both devices off', 10000);
    ok('mute and camera-off controls work', true);
    await A.clickQuery(`[...document.querySelectorAll('.rtcme button')].find((b) => b.title === 'mic on/off')`);
    await A.clickQuery(`[...document.querySelectorAll('.rtcme button')].find((b) => b.title === 'camera on/off')`);
    await until(A, rtc(`r.micOn === true && r.camOn === true`), 'A media re-enabled', 10000);

    // SDP is ephemeral signaling, not page content. Check while the
    // party document is certainly live: no offer, answer or candidate
    // may be written into the CRDT the user has open.
    const docSrc = await A.eval(`__lit.liveDocSource('thread-' + ${js(party)})`, true);
    ok('party document is live for inspection', typeof docSrc === 'string');
    ok('no SDP/ICE persisted into the party document', typeof docSrc === 'string' && !/v=0|a=candidate/.test(docSrc));

    // The answering side hangs up with the in-call button. Its peer
    // connection and capture close, and the caller's mesh drops the far
    // peer and then its own capture — a one-to-one call does not leave a
    // lone camera running. Both surfaces use the same leave-party hangup
    // path, so this exercises the symmetric control rather than a test-only hook.
    await B.clickQuery(`[...document.querySelectorAll('.rtcme button')].find((b) => b.title === 'hang up')`);
    await until(B, rtc(`r.phase === 'idle'`), 'B native call ended', 15000);
    await until(A, rtc(`r.peers.length === 0`), 'A remote peer dropped', 20000);
    await until(A, rtc(`r.phase === 'idle'`), 'A native capture ended after B hung up', 20000);
    await until(A, so(`.party === null`), 'A left the ended call party', 20000);
    ok('hangup tears down both sides of the call', true);

    // Ring lifecycle edge cases. A caller who hangs up before an answer
    // retracts the incoming-call surface; a callee's decline ends the
    // caller's native session instead of leaving a lone camera running.
    await A.eval(so(`.nativeCall(${js(pb)})`), true);
    await until(A, rtc(`r.localAudioTracks === 1`), 'A capture for cancel test', 20000);
    const cancelParty = await A.eval(so('.party'));
    await until(B, so(`.toasts().some((t) => t.kind === 'ring' && /native WebRTC/.test(t.body ?? ''))`), 'B cancel-test ring', 30000);
    await A.eval(so(`.leaveParty()`), true);
    await elapse(300, 'cancel note crosses');
    await until(B, so(`.toasts().every((t) => t.kind !== 'ring')`), 'cancel dismisses B ring', 10000);
    await until(A, rtc(`r.phase === 'idle'`), 'A cancel capture stopped', 10000);
    await until(B, `!${so(`.threads().find((t) => t.roster === ${js(cancelParty)})?.rtc`)}`, 'B cancel token retired', 10000);
    ok('caller cancel retracts the ring', true);

    await A.eval(so(`.nativeCall(${js(pb)})`), true);
    await until(A, rtc(`r.localAudioTracks === 1`), 'A capture for decline test', 20000);
    await until(B, so(`.toasts().some((t) => t.kind === 'ring' && /native WebRTC/.test(t.body ?? ''))`), 'B decline-test ring', 30000);
    const declineErr = await B.eval(so(`.actOn('ring', 'decline')`), true);
    await until(A, so(`.party === null`), 'A leaves after decline', 20000);
    await until(A, rtc(`r.phase === 'idle'`), 'A decline capture stopped', 10000);
    ok('callee decline ends the caller session', !declineErr, declineErr);

    await elapse(500, 'final stats settle');
    const endA = await A.eval(`JSON.stringify(${rtc('')})`, true);
    const endB = await B.eval(`JSON.stringify(${rtc('')})`, true);
    console.log(`  [final A rtc] ${endA}`);
    console.log(`  [final B rtc] ${endB}`);
} catch (e) {
    ok('run', false, String(e).slice(0, 500));
    for (const [n, d] of [['A', A], ['B', B]]) {
        const st = await d.eval(`JSON.stringify({ rtc: __lit.net().rtc(), party: __lit.social().party, toasts: __lit.social().toasts(), status: __lit.status })`, true).catch((err) => String(err));
        console.log(`  [${n}] ${String(st).slice(0, 1600)}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 10)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
process.exit(0);
