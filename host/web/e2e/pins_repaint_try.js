// A pinned value's canvas must draw after every live pass. Several
// `let` tables grow auto pins; every pin's canvas must hold pixels at
// mount, after a plain re-run (`__lit.kick()`, no edit), and across a
// page reload. The s04 episode worked a blank pin around with a
// newline toggle — this is the contract's regression test for the fix.
// r[verify program.picture.table]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1600,1100'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);

const SRC = `use std::polars::*;

let riders = table {
    rider    clock    scorer
    "ada"    36058    "spot"
    "ada"    36060    "final"
    "bo"     36062    "final"
    "hal"    36063    "final"
    "cy"     36066    "final"
}

let finals = table {
    rider    clock
    "ada"    36060
    "bo"     36062
    "hal"    36063
    "cy"     36066
}

let spots = table {
    rider    clock
    "ada"    36058
    "gus"    36080
}

let longrace = table {
    rider    clock    scorer
    "ada"    36058    "spot"
    "ada"    36060    "final"
    "bo"     36062    "final"
    "hal"    36063    "final"
    "cy"     36066    "final"
    "di"     36070    "final"
    "fay"    36071    "final"
    "kit"    36075    "final"
    "gus"    36080    "spot"
    "eve"    36120    "final"
    "ada"    36121    "final"
    "bo"     36124    "final"
}`;

const NAMES = ['riders', 'finals', 'spots', 'longrace'];

/// Each pin's canvas, checked for any drawn (dark) pixel — a blank
/// canvas reads all-transparent or all-white.
const BLANKS = `(() => {
    const out = [];
    for (const e of document.querySelectorAll('.vizpin')) {
        const n = e.querySelector('.vizpinhead span')?.textContent ?? '?';
        const cv = e.querySelector('canvas');
        if (!cv || !cv.width || !cv.height) { out.push(n + ':nocanvas'); continue; }
        const d = cv.getContext('2d').getImageData(0, 0, cv.width, cv.height).data;
        let drew = false;
        for (let i = 0; i < d.length; i += 4) if (d[i + 3] > 0 && d[i] < 200) { drew = true; break; }
        if (!drew) out.push(n);
    }
    return out;
})()`;

try {
    await d.boot(BASE);
    await d.openPage('zz-pin-repaint');
    const ins = await ev(
        `__lit.agentOp('insert', { page: __lit.doc.name(), kind: 'code', text: ${JSON.stringify(SRC)}, x: 80, y: 300 })`,
    );
    check('code card inserted', !!ins.id, JSON.stringify(ins).slice(0, 200));

    await d.waitFor(`document.querySelectorAll('.vizpin').length >= ${NAMES.length}`, {
        timeout: 60000,
        label: 'pins mounted',
    });
    lap('pins mounted');

    // The mount paint can race a table bitmap's decode; the pin must
    // repaint itself once the bitmap lands, with no edit and no re-run.
    await d.waitFor(`(${BLANKS}).length === 0`, { timeout: 15000, label: 'pins painted' });
    check('every pin painted on mount', true);

    // A plain re-run, no edit: the pass must repaint every pin.
    for (let round = 1; round <= 6; round++) {
        await ev(`__lit.kick(); true`);
        await d.waitFor(`(async () => { await new Promise((r) => setTimeout(r, 1200)); return true; })()`, { timeout: 10000 });
        const blanks = await ev(BLANKS);
        check(`re-run ${round}: every pin painted`, blanks.length === 0, `blank: ${blanks}`);
    }

    // A reload is a fresh live pass on a cold page — the bitmap cache
    // dies with the JS heap, so every round is a fresh decode race.
    for (let round = 1; round <= 3; round++) {
        await d.navigate(BASE);
        await d.waitFor(`!!(window.__lit && __lit.cards !== undefined)`, { timeout: 240000 });
        await d.openPage('zz-pin-repaint');
        await d.waitFor(`document.querySelectorAll('.vizpin').length >= ${NAMES.length}`, {
            timeout: 60000,
            label: `pins mounted after reload ${round}`,
        });
        await d.waitFor(`(${BLANKS}).length === 0`, { timeout: 15000, label: `pins painted after reload ${round}` });
        check(`after reload ${round}: every pin painted`, true);
    }
} finally {
    await d.close().catch(() => {});
    await closeVite();
}
process.exit(ok ? 0 : 1);
