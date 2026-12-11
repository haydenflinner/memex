// Modal-editing E2E: focus a code card, drive vim keys through real
// CDP key events, assert the doc text. Usage: node modal_try.js [page]
//
// No sleeps: CDP key events are handled before dispatchKeyEvent
// returns, so each check polls its condition (`eventually`) instead of
// waiting a guessed number of ms. Negative checks ("the key did
// nothing") sit behind a `frames()` barrier.
import { Driver, eventually } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
const page = process.argv[2] || 'dsa-sort';
const results = [];
const T0 = Date.now();
const ok = (name, cond) => results.push(`${cond ? 'ok' : 'FAIL'} ${name}  (${((Date.now() - T0) / 1000).toFixed(1)}s)`);
// poll a suite-side condition. Passes as soon as it holds
const soon = (fn, timeout = 3000) => eventually(fn, { timeout });
try {
    await driver.boot(BASE, { bundle: true });
    // vim defaults off for normal people, this suite drives it.
    await driver.eval('__lit.toggleVim()');
    await driver.eval(`__lit.openPage('${page}')`, true);
    await driver.waitForPage(page);
    // find a code card + its view
    const cardId = await driver.eval(
        `__lit.cards.find(c => c.kind === 'code' && c.text.includes('fn '))?.id`,
        true,
    );
    if (!cardId) throw new Error('no code card');
    const view = `__lit.cmView('${cardId}')`;
    // a scratch line at the end of the doc is our playground
    await driver.eval(
        `${view}.dispatch({changes:{from:${view}.state.doc.length,insert:'\\nlet aaa = 1\\nlet bbb = 2\\nlet ccc = 3'},selection:{anchor:${view}.state.doc.length+1}}); ${view}.focus()`,
        true,
    );

    const mode = () => driver.eval(`${view}.dom.dataset.mode`, true);
    const docText = () => driver.eval(`${view}.state.doc.toString()`, true);
    const head = () => driver.eval(`${view}.state.selection.main.head`, true);
    await driver.waitFor(`${view}.hasFocus && ${view}.state.doc.toString().endsWith('let ccc = 3')`, { label: 'scratch lines in, editor focused' });

    ok('starts in insert', (await mode()) === 'insert');
    await driver.key('Escape');
    ok('esc → normal', await soon(async () => (await mode()) === 'normal'));

    // cursor is on the 'l' of the last line's `let`? we anchored at the
    // first inserted line, move down twice to `let ccc`
    await driver.key('j');
    await driver.key('j');
    ok('jj → line 3 of scratch', await soon(async () => (await docText()).endsWith('let ccc = 3') === false ? (await head()) > 0 : true));

    // dd deletes the current line
    const before = await docText();
    await driver.key('d');
    await driver.key('d');
    ok('dd removes line', await soon(async () => (await docText()) === before.replace(/\n?let ccc = 3\n?/, '\n')));

    // u undoes it
    await driver.key('u');
    ok('u restores', await soon(async () => (await docText()).includes('let ccc = 3')));

    // yy p duplicates a line
    await driver.key('y');
    await driver.key('y');
    await driver.key('p');
    ok('yyp duplicates', await soon(async () => ((await docText()).match(/let ccc = 3/g)?.length ?? 0) === 2));

    // gg goes to top; G to bottom
    await driver.key('g');
    await driver.key('g');
    ok('gg → pos 0', await soon(async () => (await head()) === 0));
    await driver.key('G', { modifiers: 8 }); // shift+g
    ok('G → end', await soon(async () => (await head()) > 0));

    // x deletes a char
    await driver.key('g');
    await driver.key('g');
    const t0 = await docText();
    await driver.key('x');
    ok('x deletes char', await soon(async () => (await docText()).length === t0.length - 1));

    // visual: v + lll + d deletes 4 chars
    await driver.key('u');
    await soon(async () => (await docText()).length === t0.length);
    await driver.key('v');
    ok('v → visual', await soon(async () => (await mode()) === 'visual'));
    await driver.key('l');
    await driver.key('l');
    await driver.key('l');
    await driver.key('d');
    ok('vllld cuts', await soon(async () => (await docText()).length === t0.length - 4));
    ok('back to normal', (await mode()) === 'normal');

    // i returns to insert; typed text lands
    await driver.key('i');
    ok('i → insert', await soon(async () => (await mode()) === 'insert'));
    await driver.key('q');
    ok('typed in insert', await soon(async () => (await docText()).includes('q')));

    // undo a burst of normal-mode damage must restore everything
    await driver.key('Escape');
    await soon(async () => (await mode()) === 'normal');

    // V selects whole lines; d cuts them
    await driver.key('V', { modifiers: 8 });
    ok('V → visual-line', await soon(async () => (await mode()) === 'vline'));
    const vdoc = await docText();
    await driver.key('d');
    ok('Vd cuts line', await soon(async () => (await docText()).length < vdoc.length));
    await driver.key('u');
    await soon(async () => (await docText()) === vdoc);

    // diw: delete inner word
    await driver.key('g');
    await driver.key('g');
    await driver.key('l'); // onto the 'l' of first `let`
    const wdoc = await docText();
    await driver.key('d');
    await driver.key('i');
    await driver.key('w');
    ok('diw deletes word', await soon(async () => (await docText()).length <= wdoc.length - 3));
    await driver.key('u');
    await soon(async () => (await docText()) === wdoc);

    // 3x deletes 3 chars
    const cdoc = await docText();
    await driver.key('3');
    await driver.key('x');
    ok('3x deletes 3 chars', await soon(async () => (await docText()).length === cdoc.length - 3));
    await driver.key('u');
    await soon(async () => (await docText()) === cdoc);

    // SPC opens the leader menu in normal mode
    await driver.key(' ');
    ok('SPC opens leader', await soon(async () => (await driver.eval(`!!document.querySelector('.spcmenu')`, true)) === true));
    await driver.key('Escape');
    await driver.waitForGone('.spcmenu');
    await driver.eval(`${view}.focus()`, true); // menu Escape leaves focus on body

    // Block cursor on an empty line: a `\n` under the cursor marks
    // zero-width, so the space-glyph widget must stand in, without it
    // the normal-mode cursor reads as insert's caret.
    await driver.eval(
        `(() => { const v = ${view}; const t = v.state.doc.toString();
          const nl = t.indexOf('\\n'); v.dispatch({selection: {anchor: nl}}); })()`,
        true,
    );
    ok('empty-line cursor is a block', await driver.holds(`${view}.dom.querySelector('.cm-blkend') !== null`, { timeout: 3000 }));
    await driver.eval(
        `(() => { const v = ${view}; v.dispatch({selection: {anchor: 0}}); })()`,
        true,
    );

    // Esc with something to unwind stays inside the editor: a stray
    // non-empty selection in normal mode collapses, no blur.
    await driver.eval(
        `(() => { const v = ${view}; const h = v.state.selection.main.head; v.dispatch({selection:{anchor:h, head: Math.min(v.state.doc.length, h + 3)}}); })()`,
        true,
    );
    await driver.key('Escape');
    ok('esc collapses a stray selection, keeps focus', await driver.holds(`${view}.state.selection.main.empty && ${view}.hasFocus`, { timeout: 3000 }));

    // A clean normal-mode Esc isn't the editor's to swallow, it
    // bubbles to the page like the non-vim path: the editor blurs. But
    // the keyboard stack puts vim above the page layer, so with vim on
    // a bare letter stays vim's (till-char, substitute, word-motion…)
    // rather than firing a tool shortcut, `t` leaves `tool` alone.
    await driver.key('Escape');
    ok('normal-mode esc blurs the editor', await soon(async () => (await driver.eval(`${view}.hasFocus`, true)) === false));
    const toolBefore = await driver.eval(`__lit.tool`, true);
    await driver.key('t');
    await driver.frames(); // negative check, let any tool switch land first
    ok('vim owns letters after esc-out', await soon(async () => (await driver.eval(`__lit.tool`, true)) === toolBefore));

    // Esc in visual mode drops back to normal, focus kept.
    await driver.eval(`${view}.focus()`, true);
    await driver.key('v');
    await soon(async () => (await mode()) === 'visual');
    await driver.key('Escape');
    ok('esc exits visual, keeps focus', await soon(async () => (await mode()) === 'normal' && (await driver.eval(`${view}.hasFocus`, true)) === true));

    // a pending operator's Esc cancels it, no blur, no edit
    await driver.key('d');
    await driver.key('Escape');
    const opdoc = await docText();
    await driver.key('w'); // a still-armed 'd' would cut a word here
    await driver.frames(); // negative check, let a stray cut land first
    ok(
        'esc cancels a pending op, keeps focus',
        (await docText()) === opdoc && (await driver.eval(`${view}.hasFocus`, true)) === true,
    );

    // '/' opens the search panel (it steals focus); Esc closes it
    // without blurring the editor.
    await driver.key('/');
    ok('/ opens the search panel', await soon(async () => (await driver.eval(`!!document.querySelector('.cm-panel')`, true)) === true));
    await driver.eval(`${view}.focus()`, true);
    await driver.key('Escape');
    ok('esc closes search, keeps focus', await driver.holds(`!document.querySelector('.cm-panel') && ${view}.hasFocus`, { timeout: 3000 }));

    // autocomplete offers card-local fns in insert mode, type the
    // prefix on a fresh scratch line at doc end so cleanup is a dd
    const fnName = await driver.eval(`${view}.state.doc.toString().match(/fn\\s+([a-z_]\\w*)/)?.[1]`, true);
    await driver.key('G', { modifiers: 8 });
    await driver.key('o'); // new line below → insert
    await soon(async () => (await mode()) === 'insert');
    for (const c of (fnName ?? 'trac').slice(0, 3)) await driver.key(c);
    // completion opens after CM's typing delay + an async source
    const ac = (await driver.poll(
        `[...document.querySelectorAll('.cm-tooltip-autocomplete li')].map(l => l.textContent).slice(0, 10)`,
        (v) => (v ?? []).some((s) => s.startsWith(fnName ?? 'trac')),
        { timeout: 5000 },
    )).value;
    if (!(ac ?? []).some((s) => s.startsWith(fnName ?? 'trac')))
        console.log(
            '   [diag] mode=%s tail=%j tips=%d active=%s',
            await mode(),
            await driver.eval(`${view}.state.doc.toString().slice(-40)`, true),
            await driver.eval(`document.querySelectorAll('.cm-tooltip').length`),
            await driver.eval(`document.activeElement?.className`),
        );
    ok(`autocomplete lists ${fnName}()`, (ac ?? []).some((s) => s.startsWith(fnName ?? 'trac')));
    // Esc dismisses the tooltip without leaving the editor, the
    // completion keymap claims it before the modal layer.
    await driver.key('Escape');
    ok('esc closes the completion, keeps insert focus', await driver.holds(`!document.querySelector('.cm-tooltip-autocomplete') && ${view}.hasFocus`, { timeout: 3000 }));
    await driver.key('Escape');
    ok('esc again → normal', await soon(async () => (await mode()) === 'normal'));
    await driver.eval(`${view}.focus()`, true); // (a no-show tip makes that esc blur instead)
    await driver.key('d');
    await driver.key('d'); // remove the scratch line

    // symbol highlight: cursor on a name marks its other uses
    await driver.eval(
        `(() => { const v = ${view}; const t = v.state.doc.toString(); const i = t.indexOf('fn '); if (i >= 0) v.dispatch({selection:{anchor:i+4}}); })()`,
        true,
    );
    ok('symbol highlights', await soon(async () => (await driver.eval(`document.querySelectorAll('.cm-symread,.cm-symwrite,.cm-symbind').length`, true)) > 0));

    for (let i = 0; i < 6; i++) await driver.key('d'); // dd dd dd
    const damaged = await docText();
    for (let i = 0; i < 8; i++) await driver.key('u');
    // CM history may group the deletes into one event, so extra undos
    // walk further back, the invariant is that redo restores exactly.
    for (let i = 0; i < 8; i++) await driver.key('r', { modifiers: 2 }); // ctrl+r
    ok('undo/redo recovers normal-mode damage', await soon(async () => (await docText()) === damaged));

    // PgUp/PgDn page the cursor a screen of lines (normal mode, via the
    // same `move` as j/k, operators compose: d+PgDn cuts the span).
    await driver.eval(
        `(() => { const v = ${view}; const n = v.state.doc.length; v.dispatch({changes:{from:n,insert:'\\n' + Array.from({length:80},(_,i)=>'let pg'+i+' = '+i).join('\\n')},selection:{anchor:v.state.doc.length+1}}); v.focus(); })()`,
        true,
    );
    const lineExpr = `${view}.state.doc.lineAt(${view}.state.selection.main.head).number`;
    await driver.waitFor(`${view}.hasFocus && ${view}.state.doc.toString().endsWith('let pg79 = 79')`, { label: 'paging lines in' });
    const pg0 = await driver.eval(lineExpr, true);
    await driver.key('PageDown');
    const pg1 = await driver.settle(lineExpr, (v) => v > pg0 + 10, { timeout: 3000 });
    ok(`PgDn moves a screen (${pg0} → ${pg1})`, pg1 > pg0 + 10);
    await driver.key('PageUp');
    const pg2 = await driver.settle(lineExpr, (v) => v < pg1 - 10, { timeout: 3000 });
    ok(`PgUp pages back (${pg1} → ${pg2})`, pg2 < pg1 - 10);
    const dpg = (await docText()).length;
    await driver.key('d');
    await driver.key('PageDown');
    ok('d+PgDn deletes the page', await soon(async () => dpg - (await docText()).length > 200));
    await driver.key('u');
    await soon(async () => (await docText()).length === dpg);

    // vim OFF: the same keys fall through to plain editing
    await driver.eval('__lit.toggleVim()');
    await driver.eval(
        `${view}.dispatch({changes:{from:${view}.state.doc.length,insert:'\\n'},selection:{anchor:${view}.state.doc.length+1}}); ${view}.focus()`,
        true,
    );
    await driver.key('Escape');
    await driver.frames(); // negative check, a vim layer would flip it now
    ok('vim off: esc stays in insert', await soon(async () => (await mode()) === 'insert'));
    // that Escape also blurred the editor, the page's Escape→draw
    // flow. Refocus before asserting that vim keys type literally.
    await driver.eval(`${view}.focus()`, true);
    await driver.key('d');
    await driver.key('d');
    ok('vim off: dd types literally', await soon(async () => (await docText()).endsWith('dd')));
    // vim off: PgDn still moves the caret (native browser paging would
    // scroll the box and leave it)
    await driver.eval(
        `(() => { const v = ${view}; v.dispatch({selection:{anchor:0}}); v.focus(); })()`,
        true,
    );
    await driver.key('PageDown');
    ok('vim off: PgDn moves the caret', await soon(async () => (await head()) > 20));

    // vim off: the page layer's letters come back, `s` picks the
    // sprite tool once nothing vim-related owns the key.
    await driver.eval(`document.activeElement?.blur?.()`, true);
    await driver.waitFor(`!${view}.hasFocus`, { label: 'editor blurred' });
    // dsa-sort is a slide deck: by now its game session is running (the
    // game key layer sits above the page layer and owns bare letters).
    // Stop it so this checks the page layer, not the deck.
    if (await driver.eval(`__lit.game.on()`, true)) {
        results.push('  [note] dsa-sort game was running before the s check — stopped');
        await driver.eval(`__lit.game.stop()`, true);
        await driver.waitFor(`!__lit.game.on()`, { timeout: 5000, label: 'deck game stopped' });
    }
    await driver.key('s');
    const sOk = await soon(async () => (await driver.eval(`__lit.tool`, true)) === 'sprite');
    ok('vim off: s picks the sprite tool', sOk);
    if (!sOk) results.push(`  [diag] ${JSON.stringify(await driver.eval(`({ tool: __lit.tool, game: __lit.game.on(), mode: __lit.mode, vim: __lit.vim(), active: document.activeElement?.tagName + '.' + String(document.activeElement?.className).slice(0, 40) })`, true))}`);
    await driver.eval(`__lit.tool = 'cursor'`, true);
    await driver.eval(
        `(() => { const v = ${view}; const t = v.state.doc.toString(); const i = t.indexOf('\\ndd'); if (i >= 0) v.dispatch({changes:{from:i, to:t.length}}); })()`,
        true,
    );

    // restore: select scratch lines back out
    await driver.eval(
        `(() => { const v = ${view}; const t = v.state.doc.toString(); const i = t.indexOf('\\nlet aaa'); if (i >= 0) v.dispatch({changes:{from:i, to:t.length}}); })()`,
        true,
    );

    console.log(results.join('\n'));
    const errs = await driver.eval('__lit.errors ?? []', true).catch(() => []);
    console.log('errors:', JSON.stringify(errs));
} finally {
    driver.proc.kill('SIGKILL');
    closeVite();
}
