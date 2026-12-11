// Voice between two machines through one hub (devlog-windows-voice).
// A local Chrome and a browser on ANOTHER machine join one 🔊 lounge
// on a shared hub and hear each other. voiceroom_try.js proves the
// room on one machine with a private keeper. This proves the seam
// that test cannot: a second OS, a second network stack, and the hub
// as the rendezvous, with the opus frames riding a browser-to-browser
// iroh link.
//
// The remote browser must load the SAME origin as the local one (the
// keeper ticket names the relay as http://localhost:3340, so both
// sides must reach the hub at localhost). Reverse-tunnel it:
//
//   ssh -R 127.0.0.1:5211:127.0.0.1:5211 -R 127.0.0.1:3340:127.0.0.1:3340 \
//       -L 127.0.0.1:19333:127.0.0.1:9333 me@pc \
//       chrome --headless=new --remote-debugging-port=9333 \
//       --use-fake-device-for-media-stream --use-fake-ui-for-media-stream \
//       --autoplay-policy=no-user-gesture-required about:blank
//   LIT_BASE=http://localhost:5211/ REMOTE_CDP=19333 node e2e/voice_lan_try.js
//
// The script writes persons and one community into the hub's world
// (names carry a random suffix), and leaves the room at the end.
import { Driver } from './drive.js';
import { remoteTab } from './remotecdp.js';

const BASE = process.env.LIT_BASE ?? 'http://localhost:5211/';
const REMOTE = Number(process.env.REMOTE_CDP ?? 19333);
const js = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

const MEDIA_ARGS = ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required'];
const M = await Driver.launch({ args: MEDIA_ARGS });
let W;
const co = (expr) => `__lit.communities()${expr}`;
const heard = (dev, n) => `__lit.net().media().peers.some((p) => p.key === ${js(dev)} && p.audioChunks > ${n})`;
const stats = (dev) => `(() => { const p = __lit.net().media().peers.find((q) => q.key === ${js(dev)}); return p && { audioChunks: p.audioChunks, voice: p.voice }; })()`;
const t0 = Date.now();
const lap = () => `${((Date.now() - t0) / 1000).toFixed(1)}s`;
const report = {};
try {
    W = await remoteTab(REMOTE, BASE);
    await M.boot(BASE);
    await Promise.all([
        M.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'mac linked' }),
        W.waitFor(`window.__lit && __lit.network().connected`, { timeout: 120000, label: 'remote linked' }),
    ]);
    report.linked = lap();
    report.ua = { mac: await M.eval('navigator.userAgent'), remote: await W.eval('navigator.userAgent') };
    ok('both browsers link to the hub', true);

    const tag = Math.random().toString(36).slice(2, 7);
    const names = [`wv-mac-${tag}`, `wv-win-${tag}`];
    for (const [d, n] of [[M, names[0]], [W, names[1]]]) {
        await d.eval(`__lit.network().create(${js(n)})`, true);
        const err = await d.eval(`__lit.network().claim(${js(n)})`, true);
        if (err) throw new Error(`claim ${n}: ${err}`);
    }
    await M.waitFor(`__lit.social().ready`, { timeout: 60000, label: 'mac social' });
    await W.waitFor(`__lit.social().ready`, { timeout: 60000, label: 'remote social' });
    const [dm, dw] = [await M.eval(`__lit.net().id`), await W.eval(`__lit.net().id`)];

    const group = await M.eval(co(`.create(${js(`winvoice ${tag}`)})`), true, 120000);
    const mine = `.list().find((c) => c.group === ${js(group)})?.channels.find((ch) => ch.voice)?.roster`;
    await M.waitFor(co(mine), { timeout: 60000, label: 'mac sees its lounge' });
    const lounge = await M.eval(co(mine));
    ok('the community comes with a 🔊 lounge', !!lounge);
    const link = await M.eval(co(`.invite(${js(group)}, { uses: 2 })`), true);
    await W.eval(co(`.join(${js(link)})`), true, 90000);
    await W.waitFor(co(`.list().some((c) => c.channels.some((ch) => ch.roster === ${js(lounge)} && ch.voice))`), { timeout: 60000, label: 'remote sees the lounge' });
    report.joined = lap();
    ok('the remote browser joins through the invite', true);

    await M.eval(co(`.joinVoice(${js(lounge)})`), true, 30000);
    await W.eval(co(`.joinVoice(${js(lounge)})`), true, 30000);
    await W.waitFor(heard(dm, 25), { timeout: 60000, label: 'remote hears mac' });
    await M.waitFor(heard(dw, 25), { timeout: 60000, label: 'mac hears remote' });
    report.heard = lap();
    ok('each side decodes the other side\'s voice', true);

    // 5 s of steady flow: frames counted, jitter buffer stats, link path.
    const before = { m: await M.eval(stats(dw)), w: await W.eval(stats(dm)) };
    await sleep(5000);
    const after = { m: await M.eval(stats(dw)), w: await W.eval(stats(dm)) };
    report.framesIn5s = { macHeard: after.m.audioChunks - before.m.audioChunks, remoteHeard: after.w.audioChunks - before.w.audioChunks };
    report.voice = { mac: after.m.voice, remote: after.w.voice };
    report.paths = { mac: await M.eval(`__lit.net().paths()`), remote: await W.eval(`__lit.net().paths()`) };
    ok('voice keeps flowing (≥150 of 250 frames in 5 s each way)', report.framesIn5s.macHeard >= 150 && report.framesIn5s.remoteHeard >= 150, js(report.framesIn5s));

    await M.eval(co(`.leaveVoice()`), true);
    await W.eval(co(`.leaveVoice()`), true);
} catch (e) {
    ok('run', false, e.message);
} finally {
    console.log(JSON.stringify(report, null, 1));
    for (const r of results) console.log(r);
    if (W?.errors.length) console.log('remote exceptions:', W.errors.slice(0, 5));
    await W?.close().catch(() => {});
    await M.close().catch(() => {});
    process.exit(results.every((r) => r.startsWith('ok')) ? 0 : 1);
}
