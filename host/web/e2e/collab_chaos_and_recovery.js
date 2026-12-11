// Seeded chaos on a shared page (e2e/collab_kit.js: a real relay and
// keeper, one browser per person).
//
//   Alice, Bob and Carol share one page. For each seed a PRNG drives 60
//   operations spread over the three: add a card, insert a unique token
//   at a random spot, rewrite a card whole (the widget/sheet path),
//   move, delete a card, add a layer, reorder the layers, cut one
//   person's network or bring it back, reload a tab, retitle the page.
//   In the middle of the first seed the keeper process stops and starts
//   again from its own state. After each seed all three browsers must
//   show the same page, every token in a card nobody deleted must be
//   there exactly once, every person keeps their handle and presence
//   name, and no browser logs an exception.
//
//   CHAOS_SEEDS=1,2,3 picks the seeds (default 1,2,3); CHAOS_OPS the
//   count per seed (default 60).
//
// r[verify page.splice.narrow]
// r[verify app.presence.name-stable]
// r[verify app.pages.joined-reopens]
// r[verify sync.host.stall-redial]
// r[verify store.tx.fail-settles]
// r[verify page.peer.per-handle]
// r[verify page.rects.skip-gone]
// r[verify net.rtc.detach-before-drop]
// r[verify page.peer.nonce-kept]
//
//     node e2e/collab_chaos_and_recovery.js   (needs literate-keeper and iroh-relay built)
import { writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { startCollab, converged, ops, identity, rng, cut } from './collab_kit.js';
import { checker, appErrors, reload } from './durability_kit.js';

const { check, done } = checker('collab_chaos_and_recovery');
const js = JSON.stringify;
const SEEDS = (process.env.CHAOS_SEEDS ?? '1,2,3').split(',').map(Number);
const OPS = Number(process.env.CHAOS_OPS ?? 60);
const net = await startCollab();
const PAGE = 'chaos-room';

const cardsOf = (d) => d.eval(`__lit.doc.cards().map((c) => c.id)`);

try {
    const people = await net.people(['alice', 'bob', 'carol']);
    const [A] = people;
    for (const d of people) await d.eval(`__lit.mode = 'edit'`);
    await net.share(A, people.slice(1), PAGE);
    await converged(people, 'joined');
    // one online reload each: everyone comes back to the page, and the
    // service worker keeps every file the app fetched, so a later reload
    // with the network cut boots as it would after days of use
    for (const d of people) {
        const was = await d.eval('__lit.doc.id');
        await reload(d);
        await d.waitFor(`__lit.doc?.id === ${js(was)}`, { timeout: 60000, label: `${d.label} back on the page` });
        await d.eval(`__lit.mode = 'edit'`);
    }
    await converged(people, 'after a reload each');
    check('a reload brings each person back to the shared page', true);
    const who0 = await Promise.all(people.map(identity));
    const offline = new Set();

    for (const seed of SEEDS) {
        const r = rng(seed);
        const pick = (xs) => xs[Math.floor(r() * xs.length)];
        const tokens = new Map(); // token → card id
        const deleted = new Set();
        const log = [];
        let layers = 0;
        const t0 = Date.now();
        for (let n = 0; n < OPS; n++) {
            const d = pick(people);
            const live = (await cardsOf(d)).filter((id) => !deleted.has(id));
            const roll = r();
            const tok = `<s${seed}o${n}>`;
            if (seed === SEEDS[0] && n === Math.floor(OPS / 2)) {
                log.push(`${n}:keeper-restart`);
                await net.restartKeeper({ downMs: 1500 });
                continue;
            }
            if (roll < 0.15 || live.length < 2) {
                const id = await ops.add(d, Math.floor(r() * 900), Math.floor(r() * 900), 'code', `${tok}\n`);
                tokens.set(tok, id);
                log.push(`${n}:${d.label}:add`);
            } else if (roll < 0.5) {
                // only at a line start: a token spliced inside another
                // token would split it and read as lost
                const id = pick(live);
                const k = Math.floor(r() * 1000);
                await d.eval(
                    `(() => { const c = __lit.doc.cards().find((c) => c.id === ${js(id)}); if (!c) return false;` +
                        ` const at = [0]; for (let i = 0; i < c.text.length; i++) if (c.text[i] === '\\n') at.push(i + 1);` +
                        ` __lit.doc.spliceCard(${js(id)}, at[${k} % at.length], 0, ${js(tok + '\n')}); __lit.doc.dirty(); __lit.syncCards(); return true; })()`,
                );
                tokens.set(tok, id);
                log.push(`${n}:${d.label}:insert`);
            } else if (roll < 0.62) {
                const id = pick(live);
                await ops.rewrite(d, id, `(t) => t + ${js(tok + '\n')}`);
                tokens.set(tok, id);
                log.push(`${n}:${d.label}:rewrite`);
            } else if (roll < 0.7) {
                await ops.move(d, pick(live), Math.floor(r() * 900), Math.floor(r() * 900));
                log.push(`${n}:${d.label}:move`);
            } else if (roll < 0.75) {
                const id = pick(live);
                await ops.del(d, id);
                deleted.add(id);
                log.push(`${n}:${d.label}:delete`);
            } else if (roll < 0.8) {
                await ops.layer(d, `s${seed}L${layers++}`);
                log.push(`${n}:${d.label}:layer`);
            } else if (roll < 0.84) {
                const order = await d.eval('__lit.doc.layerOrder()');
                for (let i = order.length - 1; i > 0; i--) {
                    const j = Math.floor(r() * (i + 1));
                    [order[i], order[j]] = [order[j], order[i]];
                }
                await ops.order(d, order);
                log.push(`${n}:${d.label}:reorder`);
            } else if (roll < 0.9) {
                const goOff = !offline.has(d);
                await cut(d, goOff);
                goOff ? offline.add(d) : offline.delete(d);
                log.push(`${n}:${d.label}:${goOff ? 'offline' : 'online'}`);
            } else if (roll < 0.95) {
                await d.waitForIdle().catch(() => {});
                // a joiner's copy is a library doc with no name: wait by id
                const was = await d.eval('__lit.doc.id');
                await reload(d);
                await d.waitFor(`__lit.doc?.id === ${js(was)}`, { timeout: 60000, label: `${d.label} back on the page` });
                await d.eval(`__lit.mode = 'edit'`);
                log.push(`${n}:${d.label}:reload`);
            } else {
                await d.eval(`(() => { __lit.doc.page.metaSet('title', ${js(`Chaos ${seed}.${n}`)}); __lit.doc.dirty(); })()`);
                log.push(`${n}:${d.label}:title`);
            }
        }
        // everyone back online, then the page must settle
        for (const d of offline) await cut(d, false);
        offline.clear();
        let fp = null;
        try {
            fp = JSON.parse(await converged(people, `seed ${seed}`, { timeout: 120000 }));
        } catch (e) {
            // the keeper's own view (links, re-dials, denials) for the post-mortem
            const keeperLog = join(tmpdir(), `collab-chaos-seed${seed}-keeper.log`);
            writeFileSync(keeperLog, `${net.keeper.log?.() ?? ''}\n--- relay ---\n${net.relay.log?.() ?? ''}`);
            check(`seed ${seed}: the three browsers converge`, false, `${e.message}\n    ops: ${log.join(' ')}\n    keeper log: ${keeperLog}`);
            continue;
        }
        check(`seed ${seed}: ${OPS} ops (${log.filter((l) => /offline|reload|keeper/.test(l)).length} disruptions) converge in ${Math.round((Date.now() - t0) / 1000)} s`, true);
        const text = new Map(fp.cards.map((c) => [c[0], c[2]]));
        const lost = [];
        const doubled = [];
        for (const [tok, id] of tokens) {
            if (deleted.has(id) || !text.has(id)) continue;
            const n = text.get(id).split(tok).length - 1;
            if (n === 0) lost.push(`${tok}@${id}`);
            if (n > 1) doubled.push(`${tok}×${n}`);
        }
        check(`seed ${seed}: no token in a kept card is lost`, lost.length === 0, `${lost.join(' ')}\n    ops: ${log.join(' ')}`);
        check(`seed ${seed}: no token is doubled`, doubled.length === 0, doubled.join(' '));
        const titles = await Promise.all(people.map((d) => d.eval(`__lit.doc.page.metaGet('title') ?? ''`)));
        check(`seed ${seed}: everyone shows the same title`, titles.every((t) => t === titles[0]), titles);
        const ls = fp.layers;
        check(`seed ${seed}: each layer is listed once`, new Set(ls).size === ls.length, ls);
        console.log(`  seed ${seed} ops: ${log.join(' ')}`);
    }

    await Promise.all(people.map((d) => d.waitFor(`__lit.network().connected`, { timeout: 180000, label: `${d.label} relinked` })));
    check('all three relink to the restarted keeper', true);
    const who1 = await Promise.all(people.map(identity));
    check('every handle, person and presence name survived the chaos', js(who1) === js(who0), { before: who0, after: who1 });
    for (const d of people) check(`${d.label}: no app errors or exceptions`, appErrors(d).length === 0, appErrors(d).slice(0, 5));
} catch (e) {
    check('threw', false, e instanceof Error ? e.stack : String(e));
} finally {
    await net.stop();
    done();
}
