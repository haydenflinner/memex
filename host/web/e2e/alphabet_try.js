// Engineering alphabet showcase: the bundled book index, a widget-driven
// electrical plate, and two draggable livelit plates boot as real Nina
// pages. This is a render/live-environment proof, not a synthetic compile.
// r[verify app.internal.bundles]
process.env.LIT_DEVNET_HUB ??= 'off';
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({ args: ['--window-size=1400,1000'] });
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const ev = (body) => d.eval(body, true);
const shot = async (path) => writeFileSync(path, Buffer.from((await d.send('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
// The sheet pans by transform rather than scroll. Centre a poke element
// through the page's own plane mapping before measuring its viewport rect.
const elRect = (sel) =>
    ev(`(() => { const r = document.querySelector(${JSON.stringify(sel)})?.getBoundingClientRect(); return r ? [r.x, r.y, r.width, r.height] : null; })()`);
const figFit = (scene) => `(() => {
    const q = document.querySelector('.figpin[data-scene=${scene}]');
    const b = q?.querySelector('.figbody');
    if (!q || !b) return false;
    return Math.abs(q.getBoundingClientRect().height - b.getBoundingClientRect().height) < 8;
})()`;
const centerEl = async (sel) => {
    const plane = await ev(`(() => { const el = document.querySelector(${JSON.stringify(sel)});
        if (!el) return null;
        const r = el.getBoundingClientRect();
        const cr = document.querySelector('canvas').getBoundingClientRect();
        return __lit.s2p(r.x + r.width / 2 - cr.x, r.y + r.height / 2 - cr.y); })()`);
    if (!plane) return null;
    await ev(`__lit.centerOn(${plane[0]}, ${plane[1]})`, true);
    await d.frames(2);
    return elRect(sel);
};

try {
    await d.boot(BASE);
    await d.waitForApp({ timeout: 120000 });
    await d.waitForBundle();

    await d.openPage('make/alphabet', { listed: true, timeout: 120000 });
    await d.waitFor(`__lit.cards.some((c) => (c.text ?? '').includes('Eleven plates are machined deeply'))`, {
        timeout: 30000,
        label: 'alphabet index prose',
    });
    const idx = await ev(`JSON.stringify({
        name: __lit.doc.name(),
        prose: __lit.cards.filter((c) => c.kind === 'prose').length,
        links: __lit.doc.texts().map((t) => t.content ?? '').join('\\n').match(/alphabet\\/[a-z]-/g)?.length ?? 0,
    })`);
    const ix = JSON.parse(idx);
    check('book index opens in the make shelf namespace', ix.name.includes('make/alphabet'), ix.name);
    check('index carries scope prose and letter links', ix.prose >= 1 && ix.links >= 20, idx);
    await new Promise((r) => setTimeout(r, 800));
    await shot('/tmp/alphabet-index.png');

    await d.openPage('alphabet/o-ohm', { listed: true, timeout: 120000 });
    await d.waitFor(`typeof __lit.liveEnv?.current_ma === 'number'`, { timeout: 30000, label: 'ohm live env' });
    const ohm = await ev(`JSON.stringify({
        current: __lit.liveEnv.current_ma,
        power: __lit.liveEnv.power_mw,
        widgets: __lit.cards.filter((c) => c.kind === 'widget').length,
        prose: __lit.cards.filter((c) => c.kind === 'prose').length,
    })`);
    const oh = JSON.parse(ohm);
    check('ohm plate computes live current and power', Math.abs(oh.current - 40.9090909091) < 0.001 && oh.power > 360, ohm);
    check('ohm plate renders widgets and document prose', oh.widgets >= 2 && oh.prose >= 2, ohm);

    await d.openPage('alphabet/l-lever', { listed: true, timeout: 120000 });
    await d.waitFor(`__lit.liveEnv?.beam?.fulcrum === 2.0`, { timeout: 30000, label: 'lever live env' });
    await d.waitFor(`!!document.querySelector('.figpin[data-scene=beam] .vizpoke[title=load]')`, { timeout: 30000, label: 'lever figure poke mounted' });
    const lever = JSON.parse(await ev(`JSON.stringify({
        torque: __lit.liveEnv.torque,
        pokes: document.querySelectorAll('.figpin[data-scene=beam] .vizpoke').length,
    })`));
    check('lever figure is live in reading view', lever.torque === 0 && lever.pokes === 3, JSON.stringify(lever));

    await d.openPage('alphabet/s-spring', { listed: true, timeout: 120000 });
    await d.waitFor(`__lit.liveEnv?.scale?.stretch === 2.5`, { timeout: 30000, label: 'spring live env' });
    const spring = await ev(`JSON.stringify({
        stretch: __lit.liveEnv.scale?.stretch,
        force: __lit.liveEnv.force_n,
        code: __lit.cards.filter((c) => c.kind === 'code').length,
        containers: __lit.cards.filter((c) => c.kind === 'container').length,
    })`);
    const sp = JSON.parse(spring);
    check('spring livelit state reaches the live environment', sp.stretch === 2.5 && Math.abs(sp.force - 1.0) < 0.0001, spring);
    check('spring chapter is a live document', sp.code >= 1 && sp.containers >= 1, spring);
    await d.waitFor(`!!document.querySelector('.figpin[data-scene=scale]')`, { timeout: 30000, label: 'spring figure mounted in prose' });
    await d.waitFor(`!!document.querySelector('.figpin[data-scene=scale] .vizpoke[title=pull]')`, { timeout: 30000, label: 'spring pull poke mounted in prose' });
    check('spring figure and pull poke are mounted in reading view', true);
    await d.waitFor(figFit('scale'), { timeout: 60000, label: 'spring figure hole fit to its aspect' });
    check('spring figure hole fits its picture aspect', true);

    // Drag the brass mass downward with real mouse input. `DragSpec::Vary`
    // should solve the vertical motion into centimetres and write the new
    // extension back through the `let scale` binding.
    const pullRect = await centerEl('.figpin[data-scene=scale] .vizpoke[title=pull]');
    check('the spring pull region can be centred in the viewport', !!pullRect, JSON.stringify(pullRect));
    const pull0 = { x: pullRect[0] + pullRect[2] / 2, y: pullRect[1] + pullRect[3] / 2 };
    const hitPoke = await ev(`(() => {
        const e = document.elementFromPoint(${pull0.x}, ${pull0.y});
        return e === document.querySelector('.figpin[data-scene=scale] .vizpoke[title=pull]');
    })()`);
    check('the spring pull region is the real hit target', hitPoke === true, JSON.stringify({ pull0, pullRect }));
    await d.mouse('mousePressed', pull0.x, pull0.y);
    await d.mouse('mouseMoved', pull0.x, pull0.y + 24);
    await d.mouse('mouseMoved', pull0.x, pull0.y + 48);
    await d.mouse('mouseReleased', pull0.x, pull0.y + 48);
    await d.waitFor(`__lit.liveEnv?.scale?.stretch > 2.7`, { timeout: 30000, label: 'spring drag rewrote extension' });
    const dragged = await ev(`__lit.liveEnv.scale.stretch`);
    check('a real drag stretches the spring', dragged > 2.7, String(dragged));

    await centerEl('.figpin[data-scene=scale] .vizpoke[title=pull]');
    await new Promise((r) => setTimeout(r, 500));
    await shot('/tmp/alphabet-spring.png');

    await d.openPage('alphabet/t-tolerance', { listed: true, timeout: 120000 });
    await d.waitFor(`__lit.liveEnv?.fit === 'within the clearance window'`, { timeout: 30000, label: 'tolerance live env' });
    const tol = await ev(`JSON.stringify({
        shaft: __lit.liveEnv.pin?.shaft,
        clearance: __lit.liveEnv.clearance_um,
        fit: __lit.liveEnv.fit,
        prose: __lit.cards.filter((c) => c.kind === 'prose').length,
    })`);
    const tv = JSON.parse(tol);
    check('tolerance plate computes fit arrangement', tv.shaft === 19.98 && Math.abs(tv.clearance - 20) < 0.001 && tv.fit.includes('clearance'), tol);
    check('tolerance page carries the entropy/tolerance prose', tv.prose >= 3, tol);
    await d.waitFor(`!!document.querySelector('.figpin[data-scene=pin] .vizpoke[title=shaft]')`, { timeout: 30000, label: 'tolerance shaft poke mounted in prose' });
    check('tolerance shaft poke is mounted in reading view', true);

    const errors = (d.consoleErrors ?? []).filter((e) =>
        !e.includes('ERR_CONNECTION_REFUSED') &&
        !e.includes('__diff/health') &&
        !e.includes('pkg-lite is stale'));
    check('no browser console errors across the alphabet walk', errors.length === 0, errors.join('\n'));
} finally {
    await d.close();
    await closeVite();
}

console.log(ok ? 'alphabet e2e: ok' : 'alphabet e2e: failed');
process.exit(ok ? 0 : 1);
