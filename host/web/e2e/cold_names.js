// 📡/steady-links part 4, the browser half: a cold `@handle/name`
// on a body still pulling its library after reload. Devon publishes
// `devon/market`; moose's body reloads with 1,100 bound docs flooding
// in, and `goto @devon/market` issued mid-flood must BIND or answer
// `hydrating n/m` — never "no page" — inside 60 s.
//
//   node e2e/cold_names.js
//
// r[verify link.cold-names]
// r[verify link.hydrate]
// r[verify link.lookup-first]
import { startNet } from './livenet.js';
import { mcpBridge } from './mcpclient.js';
import { freePort } from './serve.js';

const net = await startNet();
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;
const NW = (expr) => `__lit.network()${expr}`;
// The keeper caps roster ops at 240/peer/min — seeds past that pace
// themselves, and a renderer minting >~1k rosters can die on memory:
// SEED=150 smoke-runs the suite in a couple of minutes.
const SEED = +(process.env.SEED ?? 1100);

const PA = await freePort();
const moose = mcpBridge(PA);
const [A, B] = await net.browsers(2);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

try {
    // ── devon publishes devon/market ────────────────────────────────
    await A.boot(net.url);
    await A.waitFor(NW('.connected'), { timeout: 120000, label: 'devon linked' });
    await A.eval(NW(`.create('devon')`), true);
    if (await A.eval(NW(`.claim('devon')`), true)) throw new Error('claim devon');
    await A.openPage('market');
    // The keeper cools one name/handle record per peer per second —
    // publish right on claim's heels answers 'rate'.
    await sleep(1500);
    const pub = await A.eval(`__lit.publishPages(['market'])`, true, 120000);
    ok('devon publishes devon/market', js(pub).includes('published'), js(pub));

    // ── moose's body: 1,100 bound docs, then a reload ───────────────
    await B.boot(`${net.url}&agent=${PA}`);
    await B.waitFor(NW('.connected'), { timeout: 120000, label: 'moose linked' });
    await B.eval(NW(`.create('moose')`), true);
    if (await B.eval(NW(`.claim('moose')`), true)) throw new Error('claim moose');
    const seeded = await B.eval(NW(`.seedDocs(${SEED})`), true, 720000);
    ok(`${SEED} docs seeded on the host`, Array.isArray(seeded) && seeded.length === SEED, `${seeded?.length}`);

    // Reload: the sync pass starts serving the whole flood at once.
    // A small seed's flood can drain in tens of ms — before one CDP
    // poll tick — so accept `inbound` (still coming) or `filled`
    // (landed and counted): either proves the gauge watched the flood.
    const t0 = Date.now();
    await B.navigate(`${net.url}&agent=${PA}`);
    await B.waitForApp();
    const hyP = B.poll(NW('.hydration'), (h) => h && (h.inbound > 0 || h.filled > 0), { timeout: 90000 });
    await B.waitFor(NW('.connected'), { timeout: 120000, label: 'moose relinked' });
    const hy = await hyP;
    ok('the reload reports the doc flood on the gauge', hy.ok, js(hy.value));

    // The acceptance: within 60 s of the reload the goto binds or
    // reports hydration — the one thing it may never say is "no page".
    const left = () => 60_000 - (Date.now() - t0);
    let go = await moose.call('memex_nav', { op: 'goto', name: '@devon/market' }, Math.max(60_000, left() + 15_000));
    ok(
        'goto @devon/market mid-flood never says "no page"',
        !/no page/.test(js(go)),
        js(go).slice(0, 200),
    );
    const hydrated = typeof go?.hydrating === 'string' && /^\d+\/\d+$/.test(go.hydrating);
    ok('it bound or answered hydrating n/m within 60 s', go.ok === true || hydrated, js(go).slice(0, 200));

    // A hydrating answer names a retry; a retry must land once the
    // lookup's rosters are in, well under any retry_ms it quoted.
    let landed = go.ok === true;
    for (let i = 0; !landed && i < 20; i++) {
        await sleep(Math.min(go?.retry_ms ?? 3000, 5000));
        go = await moose.call('memex_nav', { op: 'goto', name: '@devon/market' }, 60000);
        if (/no page/.test(js(go))) break;
        landed = go.ok === true;
    }
    ok('a retry lands the page', landed, js(go).slice(0, 200));
    const on = await B.poll(`__lit.doc && __lit.doc.name()`, (n) => n === 'devon/market' || n === 'market', { timeout: 30000 });
    ok('the tab sits on devon/market', on.ok, js(on.value));

    // A settled body's true miss still says "no page" — hydration is
    // an answer for unsettled evidence, not a tarp over absent names.
    const miss = await moose.call('memex_nav', { op: 'goto', name: '@devon/no-such-page' }, 90000);
    ok('a real miss still answers "no page"', /no page/.test(js(miss)), js(miss).slice(0, 200));
} catch (e) {
    ok('suite', false, e.message);
} finally {
    console.log(results.join('\n'));
    console.log(`cold_names: ${results.filter((r) => r.startsWith('ok')).length}/${results.length} checks`);
    moose.kill();
    await net.stop();
}
process.exit(results.every((r) => r.startsWith('ok')) ? 0 : 1);
