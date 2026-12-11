// Debug: why doesn't the color tooltip fire?
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();

const driver = await Driver.launch();
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await driver.eval(`__lit.openPage('pong')`, true);
    await driver.waitFor(`__lit.doc.name() === 'pong'`, { timeout: 15000 });
    await driver.waitFor(`!!document.querySelector('.cm-line')`, { timeout: 8000 });
    await sleep(500);
    await driver.eval(`__lit.mode = 'edit'`);

    const dbg = await driver.eval(`(() => {
        const card = __lit.doc.cards().find(c => c.text.includes('e2554a'));
        if (!card) return { err: 'no card' };
        const view = __lit.cmView(card.id);
        const i = card.text.indexOf('#e2554a');
        const co = view.coordsAtPos(i + 3);
        if (!co) return { err: 'no coords', i, len: card.text.length };
        const x = (co.left + co.right) / 2, y = (co.top + co.bottom) / 2;
        const el = document.elementFromPoint(x, y);
        const pos = view.posAtCoords({ x, y });
        return { x, y, i, pos, hit: el?.className ?? el?.tagName,
                 scroll: view.scrollDOM.scrollTop, vh: view.dom.clientHeight };
    })()`);
    console.log('hit test:', JSON.stringify(dbg));
    if (!dbg || dbg.err) throw new Error('probe failed');

    // Resolve the node name at that pos, replicating literalAt
    const node = await driver.eval(`(() => {
        const card = __lit.doc.cards().find(c => c.text.includes('e2554a'));
        const view = __lit.cmView(card.id);
        const pos = ${dbg.pos};
        const names = [];
        for (let n = view.state.tree.resolveInner(pos, -1); n; n = n.parent) names.push(n.name);
        return { pos, names };
    })()`).catch((e) => `state.tree n/a: ${e}`);
    console.log('nodes:', JSON.stringify(node));

    // Reproduce the real sequence: hover 960.0 first (opens numtip),
    // THEN move to the color literal.
    const p960 = await driver.eval(`(() => {
        const card = __lit.doc.cards().find(c => c.text.includes('960.0'));
        const view = __lit.cmView(card.id);
        const i = card.text.indexOf('960.0');
        const co = view.coordsAtPos(i + 2);
        return { x: (co.left + co.right) / 2, y: (co.top + co.bottom) / 2 };
    })()`);
    await driver.mouse('mouseMoved', p960.x, p960.y, { buttons: 0 });
    await sleep(700);
    console.log('after num hover:', await driver.eval(
        `[...document.querySelectorAll('.cm-tooltip')].map(t => t.className).join(';') || 'none'`));

    await driver.mouse('mouseMoved', dbg.x, dbg.y, { buttons: 0 });
    await sleep(700);
    const tips = await driver.eval(`[...document.querySelectorAll('.cm-tooltip')].map(t => t.className + '|' + t.innerHTML.slice(0, 120))`);
    console.log('tooltips:', JSON.stringify(tips));
} finally {
    driver.close();
    closeVite();
}
