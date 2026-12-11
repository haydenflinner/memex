// Remote props on the commons (propsnet.ts): alice's public page
// publishes a geo-ed model card; bob, a stranger who never opened
// her page, opens the world near that spot and her prop stands —
// the `prop.<roster>` object reached his tuned cells and the blob
// fetched by hash. Then her eye closing tombstones it away.
//
//     node e2e/world_propnet_try.js
//
// r[verify spot.world.propnet]
import { startNet } from './livenet.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const js = JSON.stringify;
const LAT = 20.8698, LON = -105.4409;
const until = (d, expr, label, timeout = 60000) => d.waitFor(expr, { timeout, label });
const state = (d) => d.eval(`__lit.worldMode && __lit.worldMode.state()`, true);

const OBJ = `v -1 0 -1
v 1 0 -1
v 1 0 1
v -1 0 1
v 0 2 0
f 1 2 3 4
f 1 2 5
f 2 3 5
f 3 4 5
f 4 1 5
`;

try {
    for (const d of [A, B]) await d.boot(net.url);
    for (const d of [A, B]) await until(d, `__lit.network().connected`, 'linked to the host', 120000);
    await A.eval(`__lit.network().create('alice')`, true);
    await B.eval(`__lit.network().create('bob')`, true);

    // Alice's page: a geo-ed model card, then the eye opens.
    await A.openPage('scans');
    await A.eval(`(() => {
        const tok = __lit.doc.page.putBlob(new Uint8Array(Array.from(new TextEncoder().encode(${js(OBJ)}))));
        __lit.doc.addCard(200, 200, 360, 'model',
            'courtyard\\ngeo ${LAT} ${LON}\\nmodel obj ' + tok + '\\n');
        __lit.doc.dirty(); __lit.syncCards(); return 'ok';
    })()`);
    await A.eval(`__lit.network().access('read')`, true);
    await until(A, `!!__lit.network().rosterOf(__lit.doc.id)`, 'scans gets a roster');
    const roster = await A.eval(`__lit.network().rosterOf(__lit.doc.id)`);

    // Alice opens the world once — the mount chain propScans the
    // shelf then announceAll posts prop.<roster> on prop:<cells>
    // (announce waits on anchorOnce, so wait for the announce itself).
    await A.eval(`location.hash = '#/@${LAT},${LON}'`, true);
    await until(A, `!!__lit.worldMode`, 'alice world mounts', 150000);
    await until(A, `Object.keys(JSON.parse(localStorage.getItem('nina:props:announced') ?? '{}')).includes(${js(roster)})`, 'prop.<roster> announced', 90000);
    await A.eval(`__lit.worldMode.leave()`, true);

    // Bob opens the world there: near() tunes the cells, props()
    // lands the heard model, the blob resolves by hash.
    await B.eval(`location.hash = '#/@${LAT},${LON}'`, true);
    await until(B, `!!__lit.worldMode`, 'bob world mounts', 150000);
    const placed = await B.waitFor(
        `(() => { const p = __lit.worldMode.state().props.find((x) => x.card === 'courtyard' && x.page === 'scans'); return p && p.placed && p.loaded && !p.failed; })()`,
        { timeout: 90000, label: 'remote prop placed' },
    ).catch(async () => {
        const s = await state(B);
        console.log('  props state:', js(s?.props), 'tiles:', s?.tiles?.length, 'frozen:', s?.frozen);
        return false;
    });
    check("a stranger's prop stands in the world", placed);

    // The wire shape behind it, read on alice's client — her `seen`
    // is fresh (Channels dedups records globally, so bob's tune would
    // find the backlog row already consumed by PropNet's).
    await A.eval(`window.got = []; __lit.channels.tune('prop:9et', (o) => window.got.push(o))`, true);
    await until(A, `window.got.some((o) => o.rec.id === 'prop.${roster}' && o.value)`, 'alice hears prop.<roster>', 60000);
    const heard = await A.eval(`(() => { const o = window.got.find((o) => o.rec.id === ${js('prop.' + roster)}); return o ? JSON.parse(new TextDecoder().decode(o.value)) : null; })()`);
    check('the object names the page and its props', heard?.name === 'scans' && heard?.props?.[0]?.card === 'courtyard', js(heard?.props));

    // Alice closes the eye: the tombstone reaches bob's world.
    await A.eval(`__lit.network().access('none')`, true);
    check('closing the eye drops the prop', await B.waitFor(
        `__lit.worldMode.state().props.every((x) => x.card !== 'courtyard' || x.page !== 'scans')`,
        { timeout: 60000, label: 'prop retracts' },
    ), js((await state(B))?.props));
} finally {
    await net.stop();
}
console.log(ok ? 'ok' : 'FAILED');
process.exit(ok ? 0 : 1);
