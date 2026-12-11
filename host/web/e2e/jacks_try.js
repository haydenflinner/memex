// Jacks end to end (docs/network.md *Ledger*): a real keeper, a real
// browser. A becomes a person and is born with five jacks; a hold on the
// keeper's own person waits in escrow and a post settles it; a second
// hold is refunded; a pay moves one; the playground guide says the
// balance; and with no model awake, asking for an authored exercise
// charges nothing.
//
//     node e2e/jacks_try.js
//
// r[verify ledger.hold] r[verify ledger.covered] r[verify ledger.welcome] r[verify app.guide.jacks]
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and current wasm packages (npm run wasm, wasm:lite:dev, wasm:net,
// wasm:seal).
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
console.log(`[jacks] relay ${relay.url} · keeper ${keeper.id.slice(0, 12)}`);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
const results = [];
const ok = (name, cond, detail = '') => {
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    console.log(results.at(-1));
};
const net = (expr) => `__lit.network()${expr}`;
let A = null;
try {
    A = await Driver.launch();
    A.label = 'A';
    await A.boot(url);
    await A.waitFor(net('.connected'), { timeout: 120000, label: 'A linked to the keeper' });

    // ── born with five ─────────────────────────────────────────────────
    const keycard = await A.eval(net(`.create('alice')`), true);
    ok('A is a person', typeof keycard === 'string' && keycard.length === 64, String(keycard));
    const host = { person: await A.eval(net('.hostPerson')) };
    ok('the keeper has a person', typeof host.person === 'string' && host.person.length === 64, JSON.stringify(host));
    const me = await A.eval(net('.person'));
    const b0 = await A.eval(net('.account()'), true);
    ok('a new person starts with five jacks', b0?.posted === 5 && b0?.held === 0 && b0?.person === me, JSON.stringify(b0));
    await A.waitFor(`(${net('.jacks')})?.posted === 5`, { timeout: 10000, label: 'the hub heard its balance' });

    // ── a hold waits, a post settles ───────────────────────────────────
    const hold1 = '0123456789abcdef0123456789abcdef';
    const h = await A.eval(net(`.hold(${JSON.stringify(host.person)}, 1, 600, 'an exercise, please', '${hold1}')`), true);
    ok('the hold is stamped', h?.seq > 0 && h?.at > 0, JSON.stringify(h));
    const b1 = await A.eval(net('.account()'), true);
    ok('held jacks leave the available balance', b1?.posted === 5 && b1?.held === 1, JSON.stringify(b1));
    await A.eval(net(`.postHold({ id: '${hold1}', to: ${JSON.stringify(host.person)} }, 1)`), true);
    const b2 = await A.eval(net('.account()'), true);
    ok('a post pays the keeper', b2?.posted === 4 && b2?.held === 0, JSON.stringify(b2));
    let threw = '';
    await A.eval(net(`.postHold({ id: '${hold1}', to: ${JSON.stringify(host.person)} }, 1)`), true).catch((e) => (threw = String(e.message ?? e)));
    ok('a hold settles once', /settled/.test(threw), threw);

    // ── a hold refunded, a pay ─────────────────────────────────────────
    const hold2 = 'fedcba9876543210fedcba9876543210';
    await A.eval(net(`.hold(${JSON.stringify(host.person)}, 2, 600, 'changed my mind', '${hold2}')`), true);
    await A.eval(net(`.voidHold({ id: '${hold2}', from: ${JSON.stringify(me)}, to: ${JSON.stringify(host.person)} })`), true);
    const b3 = await A.eval(net('.account()'), true);
    ok('a void returns the hold whole', b3?.posted === 4 && b3?.held === 0, JSON.stringify(b3));
    await A.eval(net(`.pay(${JSON.stringify(host.person)}, 1, 'tip')`), true);
    const b4 = await A.eval(net('.account()'), true);
    ok('a pay moves one', b4?.posted === 3 && b4?.held === 0, JSON.stringify(b4));
    threw = '';
    await A.eval(net(`.pay(${JSON.stringify(host.person)}, 9, 'too much')`), true).catch((e) => (threw = String(e.message ?? e)));
    ok('spending past the balance is refused', /insufficient jacks/.test(threw), threw);
    await A.waitFor(`(${net('.jacks')})?.posted === 3`, { timeout: 10000, label: 'the hub tracks the balance live' });

    // ── the guide says it ──────────────────────────────────────────────
    await A.openPage('playground');
    const chat = await A.waitFor(`__lit.cards.find((c) => (c.text ?? '').includes('bot: hi'))?.id ?? null`, { timeout: 40000, label: 'the playground chat card' });
    // The bot writes through the doc; `__lit.cards` is the UI's copy and
    // lags until the next sync, read the doc.
    const chatText = () => A.eval(`__lit.doc.cards().find((c) => c.id === ${JSON.stringify(chat)})?.text ?? ''`);
    await A.eval(`__lit.chromeBot.guideTurn(${JSON.stringify(chat)}, 'jacks')`, true);
    const said = await chatText();
    ok('the guide says the balance', /you have 3 jacks\./.test(said), said.slice(-300));
    // Is the big local model awake (`npm run mlx`)? The author path
    // charges only then; without it a request is declined for free.
    const health = await fetch('http://127.0.0.1:8765/health').then((r) => r.json()).catch(() => null);
    const big = !!(health?.ok && health?.ready && !/lfm/i.test(String(health.model ?? '')));
    if (!big) {
        await A.eval(`__lit.chromeBot.guideTurn(${JSON.stringify(chat)}, 'an exercise about leap years')`, true);
        const said2 = await chatText();
        const b5 = await A.eval(net('.account()'), true);
        ok('declining to author charges nothing', /leap years/.test(said2) && b5?.posted === 3 && b5?.held === 0, JSON.stringify(b5));
        console.log('[jacks] no big model awake — skipping the charged author loop');
    } else {
        // ── the charged loop ───────────────────────────────────────────
        // A hold goes up before the model writes; a pass posts it, a
        // refusal returns it, either way the balance comes out even. The
        // turn takes a minute or two: fire it, then watch the chat.
        console.log(`[jacks] ${health.model} is awake — the charged author loop`);
        await A.eval(`void __lit.chromeBot.guideTurn(${JSON.stringify(chat)}, 'an exercise about acronyms')`);
        const held = await A.waitFor(`(__lit.doc.cards().find((c) => c.id === ${JSON.stringify(chat)})?.text ?? '').includes('1 jack is held for it')`, { timeout: 30000, label: 'the hold went up' });
        ok('the hold went up before the model wrote', held === true);
        const bh = await A.eval(net('.account()'), true);
        ok('the hold shows in the balance while the model writes', bh?.posted === 3 && bh?.held === 1, JSON.stringify(bh));
        await A.waitFor(`/paid 1 jack for it|your 1 jack came back/.test(__lit.doc.cards().find((c) => c.id === ${JSON.stringify(chat)})?.text ?? '')`, { timeout: 300000, label: 'the author loop settled' });
        const said3 = await chatText();
        const b6 = await A.eval(net('.account()'), true);
        const passed = /paid 1 jack for it; 2 jacks left\./.test(said3) && b6?.posted === 2 && b6?.held === 0;
        const refused = /your 1 jack came back — 3 jacks are yours\./.test(said3) && b6?.posted === 3 && b6?.held === 0;
        ok(`the author loop settled (${passed ? 'posted' : refused ? 'refunded' : 'neither'})`, passed || refused, `${JSON.stringify(b6)} ${said3.slice(-300)}`);
    }
} catch (e) {
    ok('run', false, String(e?.stack ?? e));
} finally {
    await A?.close?.();
    await closeVite();
    keeper.stop();
    relay.stop();
}
console.log('\n' + results.join('\n'));
process.exit(results.some((r) => r.startsWith('FAIL')) ? 1 : 0);
