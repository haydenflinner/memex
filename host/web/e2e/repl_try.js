// The `repl` card: a scratch Mimas session on the eval worker.
//   1. Entering lines evals them. Exprs echo their value, prints land.
//   2. `let`s persist across inputs and `__it` binds the last value.
//   3. A broken input shows the diagnostic but doesn't poison the
//      session. The next line still runs.
//   4. An eval-worker restart rebuilds the session from the committed
//      inputs: state survives, output doesn't double-print.
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

/// Type `line` into the card's repl input, hit Enter, and wait for the
/// row to resolve. A sibling `.replout`/`.replerr` after its `.replin`,
/// or nothing when the input legitimately produced no output. A quiet
/// line needs no wait: the worker evals in order, so any stray output
/// would land before the next line's, and the checks read the log after it.
const type = async (id, line, { quiet = false } = {}) => {
    const n0 = await ev(`document.querySelectorAll('[data-card-id="${id}"] .repllog > *').length`);
    await ev(`(() => {
        const inp = document.querySelector('[data-card-id="${id}"] .replinput');
        inp.value = ${JSON.stringify(line)};
        inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    })()`);
    await d.waitFor(
        `document.querySelectorAll('[data-card-id="${id}"] .repllog > *').length > ${n0}`,
        { timeout: 30000, label: `repl row for '${line}'` },
    );
    if (quiet) return;
    const sel = `[data-card-id="${id}"] .repllog > *:nth-child(${n0 + 1}) ~ :is(.replout, .replerr)`;
    await d.waitFor(`!!document.querySelector(${JSON.stringify(sel)})`, {
        timeout: 30000,
        label: `output for '${line}'`,
    });
};

/// The log's rows, flattened to [{cls, text}], `cls` is the first class
/// only, so `replout` not `replout svelte-xyz`.
const logRows = (id) =>
    ev(`[...document.querySelectorAll('[data-card-id="${id}"] .repllog > *')]
        .map((n) => ({ cls: n.className.split(' ')[0], text: n.textContent }))`);

try {
    await d.boot(BASE);
    await d.openPage('factory', { listed: true });
    await d.waitFor(`(__lit.report?.results?.length ?? 0) >= 4`, { timeout: 30000 });

    // Plant a repl card, the frame mounts → the worker session opens.
    const id = await ev(`(() => {
        const id = __lit.doc.addCard(200, 400, 620, 'repl', '');
        __lit.syncCards();
        return id;
    })()`);
    check('repl card planted', !!id, 'addCard returned null');
    await d.waitFor(
        `!!document.querySelector('[data-card-id="${id}"] .replinput')`,
        { timeout: 8000, label: 'repl input mounted' },
    );

    // 1 + 2, echo + persistence + __it + a print.
    await type(id, '1 + 2');
    await type(id, 'let x = 5', { quiet: true });
    await type(id, 'x * 2');
    await type(id, '__it + 1');
    await type(id, 'print("hi")');
    const rows = await logRows(id);
    const flat = rows.map((r) => `${r.cls}:${r.text}`).join('|');
    check('expr echoes its value', flat.includes('replin:> 1 + 2') && flat.includes('replout:3\n'), flat);
    check('let runs quiet', !flat.includes('replout:5\n') && !flat.includes('replin:> let x = 5|replout'), flat);
    check('binding persists', flat.includes('replout:10\n'), flat);
    check('__it holds the last value', flat.includes('replout:11\n'), flat);
    check('print lands in the log', flat.includes('replout:hi\n'), flat);

    // 3, a faulting line shows the diagnostic, the session survives.
    await type(id, 'x +++ ');
    await type(id, 'x + 1');
    const rows2 = await logRows(id);
    const flat2 = rows2.map((r) => `${r.cls}:${r.text}`).join('|');
    check('error line shows a diagnostic', flat2.includes('replerr:'), flat2);
    check('session survives a bad input', flat2.includes('replout:6\n'), flat2);

    // 4, kill the worker; the next eval replays history → same state,
    //     and prior outputs come back through `replays` (not duped).
    await ev(`__lit.evalClient.restart('repl_try: forced restart')`);
    await type(id, 'x * 10');
    const rows3 = await logRows(id);
    const flat3 = rows3.map((r) => `${r.cls}:${r.text}`).join('|');
    check('state survives a worker restart', flat3.includes('replout:50\n'), flat3);
    check('no duplicated outputs after rebuild',
        rows3.filter((r) => r.cls === 'replout' && r.text === '3\n').length === 1, flat3);

    // The committed transcript is the card's text, reload-safe.
    const text = await ev(`__lit.cards.find((c) => c.id === '${id}')?.text`);
    check(
        'card.text stores the committed inputs',
        text?.includes('x + 1') && !text?.includes('x +++'),
        JSON.stringify(text),
    );
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
