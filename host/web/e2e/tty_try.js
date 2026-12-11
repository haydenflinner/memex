// The tty card's browser proof: a real PTY shell renders in the card,
// real key input reaches the shell, echo output renders as terminal rows,
// and `exit` reaches the card face as the process exit. Card creation is
// test setup; the input under test is keyboard input through the browser.
process.env.LIT_DEVNET_HUB ??= 'off';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1280,960'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const faceText = `document.querySelector('.ttyface')?.textContent ?? ''`;
const lineTexts = `[...document.querySelectorAll('.ttyface .ttyline')].map((l) => l.textContent.trim())`;

try {
    await d.boot(BASE);
    let opened = false;
    for (let i = 0; i < 80 && !opened; i++) {
        await ev(`__lit.openPage('zz-tty')`);
        await new Promise((r) => setTimeout(r, 3000));
        opened = (await ev(`__lit.doc.name()`)) === 'zz-tty';
    }
    check('zz-tty opens (retry past bundle mint)', opened);
    await d.waitForPage('zz-tty');

    const cardId = await ev(`__lit.addCard(80, 80, 680, 'tty', 'sh')`);
    check('tty card enters the page', typeof cardId === 'string' && cardId.length > 0, String(cardId));
    await d.waitFor(`!!document.querySelector('.card[data-card-id="${cardId}"] .ttyface')`, {
        timeout: 15000,
        label: 'tty face mounted',
    });
    await d.waitFor(`document.querySelectorAll('.ttyface .ttyline').length > 0`, { timeout: 15000, label: 'first terminal frame' });
    check('tty bridge renders the first terminal frame', true);
    check('terminal cursor renders', await ev(`!!document.querySelector('.ttyface .ttycursor')`));

    await d.clickEl('.ttyface');
    await d.typeKeys('echo ttye2eok', { cps: 20 });
    await d.key('Enter');
    await d.waitFor(`(${lineTexts}).includes('ttye2eok')`, {
        timeout: 15000,
        label: 'shell echo output row',
    });
    const rows = await ev(lineTexts);
    check('real key input reaches the shell and output renders as a row', true);
    check('the output is its own terminal row, not the echoed command', rows.filter((x) => x === 'ttye2eok').length === 1, rows.join(' | '));

    // The PTY spawns at the grid the face's pixel box measures, not the
    // old hardcoded 80x24. `stty size` reads the PTY's own winsize; the
    // browser-side eval replicates the face's probe math independently.
    const measureExpr = `(() => {
        const el = document.querySelector('.ttyface');
        const probe = document.createElement('span');
        probe.textContent = '0'.repeat(100);
        probe.style.cssText = 'position:absolute;visibility:hidden;white-space:pre';
        el.appendChild(probe);
        const chw = probe.getBoundingClientRect().width / 100;
        probe.remove();
        const cs = getComputedStyle(el);
        const padx = parseFloat(cs.paddingLeft) + parseFloat(cs.paddingRight);
        const pady = parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom);
        const lineh = parseFloat(cs.lineHeight) || 17;
        return { cols: Math.max(20, Math.floor((el.clientWidth - padx) / chw)), rows: Math.max(4, Math.floor((el.clientHeight - pady) / lineh)) };
    })()`;
    const sizeRows = `(${lineTexts}).filter((x) => /^\\d+ \\d+$/.test(x))`;
    await d.typeKeys('stty size', { cps: 20 });
    await d.key('Enter');
    await d.waitFor(`(${sizeRows}).length > 0`, { timeout: 15000, label: 'stty size row' });
    const first = (await ev(sizeRows)).at(-1).split(' ').map(Number);
    const want = await ev(measureExpr);
    check('the PTY spawns at the measured grid', first[1] === want.cols && first[0] === want.rows, `pty ${first[1]}x${first[0]} vs measured ${want.cols}x${want.rows}`);
    check('the spawn grid is not the old hardcoded 80x24', !(first[1] === 80 && first[0] === 24), `${first[1]}x${first[0]}`);

    // Resize plumbing: the face's pixel box changes (the trigger here is
    // a direct width mutation — ResizeObserver does not care why; the
    // card frame's own resize UX is the app's surface, not this proof),
    // and the PTY follows within the debounce.
    const before = (await ev(sizeRows)).length;
    await ev(`document.querySelector('.ttyface').style.width = '400px'`);
    await new Promise((r) => setTimeout(r, 800));
    await d.typeKeys('stty size', { cps: 20 });
    await d.key('Enter');
    await d.waitFor(`(${sizeRows}).length > ${before}`, { timeout: 15000, label: 'second stty size row' });
    const second = (await ev(sizeRows)).at(-1).split(' ').map(Number);
    const want2 = await ev(measureExpr);
    check('the PTY follows a narrower face', second[1] === want2.cols && second[1] < first[1], `pty ${second[1]}x${second[0]} vs measured ${want2.cols}x${want2.rows} (was ${first[1]}x${first[0]})`);

    await d.typeKeys('exit', { cps: 20 });
    await d.key('Enter');
    await d.waitFor(`document.querySelector('.ttyface .ttyerr')?.textContent.includes('exited 0')`, {
        timeout: 15000,
        label: 'shell process exit',
    });
    check('process exit reaches the card face', true);
} catch (e) {
    check('run completes', false, String(e?.message ?? e));
} finally {
    for (const err of d.consoleErrors ?? []) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
