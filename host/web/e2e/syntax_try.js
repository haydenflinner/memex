// Code style: the ␣ menu flips code cards to the indented (Python-style)
// view; typing there stores braces; compile errors land on view lines;
// flipping back restores the braces exactly.
import { Driver, settled } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
// CodeMirror handles a key inside dispatchKeyEvent, no settle needed
const key = (k) => d.key(k);
// ␣ opens the cmd-menu; its input focuses on mount
const menu = async (q) => {
    await key(' ');
    await d.waitFor(`document.activeElement === document.querySelector('.cmdmenu input')`, { timeout: 5000, label: 'cmd-menu open' });
    await d.type(q);
    await key('Enter');
};
// the code card's editor text vs what the page stores
const texts = () =>
    ev(`(() => {
        const card = __lit.cards.find((c) => c.kind === 'code');
        return { view: __lit.cmView(card.id).state.doc.toString(), stored: __lit.doc.cards().find((c) => c.id === card.id).text };
    })()`);

try {
    await d.boot(BASE);
    await d.waitForBundle({ names: ['pong'] });
    await d.openPage('pong');
    await d.waitFor(`(() => { const c = __lit.cards.find((c) => c.kind === 'code'); return !!(c && __lit.cmView(c.id)); })()`, { label: 'pong code editor mounted' });
    await ev('__lit.game.stop()');
    const before = (await texts()).stored;

    // ␣ menu → "code style"
    await ev(`__lit.mode = 'draw'`);
    await menu('code style');
    let t = await settled(texts, (t) => t.view.includes('def tick(w: W, inp: Input, _evs: [Ev]) -> W:'));
    check('the view shows def', t.view.includes('def tick(w: W, inp: Input, _evs: [Ev]) -> W:'), t.view.slice(0, 80));
    check('one-liners read as `if c: x`', t.view.includes('if dt > DT_CAP: dt = DT_CAP;'));
    check('the page still stores braces', t.stored === before);

    // type a block after `let dt = inp.dt;` with real keys
    await ev(`__lit.mode = 'edit'`);
    await ev(`(() => {
        const card = __lit.cards.find((c) => c.kind === 'code');
        const v = __lit.cmView(card.id);
        const at = v.state.doc.toString().indexOf('let dt = inp.dt;') + 'let dt = inp.dt;'.length;
        v.focus();
        v.dispatch({ selection: { anchor: at } });
    })()`);
    await d.waitFor(`__lit.cmView(__lit.cards.find((c) => c.kind === 'code').id).hasFocus`, { timeout: 5000, label: 'code editor focused' });
    await key('Enter');
    await d.type('if dt < 0.0:');
    await key('Enter'); // auto-indents the body
    await d.type('dt = 0.0;');
    t = await settled(texts, (t) => t.view.includes('    if dt < 0.0:\n        dt = 0.0;'));
    check('typed header auto-indented its body', t.view.includes('    if dt < 0.0:\n        dt = 0.0;'), JSON.stringify(t.view.slice(t.view.indexOf('let dt'), t.view.indexOf('let dt') + 60)));
    check('stored as a brace block', t.stored.includes('    if dt < 0.0 {\n        dt = 0.0;\n    }\n'));

    // `else:` typed at body depth snaps back to its `if`; its body
    // indents; the stored chain is `} else {`
    await key('Enter');
    await d.type('else:');
    await key('Enter');
    await d.type('dt = dt;');
    t = await settled(texts, (t) => t.view.includes('    if dt < 0.0:\n        dt = 0.0;\n    else:\n        dt = dt;'));
    check('else: dedented to its if', t.view.includes('    if dt < 0.0:\n        dt = 0.0;\n    else:\n        dt = dt;'), JSON.stringify(t.view.slice(t.view.indexOf('if dt <'), t.view.indexOf('if dt <') + 80)));
    check('stored as } else {', t.stored.includes('        dt = 0.0;\n    } else {\n        dt = dt;\n    }\n'));
    // Backspace at the start of a body line removes a whole level
    await key('Enter');
    await key('Backspace');
    await d.type('let q = 1;');
    t = await settled(texts, (t) => t.view.includes('        dt = dt;\n    let q = 1;'));
    check('Backspace dedents a level', t.view.includes('        dt = dt;\n    let q = 1;'), JSON.stringify(t.view.slice(t.view.indexOf('dt = dt;'), t.view.indexOf('dt = dt;') + 40)));
    check('the dedent closed the block in storage', t.stored.includes('        dt = dt;\n    }\n    let q = 1;'));
    // Python spellings type straight in: `#` comments, True, and/not
    await d.type(' # tidy up');
    await key('Enter');
    await d.type('let ok = True and not False;');
    t = await settled(texts, (t) => t.stored.includes('let q = 1; // tidy up'));
    check('# comment stored as //', t.stored.includes('let q = 1; // tidy up'), JSON.stringify(t.stored.slice(t.stored.indexOf('let q'), t.stored.indexOf('let q') + 30)));
    check('True/and/not stored as true/&&/!', t.stored.includes('let ok = true && !false;'));

    // a compile error lands on its view line (source lines differ)
    await ev(`(() => {
        const card = __lit.cards.find((c) => c.kind === 'code');
        const v = __lit.cmView(card.id);
        const at = v.state.doc.toString().indexOf('s2 += 1;');
        v.dispatch({ changes: { from: at, to: at + 8, insert: 's2 += ;' } });
    })()`);
    const errLine = await settled(async () => await ev(`document.querySelector('.cm-errmark')?.closest('.cm-line')?.textContent ?? null`), (errLine) => errLine?.trim() === 's2 += ;');
    check('error marked on its view line', errLine?.trim() === 's2 += ;', errLine);
    await ev(`(() => {
        const card = __lit.cards.find((c) => c.kind === 'code');
        const v = __lit.cmView(card.id);
        const at = v.state.doc.toString().indexOf('s2 += ;');
        v.dispatch({ changes: { from: at, to: at + 7, insert: 's2 += 1;' } });
    })()`);
    await d.waitForGone('.cm-errmark', { timeout: 10000 });

    // flip back: braces, with the new block, exactly as stored
    await ev(`__lit.mode = 'draw'; document.activeElement?.blur?.()`);
    await menu('code style');
    t = await settled(texts, (t) => t.view === t.stored && t.view.includes('fn tick('));
    check('braces again, identical to what was stored', t.view === t.stored && t.view.includes('fn tick('));
    check('the typed block is still there', t.stored.includes('if dt < 0.0 {'));
    const compileErr = await ev(`__lit.evalClient.runChecks(__lit.doc.page.source()).then((r) => JSON.parse(r).compileError ?? null)`);
    check('and it compiles', compileErr === null, compileErr);
    const errs = d.consoleErrors.filter((e) => !/favicon/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
