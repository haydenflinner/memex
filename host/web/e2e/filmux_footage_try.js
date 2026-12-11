// Regression probe for the filmux footage fixes: compact sprite
// captions, quiet coverage marks, and card-local typing feedback. The
// game is minimal on purpose: the probe is about editor feedback, not
// one game’s rules.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const GAME_SRC = `use game;
fn init() -> int { 0 }
fn tick(w, i) -> int {
    if w < 0 { return -1; }
    w + 1
}
fn draw(w) {}
fn sign(n: int) -> int {
    if n < 0 {
        return -1;
    }
    1
}
check sign(3) == 1
`;

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
try {
    await d.boot(BASE, { bundle: true });
    await d.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    const page = `filmux-verify-${Date.now() % 100000}`;
    await ev(`__lit.agentOp('goto', { page: '${page}', create: true })`);
    await d.waitFor(`__lit.doc && __lit.doc.name() === '${page}'`, { timeout: 20000, label: 'fresh page' });

    const setup = await ev(`(() => {
        const src = ${JSON.stringify(GAME_SRC)};
        for (const c of __lit.doc.cards()) __lit.doc.deleteCard(c.id);
        const code = __lit.doc.addCard(300, 60, 520, 'code', src);
        const a = __lit.doc.addCard(60, 60, 150, 'sprite', 'hero');
        const b = __lit.doc.addCard(170, 70, 150, 'sprite', 'ball 2x1');
        __lit.doc.setCardRect(a, 60, 60, 150, 150);
        __lit.doc.setCardRect(b, 170, 70, 150, 150);
        __lit.doc.dirty();
        __lit.syncCards();
        __lit.kick();
        return { code, a, b };
    })()`);
    check('test cards created', !!setup?.code && !!setup?.a && !!setup?.b, JSON.stringify(setup));

    await d.waitFor('document.querySelector(".cm-cov-none")', { timeout: 60000, label: 'coverage marks rendered' })
        .catch(async () => check('coverage marks rendered', false, await ev(`document.querySelector('.status')?.textContent + ' | ' + [...document.querySelectorAll('.cm-errval')].map((e) => e.textContent).join('|')`)));
    const cov = await ev(`(() => {
        const n = document.querySelector('.cm-cov-none');
        return {
            none: document.querySelectorAll('.cm-cov-none').length,
            noneLines: document.querySelectorAll('.cm-covline-none').length,
            text: n?.textContent ?? '',
            title: n?.getAttribute('title') ?? '',
        };
    })()`);
    check('uncovered coverage uses hollow marks', cov?.none > 0 && cov?.text === '○', JSON.stringify(cov));
    check('uncovered coverage leaves the line unpainted', cov?.noneLines === 0, JSON.stringify(cov));
    check('coverage hover names itself', cov?.title?.startsWith('coverage —'), cov?.title);

    const lens0 = await ev(`(() => {
        const el = document.querySelector('.card[data-card-id="${setup.a}"] .spritecap');
        if (!el) return null;
        const cs = getComputedStyle(el);
        return { text: el.textContent, bg: cs.backgroundColor, alpha: cs.opacity };
    })()`);
    check('sprite caption is compact', !!lens0 && !/a lens|copy code/.test(lens0.text), lens0?.text);
    check('sprite caption plate is opaque', !!lens0 && /^rgb\(/.test(lens0.bg), lens0?.bg);

    await ev(`document.querySelector('.card[data-card-id="${setup.a}"] .spritecapname')?.click()`);
    const top = await d.waitFor(
        `document.querySelector('.card[data-card-id="${setup.a}"]')?.classList.contains('spritetop')`,
        { timeout: 3000, label: 'touched sprite lens rises' },
    ).catch(() => false);
    check('touched sprite lens rises', !!top);
    const z = await ev(`getComputedStyle(document.querySelector('.card[data-card-id="${setup.a}"]')).zIndex`);
    check('sprite lens z-order is above neighbours', z === '24', z);

    await ev(`__lit.centerOn(155, 135)`);
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/filmux-verify.png', Buffer.from(shot.data, 'base64'));
    console.log('shot: /tmp/filmux-verify.png');

    await ev(`__lit.game.start()`);
    const run = await d.waitFor('__lit.game.frames() > 5', { timeout: 30000, label: 'game running' }).catch(async () => ({ err: await ev(`document.querySelector('.status')?.textContent + ' | ' + [...document.querySelectorAll('.cm-errval')].map((e) => e.textContent).join('|')`) }));
    if (run?.err) throw new Error(`game never ran — ${run.err}`);
    await ev(`(() => {
        window.__quakeSeen = false;
        new MutationObserver((ms) => {
            for (const m of ms) if (m.target?.classList?.contains('typequake')) window.__quakeSeen = true;
        }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ['class'] });
        const v = __lit.cmView('${setup.code}');
        v?.focus();
        return !!v;
    })()`);
    await d.send('Input.insertText', { text: 'x' });
    const quake = await d.waitFor('window.__quakeSeen === true', { timeout: 1500, label: 'typequake class pulse' }).catch(() => false);
    check('typing in a live game jolts only the edited card', !!quake);

    const errs = (d.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347|__diff\/health/i.test(e));
    check('no console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    if (d.consoleErrors?.length) console.log(`  console: ${d.consoleErrors.slice(0, 5).join(' | ')}`);
    ok = false;
}
await d.close();
await close();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
