// Video-call smoke: two persons on one page, linked live (e2e/livenet.js), Chrome's fake
// media devices (rolling test pattern + tone). A shares a page with B,
// both call. Then we check the far side's tile actually decoded frames
// and audio chunks flowed, in both directions, and that a hangup tears
// the tile down. Media rides datagrams: nothing lands in the CRDT.
//
//     node e2e/call_try.js

import { elapse } from './drive.js';
import { startNet, livePair } from './livenet.js';

const net = await startNet();

// Fake cam = green rolling bars, fake mic = a tone; fake-ui grants the
// permission prompt; autoplay unlocks AudioContext without a gesture.
const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    // headless getDisplayMedia: auto-pick a source instead of the picker
    '--auto-select-desktop-capture-source=Entire screen',
    '--mute-audio',
];
const [A, B] = await net.browsers(2, { args: MEDIA_ARGS });
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

// waitFor polls have been flaky in this harness; poll with eval ourselves.
async function poll(d, expr, { timeout = 30000, label = expr } = {}) {
    return d.waitFor(expr, { timeout, label });
}

try {
    await livePair(net, A, B, 'call-room');
    ok('peers linked live on call-room', true);

    // A calls, b should start decoding A's fake-camera frames.
    await A.eval(`__lit.net().call()`, true);
    await poll(A, `__lit.net().media().calling`, { timeout: 20000, label: 'A capturing' });
    ok('A local capture up', true);
    await poll(
        B,
        `__lit.net().media().peers.length === 1 && __lit.net().media().peers[0].videoFrames > 3`,
        { timeout: 30000, label: 'B decoding A video' },
    );
    ok('B decodes A video', true);

    // The tile canvas got real pixels, fake cam paints a pattern, so
    // the center shouldn't stay black.
    const lit = await B.eval(`(() => {
        const c = document.querySelector('.calltile .callframe canvas');
        if (!c) return -1;
        const d = c.getContext('2d').getImageData(c.width/2|0, c.height/2|0, 1, 1).data;
        return d[0] + d[1] + d[2];
    })()`, true);
    ok('B tile canvas painted (non-black center px)', lit > 0, `rgb-sum=${lit}`);

    // B calls back, bidirectional.
    await B.eval(`__lit.net().call()`, true);
    await poll(
        A,
        `__lit.net().media().peers.length === 1 && __lit.net().media().peers[0].videoFrames > 3`,
        { timeout: 30000, label: 'A decoding B video' },
    );
    ok('A decodes B video', true);

    // Voice (voice.ts): libopus wasm → datagrams → B's jitter-buffer
    // worklet. Open mic first, so the fake device's beeps all ship.
    await A.eval(`__lit.net().voiceMode('open')`, true);
    await poll(
        B,
        `__lit.net().media().peers[0].audioChunks > 25`,
        { timeout: 20000, label: 'B decoding A voice' },
    );
    ok('A→B voice frames decoded', true);
    const vst = await B.eval(`JSON.stringify(__lit.net().media().peers[0].voice)`, true);
    const v = JSON.parse(vst);
    ok(
        'B jitter buffer healthy on a local link',
        v && v.target >= 20 && v.target <= 120 && v.loss < 0.05 && v.delay < 200,
        vst,
    );
    await poll(B, `__lit.net().media().peers[0].talking`, { timeout: 10000, label: 'B sees A talking' });
    ok('B shows A talking', true);
    const micDb = await A.eval(`__lit.net().media().out.micDb`, true);
    ok('A meters its mic', micDb > -100, `micDb=${micDb}`);

    // Push-to-talk: nothing ships until the key is held.
    await A.eval(`__lit.net().voiceMode('ptt')`, true);
    await elapse(1200, 'let in-flight voice drain and a stats tick land');
    const c0 = await B.eval(`__lit.net().media().peers[0].audioChunks`, true);
    await elapse(1500, 'ptt idle window');
    const c1 = await B.eval(`__lit.net().media().peers[0].audioChunks`, true);
    ok('ptt released sends nothing', c1 - c0 <= 2, `${c0}→${c1}`);
    const s0 = await B.eval(`__lit.net().media().peers[0].voice.spurts`, true);
    await A.eval(`__lit.net().ptt(true)`, true);
    await poll(B, `__lit.net().media().peers[0].audioChunks > ${c1 + 20}`, { timeout: 10000, label: 'ptt held' });
    await A.eval(`__lit.net().ptt(false)`, true);
    ok('ptt held sends', true);
    // The release ends the spurt with an END packet: B's buffer goes
    // idle on it rather than concealing into a stall.
    await poll(B, `__lit.net().media().peers[0].voice.mode === 'idle'`, { timeout: 5000, label: 'END → idle' });
    const pv = JSON.parse(await B.eval(`JSON.stringify(__lit.net().media().peers[0].voice)`, true));
    ok('a ptt spurt ends on END, not a stall', pv.spurts === s0 + 1 && pv.expand <= 2, JSON.stringify(pv));

    // Voice activation (the default): Chrome's fake mic is continuous
    // sound RNNoise rates as speech, so the gate opens and stays open.
    await A.eval(`__lit.net().voiceMode('vad')`, true);
    await poll(A, `__lit.net().media().talking`, { timeout: 5000, label: 'vad opens' });
    ok('voice activation opens on the fake mic', true);

    // Positional voice: A's cursor on B's screen pans A's voice there.
    const aId = await B.eval(`__lit.net().media().peers[0].id`, true);
    const side = async (fx) => {
        const [x, y] = await B.eval(`__lit.s2p(innerWidth * ${fx}, innerHeight / 2)`, true);
        await A.eval(`__lit.net().cursor(${x}, ${y})`, true);
        await poll(
            B,
            `(() => { const s = __lit.net().spatial('${aId}'); return s && Math.abs(s.pan - ${fx < 0.5 ? -1 : 1} * 0.6) < 0.25; })()`,
            { timeout: 10000, label: `pan toward ${fx}` },
        );
    };
    await side(0.1);
    await side(0.9);
    ok('positional voice pans with the cursor', true);
    await A.eval(`__lit.net().voiceMode('open')`, true);

    // A lossy link: B reports the loss (ctl 'aq'), A's encoder starts
    // planning in-band FEC, and B rebuilds lost frames from it.
    await A.eval(`__lit.net().dropVoice(0.12)`, true);
    await poll(A, `__lit.net().media().out.peerLoss > 3`, { timeout: 15000, label: 'A hears B\'s loss report' });
    ok('receiver loss reports reach the sender', true);
    const f0 = await B.eval(`__lit.net().media().peers[0].voice.fec`, true);
    await poll(B, `__lit.net().media().peers[0].voice.fec > ${f0 + 10}`, { timeout: 15000, label: 'FEC rebuilds' });
    const lossy = JSON.parse(await B.eval(`JSON.stringify(__lit.net().media().peers[0].voice)`, true));
    ok('B rebuilds lost voice from FEC', lossy.fec > lossy.plc * 0.3, JSON.stringify(lossy));
    await A.eval(`__lit.net().dropVoice(0)`, true);
    if (process.env.CALL_SHOT) {
        // CALL_SHOT=<png path>: B's view mid-call, for eyeballing the strip.
        const { writeFileSync } = await import('node:fs');
        const shot = await B.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(process.env.CALL_SHOT, Buffer.from(shot.data, 'base64'));
    }

    // Screenshare mid-call: A swaps cam → screen, B's tile badges it
    // (hello v.kind re-emits with the reconfigured encoder).
    await A.eval(`__lit.net().shareScreen()`, true);
    await poll(A, `__lit.net().media().kind === 'screen'`, { timeout: 20000, label: 'A screen src' });
    ok('A swapped to screen', true);
    await poll(B, `__lit.net().media().peers[0].screen === true`, {
        timeout: 30000,
        label: 'B sees screen',
    });
    ok('B tile flags the share', true);
    await poll(B, `__lit.net().media().peers[0].videoFrames > 8`, {
        timeout: 20000,
        label: 'B still decoding',
    });
    ok('B keeps decoding screen frames', true);

    // B records the decoded tile → stop → a video card lands on the
    // shared page (canvas.captureStream + tapped audio → webm blob).
    const peerId = await B.eval(`__lit.net().media().peers[0].id`, true);
    const had = await B.eval(`__lit.cards.filter(c => c.kind === 'video').length`, true);
    await B.eval(`__lit.net().record('${peerId}')`, true);
    await poll(B, `__lit.net().media().recording === '${peerId}'`, { timeout: 10000 });
    await elapse(1600, 'a recording needs real seconds of media to be a clip');
    await B.eval(`__lit.net().record('${peerId}')`, true);
    await poll(
        B,
        `__lit.cards.filter(c => c.kind === 'video').length > ${had}`,
        { timeout: 20000, label: 'video card' },
    );
    ok('recorded tile landed as a video card', true);

    // And back to camera, hello re-badges the tile.
    await A.eval(`__lit.net().shareScreen()`, true);
    await poll(B, `__lit.net().media().peers[0].screen === false`, {
        timeout: 30000,
        label: 'B sees cam again',
    });
    ok('swap back to cam re-badges', true);

    // Peer tile carries the caller's presence name.
    const peerName = await B.eval(`__lit.net().media().peers[0].name`, true);
    ok('peer tile labelled with presence name', !!peerName && peerName !== 'peer', peerName);

    // Hangup tears the far tile down.
    await A.eval(`__lit.net().hangup()`, true);
    await poll(B, `__lit.net().media().peers.length === 0`, { timeout: 15000, label: 'bye' });
    ok('hangup drops the remote tile', true);

    // And nothing media-shaped persisted into the synced doc.
    const clean = await B.eval(
        `!__lit.doc.source().includes('vp8') && !__lit.doc.source().includes('opus')`,
        true,
    );
    ok('media stayed out of the CRDT', clean);
} catch (e) {
    ok('run', false, String(e).slice(0, 400));
    for (const [n, d] of [['A', A], ['B', B]]) {
        const m = await d.eval(`JSON.stringify(__lit?.net?.().media?.() ?? null)`, true).catch(() => '');
        console.log(`  [${n} media] ${m}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 8))
            console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
