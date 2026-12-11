// The recursion-schemes book: higher-kinded types (`F<_>`), bundled
// recursion schemes (`tail_recurse`, `Functor<_>`, `Fix<F<_>>`, `cata`,
// `ana`, `hylo`, `para`, `hylo_bin`, `play_steps`), single-loop IR stream
// fusion, coalgebraic game loops, interactive `rec-kit` livelits, and the
// live `→ tail_recurse` editor refactoring.
//
// Driven with strictly real browser input (`d.clickEl` / `d.clickQuery` /
// `d.click`), zero synthetic DOM events.
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const t0 = Date.now();
const lap = (m) => console.log(`  [${((Date.now() - t0) / 1000).toFixed(1)}s] ${m}`);
const d = await Driver.launch({ shell: true });
await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 900, deviceScaleFactor: 1, mobile: false });
lap('launched');

const ev = (e) => d.eval(e, true);
const poke = (scene, on) => `.cardpin[data-scene="${scene}"] .vizpoke[title="${on}"]`;
const letLine = (name) =>
    ev(
        `(__lit.cards.find((c) => c.text.includes('let ${name} =')) ?? { text: '' }).text.match(/let ${name} = [^\\n]*/)?.[0] ?? ''`,
    );
const waitLetChange = (name, from, label) =>
    d.waitFor(
        `((__lit.cards.find((c) => c.text.includes('let ${name} =')) ?? { text: '' }).text.match(/let ${name} = [^\\n]*/)?.[0] ?? '') !== ${JSON.stringify(from)}`,
        { timeout: 120000, label },
    );
const quiesce = () =>
    d.waitFor(`(__lit.evalClient.rpc?.pending?.size ?? 0) === 0`, { timeout: 120000, label: 'eval calls drained' });

try {
    await d.boot(BASE, { bundle: ['recursion-schemes', 'rec-kit', 'recursion-schemes-guide'] });
    lap('booted');

    const names = await ev(`__lit.pages.map((p) => p.name)`);
    for (const leaf of ['recursion-schemes', 'rec-kit', 'recursion-schemes-guide']) {
        check(
            `page ${leaf} is seeded`,
            names.some((n) => n === leaf || n.endsWith(`/${leaf}`)),
            names.filter((x) => x.includes('rec')).join(','),
        );
    }

    for (const n of ['rec-kit', 'recursion-schemes-guide']) {
        await ev(`window.__prevRep = __lit.report`);
        await d.openPage(n, { listed: true, timeout: 120000 });
        await d.waitFor(`__lit.report && __lit.report !== window.__prevRep && !__lit.reportStale`, {
            timeout: 120000,
            label: `${n} checks ran`,
        });
        const rep = JSON.parse(await d.eval(`JSON.stringify(__lit.report ?? {})`));
        const bad = JSON.parse(
            await d.eval(
                `(async () => {
                    const r = await Promise.all(__lit.cards.filter((c) => c.kind === 'prose' && !/#m\\b/.test(c.text)).map(async (c) => [c.text.slice(0, 40), (await __lit.doc.typesetMarkup(c.text, c.w, '#1b1b1b', 4)).error]));
                    return JSON.stringify(r.filter((x) => x[1]));
                })()`,
                true,
            ),
        );
        check(`${n}: every prose card typesets`, !bad.length, JSON.stringify(bad).slice(0, 300));
        check(`${n}: compiles`, !rep.compileError, rep.compileError ?? '');
        const failed = (rep.results ?? []).filter((r) => !r.ok);
        check(
            `${n}: all ${rep.results?.length ?? 0} checks pass`,
            (rep.results?.length ?? 0) >= 4 && !failed.length,
            failed.map((f) => `${f.name}: ${f.msg ?? ''}`).join(' | '),
        );
    }
    lap('chapters verified');

    // ---- 1. Inline live figures on recursion-schemes-guide ----
    await d.waitFor(`document.querySelectorAll('.cardpin').length >= 4`, {
        timeout: 60000,
        label: 'four live figures mounted',
    });
    const pins = await ev(`[...document.querySelectorAll('.cardpin')].map((e) => e.dataset.scene)`);
    check(
        'all four visualizers mount inline',
        ['tail_fig', 'hylo_fig', 'stream_fig', 'game_fig'].every((f) => pins.includes(f)),
        pins.join(','),
    );
    const pokes = await ev(`[...document.querySelectorAll('.cardpin .vizpoke')].map((e) => e.title)`);
    check(
        'interactive poke chips mount',
        ['seed1', 'm2', 'fused', 't2', 'next'].every((t) => pokes.includes(t)),
        pokes.slice(0, 20).join(','),
    );
    lap('figures mounted');

    const clickViz = async (sel) => {
        await d.waitFor(`!!document.querySelector(${JSON.stringify(sel)})`, { timeout: 30000, label: sel });
        await ev(`(() => {
            const el = document.querySelector(${JSON.stringify(sel)});
            if (!el) return;
            const r = el.getBoundingClientRect();
            __lit.centerOn(...__lit.s2p(r.left + r.width / 2, r.top + r.height / 2));
        })()`);
        await d.frames(2);
        await d.clickEl(sel);
    };

    // ---- 2. TailView: step forward and switch seed via real clicks ----
    const tf0 = await letLine('tail_fig');
    await clickViz(poke('tail_fig', 'next'));
    await waitLetChange('tail_fig', tf0, 'tail_fig stepped');
    await quiesce();
    const tf1 = await letLine('tail_fig');
    check('TailView next chip advances step_idx', tf1.includes('step_idx = 1'), tf1);

    await clickViz(poke('tail_fig', 'seed1'));
    await waitLetChange('tail_fig', tf1, 'tail_fig seed changed');
    await quiesce();
    const tf2 = await letLine('tail_fig');
    check('TailView seed chip switches trajectory', tf2.includes('seed = 5') && tf2.includes('step_idx = 0'), tf2);

    // ---- 3. HyloView: switch Unfold (mode = 0) -> Fused (mode = 2) ----
    const hf0 = await letLine('hylo_fig');
    await clickViz(poke('hylo_fig', 'm0'));
    await waitLetChange('hylo_fig', hf0, 'hylo_fig switched to unfold');
    await quiesce();
    const hf1 = await letLine('hylo_fig');
    check('HyloView switches to Unfold (mode = 0)', hf1.includes('mode = 0'), hf1);

    await clickViz(poke('hylo_fig', 'm2'));
    await waitLetChange('hylo_fig', hf1, 'hylo_fig switched to fused');
    await quiesce();
    const hf2 = await letLine('hylo_fig');
    check('HyloView switches to Fused (mode = 2)', hf2.includes('mode = 2'), hf2);

    // ---- 4. StreamView: toggle Unfused -> Fused IR ----
    const sf0 = await letLine('stream_fig');
    await clickViz(poke('stream_fig', 'unfused'));
    await waitLetChange('stream_fig', sf0, 'stream_fig toggled unfused');
    await quiesce();
    const sf1 = await letLine('stream_fig');
    check('StreamView toggles to Unfused', sf1.includes('fused = false'), sf1);

    await clickViz(poke('stream_fig', 'fused'));
    await waitLetChange('stream_fig', sf1, 'stream_fig toggled fused');
    await quiesce();
    const sf2 = await letLine('stream_fig');
    check('StreamView toggles back to Fused IR', sf2.includes('fused = true'), sf2);

    // ---- 5. GameLoopView: switch to Trap Fall tape and step ----
    const gf0 = await letLine('game_fig');
    await clickViz(poke('game_fig', 't2'));
    await waitLetChange('game_fig', gf0, 'game_fig switched tape');
    await quiesce();
    const gf1 = await letLine('game_fig');
    check('GameLoopView switches to Trap Fall tape', gf1.includes('tape_idx = 2'), gf1);

    await clickViz(poke('game_fig', 'next'));
    await waitLetChange('game_fig', gf1, 'game_fig stepped');
    await quiesce();
    const gf2 = await letLine('game_fig');
    check('GameLoopView advances step_idx', gf2.includes('step_idx = 1'), gf2);
    lap('all four livelits interacted');

    // ---- 6. Editor refactor: while loop -> tail_recurse via real clicks ----
    const sumCardId = await ev(`__lit.cards.find((c) => c.kind === 'code' && c.text.includes('fn sum_to('))?.id ?? ''`);
    check('found sum_to code card', !!sumCardId, sumCardId);

    // Enter edit mode, mount CodeMirror on sum_to's card, and pan `sum_to` to center of viewport.
    await ev(`__lit.mode = 'edit'`);
    await d.waitFor(`!!__lit.cmView(${JSON.stringify(sumCardId)})`, {
        timeout: 15000,
        label: 'sum_to CodeMirror view mounted',
    });
    await ev(`(() => {
        const v = __lit.cmView(${JSON.stringify(sumCardId)});
        const idx = v.state.doc.toString().indexOf('fn sum_to(');
        if (idx >= 0) {
            const dom = v.domAtPos(idx + 5)?.node;
            const el = dom?.nodeType === 1 ? dom : dom?.parentElement;
            if (el) el.scrollIntoView({ block: 'center', inline: 'nearest' });
        }
    })()`);
    await d.frames(3);
    await ev(`(() => {
        const v = __lit.cmView(${JSON.stringify(sumCardId)});
        const idx = v.state.doc.toString().indexOf('fn sum_to(');
        if (idx >= 0) {
            const c = v.coordsAtPos(idx + 5);
            if (c && (c.top < 200 || c.top > window.innerHeight - 160 || c.left < 0 || c.left > window.innerWidth)) {
                __lit.centerOn(...__lit.s2p(c.left, c.top));
            }
        }
    })()`);
    await d.frames(3);
    const pos = await ev(`(() => {
        const v = __lit.cmView(${JSON.stringify(sumCardId)});
        const idx = v.state.doc.toString().indexOf('fn sum_to(');
        if (idx < 0) return null;
        const a = v.coordsAtPos(idx + 3);
        const b = v.coordsAtPos(idx + 9);
        return a && b ? [(a.left + b.right) / 2, (a.top + b.bottom) / 2] : null;
    })()`);
    const hitInfo = await ev(`(() => {
        const [x, y] = ${JSON.stringify(pos ?? [0, 0])};
        const el = document.elementFromPoint(x, y);
        const v = __lit.cmView(${JSON.stringify(sumCardId)});
        return {
            pos: [x, y],
            win: [window.innerWidth, window.innerHeight],
            el: el ? el.tagName + '.' + String(el.className).slice(0, 40) : null,
            inView: !!(el && v.dom.contains(el)),
            atPos: v.posAtCoords({ x, y }),
            mode: __lit.mode,
        };
    })()`);
    check('resolved sum_to symbol coordinates', Array.isArray(pos) && pos.length >= 2 && hitInfo.inView, JSON.stringify(hitInfo));
    await d.click(pos[0], pos[1]);
    await d.waitFor(`!!document.querySelector('.symmenu')`, {
        timeout: 15000,
        label: 'symbol menu opened on sum_to',
    });
    const menuBtns = await ev(`[...document.querySelectorAll('.symmenu button')].map((b) => b.textContent).join(' | ')`);
    check('symbol menu offers → tail_recurse', menuBtns.includes('tail_recurse'), menuBtns);

    await ev(`window.__prevRep = __lit.report`);
    await d.clickQuery(
        `[...document.querySelectorAll('.symmenu button')].find((b) => b.textContent.includes('tail_recurse'))`,
    );
    await d.waitFor(
        `!(__lit.cards.find((c) => c.id === ${JSON.stringify(sumCardId)})?.text ?? '').includes('while i < n')`,
        { timeout: 15000, label: 'sum_to while loop replaced by tail_recurse' },
    );
    const afterSrc = await ev(`__lit.cards.find((c) => c.id === ${JSON.stringify(sumCardId)})?.text ?? ''`);
    const sumBody = afterSrc.slice(afterSrc.indexOf('fn sum_to('));
    check(
        'while loop replaced by tail_recurse',
        sumBody.includes('tail_recurse(') && !afterSrc.includes('while i < n'),
        sumBody.slice(0, 400),
    );
    await d.waitFor(`__lit.report && __lit.report !== window.__prevRep && !__lit.reportStale`, {
        timeout: 120000,
        label: 're-evaluated after tail_recurse refactor',
    });
    const repAfter = JSON.parse(await d.eval(`JSON.stringify(__lit.report ?? {})`));
    const failedAfter = (repAfter.results ?? []).filter((r) => !r.ok);
    check('refactored page compiles cleanly', !repAfter.compileError, repAfter.compileError ?? '');
    check(
        'all checks stay green after → tail_recurse',
        (repAfter.results?.length ?? 0) >= 8 && !failedAfter.length,
        failedAfter.map((f) => `${f.name}: ${f.msg ?? ''}`).join(' | '),
    );
    lap('refactor verified');
} catch (e) {
    console.log('  FAIL exception:', e?.stack ?? e?.message ?? e);
    try {
        console.log('  status:', await d.eval('window.__lit?.status ?? ""'));
        console.log('  consoleErrors:', d.consoleErrors);
    } catch {}
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'rec_schemes: all ok' : 'rec_schemes: FAILURES');
process.exit(ok ? 0 : 1);
