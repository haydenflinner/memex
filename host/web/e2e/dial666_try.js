// Dial 666: a stranger opens a call link and reaches the root person.
// Two browsers on a real keeper and relay, Chrome's fake media.
//
//   H — "Hayden": a person holding the handle @hayden.
//   J — "JohnJohn": a fresh browser, no person, never met H. Opens
//       `<site>#dial=666`, types a name, taps Call (real input).
//
// The network's dial plan (public/dial.json, src/dialplan.ts) routes
// 666 to @hayden. The tap makes J a person, resolves the handle on the
// host and rings H through the social layer (a party with H, a sealed
// ring note). H's ring names J honestly (not a friend, unverified), H
// answers, and opus flows both ways. Then: a route pinned to another
// key refuses the handle's holder, and the stranger gate drops a ring
// flood past its cap.
//
//     node e2e/dial666_try.js
import { elapse } from './drive.js';
import { startNet } from './livenet.js';

const net = await startNet();
const MEDIA_ARGS = [
    '--use-fake-device-for-media-stream',
    '--use-fake-ui-for-media-stream',
    '--autoplay-policy=no-user-gesture-required',
    '--mute-audio',
];
const [H, J] = await net.browsers(2, { args: MEDIA_ARGS });
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const so = (expr) => `__lit.social()${expr}`;
const until = (d, expr, label, timeout = 30000) => d.waitFor(expr, { timeout, label });
const t0 = Date.now();
const ms = () => Date.now() - t0;
const marks = {};

try {
    // r[verify phone.dial.link]
    // H takes the handle through the claim link, with real input.
    await H.boot(`${net.url}&claim=1#claim=hayden`);
    await H.waitForEl('.claim-go', { timeout: 60000, visible: true });
    await H.clickEl('.claim-name input');
    await H.typeKeys('Hayden');
    await H.clickEl('.claim-go');
    await until(H, `document.querySelector('.claim-line')?.textContent.includes('is yours')`, 'H claimed @hayden', 60000);
    const ph = await H.eval(`__lit.network().person`);
    const shown = await H.eval(`document.querySelector('.claim-key code')?.textContent`);
    ok('the claim link shows the person key to pin', shown === ph, String(shown));
    await H.waitForGone('.claim-veil', { timeout: 15000 });
    ok('the claim sheet steps aside by itself', true);
    await until(H, so('.ready'), 'H social page', 60000);
    // Open mic both sides: the fake device's tone is not speech.
    await H.eval(`__lit.net().voiceMode('open')`, true);
    ok('H is a person holding @hayden', !!ph);

    // J: the call link. No person yet, no friends, no page.
    // The served plan pins the real root person's key; this keeper's
    // @hayden is H, so J carries a dev-only plan (localStorage, read on
    // dev servers only) that routes 666 to the handle.
    const callUrl = `${net.url}&call=1#dial=666`; // a new URL, so a full load
    await J.navigate(net.url);
    await J.eval(`localStorage.setItem('nina:dial-plan', ${js(JSON.stringify({ routes: { 666: { name: 'Hayden', handle: 'hayden' } } }))})`);
    await J.boot(callUrl);
    await J.waitForEl('.dial-go', { timeout: 60000, visible: true });
    const addr = await J.eval(`location.href`);
    ok('the number leaves the address bar', !addr.includes('dial='), addr);
    const title = await J.eval(`document.querySelector('.dial-sheet h1')?.textContent`);
    ok('the sheet names who 666 reaches', title === 'Call Hayden', title);
    const hadPerson = await J.eval(`!!__lit.network().person`);
    ok('J arrives with no person', !hadPerson);
    await J.eval(`__lit.net().voiceMode('open')`, true);
    await J.clickEl('.dial-name input');
    await J.typeKeys('JohnJohn');
    marks.tap = ms();
    await J.clickEl('.dial-go');

    // H rings, and the ring names J for what J is.
    // r[verify phone.ring.label]
    await until(H, so(`.toasts().some((t) => t.kind === 'ring')`), 'H rings', 60000);
    marks.ring = ms();
    const ring = await H.eval(so(`.toasts().find((t) => t.kind === 'ring')`));
    ok('the ring says the caller is not a friend', /not a friend/.test(ring.title), ring.title);
    ok('the ring quotes a self-chosen name as unverified', /"JohnJohn".*unverified/.test(ring.title), ring.title);
    const pj = await J.eval(`__lit.network().person`);
    ok('the tap made J a person', !!pj && pj !== ph);

    // r[verify phone.dial.honest]
    // The ring reached H's device, but nobody answered: the caller must
    // not be told H is on the line.
    await elapse(3000, 'give a false "on the line" time to show');
    const early = await J.eval(`(async () => ({ c: (await __lit.dialState()).leg?.connected, line: document.querySelector('.dial-line')?.textContent }))()`, true);
    ok('before the answer the caller is not told "on the line"', !early.c && !/on the line/.test(early.line), JSON.stringify(early));

    // H answers: voice both ways.
    await H.eval(so(`.actOn('ring', 'answer')`), true);
    await until(J, `(async () => (await __lit.dialState()).leg?.connected)()`, 'J sees H on the line', 45000);
    marks.connected = ms();
    await until(J, `document.querySelector('.dial-line')?.textContent.includes('on the line')`, 'J sheet says on the line', 10000);
    ok('the caller sees "on the line"', true);
    await until(J, `__lit.net().media().peers.some((p) => p.audioChunks > 25)`, 'J hears H', 45000);
    await until(H, `__lit.net().media().peers.some((p) => p.audioChunks > 25)`, 'H hears J', 45000);
    marks.voice = ms();
    ok('opus flows both ways', true);

    // r[verify phone.dial.observe]
    // The call-state page on H reads the ring off the screen: who rang,
    // and that it was answered.
    await H.eval(`location.hash = '#calls'`);
    await H.waitForEl('.calls-sheet', { timeout: 15000, visible: true });
    await until(H, `/rang · answered/.test(document.querySelector('.calls-sheet')?.textContent ?? '')`, 'H #calls shows the answered ring', 10000);
    ok('the call-state page shows the ring and the answer', true);
    await H.clickEl('.calls-close');

    // J hangs up from the sheet; H's party loses J.
    await J.clickEl('.dial-end');
    await until(J, `(async () => !(await __lit.dialState()).leg)()`, 'J leg ends', 15000);
    await until(H, so(`.partyMembers().every((m) => m.person !== ${js(pj)} || !m.here)`), 'H sees J leave', 30000);
    ok('hanging up ends the call on both sides', true);

    // r[verify phone.dial.callback]
    // H calls J back from #calls: J (a stranger with no handle) rings.
    await H.eval(`location.hash = '#calls'`);
    await H.waitForEl('.calls-sheet', { timeout: 15000, visible: true });
    await H.clickQuery(`[...document.querySelectorAll('.calls-sheet button')].find((b) => b.textContent.trim() === 'call back')`);
    await until(J, so(`.toasts().some((t) => t.kind === 'ring')`), 'J rings on the call back', 30000);
    ok('call back from #calls rings the caller', true);
    await J.eval(so(`.actOn('ring', 'decline')`), true);
    await H.clickEl('.calls-close');
    await H.eval(`__lit.social().leaveParty()`, true);

    // A route pinned to another key refuses the handle's holder.
    // r[verify phone.dial.route]
    await J.eval(`__lit.dialPlan({ routes: { '666': { name: 'Hayden', handle: 'hayden', person: ${js('f'.repeat(64))} } } })`, true);
    const refused = await J.eval(`__lit.dial('666').then(() => 'dialed', (e) => String(e.message ?? e))`, true);
    ok('a pinned route refuses a squatter', /held by someone other than/.test(refused), refused);
    await J.eval(`__lit.dialPlan({ routes: { '666': { name: 'Hayden', handle: 'hayden', person: ${js(ph)} } } })`, true);

    // The stranger cap is the owner's choice and off by default: H turns
    // it on, J rings again and again, and past 3 an hour H's device
    // drops the ring and says so in a toast (never silently).
    // r[verify phone.ring.gate]
    const policy0 = await H.eval(so('.ringPolicy()'), true);
    ok('the stranger cap is off by default', policy0 === 'all', String(policy0));
    await H.eval(so(`.ringPolicy('cap')`), true);
    for (let i = 0; i < 4; i++) {
        await J.eval(`__lit.dial('666')`, true);
        await elapse(2500, 'a ring note crosses the host');
        await J.eval(`__lit.hangup()`, true);
        await elapse(500, 'the party closes');
    }
    await until(H, `(async () => (await __lit.dialState()).dropped >= 1)()`, 'H drops a ring past the cap', 30000);
    const dropped = await H.eval(`(async () => (await __lit.dialState()).dropped)()`, true);
    ok('the stranger gate drops rings past its cap', dropped >= 1, String(dropped));
    const said = await H.eval(so(`.toasts().some((t) => /missed a ring/.test(t.title))`), true);
    ok('a dropped ring is said, not silent', said);
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 800));
    for (const [n, d] of [['H', H], ['J', J]]) {
        const st = await d
            .eval(`(async () => JSON.stringify({ person: __lit.network().person, linked: __lit.network().connected, line: document.querySelector('.dial-line,.claim-line')?.textContent, go: document.querySelector('.dial-go')?.disabled, toasts: __lit.social().toasts(), rings: __lit.social().ringLog, dial: await __lit.dialState(), status: __lit.status }))()`, true)
            .catch((x) => String(x));
        console.log(`  [${n}] ${String(st).slice(0, 1500)}`);
    }
} finally {
    await net.stop();
}
console.log(results.join('\n'));
console.log(`timing (ms from H ready): ${JSON.stringify(marks)}`);
if (marks.tap != null && marks.ring != null) console.log(`tap → ring ${marks.ring - marks.tap} ms; tap → connected ${(marks.connected ?? NaN) - marks.tap} ms`);
process.exit(results.some((r) => r.startsWith('FAIL')) ? 1 : 0);
