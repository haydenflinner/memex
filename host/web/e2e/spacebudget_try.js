// The space envelope end to end (spec chapter "Offline and budgets",
// "Budgets and envelopes"): a real keeper and relay, two persons. Bob
// shares a page with a 40 KB photo. Alice opens it, so her device holds
// a cached copy. In the device panel she sets the space envelope to
// 0 MiB with real input: the cached file is evicted at once, without a
// prompt, and the ledger says so. Her own page's photo stays. She keeps
// the copy from the panel: its file is fetched ahead, and the envelope
// no longer touches it. The ledger survives a reload.
//
// r[verify budget.standing] r[verify budget.over] r[verify budget.spent]
// r[verify budget.ledger.read] r[verify budget.ledger.durable] r[verify keep.list]
// r[verify keep.mark] r[verify keep.fetch-ahead] r[verify budget.kept-over]
// r[verify keep.evict]
//
//     node e2e/spacebudget_try.js   (needs host/target/debug/literate-keeper)
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';
import { acceptSent } from './sent.js';

const SHOTS = process.env.OUTBOX_SHOTS ?? '';
const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base, close: closeVite } = await serve();
const url = `${base}?relay=${relay.url}&library=${keeper.id}&home`;
const results = [];
const ok = (name, cond, detail = '') => {
    const line = `${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`;
    results.push(line);
    console.log(line);
};
const js = JSON.stringify;
const N = (expr) => `__lit.network()${expr}`;
const browsers = [];
const launch = async (label) => {
    const d = await Driver.launch({ args: ['--window-size=1200,900'] });
    d.label = label;
    browsers.push(d);
    return d;
};
const device = (d) => d.eval(`__lit.agentOp('self', { op: 'device' })`, true, 60000);
const shot = async (d, name) => {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    const s = await d.send('Page.captureScreenshot', { format: 'png' }).catch(() => null);
    if (s?.data) writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(s.data, 'base64'));
};
const addPhoto = (d, size, mark) =>
    d.eval(
        `(async () => {
            const t0 = performance.now();
            const { storeBytes } = await __lit.mod('media');
            const rnd = crypto.getRandomValues(new Uint8Array(${size}));
            const head = new TextEncoder().encode(${js(mark)});
            const bytes = new Uint8Array(head.length + rnd.length);
            bytes.set(head);
            bytes.set(rnd, head.length);
            const token = storeBytes(__lit.doc.page, bytes);
            __lit.doc.addCard(100, 300, 300, 'image', 'photo\\nimage image/png ' + token + '\\n');
            __lit.doc.dirty();
            __lit.syncCards();
            return { token, ms: performance.now() - t0 };
        })()`,
        true,
    );
const pill = `document.querySelector('[data-testid="outbox-pill"]')`;

try {
    const A = await launch('A');
    const B = await launch('B');
    for (const d of [A, B]) await d.boot(url);
    for (const d of [A, B]) await d.waitFor(N('.connected'), { timeout: 120000, label: `${d.label} linked` });
    for (const [d, name] of [[A, 'alicesb'], [B, 'bobsb']]) {
        await d.eval(N(`.create(${js(name)})`), true);
        const err = await d.eval(N(`.claim(${js(name)})`), true);
        if (err) throw new Error(`claim ${name}: ${err}`);
    }
    // alice's own page with a photo: kept, outside the envelope
    await A.openPage('alice-own');
    await addPhoto(A, 30000, 'alice-own-photo');
    const aLocal = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${N(`.rosterOf(${js(aLocal)})`)}`, { timeout: 60000, label: 'alice-own gets a roster' });

    // ── part 2: the space envelope ────────────────────────────────
    await B.openPage('bob-trailhead');
    await addPhoto(B, 40000, 'bob-photo');
    const bLocal = await B.eval('__lit.doc.id');
    await B.waitFor(`!!${N(`.rosterOf(${js(bLocal)})`)}`, { timeout: 60000, label: 'bob-trailhead gets a roster' });
    await B.eval('__lit.doc.flush()');
    await B.poll(`__lit.agentOp('self', { op: 'device' }).then((r) => r.outbox && r.outbox.count === 0)`, Boolean, { timeout: 90000, interval: 1000 });
    await B.eval(N(`.share('@alicesb', 'read')`), true);
    await acceptSent(A, { name: 'bob-trailhead' });
    await A.waitFor(`__lit.pages.some((p) => p.name === 'bob-trailhead' && p.id.startsWith('library-'))`, { timeout: 90000, label: 'the share reaches alice' });
    const copy = await A.eval(`__lit.pages.find((p) => p.name === 'bob-trailhead' && p.id.startsWith('library-')).id`);
    for (let i = 0; i < 10; i++) {
        if (await A.eval(`__lit.doc && __lit.doc.id === ${js(copy)}`, true)) break;
        await A.eval(`__lit.openPageId(${js(copy)})`, true);
        await elapse(3000, 'the copy fills');
    }
    await A.waitFor(`__lit.cards.some((c) => c.kind === 'image')`, { timeout: 90000, label: 'the photo card on alice' });
    await A.poll(
        `__lit.agentOp('self', { op: 'device' }).then((r) => r.cached.pages.some((p) => p.page === ${js(copy)} && p.bytes > 39000))`,
        Boolean,
        { timeout: 90000, interval: 1500 },
    );
    const before = await device(A);
    ok('opening bob\'s page leaves a cached copy with its photo', before.cached.pages.some((p) => p.page === copy && p.bytes > 39000), js(before.cached));
    ok('alice\'s own photo counts as kept, outside the envelope', before.kept.bytes >= 30000, js(before.kept));

    await A.eval(`__lit.agentOp('command', { id: 'device.open' })`, true);
    await A.waitForEl('[data-testid="space-input"]', { visible: true });
    await A.waitFor(`document.querySelectorAll('[data-testid="cached-row"]').length >= 1`, { timeout: 15000, label: 'the cached list' });
    await shot(A, '3-cached-copy');
    await A.clickEl('[data-testid="space-input"]');
    await A.key('End');
    for (let i = 0; i < 10; i++) await A.key('Backspace');
    await A.typeKeys('0');
    await A.clickEl('[data-testid="space-set"]');
    await A.waitFor(`document.querySelector('[data-testid="ledger"]')?.textContent.includes('evicted')`, { timeout: 30000, label: 'the ledger shows the eviction' });
    const after = await device(A);
    ok('a 0 MiB envelope evicts the cached photo at once, without a prompt', after.cached.bytes === 0 && after.envelope.amount === 0 && !after.envelope.auto, js({ c: after.cached, e: after.envelope }));
    ok('the kept bytes stay', after.kept.bytes === before.kept.bytes, `${before.kept.bytes} → ${after.kept.bytes}`);
    const ev = after.ledger.find((e) => e.kind === 'evict');
    ok('the ledger records the eviction with its bytes', !!ev && ev.bytes > 39000 && ev.blobs >= 1, js(after.ledger.slice(0, 3)));
    ok('the ledger records the envelope change', after.ledger.some((e) => e.kind === 'envelope' && e.to === 0), js(after.ledger.slice(0, 3)));
    const lineText = await A.eval(`document.querySelector('[data-testid="space-line"]').textContent.replace(/\\s+/g, ' ')`);
    ok('the panel shows cached bytes against the envelope', /Cached copies 0 bytes of 0 bytes/.test(lineText), lineText);
    await shot(A, '4-evicted');

    // keep the copy: it fetches ahead, and the envelope no longer touches it
    const keepBtn = `[...document.querySelectorAll('[data-testid="cached-row"]')].find((r) => r.textContent.includes('bob-trailhead'))?.querySelector('[data-testid="keep-btn"]')`;
    await A.waitFor(`!!${keepBtn}`, { timeout: 15000, label: 'the evicted copy is still listed, with keep' });
    await A.clickQuery(keepBtn);
    await A.poll(`__lit.agentOp('self', { op: 'device' }).then((r) => r.kept.copies.includes(${js(copy)}) && r.ledger.some((e) => e.kind === 'fetch'))`, Boolean, { timeout: 60000, interval: 1000 });
    const kept = await device(A);
    ok('a kept copy fetches its photo ahead', kept.ledger.some((e) => e.kind === 'fetch' && e.bytes > 39000), js(kept.ledger.slice(0, 4)));
    ok('a kept copy counts as kept, no longer cached', kept.kept.copies.includes(copy) && !kept.cached.pages.some((p) => p.page === copy), js({ kept: kept.kept, cached: kept.cached }));
    await A.eval(`(async () => { const m = await __lit.mod('devicestore'); await m.setSpace(null, 0); return true; })()`, true);
    await shot(A, '5-kept');
    const still = await device(A);
    ok('the envelope never evicts a kept copy', still.kept.bytes === kept.kept.bytes, `${kept.kept.bytes} → ${still.kept.bytes}`);

    // the ledger survives a reload
    await A.navigate(url);
    await A.waitForApp();
    const reread = await device(A);
    ok('the ledger survives a reload', reread.ledger.some((e) => e.kind === 'evict') && reread.ledger.some((e) => e.kind === 'keep'), js(reread.ledger.slice(0, 5)));
} catch (e) {
    ok('threw', false, e instanceof Error ? e.stack : String(e));
} finally {
    const fails = results.filter((r) => r.startsWith('FAIL')).length;
    console.log(`${results.length - fails}/${results.length} ok`);
    for (const b of browsers) await b.close().catch(() => {});
    await closeVite();
    keeper.stop();
    relay.stop?.();
    console.log(fails ? 'FAIL spacebudget' : 'PASS spacebudget');
    process.exit(fails ? 1 : 0);
}
