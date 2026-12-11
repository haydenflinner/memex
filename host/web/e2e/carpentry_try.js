// the carpentry book. Spec/viz pages seed under the `carp` book, every
// page runs its loop, and a pointer drag on a deck handle writes the
// number back into deck-spec's source via host::set_const.
import { Driver } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
// let the running game step `n` more frames. Each queued pointer event
// must land on its own sim frame to read as a drag
// pages that drive the host (host::set_const) sit behind a consent gate:
// a real click on the play control arms the modal (compile length
// varies), a real Allow click runs the held start
const startGame = async () => {
    const play = await ev(`document.querySelector('.bigplay') ? '.bigplay' : '.cardplay'`);
    await d.clickEl(play);
    if (await d.holds(`!!document.querySelector('.hostaskgo')`, { timeout: 15000 }) && !(await ev(`__lit.game.on()`)))
        await d.clickEl('.hostaskgo');
};
const steps = async (n = 1) => {
    const f0 = await ev(`__lit.game.frames()`);
    await d.waitFor(`__lit.game.frames() >= ${f0 + n}`, { timeout: 5000, label: `game steps ${n}` });
};
let ok = true;
function check(name, cond, detail = '') {
    if (cond) console.log(`  ok   ${name}`);
    else { ok = false; console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`); }
}

const CARP = [
    'carp', 'carp-kit', 'carp-viz', 'carp-report',
    'deck', 'deck-spec', 'stair', 'stair-spec',
    'shelf', 'shelf-spec', 'trim', 'trim-spec',
];
try {
    await d.boot(BASE, { bundle: true });
    await d.waitFor(`__lit.pages.some(p => (p.name === 'trim-spec' || p.name.endsWith('/trim-spec')))`, { timeout: 30000 });

    // -- seeding -----------------------------------------------------------
    // shipped pages live under a namespace: the book's index is
    // `work/carp`, its leaves `carp/deck` and so on
    const names = (await ev(`__lit.pages.map(p => p.name)`)).map((n) => n.slice(n.lastIndexOf('/') + 1));
    for (const n of CARP) check(`page '${n}' seeded`, names.includes(n));
    check(
        'carp leaves claim [[work/carp]]',
        await ev(`(() => {
            const b = __lit.book;
            return ${JSON.stringify(CARP.filter((n) => n !== 'carp'))}
                .every(n => { const p = __lit.pages.find(p => p.name === 'nina/carp/' + n); return p && b[p.id] === 'work/carp'; });
        })()`),
    );

    // -- every page runs ---------------------------------------------------
    for (const name of ['deck', 'stair', 'shelf', 'trim', 'carp-report']) {
        await d.openPage(name, { listed: true });
        await startGame();
        const run = await d.waitFor(`__lit.game.frames() > 10`, {
            timeout: 20000,
            label: `${name} ticks past 10 frames`,
        }).catch(() => false);
        check(`${name} runs`, !!run);
        check(`${name} emits prims`, await ev(`__lit.game.prims() > 0`));
        check(`${name} no session errors`, await ev(`!__lit.game.log().some(l => l.err || /error/i.test(String(l)))`));
        await ev(`__lit.game.stop()`);
    }

    // -- drag a handle → the spec literal rewrites -------------------------
    // deck-spec defaults: DECK_W = 20ft (240in), DECK_D = 12ft (144in).
    // The page measures y down from a ledger line at OY = 130, so the
    // width handle sits at (110 + 240·2.2, 130 + 144·2.2/2) = (638, 288.4)
    // in game coords; drag left to x = 110 + 216·2.2 = 585.2 → 18ft.
    await d.openPage('deck', { listed: true });
    await startGame();
    await d.waitFor(`__lit.game.frames() > 10`, { timeout: 20000 });
    const before = await ev(`__lit.pages.find(p => (p.name === 'deck-spec' || p.name.endsWith('/deck-spec')))`);
    check('deck-spec page exists', !!before);

    await ev(`__lit.game.queue({ kind: 'mouse_down', x: 638, y: 288, button: 'left' })`);
    for (let x = 630; x >= 586; x -= 8) {
        await ev(`__lit.game.queue({ kind: 'mouse_move', x: ${x}, y: 288 })`);
        await steps(1);
    }
    await ev(`__lit.game.queue({ kind: 'mouse_move', x: 585.2, y: 288 })`);
    await ev(`__lit.game.queue({ kind: 'mouse_up', x: 585.2, y: 288, button: 'left' })`);
    await steps(3); // the release drains and host::set_const fires
    await d.waitForIdle(); // the spec page's rewrite reached the store
    await ev(`__lit.game.stop()`);

    // Reopen the spec page, its persisted source must carry the new literal.
    await d.openPage('deck-spec', { listed: true });
    const src = await d.settle(`__lit.doc.page.source()`, (t) => /DECK_W\s*=\s*18ft/.test(t), { timeout: 5000 });
    check(
        'drag rewrote DECK_W to 18ft',
        /DECK_W\s*=\s*18ft/.test(src),
        // A refused or dropped write says why on the console (`[host] …`).
        `${src.match(/DECK_W\s*=\s*[^\s;]+/)?.[0] ?? 'DECK_W not found'}; ${(d.consoleAll ?? []).filter((l) => l.startsWith('[host]')).join(' | ') || 'no write was emitted'}`,
    );

    // -- report reflects the spec ------------------------------------------
    await d.openPage('carp-report', { listed: true });
    await startGame();
    await d.waitFor(`__lit.game.frames() > 10`, { timeout: 20000 });
    check(`report still runs after the edit`, await ev(`__lit.game.prims() > 0`));
    await ev(`__lit.game.stop()`);
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    if (d.consoleErrors?.length) console.log(`  console: ${d.consoleErrors.slice(0, 5).join(' | ')}`);
    ok = false;
}
await d.close();
await close();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
