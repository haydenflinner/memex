// Selection-refactor E2E: the ✂ corner button → Simplify folds pong's
// two scoring arms into a fn; clicking `toward_left` → bool→enum.
// Usage: node refactor_try.js
import { Driver, elapse, eventually, settled } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
const results = [];
const ok = (name, cond) => results.push(`${cond ? 'ok' : 'FAIL'} ${name}`);

const setInput = (sel, val) => `(() => { const el = document.querySelector(${JSON.stringify(sel)}); el.value = ${JSON.stringify(val)}; el.dispatchEvent(new Event('input', { bubbles: true })); return el.value; })()`;
const docText = (v) => `${v}.state.doc.toString()`;

try {
    await driver.boot(BASE, { bundle: true });
    await driver.openPage('pong', { listed: true });
    await driver.eval(`__lit.mode = 'edit'`);

    // ---- the scoring-arm selection → ✂ → Simplify --------------------
    const cardId = await driver.eval(`__lit.cardWith('if b.x < MISS_LEFT')`, true);
    ok('pong card found', !!cardId);
    const view = `__lit.cmView('${cardId}')`;

    // ---- unique-code selection → no ✂ -------------------------------
    // the hover only exists when simplify can find repetition; a unique
    // range must stay bare even after the debounced probe settles
    const solo = await driver.eval(`(() => {
        const d = ${docText(view)};
        const lo = d.indexOf('let dt = inp.dt');
        return [lo, lo + 80];
    })()`, true);
    await driver.eval(
        `(() => { const v = ${view};
            v.dispatch({ selection: { anchor: ${solo[0]}, head: ${solo[1]} } });
            v.focus();
        })()`,
        true,
    );
    // negative check behind a debounce with no "probe finished" signal:
    // the wait itself is the assertion window
    await elapse(1400, 'debounced simplify probe (280ms) + eval round-trip; no ✂ may appear in that window');
    ok('no ✂ for unique code', !(await driver.eval(`document.querySelector('.selbtn')`, true)));

    const range = await driver.eval(`(() => {
        const d = ${docText(view)};
        const lo = d.indexOf('if b.x < MISS_LEFT');
        const hi = d.indexOf('v = serve(true);') + 'v = serve(true);\\n    }'.length;
        return [lo, hi];
    })()`, true);
    ok('scoring arms located', range[0] >= 0 && range[1] > range[0]);

    // select backward. The head (and the ✂) sits at the top corner; then
    // pan the plane so the corner is on-screen for the click
    await driver.eval(
        `(() => { const v = ${view};
            v.dispatch({ selection: { anchor: ${range[1]}, head: ${range[0]} }, scrollIntoView: true });
            const co = v.coordsAtPos(${range[0]});
            __lit.centerOn(...__lit.s2p(co.left + 100, co.top - 30));
            v.focus();
        })()`,
        true,
    );
    // the ✂ waits on a debounced simplify probe. Repeated code → button
    await driver.waitFor(`!!document.querySelector('.selbtn')`, { timeout: 15000 });
    ok('✂ button at selection corner', true);

    // click it. The menu offers Simplify
    await driver.clickEl('.selbtn');
    ok('refactor menu opens', await eventually(async () => !!(await driver.eval(`document.querySelector('.refacmenu')`, true))));
    ok('menu has Simplify', (await driver.eval(`[...document.querySelectorAll('.refacmenu button')].map(b => b.textContent).join()` , true)).includes('simplify'));

    await driver.clickEl('.refacmenu .symactions button');
    await driver.waitFor(`!!document.querySelector('.refacmenu input')`, { timeout: 15000 });
    ok('plan computed (name input shows)', true);
    const summary = await driver.eval(`document.querySelector('.refacmenu .symdim')?.textContent ?? ''`, true);
    ok('summary mentions 2 copies', /2 copies/.test(summary));

    await driver.eval(setInput('.refacmenu input', 'scored'), true);
    await driver.eval(`[...document.querySelectorAll('.refacmenu button')].find(b => b.textContent === 'apply')?.click()`, true);
    const after = await settled(async () => await driver.eval(docText(view), true), (after) => /fn scored\(/.test(after));
    ok('fn extracted', /fn scored\(/.test(after));
    ok('arms became calls', (after.match(/scored\(/g) ?? []).length >= 3);
    ok('score increments stayed in arms', after.includes('s1 += 1') && after.includes('s2 += 1'));
    ok('call sites differ in args', after.includes('serve(toward_left)'));
    // the whole page still compiles, a broken edit surfaces as `live: × …`;
    // the recompile is async, so wait for a settled non-× status
    let status1 = '';
    try {
        await driver.waitFor(`__lit.status && !/×|error|can't|fail/i.test(__lit.status)`, { timeout: 20000 });
        status1 = await driver.eval(`__lit.status`, true);
        ok(`page compiles after apply (status: ${status1.slice(0, 60)})`, true);
    } catch {
        status1 = await driver.eval(`__lit.status ?? ''`, true);
        ok(`page compiles after apply (status: ${status1.slice(0, 60)})`, false);
    }

    // ---- click toward_left → bool → enum ------------------------------
    const servePos = await driver.eval(`(() => {
        const d = ${docText(view)};
        return d.indexOf('toward_left: bool');
    })()`, true);
    ok('serve param located', servePos > 0);
    // pan so the param is on-screen, then a real click
    const co = await driver.eval(`(() => {
        const c = ${view}.coordsAtPos(${servePos} + 3);
        __lit.centerOn(...__lit.s2p(c.left, c.top));
        return 0;
    })()`, true);
    await driver.frames(2); // coordsAtPos reads the re-laid-out view
    const co2 = await driver.eval(`(() => { const c = ${view}.coordsAtPos(${servePos} + 3); return [c.left + 2, c.top + (c.bottom - c.top) / 2]; })()`, true);
    const elAt = await driver.eval(`(() => {
        const el = document.elementFromPoint(${co2[0]}, ${co2[1]});
        const v = ${view};
        return { el: el ? el.tagName + '.' + String(el.className).slice(0, 40) : 'null',
                 pos: v.posAtCoords({ x: ${co2[0]}, y: ${co2[1]} }),
                 inView: el ? v.dom.contains(el) : false };
    })()`, true);
    console.log('click target:', elAt);
    // The symbol menu opens on a single click since 71cda7c (after the
    // 280ms double-click window); a double-click on a name is go-to-def.
    await driver.mouse('mousePressed', co2[0], co2[1], { clickCount: 1 });
    await driver.mouse('mouseReleased', co2[0], co2[1], { clickCount: 1 });
    try {
        await driver.waitFor(`!!document.querySelector('.symmenu')`, { timeout: 15000 });
    } catch (e) {
        console.log('dbgSym:', await driver.eval(`window.__dbgSym ? window.__dbgSym.name : 'none'`, true));
        console.log('dbgStage:', await driver.eval(`window.__dbgStage ?? 'none'`, true));
        console.log('consoleErrors:', driver.consoleErrors.slice(0, 5));
        throw e;
    }
    const btns = await driver.eval(`[...document.querySelectorAll('.symmenu button')].map(b => b.textContent).join(',')`, true);
    ok('bool → enum offered', btns.includes('bool → enum'));

    await driver.eval(`[...document.querySelectorAll('.symmenu button')].find(b => b.textContent.includes('bool → enum'))?.click()`, true);
    ok('enum form opens', await eventually(async () => !!(await driver.eval(`document.querySelector('.symenum')`, true))));
    await driver.eval(setInput('.symenum label:nth-child(1) input', 'Side'), true);
    await driver.eval(setInput('.symenum label:nth-child(2) input', 'Left'), true);
    await driver.eval(setInput('.symenum label:nth-child(3) input', 'Right'), true);
    await driver.eval(setInput('.symenum label:nth-child(4) input', 'dir'), true);
    await driver.eval(`document.querySelector('.symenum button')?.click()`, true);
    const out = await settled(async () => await driver.eval(docText(view), true), (out) => out.includes('enum Side'));
    ok('enum declared', out.includes('enum Side'));
    ok('param retyped', out.includes('fn serve(dir: Side)'));
    // `serve(toward_left)` keeps a bool in hand → `serve(if … Side::Left else Side::Right)`
    ok('callers rewired', out.includes('Side::Left') && out.includes('Side::Right'));
} catch (e) {
    results.push(`FAIL threw: ${e.message}`);
} finally {
    console.log(results.join('\n'));
    await driver.close();
    await closeVite();
}
