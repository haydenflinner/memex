// 🎨/ink-size-guard, browser half: draw `size` is one brush unit on
// every path (pen ≈0.05, sane 0.005..0.7) — a size-4 draw refuses
// loud instead of clamping silent into a ~2048-px pancake. `strokes`
// reads the ink with id, size, bounds and author; `delete_strokes`
// removes a body's own strokes, refuses another's, and the page's
// admin takes anything.
//
//     node e2e/ink_guard_try.js
//
// r[verify ink.size-guard] r[verify ink.read] r[verify ink.delete-authz]
//
// Needs the keeper debug build (cd host && cargo build -p literate-keeper)
// and current wasm packages (npm run wasm, wasm:lite:dev).
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { startRelay, startKeeper } from './relay.js';

const relay = await startRelay();
const keeper = await startKeeper(relay.url);
const { base: BASE, close: closeVite } = await serve();
const url = `${BASE}?relay=${relay.url}&library=${keeper.id}&home`;
const dA = await Driver.launch();
const dB = await Driver.launch();

const issue = (d, op, args) =>
    d.eval(
        `__lit.agentOp(${JSON.stringify(op)}, ${JSON.stringify(args)})
            .then((r) => ({ ok: true, ...(r ?? {}) }))
            .catch((e) => ({ ok: false, error: String(e?.message ?? e) }))`,
        true,
    );

let fails = 0;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${detail ? ` — ${detail}` : ''}`);
    if (!cond) fails++;
};

const strokesOf = async (d, page) => {
    const r = await issue(d, 'strokes', { page });
    return r.ok ? r.strokes : [];
};

try {
    await dA.boot(url);
    await dB.boot(url);
    await dA.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'alice linked' });
    await dB.waitFor(`__lit.network().connected`, { timeout: 120000, label: 'beth linked' });

    if (!(await issue(dA, 'self', { op: 'status' })).person) {
        const mk = await issue(dA, 'self', { op: 'become', name: 'ig-alice' });
        check('alice become', !!mk.person, mk.error ?? mk.person);
    }
    if (!(await issue(dB, 'self', { op: 'status' })).person) {
        const mk = await issue(dB, 'self', { op: 'become', name: 'ig-beth' });
        check('beth become', !!mk.person, mk.error ?? mk.person);
    }

    // Alice's page, a sane draw and a refusal that names the unit.
    const c = await issue(dA, 'create', { name: 'ink-a' });
    check('create ok', c.ok === true, c.error ?? JSON.stringify(c));
    const ok = await issue(dA, 'draw', { page: 'ink-a', strokes: [[[100, 100], [200, 160]]], size: 0.1 });
    check('draw size 0.1 lands', ok.ok === true && ok.strokes === 1, ok.error ?? JSON.stringify(ok));
    const big = await issue(dA, 'draw', { page: 'ink-a', strokes: [[[0, 0], [10, 10]]], size: 4 });
    check('size 4 refuses', big.ok === false, big.error ?? 'landed');
    check('refusal names the unit', /brush unit/.test(big.error ?? '') && /0\.005\.\.0\.7/.test(big.error ?? ''), big.error);
    const tiny = await issue(dA, 'draw', { page: 'ink-a', strokes: [[[0, 0], [10, 10]]], size: 0.001 });
    check('size 0.001 refuses', tiny.ok === false, tiny.error ?? 'landed');

    // The read: id, size, bounds and the author who drew.
    const rows = await strokesOf(dA, 'ink-a');
    const mine = rows.find((s) => s.mine);
    check('read lists the stroke', !!mine, JSON.stringify(rows).slice(0, 200));
    check('row carries id size bbox author', !!mine && Math.abs(mine.size - 0.1) < 1e-6 && Array.isArray(mine.bbox) && mine.bbox.length === 4 && typeof mine.author === 'string' && mine.author.length > 0, JSON.stringify(mine));

    // Beth joins with a write grant and draws her own stroke.
    const pub = await issue(dA, 'share', { op: 'share', page: 'ink-a', role: 'write', with: (await issue(dB, 'self', { op: 'status' })).person });
    check('alice grants beth', pub.ok === true, pub.error ?? JSON.stringify(pub));
    const pl = await issue(dA, 'share', { op: 'publish', page: 'ink-a' });
    check('alice publishes ink-a', pl.ok === true, pl.error ?? JSON.stringify(pl));
    const personA = (await issue(dA, 'self', { op: 'status' })).person;
    const bDraw = await issue(dB, 'draw', { page: `@${personA}/ink-a`, strokes: [[[300, 300], [340, 320]]], size: 0.05 });
    check('beth draws', bDraw.ok === true, bDraw.error ?? JSON.stringify(bDraw));

    // Alice sees both strokes; beth's row names her as author.
    let rowsA = [];
    for (let i = 0; i < 40 && rowsA.length < 2; i++) {
        rowsA = await strokesOf(dA, 'ink-a');
        await new Promise((r) => setTimeout(r, 500));
    }
    check('alice reads two strokes', rowsA.length === 2, JSON.stringify(rowsA).slice(0, 300));
    const bethRow = rowsA.find((s) => s.id !== mine?.id);
    check('beth stroke attributed', !!bethRow && bethRow.mine === false && /ig-beth|p:|@/.test(bethRow.author ?? ''), JSON.stringify(bethRow));

    // The gate: beth cannot delete alice's stroke, can delete her own;
    // alice (admin) takes beth's leftover if any remains.
    const refuse = await issue(dB, 'delete_strokes', { page: `@${personA}/ink-a`, ids: [mine.id] });
    check('foreign delete refuses', refuse.ok === false && /not your strokes/.test(refuse.error ?? ''), refuse.error ?? 'landed');
    const still = await strokesOf(dB, `@${personA}/ink-a`);
    check('refusal deleted nothing', still.length === 2, JSON.stringify(still).slice(0, 200));
    const own = await issue(dB, 'delete_strokes', { page: `@${personA}/ink-a`, ids: [bethRow.id] });
    check('own delete ok', own.ok === true && own.deleted === 1, own.error ?? JSON.stringify(own));
    const back = await issue(dA, 'delete_strokes', { page: 'ink-a', ids: [mine.id] });
    check('admin delete ok', back.ok === true && back.deleted === 1, back.error ?? JSON.stringify(back));
    // beth's own-delete lands on alice's replica over sync — poll for it
    let last = [];
    for (let i = 0; i < 40 && last.length !== 0; i++) {
        last = await strokesOf(dA, 'ink-a');
        if (last.length) await new Promise((r) => setTimeout(r, 500));
    }
    check('page ink empty', last.length === 0, JSON.stringify(last).slice(0, 200));

    await dA.close();
    await dB.close();
} catch (e) {
    console.log('FAIL', e.message ?? e);
    fails++;
} finally {
    await closeVite?.();
    await relay?.close?.();
    await keeper?.close?.();
    dA.kill?.();
    dB.kill?.();
}
process.exit(fails ? 1 : 0);
