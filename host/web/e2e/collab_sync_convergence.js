// Live collaboration converges (e2e/collab_kit.js: a real relay and
// keeper, one browser per person).
//
//   Alice, Bob and Carol share one page by write link. Each adds and
//   types a card of their own at the same moment; then all three write
//   into one card at once; then Alice and Bob type into one card with
//   real keys at the same time. Both tick the same widget checkbox at
//   once and each sets a different field of one form. Two people move
//   one card and order the layers two ways. One deletes a card while
//   another edits it. Alice retitles the page through its header while
//   Bob edits, and Dave joins late. After each step every browser shows
//   the same page, nothing typed is lost or doubled, and every person
//   keeps their handle and presence name.
//
// r[verify page.splice.narrow]
// r[verify app.pages.title-durable]
// r[verify app.presence.name-stable]
//
//     node e2e/collab_sync_convergence.js   (needs literate-keeper and iroh-relay built)
import { startCollab, converged, cardText, ops, identity, typeInto, typeTitle, subsequence, N } from './collab_kit.js';
import { checker, appErrors } from './durability_kit.js';

const { check, done } = checker('collab_sync_convergence');
const js = JSON.stringify;
const net = await startCollab();
const PAGE = 'cs-room';

const fail = (label, e) => check(label, false, e instanceof Error ? e.message : String(e));
const step = async (label, fn) => {
    try {
        await fn();
    } catch (e) {
        fail(label, e);
    }
};

try {
    const [A, B, C] = await net.people(['alice', 'bob', 'carol']);
    const all = [A, B, C];
    for (const d of all) await d.eval(`__lit.mode = 'edit'`);
    await net.share(A, [B, C], PAGE);
    check('all three are on the page with write access', true);
    await converged(all, 'joined');
    const who0 = await Promise.all(all.map(identity));
    const ids0 = who0.map((s) => JSON.parse(s));
    check('each person holds their own handle', ids0.map((x) => x.handle).join(',') === 'alice,bob,carol', who0);
    check('the three presence names differ', new Set(ids0.map((x) => x.name)).size === 3, who0);

    // ── cross-card: each adds and fills a card of their own at once ──
    await step('cross-card edits', async () => {
        const mine = await Promise.all(all.map((d, i) => ops.add(d, 40, 60 + i * 140, 'code', `// ${d.label}'s card\n`)));
        await Promise.all(all.map((d, i) => ops.splice(d, mine[i], -1, 0, `let ${d.label} = ${i + 1}\n`)));
        await converged(all, 'cross-card');
        for (const [i, d] of all.entries()) {
            const t = await cardText(A, mine[i]);
            check(`${d.label}'s card holds exactly ${d.label}'s text`, t === `// ${d.label}'s card\nlet ${d.label} = ${i + 1}\n`, t);
        }
    });

    // ── same card, three writers at once ──
    await step('same-card edits', async () => {
        const shared = await ops.add(A, 420, 60, 'code', 'MIDDLE\n');
        await converged(all, 'shared card arrives');
        await Promise.all([ops.splice(A, shared, 0, 0, 'alice-top\n'), ops.splice(B, shared, -1, 0, 'bob-end\n'), ops.splice(C, shared, 3, 0, '[carol]')]);
        await converged(all, 'same-card');
        const t = await cardText(B, shared);
        check('three concurrent writes into one card all land once', ['alice-top\n', 'bob-end\n', '[carol]'].every((s) => t.split(s).length === 2) && t.includes('MID'), t);
        // a burst: 20 small writes each, interleaved
        await Promise.all(all.map(async (d) => {
            for (let k = 0; k < 20; k++) await ops.splice(d, shared, -1, 0, `${d.label[0]}${k};`);
        }));
        await converged(all, 'burst');
        const tb = await cardText(C, shared);
        const counts = all.map((d) => Array.from({ length: 20 }, (_, k) => tb.split(`${d.label[0]}${k};`).length - 1).every((n) => n === 1));
        check('a 60-write burst from three people keeps every write exactly once', counts.every(Boolean), tb);
    });

    // ── real keys: Alice and Bob type into one card at the same time ──
    await step('typing together', async () => {
        const pad = await ops.add(A, 820, 60, 'code', '// pad\n');
        await converged([A, B], 'pad arrives');
        // no `and`/`or`/`not`: a code card stores those words as `&&`/`||`/`!`
        const aText = 'alice types here, keeps going. ';
        const bText = 'BOB TYPES TOO, AT THE SAME TIME! ';
        await Promise.all([typeInto(A, pad, aText), typeInto(B, pad, bText)]);
        await converged(all, 'typing together');
        const t = await cardText(C, pad);
        check('both people\'s typing survives, in order, nothing doubled', subsequence(aText, t) && subsequence(bText, t) && t.length === '// pad\n'.length + aText.length + bText.length, t);
    });

    // ── the same checkbox ticked at once, two form fields at once ──
    await step('widgets', async () => {
        const box = await ops.add(A, 40, 520, 'widget', 'done\ncheck = false');
        await converged(all, 'checkbox arrives');
        for (const d of [A, B]) await d.waitForEl(`.card[data-card-id="${box}"] .wgtcheck`, { visible: true, timeout: 20000 });
        await Promise.all([A.clickEl(`.card[data-card-id="${box}"] .wgtcheck`), B.clickEl(`.card[data-card-id="${box}"] .wgtcheck`)]);
        await converged(all, 'checkbox');
        const t = await cardText(C, box);
        check('two people ticking one box at once leave one widget, not two', t.split('done').length === 2 && t.startsWith('done\ncheck = '), t);
        const ticked = await Promise.all(all.map((d) => d.eval(`document.querySelector('.card[data-card-id="${box}"] .wgtcheck')?.checked ?? null`)));
        check('everyone sees the same box state', ticked.every((v) => v === ticked[0]), { ticked, texts: await Promise.all(all.map((d) => cardText(d, box))) });

        const form = 'order\nform → orders\n  item: text = ""\n  qty: number 1..20 = 1';
        const f = await ops.add(A, 420, 520, 'widget', form);
        await converged(all, 'form arrives');
        await Promise.all([
            ops.rewrite(B, f, `(t) => t.replace('text = ""', 'text = "tea"')`),
            ops.rewrite(C, f, `(t) => t.replace('= 1', '= 4')`),
        ]);
        await converged(all, 'form fields');
        const ft = await cardText(A, f);
        check('two fields of one form set at once both land', ft === form.replace('text = ""', 'text = "tea"').replace('= 1', '= 4'), ft);
    });

    // ── moves and layer order ──
    await step('moves and order', async () => {
        const m = await ops.add(A, 820, 520, 'code', '// move me\n');
        await converged(all, 'movable arrives');
        await Promise.all([ops.move(A, m, 900, 600), ops.move(B, m, 700, 700)]);
        const fp = await converged(all, 'concurrent move');
        const card = JSON.parse(fp).cards.find((c) => c[0] === m);
        check('a card moved by two people at once lands in one of their spots', (card[3] === 900 && card[4] === 600) || (card[3] === 700 && card[4] === 700), card);

        for (const id of ['L1', 'L2', 'L3']) await ops.layer(A, id);
        await converged(all, 'layers arrive');
        const before = await A.eval('__lit.doc.layerOrder()');
        const others = before.filter((x) => !['L1', 'L2', 'L3'].includes(x));
        await Promise.all([ops.order(A, [...others, 'L3', 'L1', 'L2']), ops.order(B, [...others, 'L2', 'L3', 'L1'])]);
        const fo = JSON.parse(await converged(all, 'layer order'));
        const ls = fo.layers.filter((x) => ['L1', 'L2', 'L3'].includes(x));
        check('two orderings at once converge with every layer listed once', ls.length === 3 && new Set(ls).size === 3, fo.layers);
    });

    // ── delete against edit ──
    await step('delete vs edit', async () => {
        const v = await ops.add(A, 40, 820, 'code', '// doomed\n');
        await converged(all, 'doomed arrives');
        await Promise.all([ops.del(A, v), ops.splice(B, v, -1, 0, 'bob was here\n')]);
        const fp = JSON.parse(await converged(all, 'delete vs edit'));
        const left = fp.cards.filter((c) => c[0] === v);
        check('a card deleted while edited ends the same for everyone', left.length <= 1, left);
    });

    // ── retitle while editing, then a late joiner ──
    await step('rename + edit + late joiner', async () => {
        const e = await ops.add(B, 420, 820, 'code', '// bob edits\n');
        await converged(all, 'edit card arrives');
        await Promise.all([
            typeTitle(A, 'Shared Plans'),
            (async () => {
                for (let k = 0; k < 10; k++) await ops.splice(B, e, -1, 0, `line ${k}\n`);
            })(),
        ]);
        await converged(all, 'rename + edit');
        const metas = await Promise.all(all.map((d) => d.waitFor(`__lit.doc.page.metaGet('title') === 'Shared Plans'`, { timeout: 30000, label: `${d.label} sees the title` }).then(() => true, () => false)));
        check('the new title reaches everyone', metas.every(Boolean), metas);
        const fields = await Promise.all(all.map((d) => d.eval(`document.querySelector('.db-title')?.value ?? null`)));
        check('every header field shows the new title', fields.every((f) => f === 'Shared Plans'), fields);
        const et = await cardText(C, e);
        check('the edits made during the rename all land', Array.from({ length: 10 }, (_, k) => et.includes(`line ${k}\n`)).every(Boolean), et);

        const [D] = await net.people(['dave']);
        await D.eval(`__lit.mode = 'edit'`);
        const link = await A.eval(N(`.link('write')`), true);
        const roster = await A.eval(N(`.rosterOf(__lit.doc.id)`));
        await net.join(D, link, roster, PAGE);
        const fpAll = await converged([A, B, C, D], 'late joiner', { timeout: 90000 });
        check('a late joiner sees every card', JSON.parse(fpAll).cards.length >= 8, JSON.parse(fpAll).cards.length);
        await D.waitFor(`__lit.doc.page.metaGet('title') === 'Shared Plans' && document.querySelector('.db-title')?.value === 'Shared Plans'`, { timeout: 30000, label: 'dave sees the title' });
        check('a late joiner sees the title', true);
        await ops.splice(D, e, -1, 0, 'dave adds\n');
        await converged([A, B, C, D], 'late joiner writes');
        check('the late joiner\'s write reaches everyone', (await cardText(A, e)).includes('dave adds\n'));
    });

    // ── nobody's identity drifted ──
    const who1 = await Promise.all(all.map(identity));
    check('handles, persons and presence names are unchanged after all of it', js(who1) === js(who0), { before: who0, after: who1 });
    for (const d of all) check(`${d.label}: no app errors`, appErrors(d).length === 0, appErrors(d).slice(0, 5));
} catch (e) {
    fail('threw', e instanceof Error ? e.stack : e);
} finally {
    await net.stop();
    done();
}
