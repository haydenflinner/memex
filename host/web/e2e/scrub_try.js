// Scratch: literal scrubbing, hover tooltips, input-tape replay.
//   node e2e/scrub_try.js
import { Driver, elapse, settled } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

// Screen coords of a literal's first occurrence inside any .cm-line.
const findLit = `((needle) => {
    for (const line of document.querySelectorAll('.cm-line')) {
        const walk = document.createTreeWalker(line, NodeFilter.SHOW_TEXT);
        let n;
        while ((n = walk.nextNode())) {
            const i = n.textContent.indexOf(needle);
            if (i < 0) continue;
            const r = document.createRange();
            r.setStart(n, i); r.setEnd(n, i + needle.length);
            const b = r.getBoundingClientRect();
            return { x: b.left + b.width / 2, y: b.top + b.height / 2 };
        }
    }
    return null;
})`;

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    const L = (e) => driver.eval(`window.__lit.${e}`);

    await driver.openPage('pong', { listed: true });
    await driver.waitFor(`!!document.querySelector('.cm-line')`, {
        timeout: 8000,
        label: 'card editor mounted',
    });
    await driver.eval(`__lit.mode = 'edit'`);
    // Cards mount fully folded, the literals live inside §constants,
    // so open it via its fold-gutter marker (the first ▸ in the doc).
    const marker = await driver.eval(
        `(() => {
            const line = [...document.querySelectorAll('.cm-line')]
                .find(l => l.textContent.includes('§constants'));
            if (!line) return null;
            const ly = line.getBoundingClientRect().top;
            const m = [...document.querySelectorAll('.cm-foldGutter .cm-gutterElement')]
                .find(g => Math.abs(g.getBoundingClientRect().top - ly) < 4);
            const b = m?.getBoundingClientRect();
            return b ? { x: b.left + b.width / 2, y: b.top + b.height / 2 } : null;
        })()`,
        true,
    );
    check('found §constants fold marker', !!marker);
    // The section spans its single-blank-separated groups through to
    // `§end`, a lone blank is interior whitespace, markdown's 1-vs-2.
    const shown = await driver.eval(
        `[...document.querySelectorAll('.cm-line')].map(l => l.textContent).join('\\n')`,
    );
    check('single blank stays inside the section', !/PADDLE_W|COLOR_SCORE/.test(shown));
    check('§end folds away with its section', !/§end/.test(shown), shown.split('\n').filter((l) => /§/.test(l)).join(' | '));
    if (marker) {
        await driver.mouse('mousePressed', marker.x, marker.y);
        await driver.mouse('mouseReleased', marker.x, marker.y);
        await driver.frames(2); // the section unfolds on the next paint
    }
    // Content-fit can leave a literal below the fold, center the
    // camera on it first, then return its fresh screen position. CM
    // only paints the viewport, so an unrendered needle gets selected
    // into view first. `srcNeedle` is the source-text form when the
    // DOM renders it differently (`G_CYAN` → `GCYAN` under subIdent).
    const focusLit = async (needle, srcNeedle = needle) => {
        let p0 = await driver.eval(`${findLit}('${needle}')`);
        if (!p0) {
            await driver.eval(
                `(() => {
                    const card = __lit.doc.cards().find(c => c.text.includes('${srcNeedle}'));
                    if (!card) return;
                    const v = __lit.cmView(card.id);
                    v.dispatch({
                        selection: { anchor: card.text.indexOf('${srcNeedle}') },
                        scrollIntoView: true,
                    });
                })()`,
            );
            p0 = (await driver.poll(`${findLit}('${needle}')`, Boolean, { timeout: 3000 })).value;
        }
        if (!p0) return null;
        const pp = await driver.eval(
            `__lit.s2p(${p0.x} - document.querySelector('canvas').getBoundingClientRect().left,
                      ${p0.y} - document.querySelector('canvas').getBoundingClientRect().top)`,
            true,
        );
        await driver.eval(`__lit.centerOn(${pp[0]}, ${pp[1]})`);
        // re-measure frame by frame until the literal holds still, a
        // press measured mid-pan/re-layout lands beside it
        let last = null;
        for (let i = 0; i < 60; i++) {
            await driver.frames(1);
            const p = await driver.eval(`${findLit}('${needle}')`);
            if (p && last && Math.abs(p.x - last.x) < 0.5 && Math.abs(p.y - last.y) < 0.5) return p;
            last = p;
        }
        return last;
    };

    // -- number scrub: drag PADDLE_SPEED 460.0 right by 60px -------------
    const p460 = await focusLit('460.0');
    check('found 460.0 literal on screen', !!p460, JSON.stringify(p460));
    if (p460) {
        await driver.mouse('mousePressed', p460.x, p460.y);
        for (let dx = 5; dx <= 40; dx += 5) await driver.mouse('mouseMoved', p460.x + dx, p460.y);
        // Mid-scrub the tip is up and tracking the dragged value.
        const mid = await driver.settle(
            `document.querySelector('.cm-numtip-label')?.textContent ?? ''`,
            (t) => !!t && !t.startsWith('460.0'),
            { timeout: 3000 },
        );
        check('tip updates live mid-scrub', !!mid && !mid.startsWith('460.0'), mid);
        for (let dx = 45; dx <= 60; dx += 5) await driver.mouse('mouseMoved', p460.x + dx, p460.y);
        await driver.mouse('mouseReleased', p460.x + 60, p460.y);
        const src = await driver.settle(`__lit.doc.cards().map(c => c.text).join('\\n')`, (t) => {
            const m = t.match(/PADDLE_\(SPEED, START_Y\) = \(([\d.]+)/);
            return !!m && parseFloat(m[1]) > 460;
        }, { timeout: 3000 });
        const m = src.match(/PADDLE_\(SPEED, START_Y\) = \(([\d.]+)/);
        check('scrub raised PADDLE_SPEED', !!m && parseFloat(m[1]) > 460, m?.[0] ?? 'unchanged');
    }

    // -- number tooltip: hover a literal → geometric SVG visualizer -------
    const p960 = await focusLit('960.0');
    if (p960) {
        await driver.mouse('mouseMoved', p960.x, p960.y, { buttons: 0 });
        const tip = await driver
            .waitFor(`!!document.querySelector('.cm-numtip svg')`, {
                timeout: 4000,
                label: 'number tooltip',
            })
            .then(() => true)
            .catch(() => false);
        check('number hover shows geometric SVG tip', tip);
        const label = await driver.eval(
            `document.querySelector('.cm-numtip-label')?.textContent ?? ''`,
        );
        check('tip label shows hovered value', /960/.test(label), label);
    } else check('found 960.0 literal', false);

    // -- color tooltip: hover the "#3b4a7a" literal → swatch + picker --
    const pc = await focusLit('3b4a7a');
    if (pc) {
        await driver.mouse('mouseMoved', pc.x, pc.y, { buttons: 0 });
        const tip = await driver
            .waitFor(`!!document.querySelector('.cm-colortip input[type=color]')`, {
                timeout: 4000,
                label: 'color tooltip',
            })
            .then(() => true)
            .catch(() => false);
        check('color hover shows picker', tip);
        if (tip) {
            await driver.eval(`(() => {
                const inp = document.querySelector('.cm-colortip input[type=color]');
                inp.value = '#00ff00';
                inp.dispatchEvent(new Event('input', { bubbles: true }));
            })()`);
            const src = await settled(async () => await driver.eval(`__lit.doc.cards().map(c => c.text).join('\\n')`), (src) => /#00ff00/i.test(src));
            check('picker rewrote the literal', /#00ff00/i.test(src), 'still #3b4a7a');
        }
    } else check('found #3b4a7a literal', false);

    // -- const-name color: hover `G_CYAN` (a `use "game-kit"` const) →
    //    same picker; the input swaps the *use* for a quoted literal,
    //    the game-kit const itself is untouched. (The DOM shows `GCYAN`:
    //    subIdent hides the underscore and drops `CYAN` into a subscript
    //    text node. `CYAN` is the searchable part.)
    const gc = await focusLit('CYAN', 'G_CYAN');
    if (gc) {
        await driver.mouse('mouseMoved', gc.x, gc.y, { buttons: 0 });
        const tip = await driver
            .waitFor(`!!document.querySelector('.cm-colortip input[type=color]')`, {
                timeout: 5000,
                label: 'const color tooltip',
            })
            .then(() => true)
            .catch(() => false);
        check('const-name hover shows picker', tip);
        if (tip) {
            await driver.eval(`(() => {
                const inp = document.querySelector('.cm-colortip input[type=color]');
                inp.value = '#ff8800';
                inp.dispatchEvent(new Event('input', { bubbles: true }));
            })()`);
            const src = await settled(async () => await driver.eval(`__lit.doc.cards().map(c => c.text).join('\\n')`), (src) => /"#ff8800"/.test(src));
            check('picker swapped the use for a literal', /"#ff8800"/.test(src));
            check('name replaced, not quoted-around', !/G_CYANff8800/.test(src));
        }
    } else check('found G_CYAN on screen', false);

    // -- replay: edit a const under a running game → tape re-runs ---------
    await driver.openPage('pong', { listed: true });
    await driver.eval('__lit.game.start()', true);
    const running = await driver
        .waitFor('__lit.game.frames() > 20', { timeout: 8000, label: 'pong running' })
        .then(() => true)
        .catch(() => false);
    check('pong running for replay test', running, await L('status'));
    if (running) {
        const f0 = await L('game.frames()');
        // edit via the view → onCardUpdate → debounceLive → refreshLive → replay
        await driver.eval(`(() => {
            const card = __lit.doc.cards().find(c => c.text.includes('PADDLE_(SPEED'));
            const view = __lit.cmView(card.id);
            const t = card.text;
            const open = t.indexOf('(', t.indexOf('=', t.indexOf('PADDLE_(SPEED')));
            const at = open + t.slice(open).search(/\\d/);
            const end = at + t.slice(at).match(/[\\d.]+/)[0].length;
            view.dispatch({ changes: { from: at, to: end, insert: '700.0' } });
        })()`);
        await elapse(1500, 'debounce + recompile + tape replay — the game must survive the whole replay window'); // no replay-done signal on __lit
        const st = await L('status');
        const stillOn = await L('game.on()');
        const f1 = await L('game.frames()');
        check('game survived the edit (replayed)', stillOn === true, `on=${stillOn} status=${st}`);
        check('frame count preserved across replay', f1 >= f0, `f0=${f0} f1=${f1}`);
        check('no error status', !/error|undefined/i.test(st ?? ''), st);
        const src = await driver.eval(`__lit.doc.cards().map(c => c.text).join('\\n')`);
        check('source holds the new value', /PADDLE_\(SPEED, START_Y\) = \(700\.0/.test(src));
        await driver.eval('__lit.game.stop()', true);
    }

    const errs = (driver.consoleErrors ?? []).filter((e) => !/WebGPU|webgpu|favicon|7347/i.test(e));
    if (errs.length) console.log('CONSOLE ERRORS:', errs.slice(0, 3));
} finally {
    driver.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
