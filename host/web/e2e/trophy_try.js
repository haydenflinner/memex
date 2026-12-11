// Trophies end to end (trophies.ts): A plays pong live until it calls
// `game::achieve("first point")`; the claim (pong's code, its env and
// every frame's input) lands on A's public trophies page; B, a friend,
// replays the tape against that code in a worker and finds the same
// unlock. Doctored claims (an achievement the tape never earns, a score
// it never posts) replay to a refusal.
//
//     node e2e/trophy_try.js
import { readFileSync } from 'node:fs';
import { startNet } from './livenet.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });

try {
    for (const d of [A, B]) await d.boot(net.url);
    for (const d of [A, B]) await until(d, `__lit.network().connected`, 'linked', 120000);
    for (const [d, n] of [[A, 'alice'], [B, 'bob']]) {
        await d.eval(`__lit.network().create(${js(n)})`, true);
        const err = await d.eval(`__lit.network().claim(${js(n)})`, true);
        if (err) throw new Error(`claim ${n}: ${err}`);
    }
    for (const d of [A, B]) await until(d, `__lit.social().ready`, 'social page', 60000);
    const pa = await A.eval(`__lit.network().person`);
    await A.eval(`__lit.social().add('@bob')`, true);
    await until(B, `__lit.social().toasts().some((t) => t.kind === 'request')`, 'request');
    await B.eval(`__lit.social().actOn('request', 'accept')`, true);
    await until(A, `__lit.social().friends().some((f) => f.state === 'friend')`, 'friends');
    // B looks at A's (empty) trophies first, so a new one is news.
    await B.eval(`__lit.trophies().read(${js(pa)})`, true);
    ok('friends, and nothing on the shelf yet', true);

    // A plays pong, no input: the static paddles miss within seconds.
    // The bundled pong (its page lands after boot; opening the name
    // sooner would mint a blank page).
    await A.openPage('pong', { listed: true, timeout: 120000 });
    await A.eval(`__lit.game.start()`, true);
    await until(A, `__lit.game.on() && __lit.game.frames() > 5`, 'pong running', 60000);
    await until(
        A,
        `__lit.trophies().of(${js(pa)}).some((t) => t.k === 'a' && t.name === 'first point')`,
        'A files first point',
        90000,
    );
    ok('a live unlock files a claim on your trophies page', true);
    const toast = await A.eval(`__lit.social().toasts().some((t) => /achievement unlocked — first point/.test(t.title))`);
    ok('…and says so', toast);
    const claim = (await A.eval(`__lit.trophies().of(${js(pa)})`)).find((t) => t.name === 'first point');
    ok('the claim pins code, env and tape by hash', [claim.code, claim.env, claim.tape].every((h) => /^[0-9a-f]{64}$/.test(h)) && claim.frames > 10, js(claim).slice(0, 300));
    await A.eval(`__lit.game.stop()`);

    // B replays it.
    // B looks again (the guide does on open), a's page exists now.
    await until(B, `(async () => (await __lit.trophies().read(${js(pa)})).some((t) => t.name === 'first point'))()`, "B sees A's trophy", 30000);
    const v = await B.eval(`__lit.trophies().verifyAll(${js(pa)})`, true, 180000);
    const fp = v.find((x) => x.key.endsWith('.first point'));
    ok("a friend's replay backs the unlock", fp?.verdict?.s === 'ok', js(v));
    const news = await B.eval(`__lit.social().activity().some((a) => a.person === ${js(pa)} && /unlocked “first point”/.test(a.text))`);
    ok('…and it shows in their activity', news);

    // Doctored claims: the same real tape, claiming what it never earned.
    const base = { ...claim };
    delete base.person;
    delete base.key;
    delete base.verdict;
    const fake = { ...base, name: 'rally of 10', at: Date.now() };
    await A.eval(`__lit.trophies().forge(${js(`a.${'~pong'}.rally of 10`)}, ${js(js(fake))})`, true);
    const fakeScore = { ...base, k: 's', name: 'longest rally', value: 999, at: Date.now() };
    await A.eval(`__lit.trophies().forge(${js(`s.${'~pong'}.longest rally`)}, ${js(js(fakeScore))})`, true);
    await until(B, `(async () => (await __lit.trophies().read(${js(pa)})).length >= 3)()`, 'B sees the forgeries', 30000);
    const v2 = await B.eval(`__lit.trophies().verifyAll(${js(pa)})`, true, 180000);
    const rally = v2.find((x) => x.key.endsWith('.rally of 10'));
    const score = v2.find((x) => x.key.endsWith('.longest rally'));
    ok('an achievement the tape never earns is refused', rally?.verdict?.s === 'bad', js(rally));
    ok('a score the tape never posts is refused', score?.verdict?.s === 'bad', js(score));
    const still = v2.find((x) => x.key.endsWith('.first point'));
    ok('the real one still stands', still?.verdict?.s === 'ok', js(still));

    // Official: pong on A's own synced page. A manages it, so starting
    // the game lists this code as a release; B's verdict says official.
    await A.openPage('my-pong');
    const src = readFileSync(new URL('../games/pong.lina', import.meta.url), 'utf8');
    const card = await A.eval(`__lit.doc.addCard(48, 140, 1050, 'code', ${js(src)})`);
    for (const c of await A.eval('__lit.doc.cards()')) if (c.id !== card && !c.text.trim()) await A.eval(`__lit.doc.deleteCard(${js(c.id)})`);
    await A.eval('__lit.doc.dirty()');
    const local = await A.eval('__lit.doc.id');
    await until(A, `!!__lit.network().rosterOf(${js(local)})`, 'my-pong roster', 60000);
    const mine = await A.eval(`__lit.network().rosterOf(${js(local)})`);
    await A.eval(`__lit.game.start()`, true);
    await until(A, `__lit.trophies().of(${js(pa)}).some((t) => t.key === ${js(`a.${mine}.first point`)})`, 'first point on my-pong', 90000);
    await A.eval(`__lit.game.stop()`);
    await until(B, `(async () => (await __lit.trophies().read(${js(pa)})).some((t) => t.game.roster === ${js(mine)}))()`, 'B sees the my-pong trophy', 30000);
    const v3 = await B.eval(`__lit.trophies().verifyAll(${js(pa)})`, true, 180000);
    const off = v3.find((x) => x.key === `a.${mine}.first point`);
    ok("code a game's manager released verifies as official", off?.verdict?.s === 'ok' && off.verdict.official === true, js(off));
    if (process.env.TROPHY_SHOT) {
        const { writeFileSync } = await import('node:fs');
        await B.eval(`__lit.social().open({ tab: 'trophies' })`);
        await new Promise((r) => setTimeout(r, 1500));
        const png = await B.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(`${process.env.TROPHY_SHOT}-tab.png`, Buffer.from(png.data, 'base64'));
        await B.eval(`__lit.social().open({ person: ${js(pa)} })`);
        await new Promise((r) => setTimeout(r, 1500));
        const png2 = await B.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(`${process.env.TROPHY_SHOT}-profile.png`, Buffer.from(png2.data, 'base64'));
    }
} catch (e) {
    ok('run', false, String(e).slice(0, 500));
    for (const [n, d] of [['A', A], ['B', B]]) {
        const st = await d.eval(`JSON.stringify({ status: __lit.status, on: __lit.game.on(), frames: __lit.game.frames(), playback: __lit.game.playback(), doc: __lit.doc?.name(), log: __lit.game.log().slice(-8), tape: __lit.game.tape(), mine: __lit.trophies().of(__lit.network().person), toasts: __lit.social().toasts() })`, true).catch((e) => String(e));
        console.log(`  [${n}] ${String(st).slice(0, 1500)}`);
        for (const err of (d.consoleErrors ?? []).slice(0, 8)) console.log(`  [${n} console] ${err}`);
    }
}

for (const r of results) console.log(r);
await net.stop();
if (results.some((r) => r.startsWith('FAIL'))) process.exit(1);
console.log('all green');
