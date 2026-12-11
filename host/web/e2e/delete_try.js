// Real deletes end to end (docs/devlog/delete-and-export-2026-11-28.md):
// real browsers, a real keeper, a dev iroh relay.
//
//   A (@alice) writes a page, publishes it, shares it with C (@carol).
//   C deletes it from her shelf: she leaves, and the page stays for A.
//   A deletes it: the keeper drops its log and its name, and C can no
//     longer read it.
//   A deletes her account: the keeper answers, keeps her person record
//     (C's pages name her), and refuses A's device from then on.
//
//     node e2e/delete_try.js
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and current wasm packages (npm run wasm, wasm:lite:dev, wasm:net,
// wasm:seal).
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { acceptSent } from './sent.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
console.log(`[del] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const browsers = [];
const launch = async (label) => {
    const b = await Driver.launch();
    browsers.push(b);
    b.label = label;
    return b;
};
const net = (expr) => `__lit.network()${expr}`;
const connected = (b) => b.waitFor(net('.connected'), { timeout: 120000, label: `${b.label} linked to the host` });
const cardOn = (b, text, timeout = 40000) =>
    b.waitFor(`__lit.cards.some((c) => c.text && c.text.includes(${JSON.stringify(text)}))`, { timeout, label: `${b.label}: card "${text}"` });
const addCard = (b, text, y = 40) => b.eval(`__lit.doc.addCard(40, ${y}, 400, 'code', ${JSON.stringify(text)}); __lit.syncCards()`, true);

try {
    const A = await launch('A');
    const C = await launch('C');
    for (const b of [A, C]) await b.boot(url);
    for (const b of [A, C]) await connected(b);
    ok('A and C linked to a v9 keeper', (await A.eval(net('.accountAdmin'))) === true);

    ok('A claims @alice', (await A.eval(net(`.claim('alice')`), true)) === null);
    ok('C claims @carol', (await C.eval(net(`.claim('carol')`), true)) === null);
    const alice = await A.eval(net('.person'));

    // A page A keeps, so the shelf never runs out.
    await A.openPage('keep');
    await addCard(A, 'fn keep() { 0 }');
    await A.openPage('garden');
    await addCard(A, 'fn alice_wrote() { 1 }');
    const gardenA = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${net(`.rosterOf(${JSON.stringify(gardenA)})`)}`, { timeout: 60000, label: 'garden gets a roster' });
    const garden = await A.eval(net(`.rosterOf(${JSON.stringify(gardenA)})`));
    await A.eval(net(`.publishName(${JSON.stringify(gardenA)}, 'garden')`), true);
    ok('A publishes garden', (await A.eval(`${net('.names()')}.then((r) => r.some((n) => n.name === 'garden' && n.page === ${JSON.stringify(garden)}))`, true)) === true);

    await A.eval(net(`.share('@carol', 'write')`), true);
    await acceptSent(C, { roster: garden });
    await C.waitFor(`__lit.pages.some((p) => p.name === 'garden')`, { timeout: 60000, label: "the share reaches C" });
    await C.openPage('garden');
    await cardOn(C, 'fn alice_wrote() { 1 }', 90000);
    ok('C reads the shared page', true);
    await C.eval(`window.__garden = ${JSON.stringify(garden)}`);

    // ── C deletes it: she leaves, the page stays for A ─────────────────
    // r[verify page.delete.member]
    await C.openPage('scratch');
    await addCard(C, 'fn c_keep() { 0 }');
    await C.openPage('garden');
    await C.eval('__lit.deletePage()', true);
    await C.waitFor(`!__lit.pages.some((p) => p.name === 'garden')`, { timeout: 30000, label: "garden leaves C's shelf" });
    await A.waitFor(`!${net(`.view(${JSON.stringify(garden)})`)}.members.some((m) => m.principal === 'p:' + ${JSON.stringify(await C.eval(net('.person')))})`, {
        timeout: 30000,
        label: 'A sees C leave',
    });
    ok('C left the page; A still holds it', (await A.eval(`!${net(`.view(${JSON.stringify(garden)})`)}.deleted`)) === true);
    await addCard(A, 'fn after_leave() { 2 }', 160);
    await cardOn(A, 'fn after_leave() { 2 }');

    // ── A deletes it for everyone ──────────────────────────────────────
    // r[verify page.delete.owner] r[verify page.delete.names] r[verify page.delete.local]
    await A.eval('__lit.deletePage()', true);
    await A.waitFor(`!__lit.pages.some((p) => p.name === 'garden')`, { timeout: 30000, label: "garden leaves A's shelf" });
    await A.waitFor(`${net(`.view(${JSON.stringify(garden)})`)}?.deleted === true`, { timeout: 30000, label: 'the roster is deleted' });
    ok('the roster ends in delete', true);
    ok('its name is gone', (await A.eval(`${net('.names()')}.then((r) => !r.some((n) => n.page === ${JSON.stringify(garden)} || n.name === 'garden'))`, true)) === true);
    ok('A deleted its local bytes', (await A.eval(`(async () => { const { idbPageIds } = await __lit.mod('page'); return !(await idbPageIds()).has(${JSON.stringify(gardenA)}); })()`, true)) === true);
    ok('the keeper logged the delete without the name', /page [0-9a-f]{8} deleted: log and 1 name/.test(keeper.log()) && !keeper.log().includes("'garden'"), keeper.log().slice(-600));

    // ── A deletes her account ──────────────────────────────────────────
    // r[verify account.delete] r[verify account.delete.replay] r[verify account.delete.tombstone]
    const r = await A.eval(`__lit.mod('account').then((m) => m.deleteAccount())`, true);
    ok('the keeper deletes the account', r?.ok === true, JSON.stringify(r));
    ok('…and says the person record stayed, and why', typeof r?.text === 'string' && r.text.includes('Your person record stays'), r?.text);
    await new Promise((res) => setTimeout(res, 1500));
    const after = await A.eval(`__lit.network().names(${JSON.stringify(alice)}).then(() => 'answered', (e) => String(e))`, true);
    ok("A's device is refused after the delete", after !== 'answered' || (await A.eval(net('.connected'))) === false || /deleted|silent|not connected/.test(after), after);
    ok('C still sees the handle as free', (await C.eval(`__lit.network().names(${JSON.stringify(alice)}).then((r) => r.length)`, true)) === 0);
    ok('the keeper logged the account delete', keeper.log().includes('deleted their account'), keeper.log().slice(-600));
} catch (e) {
    ok('suite ran to the end', false, e?.stack ?? String(e));
    for (const b of browsers) {
        try {
            console.log(`[${b.label}] status: ${await b.eval('__lit.status')}`);
            for (const l of (b.consoleAll ?? []).slice(-30)) console.log(`[${b.label}]   ${l}`);
            for (const l of (b.consoleErrors ?? []).slice(-6)) console.log(`[${b.label}] ! ${l}`);
        } catch (e) {
            console.log(`[${b.label}] dump failed: ${e}`);
        }
    }
    console.log('[keeper] ' + keeper.log().slice(-3000));
} finally {
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop();
}
const failed = results.filter((r) => r.startsWith('FAIL'));
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
