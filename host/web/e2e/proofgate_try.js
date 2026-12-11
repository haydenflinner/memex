// The publish gate end to end: a page whose proof fails does not list.
// A person copies the shipped proof-demo page, shows its hidden Metamath
// proof card from the layer stack, types one byte into the proof's step
// line, hides the card again, and presses "list in My pages". The status
// line names theorem id1, the box stays clear, and the host holds no name
// record for the page. The same edit undone, the same press lists it.
// Every gesture is real input: clicks, keys and typing.
//
// The first part lists a page with no proof card and checks that the
// proof kernel never loaded: the gate costs such a page nothing.
//
// r[verify share.proof-gate] r[verify share.proof-gate.names] r[verify share.proof-gate.lazy]
//
//     node e2e/proofgate_try.js
import { writeFileSync } from 'node:fs';
import { elapse } from './drive.js';
import { startNet } from './livenet.js';

// The gate's path is DOM only: the share sheet, the layer stack and the
// card editors. chrome-headless-shell in the app's reduced mode runs it
// without WebGPU, at a tenth of the memory, and no GPU veil can cover
// the page when a busy machine kills the GPU process.
process.env.LITERATE_E2E_SHELL ||= '1';

let passed = 0;
let failed = 0;
function check(name, cond, detail = '') {
    if (cond) {
        passed++;
        console.log(`  ok   ${name}`);
    } else {
        failed++;
        console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

const js = JSON.stringify;
const N = (expr) => `__lit.network()${expr}`;
const net = await startNet();
const [A] = await net.browsers(1);

const shot = async (name) => {
    const s = await A.send('Page.captureScreenshot', { format: 'png' }).catch(() => null);
    if (!s) return;
    const path = `/tmp/proofgate-${name}.png`;
    writeFileSync(path, Buffer.from(s.data, 'base64'));
    console.log(`shot: ${path}`);
};

// What the page looks like when a step fails: the status line, the open
// page, the focused element and the proof card's state.
const where = () =>
    A.eval(`(() => {
        const c = __lit.doc?.cards().find((x) => x.kind === 'proof');
        const a = document.activeElement;
        return JSON.stringify({
            status: __lit.status,
            page: __lit.doc?.name(),
            proof: c ? { hidden: !!c.hidden, tail: c.text.slice(-40) } : null,
            badge: __lit.proofs?.status,
            active: a ? a.tagName + '.' + [...a.classList].slice(0, 3).join('.') : null,
        });
    })()`).catch((e) => String(e));

/// Press a point inside the share sheet's scrim, clear of the dialog,
/// after checking that a press there reaches the scrim.
async function closeSheet() {
    const p = await A.eval(`(() => {
        const s = document.querySelector('.sendscrim');
        if (!s) return null;
        const r = s.getBoundingClientRect();
        // The dialog sits top centre; try the sides and the bottom.
        const tries = [[r.left + 12, r.top + r.height / 2], [r.right - 12, r.top + r.height / 2], [r.left + r.width / 2, r.bottom - 12], [r.left + 12, r.bottom - 12]];
        for (const [x, y] of tries) if (document.elementFromPoint(x, y) === s) return { x, y, ok: true };
        const [x, y] = tries[0];
        const top = document.elementFromPoint(x, y);
        return { ok: false, top: top ? top.tagName + '.' + [...top.classList].join('.') : null };
    })()`);
    if (!p?.ok) throw new Error(`closeSheet: no clear press on the scrim (${js(p)})`);
    await A.click(p.x, p.y);
    await A.waitForGone('.sendsheet', { timeout: 10000 });
}

/// Press the element `expr` names at a fifth of its width, where a line
/// of text has letters under the pointer (its middle can be past the
/// end of the text, and a press there is a canvas press). Like
/// `clickQuery`, it first checks that a press there reaches the element.
async function clickText(expr) {
    const p = await A.eval(`(() => {
        const el = (${expr});
        if (!el) return null;
        el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
        const r = el.getBoundingClientRect();
        const x = r.left + r.width / 5, y = r.top + r.height / 2;
        const top = document.elementFromPoint(x, y);
        return { x, y, ok: !!top && (top === el || el.contains(top)) };
    })()`);
    if (!p?.ok) throw new Error(`clickText: no clear press on ${expr.slice(0, 80)} (${js(p)})`);
    await A.click(p.x, p.y);
}

/// An expression that is true when the element `expr` names is on screen.
const inView = (expr, margin = 24) =>
    `(() => { const e = (${expr}); if (!e) return false; const r = e.getBoundingClientRect(); return r.height > 0 && r.top >= ${margin} && r.bottom <= innerHeight - ${margin} && r.left >= 0 && r.right <= innerWidth; })()`;

/// Turn the mouse wheel over the sheet, a notch of `dy` pixels at a time,
/// until `cond` holds. A plain wheel pans the sheet, the way a person
/// brings a low card into view. Resolves whether `cond` came true.
async function wheelUntil(cond, dy, max = 24) {
    for (let i = 0; i < max; i++) {
        if (await A.eval(cond)) return true;
        const p = await A.eval(`(() => { const r = (document.querySelector('.canvas-wrap') ?? document.body).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        await A.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: p.x, y: p.y, deltaX: 0, deltaY: dy, button: 'none' });
        await A.frames(2);
    }
    return !!(await A.eval(cond));
}

/// Ctrl+wheel in the top quarter of the sheet zooms out around that
/// point, a notch at a time, until `cond` holds: the person steps back
/// until the low proof card and the who-can chip at the top both show.
async function zoomOutUntil(cond, max = 12) {
    for (let i = 0; i < max; i++) {
        if (await A.eval(cond)) return true;
        const p = await A.eval(`(() => { const r = (document.querySelector('.canvas-wrap') ?? document.body).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 4 }; })()`);
        await A.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: p.x, y: p.y, deltaX: 0, deltaY: 100, modifiers: 2, button: 'none' });
        await A.frames(2);
    }
    return !!(await A.eval(cond));
}

const proofRow = (id) => `document.querySelector('[data-card-row="card:${id}"]')?.closest('li')`;

/// The layer stack's eye on the proof card's row: show or hide the card.
async function eyeProof(id, hidden) {
    await A.clickEl('.rslot button[title^="layers"]');
    await A.waitFor(`!!(${proofRow(id)})`, { timeout: 10000, label: 'the proof card row in the layer stack' });
    await A.clickQuery(`${proofRow(id)}.querySelector('button[title="show/hide card"]')`);
    await A.waitFor(`!!__lit.doc.cards().find((c) => c.id === ${js(id)})?.hidden === ${hidden}`, {
        timeout: 10000,
        label: hidden ? 'the proof card hidden again' : 'the proof card shown',
    });
    // Close the pop the way it opened.
    await A.clickEl('.rslot button[title^="layers"]');
}

/// Edit the proof's step line through its editor: show the card, enter
/// page edit mode, put the caret right after the last proof letter of the
/// compressed step string (`…AADE| $.`), run `edit`, leave, hide the card.
async function editStep(id, edit) {
    await eyeProof(id, false);
    // The card sits low on the sheet, below the first screen at a width
    // fit: zoom out until it and the who-can chip both show.
    const card = `document.querySelector('.card[data-card-id="${id}"]')`;
    const chip = `document.querySelector('.pagewho')`;
    await A.waitFor(`!!(${card})`, { timeout: 10000, label: 'the shown proof card on the sheet' });
    await zoomOutUntil(`${inView(card)} && ${inView(chip)}`);
    // Tab after a pointer press is page edit mode: every card shows its
    // editor, the proof card's too.
    await A.key('Tab');
    // The step line is the one that ends in the compressed proof. An
    // editor can stand taller than the face it replaced: zoom out more,
    // or wheel down, until the line is on screen.
    const step = `[...document.querySelectorAll('.card[data-card-id="${id}"] .cm-line')].find((l) => /[A-Z]+ \\$\\.$/.test(l.textContent))`;
    await A.waitFor(`!!(${step})`, { timeout: 10000, label: 'the step line in the proof card editor' });
    if (!(await zoomOutUntil(inView(step), 4)) && !(await wheelUntil(inView(step), 150)))
        throw new Error(`the step line never came into view ${await where()}`);
    await clickText(step);
    await A.waitFor(`!!document.activeElement?.closest('.card[data-card-id="${id}"]')`, { timeout: 10000, label: 'the caret in the proof card' });
    // To the end of the step line, then back over ` $.`.
    await A.key('End');
    for (let i = 0; i < 3; i++) await A.key('ArrowLeft');
    await edit();
    // Esc leaves the card, the next leaves page edit mode; a third
    // finds nothing left to close.
    for (let i = 0; i < 3; i++) await A.key('Escape');
    await A.waitFor(`!document.querySelector('.card[data-card-id="${id}"] .cm-editor')`, { timeout: 10000, label: 'the proof card back in reading view' });
    await eyeProof(id, true);
    // Back up to the top of the sheet, where the who-can chip sits.
    if (!(await wheelUntil(inView(`document.querySelector('.pagewho')`), -150))) throw new Error(`the who-can chip never came into view ${await where()}`);
}

/// Break (`A` after `…AADE`) or mend (take it back out) the step line by
/// typing. If the typing path fails, that is a FAIL; the same one-byte
/// edit then goes in through the page data, so one run still tests the
/// gate itself.
async function stepEdit(id, mode) {
    try {
        await editStep(id, mode === 'break' ? () => A.typeKeys('A') : () => A.key('Backspace'));
    } catch (e) {
        check(`typing ${mode === 'break' ? 'breaks' : 'mends'} the step line`, false, `${e instanceof Error ? e.message : e} ${await where()}`);
        await shot(`${mode}-path`);
        for (let i = 0; i < 3; i++) await A.key('Escape');
        if (await A.eval(`!!document.querySelector('.rslot.open')`)) await A.clickEl('.rslot.open button[title^="layers"]').catch(() => {});
        await A.eval(`(() => {
            const d = __lit.doc, c = d.cards().find((x) => x.id === ${js(id)});
            const at = c.text.indexOf(${js(mode === 'break' ? 'AADE $.' : 'AADEA $.')});
            if (at >= 0) d.spliceCard(c.id, at + 4, ${mode === 'break' ? 0 : 1}, ${js(mode === 'break' ? 'A' : '')});
            d.setCardHidden(c.id, true);
            d.dirty();
            __lit.syncCards();
        })()`);
        const chip = inView(`document.querySelector('.pagewho')`);
        if (!(await zoomOutUntil(chip))) await wheelUntil(chip, -150);
    }
}

try {
    // A desktop window: the ribbon with its layer stack shows on a
    // landscape screen wider than a phone.
    await A.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
    // Count fetches of the proof kernel from the first script on. The dev
    // server loads hundreds of modules, more than the default resource
    // timing buffer keeps, so the count comes from an observer.
    await A.send('Page.addScriptToEvaluateOnNewDocument', {
        source: `window.__kernelFetches = 0; try { performance.setResourceTimingBufferSize(100000); new PerformanceObserver((l) => { for (const e of l.getEntries()) if (/nina-proof-kernel/.test(e.name)) window.__kernelFetches++; }).observe({ type: 'resource', buffered: true }); } catch {}`,
    });
    await A.boot(net.url);
    await A.waitFor(N('.connected'), { timeout: 120000, label: 'linked to the host' });
    await A.eval(N(`.create('prover')`), true);
    await A.waitFor(`!!${N('.person')}`, { timeout: 30000, label: 'a person' });

    // ── a page with no proof lists without the kernel ──
    // Its own try: a miss here is reported, and the gate below still runs.
    try {
        await A.openPage('plain-gate');
        await A.eval(`__lit.doc.addCard(40, 40, 400, 'code', 'fn plain() { 1 }'); __lit.syncCards()`, true);
        const plainLocal = await A.eval('__lit.doc.id');
        await A.waitFor(`!!${N(`.rosterOf(${js(plainLocal)})`)}`, { timeout: 60000, label: 'the plain page gets a roster' });
        await A.eval(N('.setListed(true)'), true);
        await A.waitFor(N('.listed()'), { timeout: 30000, label: 'the plain page lists' });
        // An observer reports a finished fetch a moment later; give it time.
        await elapse(1000, 'resource entries land');
        const kernelLoads = await A.eval(`window.__kernelFetches`);
        check('a page with no proof card lists without loading the proof kernel', kernelLoads === 0, `${kernelLoads} kernel fetches`);
    } catch (e) {
        check('a page with no proof card lists without loading the proof kernel', false, `${e instanceof Error ? e.message : e} ${await where()}`);
    }
    // The keeper takes one name record a second for each link.
    await elapse(1500, 'name record cooldown');

    // ── copy proof-demo to my own pages ──
    await A.openPage('parts/proof-demo', { listed: true, timeout: 120000 });
    const shipped = await A.settle(`window.__lit.proofs.status`, 'verified', { timeout: 20000 });
    check('the shipped proof-demo verifies', shipped === 'verified', `status ${shipped}`);
    // SPC opens the command menu; "copy page" is its detached duplicate.
    // Esc first: no card holds the keys.
    await A.key('Escape');
    await A.key(' ');
    await A.waitFor(`!!document.querySelector('.cmdmenu')`, { timeout: 10000, label: 'the command menu' });
    await A.typeKeys('copy page');
    const top = await A.settle(`document.querySelector('.cmdrow')?.textContent ?? ''`, (t) => t.includes('copy page'), { timeout: 5000 });
    if (!top.includes('copy page')) throw new Error(`the command menu's top row is ${js(top)}, not copy page`);
    check('the command menu offers copy page first', true);
    await A.key('Enter');
    await A.waitFor(`!!__lit.doc && !__lit.doc.id.startsWith('bnd') && /proof-demo-copy/.test(__lit.doc.name() ?? '')`, {
        timeout: 20000,
        label: 'the copy opens',
    });
    const local = await A.eval('__lit.doc.id');
    await A.waitFor(`!!${N(`.rosterOf(${js(local)})`)}`, { timeout: 60000, label: 'the copy gets a roster' });
    const roster = await A.eval(N(`.rosterOf(${js(local)})`));
    const copied = await A.settle(`window.__lit.proofs.status`, 'verified', { timeout: 20000 });
    check('the copy carries the hidden proof and verifies', copied === 'verified', `status ${copied}`);
    const proofId = await A.eval(`__lit.doc.cards().find((c) => c.kind === 'proof')?.id ?? null`);
    if (!proofId) throw new Error('the copy has no proof card');
    const nameRecs = async () => (await A.eval(`(async () => JSON.stringify(await ${N('.names()')}))()`, true).then(JSON.parse)).filter((n) => n.page === roster);

    // ── break one step by typing ──
    await stepEdit(proofId, 'break');
    const broken = await A.eval(`__lit.doc.cards().find((c) => c.id === ${js(proofId)}).text`);
    check('typing changed one letter of the step line', broken.includes('AADEA $.'), js(broken.slice(-60)));
    const verdict = await A.settle(`window.__lit.proofs.status`, 'failed', { timeout: 20000 });
    check('the badge reports the broken proof', verdict === 'failed', `status ${verdict} ${await where()}`);
    await shot('broken');

    // ── the listed toggle refuses ──
    await A.clickEl('.pagewho');
    const box = `document.querySelector('label[title^="list this page under your name"] input[type="checkbox"]')`;
    await A.waitFor(`!!(${box})`, { timeout: 15000, label: 'the listed box in the share sheet' });
    await A.clickQuery(box);
    const refusal = await A.waitForStatus(/not listed: the proof of theorem/, { timeout: 20000 }).catch(() => null);
    check('the refusal names the failing theorem', /not listed: the proof of theorem id1 fails \(artifact hash mismatch/.test(String(refusal)), `${refusal} ${await where()}`);
    await shot('refused');
    check('the box shows the page is not listed', (await A.eval(`${box}.checked`)) === false);
    check('the page is not listed', !(await A.eval(N('.listed()'))));
    await elapse(1500, 'a name record would have landed');
    const none = await nameRecs();
    check('the host holds no name record for the page', none.length === 0, js(none));
    await closeSheet();

    // ── repaired, the same press lists it ──
    await stepEdit(proofId, 'mend');
    const mended = await A.eval(`__lit.doc.cards().find((c) => c.id === ${js(proofId)}).text`);
    check('Backspace put the step line back', mended.includes('AADE $.') && !mended.includes('AADEA'), js(mended.slice(-60)));
    const again = await A.settle(`window.__lit.proofs.status`, 'verified', { timeout: 20000 });
    check('the repaired proof verifies', again === 'verified', `status ${again} ${await where()}`);
    await A.clickEl('.pagewho');
    await A.waitFor(`!!(${box})`, { timeout: 15000, label: 'the listed box again' });
    await A.clickQuery(box);
    await A.waitFor(N('.listed()'), { timeout: 30000, label: 'the repaired page lists' });
    const listedStatus = await A.eval('__lit.status');
    check('the repaired page lists under its owner', /^listed/.test(listedStatus), listedStatus);
    check('the box shows the listing', (await A.eval(`${box}.checked`)) === true);
    const recs = await nameRecs();
    check('the host holds the name record', recs.length === 1, js(recs));
    await shot('listed');
} catch (e) {
    failed++;
    console.log(`  FAIL ${e instanceof Error ? e.message : e}`);
    console.log(`  at: ${await where()}`);
    for (const line of (A.consoleErrors ?? []).slice(-6)) console.log(`  console: ${String(line).slice(0, 300)}`);
    await shot('error');
} finally {
    console.log(`proofgate: ${passed} passed, ${failed} failed`);
    await net.stop();
}
process.exit(failed ? 1 : 0);
