// Editor power-up E2E: fold (za), peek callee (SPC i f), extract fn
// (SPC e f), run-target panel (SPC r). Usage: node peek_try.js [page]
import { Driver, eventually, settled } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
const page = process.argv[2] || 'dsa-sort';
const results = [];
const ok = (name, cond) => results.push(`${cond ? 'ok' : 'FAIL'} ${name}`);
// SPC opens the fuzzy cmd-menu (its input focuses on mount); the chord
// keys filter it, Enter runs the top row.
const spc = async (...keys) => {
    await driver.key(' ');
    await driver.waitFor(`document.activeElement === document.querySelector('.cmdmenu input')`, { timeout: 5000, label: 'cmd-menu input focused' });
    for (const k of keys) await driver.key(k);
    await driver.key('Enter');
};
try {
    await driver.boot(BASE);
    await driver.waitForBundle({ names: [page] });
    // SPC-leader / za folds are vim-mode features, off by default.
    await driver.eval('__lit.toggleVim()');
    await driver.openPage(page);
    const cardId = await driver.eval(
        `__lit.cards.find(c => c.kind === 'code' && c.text.includes('fn '))?.id`,
        true,
    );
    if (!cardId) throw new Error('no code card');
    const view = `__lit.cmView('${cardId}')`;
    await driver.eval(`${view}.focus()`, true);
    const docText = () => driver.eval(`${view}.state.doc.toString()`, true);

    // prior probe runs splice into the loro doc, strip stale
    // scratch (exa/exb/doubled/aaa…) so assertions see only this run
    await driver.eval(
        `(() => { const v = ${view};
            const t = v.state.doc.toString()
                .replace(/\\n?let ex[ab] = [^\\n]*/g, '')
                .replace(/\\n?let [abc]{3} = \\d/g, '')
                .replace(/fn doubled\\([^)]*\\) \\{[^}]*\\}\\n?/g, '')
                .replace(/\\n?doubled\\([^)]*\\)/g, '');
            v.dispatch({changes: {from: 0, to: v.state.doc.length, insert: t}}); })()`,
        true,
    );

    // ---- fold: cursor on a fn line, za toggles a fold ----------------
    await driver.eval(
        `(() => { const v = ${view}; const i = v.state.doc.toString().indexOf('fn '); v.dispatch({selection:{anchor:i}}); })()`,
        true,
    );
    await driver.key('Escape'); // normal mode
    await driver.waitFor(`${view}.dom.dataset.mode === 'normal'`, { timeout: 3000, label: 'normal mode' });
    await driver.key('z');
    await driver.key('a');
    // the folded line shows a ▸ gutter marker (the placeholder itself
    // only mounts when the line is in the editor viewport)
    const foldMark = `${view}.dom.querySelector('.cm-foldGutter')?.textContent.includes('▸')`;
    ok('za folds fn block', await driver.holds(foldMark, { timeout: 3000 }));
    await driver.key('z');
    await driver.key('a'); // unfold again
    await driver.holds(`!(${foldMark})`, { timeout: 3000 });

    // ---- peek: cursor on a call to a local fn → SPC i f -------------
    const callSite = await driver.eval(
        `(() => { const t = ${view}.state.doc.toString();
            const fns = [...t.matchAll(/fn\\s+([a-z_]\\w*)\\s*\\(/g)].map(m => [m[1], m.index]);
            for (const [name, at] of fns) {
                const re = new RegExp('\\\\b' + name + '\\\\s*\\\\(', 'g');
                let m; while ((m = re.exec(t))) if (m.index !== at) return [name, m.index];
            } return null; })()`,
        true,
    );
    if (callSite) {
        await driver.eval(`${view}.dispatch({selection:{anchor:${callSite[1] + 1}}}); ${view}.focus()`, true);
        // the 'i f' chord pins peek callee to the top
        await spc('i', 'f');
        const peekOk = await driver.holds(
            `!!document.querySelector('.peek') && document.querySelector('.peek').textContent.includes('fn ${callSite[0]}')`,
            { timeout: 5000 },
        );
        ok(`SPC i f peeks ${callSite[0]}()`, peekOk === true);
        ok('peek arrow drawn', (await driver.eval(`!!document.querySelector('.peekarrow line')`, true)) === true);
        // dismiss
        await driver.eval(`document.querySelector('.peek .peekbar + *')?.dispatchEvent(new Event('x'))`, true).catch(() => {});
        await driver.key('Escape');
    } else {
        ok('SPC i f peeks callee', false);
        results.push('  (no call to a local fn found)');
    }

    // ---- extract: visual-select two lines → SPC e f → name it -------
    await driver.eval(`${view}.focus()`, true);
    // grab the scratch playground
    await driver.eval(
        `${view}.dispatch({changes:{from:${view}.state.doc.length,insert:'\\nlet exa = 10\\nlet exb = exa * 2'},selection:{anchor:${view}.state.doc.length+1}})`,
        true,
    );
    await driver.waitFor(`${view}.hasFocus`, { timeout: 3000, label: 'editor refocused' });
    await driver.key('Escape');
    await driver.waitFor(`${view}.dom.dataset.mode === 'normal'`, { timeout: 3000, label: 'normal mode' });
    await driver.key('V', { modifiers: 8 }); // visual-line on `let exa`
    await driver.key('j'); // extend down to `let exb`
    // 'e f' pins extract-function in the cmd-menu
    await spc('e', 'f');
    // SUSPECTED APP BUG (fails at HEAD too): the prompt never opens,
    // extractFn (App.svelte `if (sel.empty) return`) finds the visual-line
    // selection already collapsed by the time the cmd-menu runs it.
    const prompt = await driver.holds(`!!document.querySelector('.extractpop input')`, { timeout: 3000 });
    ok('SPC e f opens name prompt', prompt);
    if (!prompt) results.push(`  [diag] sel after menu: ${JSON.stringify(await driver.eval(`(() => { const m = ${view}.state.selection.main; return [m.from, m.to, ${view}.dom.dataset.mode]; })()`, true))}`);
    if (prompt) {
        await driver.eval(`(() => { const inp = document.querySelector('.extractpop input'); inp.value = 'doubled'; inp.dispatchEvent(new Event('input')); inp.focus(); })()`, true);
        await driver.key('Enter');
    }
    const after = prompt ? await settled(docText, (after) => after.includes('fn doubled(')) : await docText();
    ok('extract fn inserted', after.includes('fn doubled('));
    // the selected lines moved into the fn body; the call replaced them
    const moved = /fn doubled\([^)]*\) \{\s*let exa = 10\s*let exb = exa \* 2/.test(after);
    ok('call site replaced by doubled()', moved && /doubled\([^)]*\)\s*$/.test(after));
    if (!moved) results.push(`  tail: ${JSON.stringify(after.slice(-160))}`);

    // clean the scratch we added so the next run starts clean
    await driver.eval(
        `(() => { const v = ${view};
            const t = v.state.doc.toString()
                .replace(/\\n?let ex[ab] = [^\\n]*/g, '')
                .replace(/fn doubled\\([^)]*\\) \\{[^}]*\\}\\n?/g, '')
                .replace(/\\n?doubled\\([^)]*\\)/g, '');
            v.dispatch({changes: {from: 0, to: v.state.doc.length, insert: t}}); })()`,
        true,
    );

    // ---- run panel: SPC r opens it ----------------------------------
    await driver.key('Escape');
    await driver.holds(`${view}.dom.dataset.mode === 'normal'`, { timeout: 2000 }); // editor may not hold focus after the extract pop
    // 'r' pins 'run targets' (the tree row sorts ahead of 'replay
    // tape', which shares the chord)
    await spc('r');
    ok('SPC r opens run targets', await eventually(async () => (await driver.eval(`!!document.querySelector('.runspanel')`, true)) === true));

    console.log(results.join('\n'));
    const errs = await driver.eval('__lit.errors ?? []', true).catch(() => []);
    console.log('errors:', JSON.stringify(errs));
} finally {
    driver.proc.kill('SIGKILL');
    closeVite();
}
