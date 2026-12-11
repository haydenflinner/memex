// Print popovers: a `print(...)` call that ran in the live pass carries
// a subtle mark; hovering shows the emitted lines (display form), and a
// tap on the ghost pins the log open in the text flow.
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

try {
    await d.boot(BASE);
    await d.openPage('zz-printtip');

    // A code card whose fn prints twice at one site (a loop), so the
    // site carries more lines than the chip can show — that's what the
    // pin is for. The live pass runs it, so the call site gets a mark.
    const id = await ev(`(() => {
        const id = __lit.doc.addCard(80, 400, 420, 'code',
            'fn show_answer() -> int { for i in [1, 2] { print(f"the answer {i}") } 42 }');
        __lit.doc.dirty(); __lit.syncCards();
        return id;
    })()`);
    await d.waitFor(`!!__lit.cmView('${id}')`, { timeout: 10000 });

    // The card sits low on the page — center it or the hover/click
    // points land offscreen and no real event reaches the editor.
    await ev(`(() => { const c = __lit.cards.find((c) => c.id === '${id}'); __lit.centerOn(c.x + c.w / 2, c.y + 40); })()`);
    await d.frames(3);

    // Poke the card so the debounced live pass recompiles + records.
    await ev(`__lit.mode = 'edit'`);
    await ev(`__lit.cmView('${id}').focus()`);
    await d.type(' ');
    await d.waitFor(`!!__lit.cmView('${id}').dom.querySelector('.cm-printmark')`, {
        timeout: 15000,
        label: 'print mark',
    });
    check('print mark lands on the call', true);

    // Hover the call → the emitted line (display form quotes strings).
    // Aim at the site's first char through coordsAtPos: a mark that
    // wraps two visual rows has a union rect whose middle maps to a
    // pos on the other row, and CM's hover bounds-check then rejects
    // the point (pos.x is ± a char away) — no tip ever shows.
    const markXY = () =>
        ev(`(() => {
            const s = __lit.printSites('${id}')[0];
            return s ? __lit.posXY('${id}', s.from + 2) : null;
        })()`);
    const [hx, hy] = await markXY();
    await d.mouse('mouseMoved', hx, hy);
    await d.waitFor(`!!document.querySelector('.cm-printtip')`, { timeout: 4000, label: 'hover tip' });
    const tipText = await ev(`document.querySelector('.cm-printtip')?.textContent ?? ''`);
    check('hover shows the printed line', tipText.includes('"the answer'), tipText.slice(0, 120));

    // Move away → the hover tip hides.
    await d.mouse('mouseMoved', hx + 400, hy + 400);
    check('mouseout hides the hover tip', await eventually(async () => !(await ev(`!!document.querySelector('.cm-printtip')`))));

    // Tap the ghosted `→ …` chip → the pin draws in-flow under the line
    // (a block widget — it can't drift with the camera like a body-
    // mounted tooltip did). Second tap unpins.
    const chipXY = () =>
        ev(`(() => {
            const r = __lit.cmView('${id}').dom.querySelector('.cm-printval').getBoundingClientRect();
            return [r.left + Math.min(4, r.width / 2), r.top + r.height / 2];
        })()`);
    const tap = async () => {
        const [x, y] = await chipXY();
        await d.mouse('mouseMoved', x, y);
        await d.mouse('mousePressed', x, y);
        await d.mouse('mouseReleased', x, y);
    };
    // r[verify app.pin-anchored]
    await tap();
    check('chip tap pins the log', await eventually(async () => !!(await ev(`!!document.querySelector('.cm-pinblock')`))));
    const pinText = await ev(`document.querySelector('.cm-pinblock')?.textContent ?? ''`);
    check('pin shows both lines', pinText.includes('the answer 1') && pinText.includes('the answer 2'), pinText.slice(0, 120));
    await d.mouse('mouseMoved', 40, 40);
    // barrier: the mouseout was processed once the plain hover tip is gone
    await d.holds(`!document.querySelector('.cm-printtip')`, { timeout: 3000 });
    check('pin survives mouseout', !!(await ev(`!!document.querySelector('.cm-pinblock')`)));
    await tap();
    check('second chip tap unpins', await eventually(async () => !(await ev(`!!document.querySelector('.cm-pinblock')`))));
} catch (e) {
    console.log('  FAIL', e.message);
    console.log('  status:', await ev(`__lit.status`));
    console.log('  cardtext:', JSON.stringify(await ev(`__lit.doc.cards().map(c => [c.kind, c.text])`)));
    ok = false;
} finally {
    for (const err of d.consoleErrors) console.log('  console.error:', err);
    await d.close();
    await closeVite();
}
process.exit(ok ? 0 : 1);
