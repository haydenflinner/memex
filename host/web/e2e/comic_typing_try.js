// Comic balloons edit as prose. A person opens each of the four balloon
// kinds (speech, thought, caption, shout), types letters, a new line and a
// Backspace with real key presses, and the words land in the card. While
// it is edited the card keeps its balloon shape, and the editor is the
// prose editor in the balloon's comic skin (dark ink on the balloon's
// paper). After a reload the typed words are still in each balloon, and
// the rebaked lettering carries them.
//
// The owner's report: "I couldn't type anything but newlines into it."
// Before the fix a balloon opened the Lina code editor (code highlighting,
// completion, code folding, the code-only key maps) with the balloon shape
// gone; the prose editor is the one built and tested for typed words.
//
//   ../../tools/build-lock node e2e/comic_typing_try.js [--shots <dir>]
//
// r[verify comic.lettering.editor]
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { CONSOLE_ENV } from './corpus_probe.js';

const shotsAt = process.argv.indexOf('--shots');
const SHOTS = shotsAt > 0 ? process.argv[shotsAt + 1] : null;
const { mkdirSync, writeFileSync } = await import('node:fs');
const { base, close: closeVite } = await serve();
const d = await Driver.launch({ headless: true, args: ['--window-size=1440,1000'] });
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
async function shot(name) {
    if (!SHOTS) return;
    mkdirSync(SHOTS, { recursive: true });
    const r = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(`${SHOTS}/${name}`, Buffer.from(r.data, 'base64'));
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// CodeMirror's Mod is Cmd on a Mac and Ctrl elsewhere (CDP: 4 = meta, 2 = ctrl).
const MOD = process.platform === 'darwin' ? 4 : 2;
const KINDS = ['speech', 'thought', 'caption', 'shout'];
const PAGE = 'reference/surprise-flowers';

/// Centre the card in the view, so a click on it lands on the card.
async function centre(id) {
    await ev(`(() => { const el = document.querySelector('[data-card-id="${id}"]'); const r = el.getBoundingClientRect(); const cr = document.querySelector('canvas').getBoundingClientRect(); const [x, y] = __lit.s2p(r.left + r.width/2 - cr.left, r.top + r.height/2 - cr.top); __lit.centerOn(x, y); return true; })()`);
    await d.frames(3);
}

try {
    await d.boot(`${base}?demo`);
    await d.eval(`__lit.publishBundle({ dryRun: true, noTapes: true, only: ['${PAGE}'] })`, true, 180000);
    await d.openPage(PAGE, { timeout: 180000 });
    await d.waitFor(`Object.keys(__lit.proseBmp).length >= 14`, { timeout: 90000, label: 'comic lettering typeset' });

    const typed = {};
    for (const kind of KINDS) {
        const id = await ev(`__lit.doc.cards().find((c) => c.kind === '${kind}')?.id`);
        check(`${kind}: the page has a ${kind} card`, !!id, String(id));
        if (!id) continue;
        const before = await ev(`__lit.doc.cards().find((c) => c.id === '${id}').text`);
        await centre(id);
        // In this mode the card passes pointer events to the canvas, which
        // hit-tests cards and opens the one under the press: through.
        await d.clickQuery(`document.querySelector('[data-card-id="${id}"]')`, { through: true });
        await d.waitFor(`!!document.querySelector('[data-card-id="${id}"] .cm-content')`, { timeout: 10000, label: `${kind} editor opens` });
        await d.waitFor(`document.activeElement?.closest?.('[data-card-id="${id}"]') != null`, { timeout: 10000, label: `${kind} editor has focus` });
        const look = await ev(`(() => {
            const card = document.querySelector('[data-card-id="${id}"]');
            const ed = card.querySelector('.cm-editor');
            const content = card.querySelector('.cm-content');
            const cs = getComputedStyle(content);
            const rgb = (cs.color.match(/\\d+(\\.\\d+)?/g) ?? []).slice(0, 3).map(Number);
            return {
                prose: ed.classList.contains('cm-prose'),
                comic: ed.classList.contains('cm-comic-${kind}'),
                shape: !!card.querySelector('.comicshape path'),
                ink: rgb.reduce((a, b) => a + b, 0),
                font: getComputedStyle(card.querySelector('.cm-scroller')).fontFamily,
            };
        })()`);
        check(`${kind}: the editor is the prose editor in the ${kind} skin`, look.prose && look.comic, JSON.stringify(look));
        check(`${kind}: the balloon shape stays while it is edited`, look.shape, JSON.stringify(look));
        check(`${kind}: the letters are dark ink on the balloon paper`, look.ink < 200, JSON.stringify(look));
        await shot(`${kind}-editing.png`);

        // Real key presses: letters and a space, Enter, more letters, Backspace.
        const tag = `${kind} said hi`;
        await d.key('End', { modifiers: MOD });
        await d.key('Enter');
        await d.typeKeys(tag);
        await d.key('Enter');
        await d.typeKeys('line two xy');
        await d.key('Backspace');
        const want = `${before}\n${tag}\nline two x`;
        await d.waitFor(`__lit.doc.cards().find((c) => c.id === '${id}')?.text === ${JSON.stringify(want)}`, { timeout: 10000, label: `${kind} text typed` }).catch(() => {});
        const got = await ev(`__lit.doc.cards().find((c) => c.id === '${id}').text`);
        check(`${kind}: letters, a new line and Backspace all land in the card`, got === want, JSON.stringify(got.slice(-60)));
        typed[id] = { kind, want, tag };
        await d.key('Escape');
        await sleep(200);
    }

    // Leave editing, let the bakes catch up, save, and reload the tab.
    await ev(`(document.activeElement?.blur?.(), 1)`);
    for (const [id, t] of Object.entries(typed)) {
        await d.waitFor(`(__lit.proseBmp['${id}']?.sr ?? '').includes(${JSON.stringify(t.tag)})`, { timeout: 60000, label: `${t.kind} lettering rebaked` }).catch(() => {});
        const sr = await ev(`__lit.proseBmp['${id}']?.sr ?? ''`);
        check(`${t.kind}: the rebaked lettering carries the typed words`, sr.includes(t.tag) && sr.includes('line two x'), sr.slice(-80));
    }
    await shot('typed.png');
    await ev(`(__lit.doc.dirty(), __lit.doc.flush(), 1)`);
    await d.waitForIdle();
    await ev(`(window.__preReload = true, 1)`);
    await d.send('Page.reload', {});
    await d.waitFor(`!window.__preReload && !!(window.__lit && __lit.cards !== undefined)`, { timeout: 120000, label: 'reloaded app booted' });
    await d.openPage(PAGE, { timeout: 180000 });
    for (const [id, t] of Object.entries(typed)) {
        await d.waitFor(`__lit.doc.cards().some((c) => c.id === '${id}')`, { timeout: 30000, label: `${t.kind} card after reload` }).catch(() => {});
        const got = await ev(`__lit.doc.cards().find((c) => c.id === '${id}')?.text ?? null`);
        check(`${t.kind}: the typed text survives a reload`, got === t.want, JSON.stringify(got?.slice(-60)));
        await d.waitFor(`(__lit.proseBmp['${id}']?.sr ?? '').includes(${JSON.stringify(t.tag)})`, { timeout: 60000, label: `${t.kind} rebake after reload` }).catch(() => {});
        const shaped = await ev(`!!document.querySelector('[data-card-id="${id}"] .comicshape path') && (__lit.proseBmp['${id}']?.sr ?? '').includes(${JSON.stringify(t.tag)})`);
        check(`${t.kind}: after the reload the balloon shows the typed words`, shaped, String(shaped));
    }
    await shot('reloaded.png');

    for (const e of d.consoleErrors.filter((e) => !CONSOLE_ENV.some((re) => re.test(String(e))))) {
        check('no console errors', false, e);
    }
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'comic typing ok' : 'COMIC TYPING FAILED');
process.exit(ok ? 0 : 1);
