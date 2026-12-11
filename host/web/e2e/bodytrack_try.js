// Body tracking (`host::pose()`): a page reads the joints a camera sees.
// Two persons on one page, linked live (e2e/livenet.js). The checks:
//
//   1. a mocked frame reaches the page with no camera at all;
//   2. a device's own camera runs the tracker, and stops when the game
//      stops reading;
//   3. a camera arriving in a call is the input on the other device,
//      whose own camera stays off (the phone-on-a-tripod setup).
//
// Chrome's fake camera shows rolling bars, not a person, so by default
// the checks prove the plumbing: the model loads, frames are tracked, the
// source is the right one. Give a clip of a person to prove the points
// too:
//
//     ffmpeg -loop 1 -i person.jpg -vf scale=640:480 -t 4 -r 15 -pix_fmt yuv420p person.y4m
//     LIT_POSE_CLIP=$PWD/person.y4m node e2e/bodytrack_try.js
//
// The model's weights come from huggingface.co, so this needs a network.
//
//     node e2e/bodytrack_try.js
// r[verify game.pose.ask]
// r[verify game.pose.frame]
// r[verify game.pose.field]
// r[verify game.pose.remote]
// r[verify game.pose.lockstep]

import { elapse } from './drive.js';
import { startNet, livePair } from './livenet.js';

const CLIP = process.env.LIT_POSE_CLIP;
const net = await startNet();
const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    '--mute-audio',
    ...(CLIP ? [`--use-file-for-fake-video-capture=${CLIP}`] : []),
];
const [A, B] = await net.browsers(2, { args: MEDIA_ARGS });
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const poll = (d, expr, { timeout = 30000, label = expr } = {}) => d.waitFor(expr, { timeout, label });
const state = async (d) => JSON.parse(await d.eval(`JSON.stringify(__lit.pose.state())`, true));

// One ring at the nose when a body is seen: `prims` is 1 or 0.
const gameSrc = `use game;

loop {
    let p = host::pose();
    if p.seen && p.nose.score > 0.3 {
        let (x, y) = game::to_world(p.nose.x, p.nose.y);
        game::ellipse(x - 10.0px, y - 10.0px, 20.0px, 20.0px, "#ffffff", "", 0.0px);
    }
    game::yield_frame();
}
`;

try {
    await livePair(net, A, B, 'pose-room', {
        prep: (d) => d.eval(`__lit.doc.addCard(40, 40, 800, 'code', ${JSON.stringify(gameSrc)}); __lit.syncCards()`, true),
    });
    ok('peers linked live on pose-room', true);

    // 1. A mocked frame: no camera, no model. The nose sits at field
    // (500, 600), y down from the field's top, and the ring is drawn there.
    const joints = Array.from({ length: 17 }, (_, i) => [500 + i, 600 - i, 0.9]);
    // Both devices play. Two players on a linked page is where lockstep
    // would start, and lockstep has no host block: the page must read
    // the body all the same.
    await A.eval(`__lit.game.on() || __lit.game.start()`, true);
    await poll(A, `__lit.game.frames() > 5`, { label: 'A plays' });
    await B.eval(`__lit.pose.mock(${JSON.stringify({ on: true, seen: true, age: 0.02, joints })})`, true);
    await B.eval(`__lit.game.on() || __lit.game.start()`, true);
    await poll(B, `__lit.game.frames() > 5 && __lit.game.prims() === 1`, { label: 'B draws the mocked nose' });
    ok('a mocked body reaches the page while two devices play', await A.eval(`__lit.game.on()`, true));
    const camMock = (await state(B)).camera;
    ok('a mock opens no camera', camMock === 'none', camMock);
    await B.eval(`__lit.game.stop()`, true);
    await B.eval(`__lit.pose.mock(null)`, true);

    // 2. A's own camera: the model loads and tracks frames.
    await A.eval(`__lit.game.on() || __lit.game.start()`, true);
    await poll(A, `__lit.pose.state().loaded && __lit.pose.state().camera === 'own' && __lit.pose.state().frames > 5`, {
        timeout: 90000,
        label: 'A tracks its own camera',
    });
    const sa = await state(A);
    ok('own camera: the tracker runs', sa.frames > 5 && !sa.error, JSON.stringify(sa));
    results.push(`info own camera: ${sa.ms.toFixed(1)} ms for one frame, ${sa.size?.join('x')}`);
    if (CLIP) {
        await poll(A, `__lit.game.prims() === 1`, { timeout: 20000, label: 'A sees the body in the clip' });
        ok('own camera: the body in the clip is seen', true);
    }
    // The game stops reading: the camera must go off by itself.
    await A.eval(`__lit.game.stop()`, true);
    await poll(A, `!__lit.game.on() && __lit.pose.state().camera === 'none'`, { timeout: 15000, label: 'A camera off after the game stops' });
    ok('the camera stops when no game reads it', true);

    // 3. A phone on a tripod: A sends its camera in a call. B plays, and
    // reads A's camera. B's own camera never opens.
    await A.eval(`__lit.net().call()`, true);
    await poll(B, `__lit.net().media().peers.length === 1 && __lit.net().media().peers[0].videoFrames > 3`, {
        timeout: 30000,
        label: 'B decoding A video',
    });
    const before = (await state(B)).frames;
    await B.eval(`__lit.game.on() || __lit.game.start()`, true);
    await poll(B, `__lit.pose.state().camera === 'remote' && __lit.pose.state().frames > ${before + 5}`, {
        timeout: 90000,
        label: 'B tracks the camera from the call',
    });
    const sb = await state(B);
    ok('a camera from a call is the input', sb.camera === 'remote' && !sb.error, JSON.stringify(sb));
    results.push(`info call camera: ${sb.ms.toFixed(1)} ms for one frame, ${sb.size?.join('x')}`);
    if (CLIP) {
        await poll(B, `__lit.game.prims() === 1`, { timeout: 20000, label: 'B sees the body through the call' });
        ok('call camera: the body in the clip is seen', true);
    }
    await elapse(1500, 'a second and a half of play on the call camera');
    const sb2 = await state(B);
    ok("the player's own camera stays off", sb2.camera === 'remote', sb2.camera);
} catch (e) {
    ok('run completed', false, String(e?.message ?? e).slice(0, 300));
    for (const [n, d] of [['A', A], ['B', B]]) {
        const g = await d.eval(`JSON.stringify({on: __lit.game.on(), frames: __lit.game.frames(), prims: __lit.game.prims(), log: __lit.game.log().slice(-3), pose: __lit.pose.state()})`, true).catch((x) => String(x));
        console.log(`  [${n}] ${g}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 6)) console.log(`  [${n} console] ${err}`);
    }
} finally {
    console.log(results.join('\n'));
    await net.stop();
}
process.exit(results.some((r) => r.startsWith('FAIL')) ? 1 : 0);
