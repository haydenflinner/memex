// probe: does the bundled duospace face load, and do `_seg` identifier
// suffixes typeset as subscripts (hidden `_` + .cm-sub span) in the
// card editor? `dsa-bigo` opens on `fn lin_ops` in its first lines,
// sprt's underscored names sit below the first CM viewport.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { writeFileSync } from 'node:fs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);

let passed = 0,
    failed = 0;
const check = (name, cond, detail = '') => {
    if (cond) passed++, console.log(`  ok   ${name}`);
    else failed++, console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
};

try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await ev(`__lit.openPage('dsa-bigo')`);
    await d.waitFor(`__lit.doc.name() === 'dsa-bigo'`, { timeout: 30000 });
    await ev(`document.fonts.ready.then(() => true)`);
    await sleep(1000);

    const fam = await ev(
        `getComputedStyle(document.querySelector('.cm-scroller')).fontFamily`,
    );
    check('editor uses duospace stack', /iA Writer Duo/i.test(fam), fam);
    check(
        'bundled face loaded',
        await ev(`document.fonts.check("16px 'iA Writer Duo'")`),
    );

    const subs = await ev(
        `[...document.querySelectorAll('.cm-sub')].map((e) => e.textContent)`,
    );
    check('subscript runs rendered', subs.length > 0, JSON.stringify(subs.slice(0, 6)));
    check('lin_ops drops its suffix', subs.includes('ops'), JSON.stringify(subs.slice(0, 6)));

    // The hidden `_` leaves no DOM text: rendered lines show `linops`,
    // never `lin_ops`.
    const lines = await ev(
        `[...document.querySelectorAll('.cm-line')].map((l) => l.textContent)`,
    );
    // Comment lines keep literal underscores, only check real code.
    check(
        'underscore hidden — no literal x_y in code lines',
        !lines.some((t) => !t.trimStart().startsWith('//') && /[A-Za-z]_[A-Za-z0-9]/.test(t)),
        JSON.stringify(
            lines
                .filter((t) => !t.trimStart().startsWith('//') && /_/.test(t))
                .slice(0, 4),
        ),
    );
    check('sub run keeps its chars', lines.some((t) => /linops\b/.test(t)));

    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/font-probe.png', Buffer.from(shot.data, 'base64'));

    const errs = (d.consoleErrors ?? []).filter((e) => !/fetch|network|CORS/i.test(e));
    if (errs.length) console.log('errors:', errs.join('\n'));
} finally {
    await d.close();
    await closeVite();
}
console.log(`\n${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
