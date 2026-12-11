// Keyboard-stack E2E: context layers shadow the globals below them.
//   · vim on at page level. Hjkl/gg/G/i act on cards; bare letters are
//     vim's, so `G`/`H` can't fire the page layer's `g`/`r` globals.
//   · a running game's `g` still stops it, until the page calls
//     game::raw_keys, then `g` reaches the game as input (keys.lina's
//     home row is a piano: `g` is the note F).
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const focusedCard = () =>
    ev(`document.activeElement?.closest('[data-card-id]')?.dataset.cardId ?? null`);
const keyDown = (key) =>
    d.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key, code: `Key${key.toUpperCase()}` });

try {
    await d.boot(BASE);

    // ---- vim layer: G goes to vim (last card), not the page's `g` ----
    await d.openPage('zz-keystack');
    const [a, b] = await ev(`(() => {
        const mk = (x, y, t) => __lit.doc.addCard(x, y, 420, 'code', t);
        const ids = [mk(80, 1200, 'let top = 1'), mk(80, 1700, 'let bottom = 2')];
        __lit.doc.dirty(); __lit.syncCards();
        return ids;
    })()`);
    await d.waitFor(`!!__lit.cmView('${b}')`, { timeout: 10000 });
    if (!(await ev(`__lit.vim()`))) await ev(`__lit.toggleVim()`);
    await ev(`document.activeElement?.blur?.()`);
    await d.waitFor(`!document.activeElement?.closest('.cm-editor')`, { label: 'editor blurred' });

    // `G`, vim's bottom-of-buffer → last card focused, normal mode.
    // If the page layer's globals shadowed it, `g` would open the play
    // menu / click instead.
    await d.key('G');
    check('G focuses the last card (vim)', await eventually(async () => (await focusedCard()) === b), await focusedCard());
    check('G lands in normal mode', (await ev(`__lit.cmView('${b}').dom.dataset.mode`)) === 'normal');

    // blur back to page level; `gg` → first card in reading order
    // (the page's own seed card may sit above the probes).
    const first = await ev(`(() => {
        let best = null;
        for (const c of __lit.cards)
            if (__lit.cmView(c.id) && (!best || c.y < best.y || (c.y === best.y && c.x < best.x))) best = c;
        return best?.id;
    })()`);
    await ev(`document.activeElement?.blur?.()`);
    await d.waitFor(`!document.activeElement?.closest('.cm-editor')`, { label: 'editor blurred' });
    await d.key('g');
    await d.key('g');
    check('gg focuses the first card (vim)', await eventually(async () => (await focusedCard()) === first), await focusedCard());

    // `i` at page level → the tracked card enters insert mode.
    await ev(`document.activeElement?.blur?.()`);
    await d.waitFor(`!document.activeElement?.closest('.cm-editor')`, { label: 'editor blurred' });
    await d.key('i');
    await d.holds(`document.activeElement?.closest('[data-card-id]')?.dataset.cardId === '${first}' && __lit.cmView('${first}').dom.dataset.mode === 'insert'`, { timeout: 3000 });
    const iCard = await focusedCard();
    check('i enters the tracked card in insert mode',
        iCard === first && (await ev(`__lit.cmView('${first}').dom.dataset.mode`)) === 'insert',
        `${iCard} ${await ev(`__lit.cmView('${first}').dom.dataset.mode`)}`);

    // ---- game layer: shell `g` until raw_keys claims it ----
    // asteroids doesn't claim keys: `g` still stops the game.
    await ev(`document.activeElement?.blur?.()`);
    await d.openPage('asteroids', { listed: true });
    await ev(`__lit.game.start()`);
    await d.waitFor(`__lit.game.on() && __lit.game.frames() > 2`, { timeout: 20000, label: 'asteroids running' });
    await d.key('g');
    check("asteroids: g stops the game", await eventually(async () => !(await ev(`__lit.game.on()`))));

    // keys.lina calls game::raw_keys(true): `g` must reach the game as
    // input, the home row is a piano, `g` is F.
    await d.openPage('keys', { listed: true });
    await ev(`__lit.game.start()`);
    // the raw_keys fx lands on the first frame drain
    await d.waitFor(`__lit.game.on() && __lit.game.frames() > 2`, { timeout: 20000, label: 'keys running' });
    await keyDown('g'); // held, no keyup yet
    // negative check: let the game step a few frames past the key first
    const f0 = await ev(`__lit.game.frames()`);
    await d.holds(`!__lit.game.on() || __lit.game.frames() > ${f0 + 3}`, { timeout: 5000 });
    check('keys: g stays in the game', await ev(`__lit.game.on()`));
    check('keys: g reaches the game as held input', (await ev(`__lit.game.held()`)).includes('g'),
        JSON.stringify(await ev(`__lit.game.held()`)));
    await d.key('g'); // release
    // Esc remains the universal exit even under raw keys.
    await d.key('Escape');
    check('keys: Esc still exits the game', await eventually(async () => !(await ev(`__lit.game.on()`))));
} catch (e) {
    console.log('  FAIL', e.message);
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
