// Voice rooms end to end (communities.ts): three browsers on a real keeper
// with Chrome's fake mic. A founds a community, which comes with a 🔊
// lounge; B and C join. A and B go into the lounge and hear each other,
// also after B moves to another page, while C, outside, sees who's in
// it and hears nothing. Mute and deafen show to everyone, leaving empties
// the room, and starting a party takes A out of it.
//
//     node e2e/voiceroom_try.js
//     VOICE_SHOT=<prefix> node e2e/voiceroom_try.js   # + screenshots
import { elapse } from './drive.js';
import { startNet } from './livenet.js';

const net = await startNet();
const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    '--mute-audio',
];
const [A, B, C] = await net.browsers(3, { args: MEDIA_ARGS });
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const co = (expr) => `__lit.communities()${expr}`;
const X = (d, expr, ms) => d.eval(co(expr), true, ms);
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const heard = (d, dev, n) => `__lit.net().media().peers.some((p) => p.key === ${js(dev)} && p.audioChunks > ${n})`;
const chunks = (d, dev) => d.eval(`__lit.net().media().peers.find((p) => p.key === ${js(dev)})?.audioChunks ?? 0`);
const shot = async (d, name) => {
    if (!process.env.VOICE_SHOT) return;
    const { writeFileSync } = await import('node:fs');
    await elapse(800, 'paint');
    const png = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${process.env.VOICE_SHOT}-${name}.png`, Buffer.from(png.data, 'base64'));
};

try {
    for (const d of [A, B, C]) await d.boot(net.url);
    for (const d of [A, B, C]) await until(d, `__lit.network().connected`, 'linked', 120000);
    for (const [d, n] of [[A, 'alice'], [B, 'bob'], [C, 'carol']]) {
        await d.eval(`__lit.network().create(${js(n)})`, true);
        if (await d.eval(`__lit.network().claim(${js(n)})`, true)) throw new Error(`claim ${n}`);
    }
    for (const d of [A, B, C]) await until(d, `__lit.social().ready`, 'social', 60000);
    const [pa, pb] = await Promise.all([A, B].map((d) => d.eval(`__lit.network().person`)));
    const [da, db] = await Promise.all([A, B].map((d) => d.eval(`__lit.net().id`)));

    // ── a community comes with a voice room ──
    const group = await X(A, `.create('Makers')`, 120000);
    const lounge = (await X(A, `.list()`))[0]?.channels.find((c) => c.voice)?.roster;
    ok('a new community comes with a 🔊 lounge', !!lounge);
    const link = await X(A, `.invite(${js(group)}, { uses: 5 })`);
    for (const d of [B, C]) {
        await X(d, `.join(${js(link)})`, 90000);
        await until(d, co(`.list().some((c) => c.channels.some((ch) => ch.roster === ${js(lounge)} && ch.voice))`), 'sees the lounge', 60000);
    }

    // ── into the room ──
    await X(A, `.joinVoice(${js(lounge)})`, 30000);
    await until(A, `__lit.net().media().calling`, 'A voice up', 20000);
    await until(C, co(`.occupants(${js(lounge)}).some((o) => o.person === ${js(pa)})`), 'C sees A in the room', 30000);
    ok('someone outside the room sees who is in it', true);
    await X(B, `.joinVoice(${js(lounge)})`, 30000);
    await until(B, heard(B, da, 25), 'B hears A', 45000);
    await until(A, heard(A, db, 25), 'A hears B', 45000);
    ok('two people in the room hear each other', true);
    await until(A, co(`.talking(${js(pb)})`), 'A sees B talking', 20000);
    ok("the room shows who's talking", true);
    await until(C, co(`.occupants(${js(lounge)}).length === 2`), 'C sees two', 30000);
    const cPeers = await C.eval(`__lit.net().media().peers.filter((p) => p.audioChunks > 0).length`);
    ok('someone outside hears nothing', cPeers === 0, `C decodes ${cPeers} speakers`);

    // B moves to another page: the room's voice goes along.
    const general = (await X(B, `.list()`))[0]?.channels.find((c) => c.name === 'general')?.roster;
    await B.eval(co(`.open(${js(general)}, 'general')`), true);
    const before = await chunks(B, da);
    await elapse(3000, 'voice flows');
    const after = await chunks(B, da);
    ok("the room's voice follows you to another page", after > before + 40, `${before} → ${after}`);

    // ── mute and deafen ──
    await X(B, `.mute()`);
    await until(A, co(`.occupants(${js(lounge)}).some((o) => o.person === ${js(pb)} && o.muted)`), 'A sees B muted', 20000);
    await until(C, co(`.occupants(${js(lounge)}).some((o) => o.person === ${js(pb)} && o.muted)`), 'C sees B muted', 20000);
    await until(A, `!${co(`.talking(${js(pb)})`)}`, 'B stops talking', 20000);
    ok("a mute shows to everyone, and the muted person's voice stops", true);
    await X(B, `.mute()`);
    await X(B, `.deafen()`);
    const bMic = await X(B, `.mic()`);
    ok('deafening also turns the mic off', bMic?.deaf === true && bMic?.on === false, js(bMic));
    await until(A, co(`.occupants(${js(lounge)}).some((o) => o.person === ${js(pb)} && o.deaf)`), 'A sees B deaf', 20000);
    ok('a deafen shows to everyone', true);
    await X(B, `.deafen()`);
    const bMic2 = await X(B, `.mic()`);
    ok('undeafening brings the mic back', bMic2?.deaf === false && bMic2?.on === true, js(bMic2));
    if (process.env.VOICE_SHOT) {
        await A.eval(`document.querySelector('[title="communities"]')?.click()`);
        await shot(A, 'room');
        await A.eval(`document.querySelector('[title="communities"]')?.click()`);
    }

    // ── leaving ──
    await X(B, `.leaveVoice()`);
    // At once (a `bye` on the room's page), not after the 13 s timeout.
    await until(C, co(`.occupants(${js(lounge)}).length === 1`), 'C sees one', 6000);
    ok('leaving empties your seat for everyone', (await B.eval(`__lit.net().media().calling`)) === false);

    // A party takes over the room's call.
    await A.eval(`__lit.social().startParty([])`, true);
    await until(A, `__lit.communities().room() === null`, 'A out of the room', 20000);
    await until(C, co(`.occupants(${js(lounge)}).length === 0`), 'room empty', 30000);
    ok('starting a party takes you out of the room', true);
} catch (e) {
    ok('run', false, String(e).slice(0, 600));
    for (const [n, d] of [['A', A], ['B', B], ['C', C]]) {
        const s = await d.eval(`JSON.stringify({ status: __lit.status, room: __lit.communities().room(), media: __lit.net().media() })`, true).catch((e) => String(e));
        console.log(`  [${n}] ${String(s).slice(0, 900)}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 6)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
