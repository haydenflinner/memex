// Slides, print and phone flows, driven the way a person drives them.
//
// 1. The keynote deck (`essays/medium-is-the-message`) opens from the
//    shelf as seven slides; its figures sit under their own cards.
// 2. Present (the Desk bar button, F5) steps with → ← Home End and the
//    digit keys; n shows the slide's speaker notes; Esc gives the chrome
//    back. The HUD reads on a white page and nothing covers it.
// 3. Stage ↔ speaker sync: every move posts on the `nina-present`
//    channel and lands in the page's `slides.sync` meta; a phone's
//    next / goto / set_cam command moves the stage.
// 4. Slide 7 portal: a click on `CamMode::Pres` in the slide's code card
//    lists the variants; World3D rewrites the literal, flips the stage
//    camera and redraws the stage figure, and the deck's checks still
//    pass.
// 5. The speaker console (`?mode=speaker`): current title, notes, next
//    slide, Next/Prev, camera buttons.
// 6. Print: print media hides the HUD and the chrome.
// 7. Phone 390×844: Present fits, the HUD stays on screen, the Lounge
//    pill is not buried, the Desk menu is not clipped.
//
// Run: LIT_BASE=http://127.0.0.1:PORT/ node e2e/flows_slides_print_mobile.js
// r[verify app.present.second]
import { startApp, ev, sleep, reporter, realErrors, clickDesk, clickMode, shot, MOBILE } from './flows_lib.js';

const R = reporter('flows_slides_print_mobile');
const DECK = ['medium-is-the-message', 'slides-kit', 'pga3-kit', 'img'];

const hud = (d) => ev(d, `(() => { const h = document.querySelector('.presenthud'); return h ? { count: h.querySelector('.phcount')?.textContent.trim(), title: h.querySelector('.phtitle')?.textContent.trim(), active: h.querySelector('.phpill.active')?.textContent.trim(), notes: h.querySelector('.phnotes')?.textContent ?? null } : null; })()`);
const waitCount = (d, n, total = 7) => d.waitFor(`document.querySelector('.presenthud .phcount')?.textContent.trim() === '${n} / ${total}'`, { timeout: 6000, label: `slide ${n}` });

/// Every element matching `sel` that has a box: its rect, and whether a
/// probe at its centre lands on it (pointer-events: none ones are probed
/// with their pointer events switched on for the probe).
const hits = (d, sel) =>
    ev(
        d,
        `(() => [...document.querySelectorAll(${JSON.stringify(sel)})].filter((e) => e.getClientRects().length).map((e) => {
            const r = e.getBoundingClientRect();
            const pe = e.style.pointerEvents; e.style.pointerEvents = 'auto';
            const chain = []; for (let p = e.parentElement; p; p = p.parentElement) if (getComputedStyle(p).pointerEvents === 'none') { chain.push([p, p.style.pointerEvents]); p.style.pointerEvents = 'auto'; }
            const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
            for (const [p, v] of chain) p.style.pointerEvents = v; e.style.pointerEvents = pe;
            return { text: e.textContent.trim().slice(0, 30), l: r.left, t: r.top, r: r.right, b: r.bottom, on: !!top && (top === e || e.contains(top)), top: top ? (top.className?.baseVal ?? top.className) + '' : null };
        }))()`,
    );
const inView = (r, w, h) => r.l >= -0.5 && r.t >= -0.5 && r.r <= w + 0.5 && r.b <= h + 0.5;

/// Luminance contrast of an element's text against what is painted behind it,
/// read from a screenshot of its box.
async function inkContrast(d, sel) {
    const box = await ev(d, `(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; })()`);
    if (!box || box.width < 2) return null;
    const s = await d.send('Page.captureScreenshot', { format: 'png', clip: { ...box, scale: 1 } });
    return ev(
        d,
        `(async () => {
            const img = new Image(); img.src = 'data:image/png;base64,${s.data}'; await img.decode();
            const c = new OffscreenCanvas(img.width, img.height); const g = c.getContext('2d'); g.drawImage(img, 0, 0);
            const px = g.getImageData(0, 0, img.width, img.height).data;
            const lum = (r, gg, b) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(gg) + 0.0722 * f(b); };
            let lo = 1, hi = 0;
            for (let i = 0; i < px.length; i += 4) { const L = lum(px[i], px[i + 1], px[i + 2]); if (L < lo) lo = L; if (L > hi) hi = L; }
            return (hi + 0.05) / (lo + 0.05);
        })()`,
    );
}

/// The slide 7 code card and the screen box of its inline stage figure.
const slide7 = (d) =>
    ev(
        d,
        `(() => {
            const c = __lit.cards.find((x) => x.kind === 'code' && x.text.includes('let cam = CamMode::'));
            if (!c) return null;
            const el = document.querySelector('.card[data-card-id="' + c.id + '"]');
            const r = el?.getBoundingClientRect();
            return { id: c.id, text: c.text, box: r ? { l: r.left, t: r.top, w: r.width, h: r.height } : null };
        })()`,
    );

/// Scroll the canvas with the mouse wheel until a card's top sits near
/// the top of the window, the way a reader scrolls down a page.
async function revealCard(d, id, at = 140) {
    for (let i = 0; i < 40; i++) {
        const top = await ev(d, `document.querySelector('.card[data-card-id="${id}"]')?.getBoundingClientRect().top ?? null`);
        if (top == null) return false;
        const dy = top - at;
        if (Math.abs(dy) < 40) return true;
        await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 700, y: 500, deltaX: 0, deltaY: Math.max(-700, Math.min(700, dy)) });
        await d.frames(2);
    }
    return false;
}

async function figureShot(d, id) {
    await revealCard(d, id);
    await d.frames(3);
    const b = await ev(d, `(() => { const r = document.querySelector('.card[data-card-id="${id}"]').getBoundingClientRect(); return { x: Math.max(0, r.left), y: Math.max(0, r.top), width: Math.min(r.width, innerWidth - Math.max(0, r.left)), height: Math.max(40, Math.min(r.height, innerHeight - Math.max(0, r.top))) }; })()`);
    const s = await d.send('Page.captureScreenshot', { format: 'png', clip: { ...b, scale: 0.5 } });
    return s.data;
}

// =====================================================================
// Desktop: the deck, present mode, sync, the slide 7 portal
// =====================================================================
{
    const app = await startApp({ bundle: DECK });
    const d = app.d;
    try {
        R.section('deck');
        const name = await ev(d, `__lit.pages.map((p) => p.name).find((n) => n.endsWith('/medium-is-the-message')) ?? null`);
        R.ok('the keynote deck is on the shelf', !!name, name);
        await d.openPage(name, { timeout: 60000 });
        await d.waitFor(`__lit.cards.some((c) => c.kind === 'code' && c.text.includes('CamMode::Pres'))`, { timeout: 30000, label: 'deck cards' });
        const shape = await ev(d, `({ notes: __lit.cards.filter((c) => c.kind === 'notes').length, notesInProse: __lit.cards.filter((c) => c.kind === 'prose' && c.text.includes('\`\`\`notes')).length })`);
        R.ok('each ```notes block is its own speaker-notes card', shape.notes === 7 && shape.notesInProse === 0, shape);
        await d.waitFor(`__lit.checks?.().total > 0 || document.querySelectorAll('.card .ckmark, .card .chk-ok, .checkok').length > 0`, { timeout: 30000, label: 'checks ran' }).catch(() => {});
        await d.waitFor(`!!document.querySelector('.deskbar [aria-label=Present]')`, { timeout: 15000, label: 'Present button' });
        R.ok('the Desk bar offers Present for the deck', true);
        // Figures from `show_*` fns sit under their own cards, not stacked
        // at the page origin over the title.
        const title = await ev(d, `(() => { const c = __lit.cards.find((x) => x.kind === 'prose' && x.text.includes('How We May Think')); const r = document.querySelector('.card[data-card-id="' + c.id + '"]').getBoundingClientRect(); const pts = [[0.5, 0.3], [0.25, 0.5], [0.5, 0.8]].map(([fx, fy]) => document.elementFromPoint(r.left + r.width * fx, r.top + r.height * fy)); return pts.map((t) => !!t?.closest('.card[data-card-id="' + c.id + '"]')); })()`);
        R.ok('no figure is drawn over the title card', title.every(Boolean), title);

        R.section('present');
        await d.clickQuery(`document.querySelector('.deskbar [aria-label=Present]')`);
        await waitCount(d, 1);
        let h = await hud(d);
        R.ok('Present opens slide 1 of 7 with its title', h.title === 'The Medium Is the Message', h);
        R.ok('the chrome hides while presenting', !(await ev(d, `(() => { const b = document.querySelector('.deskbar'); return !!b && b.getClientRects().length > 0 && getComputedStyle(b).visibility !== 'hidden'; })()`)));
        const cover = await hits(d, '.presenthud .phcount, .presenthud .phtitle, .presenthud .phpill, .presenthud .phclock');
        R.ok('nothing covers the HUD (count, title, camera pills, clock)', cover.length >= 6 && cover.every((c) => c.on), cover.filter((c) => !c.on));
        const st = await hits(d, '.status');
        R.ok('the status line sits above the HUD, not on it', st.every((x) => x.b <= Math.min(...cover.map((c) => c.t)) + 1), st);
        R.ok('the feedback and help chips stay off the stage', !(await ev(d, `[...document.querySelectorAll('.fbchip')].some((e) => e.getClientRects().length)`)));
        const cr = await inkContrast(d, '.presenthud .phcount');
        R.ok('the slide count reads on a white page (contrast ≥ 4.5)', cr >= 4.5, cr);
        await d.key('n');
        await d.waitFor(`!!document.querySelector('.presenthud .phnotes')`, { timeout: 3000, label: 'notes' });
        h = await hud(d);
        R.ok("n shows slide 1's speaker notes", /Open slow/.test(h.notes ?? ''), h.notes);
        // a hidden card fades out over 0.25s; wait for the fade, then read
        const notesSel = `__lit.cards.filter((c) => c.kind === 'notes').map((c) => document.querySelector('.card[data-card-id="' + c.id + '"]')).filter((e) => e && e.getClientRects().length)`;
        await d.waitFor(`${notesSel}.every((e) => +getComputedStyle(e).opacity < 0.05 || getComputedStyle(e).visibility === 'hidden')`, { timeout: 3000, label: 'notes cards faded' }).catch(() => {});
        const shownNotes = await ev(d, `${notesSel}.filter((e) => +getComputedStyle(e).opacity >= 0.05 && getComputedStyle(e).visibility !== 'hidden').map((e) => ({ cls: e.className, op: getComputedStyle(e).opacity }))`);
        R.ok('speaker-notes cards stay off the stage', shownNotes.length === 0, shownNotes);
        await d.key('ArrowRight');
        await waitCount(d, 2);
        h = await hud(d);
        R.ok('→ steps to slide 2', h.title === 'Static Paper and Dead Apps', h);
        R.ok("the notes follow to slide 2's notes", /Ask the room/.test(h.notes ?? '') && !/Open slow/.test(h.notes ?? ''), h.notes);
        await d.key('n');
        await d.key('ArrowLeft');
        await waitCount(d, 1);
        R.ok('← steps back to slide 1', true);
        await d.key('End');
        await waitCount(d, 7);
        R.ok('End jumps to slide 7', /Slide Engine/.test((await hud(d)).title), (await hud(d)).title);
        await d.key('ArrowRight');
        await d.waitFor(`/end of the deck/.test(__lit.status)`, { timeout: 3000, label: 'end status' });
        R.ok('→ past the last slide says the deck has ended and stays', (await hud(d)).count === '7 / 7');
        await d.key('Home');
        await waitCount(d, 1);
        await d.key('4');
        await waitCount(d, 4);
        R.ok('Home and the digit 4 jump straight to slides 1 and 4', true);
        await d.key('o');
        await d.waitFor(`document.querySelector('.presenthud .phcount')?.textContent.trim() === 'overview'`, { timeout: 3000, label: 'overview' }).catch(async (e) => {
            const st = await ev(d, `JSON.stringify({ present: __lit.present.state(), hud: document.querySelector('.presenthud .phcount')?.textContent.trim() ?? null, focus: document.activeElement?.tagName + '.' + [...(document.activeElement?.classList ?? [])].join('.'), modal: !!document.activeElement?.closest('[aria-modal="true"]') })`).catch(() => '?');
            throw new Error(`${e.message}; ${st}`);
        });
        R.ok('o shows the deck overview', (await hud(d)).active === 'Overview');
        await d.key('Escape');
        await waitCount(d, 4);
        R.ok('Esc from the overview returns to the slide, not out of the talk', true);

        R.section('sync');
        const docId = await ev(d, `__lit.doc.id`);
        // A same-origin about:blank iframe is a second BroadcastChannel
        // context in this tab: it hears the podium and can post as a phone.
        await ev(
            d,
            `(() => {
                const f = document.createElement('iframe'); f.src = 'about:blank'; f.style.display = 'none'; document.body.appendChild(f);
                window.__msgs = []; window.__phone = new f.contentWindow.BroadcastChannel('nina-present');
                window.__phone.onmessage = (e) => window.__msgs.push(e.data);
            })()`,
        );
        const heard = (pred) => d.holds(`window.__msgs.some((m) => ${pred})`, { timeout: 4000 });
        await d.key('ArrowRight');
        await waitCount(d, 5);
        R.ok('a step posts {page, i: 4} on the present channel', await heard(`m.page === ${JSON.stringify(docId)} && m.i === 4`), await ev(d, `JSON.stringify(window.__msgs.slice(-2))`));
        const meta = await ev(d, `(() => { try { return JSON.parse(__lit.doc.page.metaGet('slides.sync')); } catch { return __lit.doc.page.metaGet('slides.sync'); } })()`);
        R.ok("the step lands in the page's slides.sync meta (the phone's CRDT path)", meta && meta.slideIdx === 4 && meta.active === true, meta);
        const phone = (cmd) => ev(d, `window.__phone.postMessage({ page: ${JSON.stringify(docId)}, cmd: { sender: 'phone-e2e', ts: Date.now(), ...${JSON.stringify(cmd)} } })`);
        await phone({ action: 'prev' });
        await waitCount(d, 4);
        R.ok("the phone's Prev moves the stage back", true);
        await phone({ action: 'goto', slideIdx: 6 });
        await waitCount(d, 7);
        R.ok("the phone's goto 7 jumps the stage", true);
        await phone({ action: 'set_cam', camMode: 'world3d' });
        await d.waitFor(`document.querySelector('.presenthud .phpill.active')?.textContent.trim() === 'World3D'`, { timeout: 3000, label: 'world3d pill' });
        R.ok("the phone's CamMode::World3D flips the stage camera", true);
        R.ok('the stage echoes the camera on the channel', await heard(`m.camMode === 'world3d'`));
        await d.clickQuery(`[...document.querySelectorAll('.presenthud .phpill')].find((b) => b.textContent.trim() === 'Pres')`);
        await d.waitFor(`document.querySelector('.presenthud .phpill.active')?.textContent.trim() === 'Pres'`, { timeout: 3000, label: 'pres pill' });
        R.ok('the HUD Pres pill flips it back', await heard(`m.camMode === 'pres'`));
        await d.key('Escape');
        await d.waitFor(`!document.querySelector('.presenthud')`, { timeout: 4000, label: 'left present' });
        R.ok('Esc leaves the talk and posts i: -1', await heard(`m.i === -1`));
        R.ok('the chrome comes back after the talk', await ev(d, `!!document.querySelector('.deskbar [aria-label=Present]')?.getClientRects().length`));

        R.section('slide 7 portal');
        await clickMode(d, 'edit');
        let s7 = await slide7(d);
        const base = await ev(d, `(() => { const r = __lit.report ?? {}; const rs = r.results ?? []; return { n: rs.length, compileError: r.compileError ?? null, fails: rs.filter((x) => !x.ok).map((x) => (x.src ?? x.name) + ': ' + (x.message ?? '')) }; })()`);
        R.ok("every check on the deck passes before the flip", base.n >= 10 && !base.compileError && base.fails.length === 0, base);
        R.ok('slide 7 carries the live `let cam = CamMode::Pres;` line', !!s7 && /let cam = CamMode::Pres;/.test(s7.text), s7?.text?.slice(0, 120));
        R.ok('the wheel scrolls the page down to slide 7', await revealCard(d, s7.id));
        const before = await figureShot(d, s7.id);
        await d.waitFor(`[...document.querySelectorAll('.card[data-card-id="${s7.id}"] .cm-enum-token')].some((t) => /CamMode::Pres|^Pres$/.test(t.textContent.trim()))`, { timeout: 20000, label: 'enum token on CamMode::Pres' }).catch(() => {});
        const tok = await ev(d, `[...document.querySelectorAll('.card[data-card-id="${s7.id}"] .cm-enum-token')].map((t) => t.textContent.trim())`);
        R.ok('CamMode::Pres is marked as a pickable enum literal', tok.some((t) => /Pres/.test(t)), tok);
        if (tok.some((t) => /Pres/.test(t))) {
            await d.clickQuery(`[...document.querySelectorAll('.card[data-card-id="${s7.id}"] .cm-enum-token')].find((t) => /Pres/.test(t.textContent))`);
            await d.waitFor(`!!document.querySelector('.cm-enumdrop')`, { timeout: 4000, label: 'enum dropdown' });
            const items = await ev(d, `[...document.querySelectorAll('.cm-enumdrop .cm-enumdrop-item')].map((b) => b.textContent.trim())`);
            R.ok('the dropdown lists Pres, World3D and Overview', ['Pres', 'World3D', 'Overview'].every((v) => items.some((t) => t.includes(v))), items);
            await d.clickQuery(`[...document.querySelectorAll('.cm-enumdrop .cm-enumdrop-item')].find((b) => /World3D/.test(b.textContent))`);
            await d.waitFor(`/let cam = CamMode::World3D;/.test(__lit.cards.find((c) => c.id === ${JSON.stringify(s7.id)})?.text ?? '')`, { timeout: 4000, label: 'literal rewritten' });
            R.ok('the pick rewrites the line to CamMode::World3D', true);
            await d.key('Escape');
            await d.clickQuery(`document.querySelector('.deskbar [aria-label=Present]')`);
            await waitCount(d, 1);
            R.ok('the stage opens in World3D after the pick', (await hud(d)).active === 'World3D', await hud(d));
            await d.key('Escape');
            await d.waitFor(`!document.querySelector('.presenthud')`, { timeout: 4000, label: 'left present' });
            await sleep(1500);
            const after = await figureShot(d, s7.id);
            R.ok('the stage figure under the card redraws in 3D', before !== after);
            await d.waitFor(`(() => { const r = __lit.report; return !!r && !__lit.reportStale && (r.results ?? []).some((x) => /keynote_stage\.cam/.test(x.src ?? x.name ?? '')); })()`, { timeout: 20000, label: 'checks re-ran' }).catch(() => {});
            const rep = await ev(d, `(() => { const r = __lit.report ?? {}; const rs = r.results ?? []; return { n: rs.length, compileError: r.compileError ?? null, fails: rs.filter((x) => !x.ok).map((x) => (x.src ?? x.name) + ': ' + (x.message ?? '')) }; })()`);
            R.ok("the deck's checks still pass after the flip", rep.n >= 10 && !rep.compileError && rep.fails.length === 0, rep);
        }
        R.ok('no console errors on the desktop pass', realErrors(d.consoleErrors).length === 0, realErrors(d.consoleErrors).slice(0, 3));
        R.ok('no uncaught exceptions on the desktop pass', d.uncaughtExceptions.length === 0, d.uncaughtExceptions.slice(0, 2).map((e) => e.desc.slice(0, 160)));

        R.section('print');
        await d.send('Emulation.setEmulatedMedia', { media: 'print', features: [{ name: 'prefers-color-scheme', value: 'light' }] });
        await d.frames(2);
        const pr = await ev(d, `({ deskbar: (() => { const b = document.querySelector('.deskbar'); return !!b && b.getClientRects().length > 0 && getComputedStyle(b).display !== 'none'; })(), title: !!document.querySelector('.card .proseimg, .card .prosebake, .card svg') })`);
        R.ok('print media hides the Desk bar and keeps the slides', !pr.deskbar && pr.title, pr);
        await d.send('Emulation.setEmulatedMedia', { media: '', features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    } catch (e) {
        R.ok('desktop pass ran to the end', false, String(e?.stack ?? e).slice(0, 600));
        console.log('  shot:', await shot(d, 'slides-desktop-fail').catch(() => ''));
    } finally {
        await app.close();
    }
}

// =====================================================================
// Speaker console (`?mode=speaker`)
// =====================================================================
{
    const app = await startApp({ bundle: DECK, hash: '?mode=speaker' });
    const d = app.d;
    try {
        R.section('speaker console');
        const name = await ev(d, `__lit.pages.map((p) => p.name).find((n) => n.endsWith('/medium-is-the-message')) ?? null`);
        await d.openPage(name, { timeout: 60000 });
        await d.waitFor(`document.querySelector('.presenter .prcount')?.textContent.trim() === '1 / 7'`, { timeout: 20000, label: 'console on slide 1' });
        const con = () => ev(d, `(() => { const p = document.querySelector('.presenter'); return { count: p.querySelector('.prcount')?.textContent.trim(), title: p.querySelector('.prhead .prtitle')?.textContent.trim(), next: p.querySelector('.prnxt .prcard-title')?.textContent.trim(), notes: p.querySelector('.prnotes')?.textContent, cam: p.querySelector('.prcam')?.textContent.trim() }; })()`);
        let c = await con();
        R.ok('the console shows slide 1 and previews slide 2', c.title === 'The Medium Is the Message' && c.next === 'Static Paper and Dead Apps', c);
        R.ok("the console shows slide 1's speaker notes", /Open slow/.test(c.notes ?? ''), c.notes?.slice(0, 80));
        await ev(d, `(() => { const f = document.createElement('iframe'); f.src = 'about:blank'; f.style.display = 'none'; document.body.appendChild(f); window.__msgs = []; window.__stage = new f.contentWindow.BroadcastChannel('nina-present'); window.__stage.onmessage = (e) => window.__msgs.push(e.data); })()`);
        await d.clickQuery(`document.querySelector('.presenter .prnav-next')`);
        await d.waitFor(`document.querySelector('.presenter .prcount')?.textContent.trim() === '2 / 7'`, { timeout: 4000, label: 'console slide 2' });
        c = await con();
        R.ok('Next → moves the console to slide 2 with its notes', /Ask the room/.test(c.notes ?? ''), c);
        R.ok('Next → sends the stage a next command', await d.holds(`window.__msgs.some((m) => m.cmd?.action === 'next' && m.cmd.slideIdx === 1)`, { timeout: 3000 }));
        await d.clickQuery(`[...document.querySelectorAll('.presenter .prcam-btn')].find((b) => b.textContent.includes('World3D'))`);
        await d.waitFor(`document.querySelector('.presenter .prcam-btn.active')?.textContent.includes('World3D')`, { timeout: 3000, label: 'console world3d' });
        R.ok('CamMode::World3D on the console sends set_cam', await d.holds(`window.__msgs.some((m) => m.cmd?.action === 'set_cam' && m.cmd.camMode === 'world3d')`, { timeout: 3000 }));
        // the stage answers: a podium post moves the console
        const docId = await ev(d, `__lit.doc.id`);
        await ev(d, `window.__stage.postMessage({ page: ${JSON.stringify(docId)}, i: 5, step: 0, overview: false, camMode: 'pres', t0: Date.now() })`);
        await d.waitFor(`document.querySelector('.presenter .prcount')?.textContent.trim() === '6 / 7'`, { timeout: 4000, label: 'console follows the stage' });
        R.ok('a stage move lands on the console (slide 6)', true);
        const ctl = await hits(d, '.presenter .prnav-btn, .presenter .prcam-btn, .presenter .prmini');
        R.ok('every console control is reachable', ctl.length >= 6 && ctl.every((x) => x.on), ctl.filter((x) => !x.on));
        R.ok('no console errors on the console pass', realErrors(d.consoleErrors).length === 0, realErrors(d.consoleErrors).slice(0, 3));
    } catch (e) {
        R.ok('speaker pass ran to the end', false, String(e?.stack ?? e).slice(0, 600));
        console.log('  shot:', await shot(d, 'slides-speaker-fail').catch(() => ''));
    } finally {
        await app.close();
    }
}

// =====================================================================
// Phone 390×844
// =====================================================================
{
    const app = await startApp({ vp: MOBILE, bundle: DECK });
    const d = app.d;
    const W = MOBILE.width;
    const H = MOBILE.height;
    try {
        R.section('phone');
        const name = await ev(d, `__lit.pages.map((p) => p.name).find((n) => n.endsWith('/medium-is-the-message')) ?? null`);
        await d.openPage(name, { timeout: 60000 });
        await d.frames(4);
        // Desk menu: opens inside the window, every item reachable.
        await d.clickQuery(`document.querySelector('[data-testid=mobile-desk-trigger]')`);
        await d.waitFor(`!!document.querySelector('.db-desk-pop')`, { timeout: 4000, label: 'desk menu' });
        const pop = await hits(d, '.db-desk-pop');
        const items = await hits(d, '.db-desk-pop [role=menuitemradio]');
        R.ok('the Desk menu opens inside the window', pop.length === 1 && inView(pop[0], W, H), pop[0]);
        R.ok('every Desk menu item is on screen and reachable', items.length === 4 && items.every((i) => i.on && inView(i, W, H)), items.filter((i) => !i.on || !inView(i, W, H)));
        await d.key('Escape');
        await d.waitFor(`!document.querySelector('.db-desk-pop')`, { timeout: 3000, label: 'desk menu closed' });

        // Lounge: the hangout pill is on top, not under the phone reader.
        await clickDesk(d, 'lounge');
        await d.waitFor(`!!document.querySelector('[data-testid=lounge-pill]')`, { timeout: 8000, label: 'lounge pill' });
        await d.frames(3);
        const lb = await hits(d, '[data-testid=lounge-pill] .lg-btn');
        R.ok('the Lounge pill is on screen with every button reachable', lb.length >= 2 && lb.every((b) => b.on && inView(b, W, H)), lb.filter((b) => !b.on || !inView(b, W, H)));
        const reader = await hits(d, '.phonereaderbtn, .phonemenu, .prscrim');
        const pill = (await hits(d, '[data-testid=lounge-pill]'))[0];
        const overlap = reader.filter((r) => pill && r.l < pill.r && r.r > pill.l && r.t < pill.b && r.b > pill.t);
        R.ok('the phone reader does not sit on the Lounge pill', overlap.length === 0, overlap);
        await clickDesk(d, 'document');

        // Present on the phone.
        await d.waitFor(`!!document.querySelector('.deskbar [aria-label=Present]')?.getClientRects().length`, { timeout: 8000, label: 'phone Present' }).catch(() => {});
        const presBtn = await hits(d, '.deskbar [aria-label=Present]');
        R.ok('Present is on screen and reachable on the phone', presBtn.length === 1 && presBtn[0].on && inView(presBtn[0], W, H), presBtn);
        if (presBtn.length) {
            await d.clickQuery(`document.querySelector('.deskbar [aria-label=Present]')`);
            await waitCount(d, 1);
            const hb = await hits(d, '.presenthud .phcount, .presenthud .phpill, .presenthud .phclock');
            R.ok('the phone HUD keeps the count, step and camera pills and clock on screen', hb.length >= 8 && hb.every((x) => inView(x, W, H)), hb.filter((x) => !inView(x, W, H)));
            R.ok('the phone slide count stays on one line', await ev(d, `(() => { const e = document.querySelector('.presenthud .phcount'); return e.getClientRects().length === 1 && e.getBoundingClientRect().height < 30; })()`));
            const st = await hits(d, '.status');
            const hudTop = Math.min(...hb.map((x) => x.t));
            R.ok('the status line sits above the HUD, not on it', st.every((x) => x.b <= hudTop + 1), { st, hudTop });
            R.ok('the phone HUD controls are reachable', hb.every((x) => x.on), hb.filter((x) => !x.on));
            await d.clickQuery(`document.querySelector('.presenthud [aria-label="Next slide"]')`);
            await waitCount(d, 2);
            R.ok('the HUD Next pill steps without a keyboard', true);
            await d.clickQuery(`document.querySelector('.presenthud [aria-label="Previous slide"]')`);
            await waitCount(d, 1);
            R.ok('the HUD Previous pill steps back', true);
            R.ok('Previous is disabled on slide 1', await ev(d, `document.querySelector('.presenthud [aria-label="Previous slide"]').disabled`));
            await d.key('Escape');
            await d.waitFor(`!document.querySelector('.presenthud')`, { timeout: 4000, label: 'phone left present' });
        }
        R.ok('the page does not scroll sideways on the phone', (await ev(d, `document.documentElement.scrollWidth - innerWidth`)) <= 1);
        R.ok('no console errors on the phone pass', realErrors(d.consoleErrors).length === 0, realErrors(d.consoleErrors).slice(0, 3));
    } catch (e) {
        R.ok('phone pass ran to the end', false, String(e?.stack ?? e).slice(0, 600));
        console.log('  shot:', await shot(d, 'slides-phone-fail').catch(() => ''));
    } finally {
        await app.close();
    }
}

process.exit(R.finish());
