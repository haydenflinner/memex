// Screen sharing between two machines in a voice lounge
// (devlog-screen-share-2026-12-04). A local Chrome and a browser on
// another machine (its CDP port, tunnelled as in voice_lan_try.js) join
// one 🔊 lounge. The local side presses 🖥 (`shareScreen`): its room
// call gains a screen track. The remote side must badge the tile as a
// share, decode its frames, and show the same picture: the test reads a
// 32×18 grey grid of what the sender sends and of what the receiver
// decoded, and needs the scene to match (see `same`). Then the
// remote side tries to share back (best effort: a browser started from
// an SSH session may have no desktop to capture).
//
//   LIT_BASE=http://localhost:5211/ REMOTE_CDP=19333 node e2e/screen_lan_try.js
//   SCREEN_SHOT=<dir>   also writes the remote page and both grids as PNGs
//
// The remote Chrome needs --use-fake-device-for-media-stream,
// --use-fake-ui-for-media-stream and
// --auto-select-desktop-capture-source="Entire screen".
import { Driver } from './drive.js';
import { remoteTab } from './remotecdp.js';
import { writeFileSync, mkdirSync } from 'node:fs';
import { deflateSync } from 'node:zlib';

const BASE = process.env.LIT_BASE ?? 'http://localhost:5211/';
const REMOTE = Number(process.env.REMOTE_CDP ?? 19333);
const SHOT = process.env.SCREEN_SHOT ?? '';
const js = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const note = (name, detail) => results.push(`note ${name} — ${detail}`);

/// Pearson correlation of two equal-length grids.
function pearson(a, b) {
    const n = a.length;
    const ma = a.reduce((s, x) => s + x, 0) / n;
    const mb = b.reduce((s, x) => s + x, 0) / n;
    let sab = 0, saa = 0, sbb = 0;
    for (let i = 0; i < n; i++) {
        sab += (a[i] - ma) * (b[i] - mb);
        saa += (a[i] - ma) ** 2;
        sbb += (b[i] - mb) ** 2;
    }
    return saa && sbb ? sab / Math.sqrt(saa * sbb) : 0;
}
/// The grid shifted by (dx, dy) with wrap: the same pixels in the wrong
/// places, the control a real match must beat. (A mirror was too weak a
/// control: Chrome's fake desktop is nearly symmetric left to right.)
const roll = (g, w, h, dx, dy) => g.map((_, i) => g[((Math.floor(i / w) + dy) % h) * w + (((i % w) + dx) % w)]);
const spread = (g) => Math.max(...g) - Math.min(...g);

/// A grey grid as a PNG, each cell s×s pixels (the evidence files).
function gridPng(g, w, h, s = 12) {
    const W = w * s, H = h * s;
    const raw = Buffer.alloc((W + 1) * H);
    for (let y = 0; y < H; y++) {
        raw[y * (W + 1)] = 0;
        for (let x = 0; x < W; x++) raw[y * (W + 1) + 1 + x] = g[Math.floor(y / s) * w + Math.floor(x / s)];
    }
    const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
    const crc = (b) => { let c = 0xffffffff; for (const x of b) c = crcTable[(c ^ x) & 0xff] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
    const chunk = (type, data) => { const t = Buffer.from(type); const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const c = Buffer.alloc(4); c.writeUInt32BE(crc(Buffer.concat([t, data]))); return Buffer.concat([len, t, data, c]); };
    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(W, 0); ihdr.writeUInt32BE(H, 4); ihdr[8] = 8; ihdr[9] = 0;
    return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    '--auto-select-desktop-capture-source=Entire screen',
];
const M = await Driver.launch({ args: MEDIA_ARGS });
let W;
const co = (expr) => `__lit.communities()${expr}`;
const peer = (dev, field) => `__lit.net().media().peers.find((p) => p.key === ${js(dev)})?.${field}`;
const t0 = Date.now();
const lap = () => `${((Date.now() - t0) / 1000).toFixed(1)}s`;
const report = {};
if (SHOT) mkdirSync(SHOT, { recursive: true });

/// Sender's outgoing grid and receiver's decoded grid, sampled together.
async function compare(sender, receiver, senderDev, label) {
    const rs = [];
    let last;
    for (let i = 0; i < 3; i++) {
        const [a, b] = await Promise.all([sender.eval(`__lit.net().localPixels()`, true), receiver.eval(`__lit.net().pixels(${js(senderDev)})`, true)]);
        if (!a || !b) return { error: `no grid (sent ${!!a}, received ${!!b})` };
        rs.push({ r: +pearson(a, b).toFixed(3), control: +pearson(roll(a, 32, 18, 8, 6), b).toFixed(3), spread: spread(b) });
        last = { a, b };
        await sleep(700);
    }
    if (SHOT) {
        writeFileSync(`${SHOT}/${label}-sent.png`, gridPng(last.a, 32, 18));
        writeFileSync(`${SHOT}/${label}-received.png`, gridPng(last.b, 32, 18));
    }
    return { samples: rs, best: Math.max(...rs.map((x) => x.r)) };
}

try {
    W = await remoteTab(REMOTE, BASE);
    await M.boot(BASE);
    await Promise.all([
        M.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'mac linked' }),
        W.waitFor(`window.__lit && __lit.network().connected`, { timeout: 120000, label: 'remote linked' }),
    ]);
    report.linked = lap();
    const tag = Math.random().toString(36).slice(2, 7);
    for (const [d, n] of [[M, `ss-mac-${tag}`], [W, `ss-win-${tag}`]]) {
        await d.eval(`__lit.network().create(${js(n)})`, true);
        const err = await d.eval(`__lit.network().claim(${js(n)})`, true);
        if (err) throw new Error(`claim ${n}: ${err}`);
    }
    await M.waitFor(`__lit.social().ready`, { timeout: 60000, label: 'mac social' });
    await W.waitFor(`__lit.social().ready`, { timeout: 60000, label: 'remote social' });
    const [dm, dw] = [await M.eval(`__lit.net().id`), await W.eval(`__lit.net().id`)];
    const group = await M.eval(co(`.create(${js(`screens ${tag}`)})`), true, 120000);
    const mine = `.list().find((c) => c.group === ${js(group)})?.channels.find((ch) => ch.voice)?.roster`;
    await M.waitFor(co(mine), { timeout: 60000, label: 'mac sees its lounge' });
    const lounge = await M.eval(co(mine));
    const link = await M.eval(co(`.invite(${js(group)}, { uses: 2 })`), true);
    await W.eval(co(`.join(${js(link)})`), true, 90000);
    await W.waitFor(co(`.list().some((c) => c.channels.some((ch) => ch.roster === ${js(lounge)}))`), { timeout: 60000, label: 'remote sees the lounge' });
    await M.eval(co(`.joinVoice(${js(lounge)})`), true, 30000);
    await W.eval(co(`.joinVoice(${js(lounge)})`), true, 30000);
    await W.waitFor(`(${peer(dm, 'audioChunks')} ?? 0) > 10`, { timeout: 60000, label: 'remote hears mac' });
    await M.waitFor(`(${peer(dw, 'audioChunks')} ?? 0) > 10`, { timeout: 60000, label: 'mac hears remote' });
    report.inRoom = lap();
    ok('both are in the lounge and hear each other', true);

    // ── the Mac shares its screen into the room's call ──
    await M.eval(`__lit.net().shareScreen()`, true);
    await M.waitFor(`__lit.net().media().kind === 'screen'`, { timeout: 20000, label: 'mac screen source' });
    await W.waitFor(`${peer(dm, 'screen')} === true`, { timeout: 30000, label: 'remote badges the share' });
    ok('the remote tile shows a screen share', true);
    const f0 = (await W.eval(peer(dm, 'videoFrames'))) ?? 0;
    await sleep(5000);
    const f1 = (await W.eval(peer(dm, 'videoFrames'))) ?? 0;
    report.macShareFramesIn5s = f1 - f0;
    ok('the remote side decodes the share (≥20 frames in 5 s)', f1 - f0 >= 20, `${f1 - f0}`);
    report.macToRemote = await compare(M, W, dm, 'mac-to-win');
    // Chrome's fake desktop animates (the centre shape and the background
    // breathe), and the two grids are read a few hundred ms apart, so r is
    // not 1. The scene must still be the one sent: best r ≥ 0.5, and the
    // mean r at least 0.1 over the rolled control's mean.
    const mean = (xs) => xs.reduce((t, x) => t + x, 0) / xs.length;
    const same = (c) => (c.best ?? 0) >= 0.5 && mean(c.samples.map((x) => x.r)) >= mean(c.samples.map((x) => x.control)) + 0.1;
    ok('the received picture is the sent scene (best r ≥ 0.5, mean r ≥ the rolled control + 0.1)', same(report.macToRemote), js(report.macToRemote));
    report.paths = await M.eval(`__lit.net().paths()`);
    if (SHOT) {
        const png = await W.shot();
        if (png) writeFileSync(`${SHOT}/win-page.png`, Buffer.from(png, 'base64'));
    }

    // ── the remote side shares back (best effort) ──
    try {
        await W.eval(`__lit.net().shareScreen()`, true, 30000);
        await W.waitFor(`__lit.net().media().kind === 'screen'`, { timeout: 15000, label: 'remote screen source' });
        await M.waitFor(`${peer(dw, 'screen')} === true && ${peer(dw, 'videoFrames')} > 10`, { timeout: 30000, label: 'mac decodes the remote share' });
        report.remoteToMac = await compare(W, M, dw, 'win-to-mac');
        ok('the Mac receives the remote share as the sent scene', same(report.remoteToMac), js(report.remoteToMac));
    } catch (e) {
        note('the remote side could not share', `${e.message}; status: ${await W.eval(`document.querySelector('.status, [role=status]')?.textContent ?? ''`).catch(() => '')}`);
    }

    await M.eval(co(`.leaveVoice()`), true);
    await W.eval(co(`.leaveVoice()`), true);
} catch (e) {
    ok('run', false, e.message);
} finally {
    console.log(JSON.stringify(report, null, 1));
    for (const r of results) console.log(r);
    if (W?.errors.length) console.log('remote exceptions:', W.errors.slice(0, 5));
    if (process.env.SCREEN_LOGS) {
        console.log('--- remote link log');
        for (const l of (W?.logs ?? []).filter((l) => /drop|path|fail|dead|silen|stall|closed|link/i.test(l)).slice(-25)) console.log(l);
        console.log('--- mac link log');
        for (const l of (M.consoleAll ?? []).filter((l) => /drop|path|fail|dead|silen|stall|closed|link/i.test(l)).slice(-25)) console.log(l);
    }
    await W?.close().catch(() => {});
    await M.close().catch(() => {});
    process.exit(results.every((r) => !r.startsWith('FAIL')) ? 0 : 1);
}
