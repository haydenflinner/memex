// Phone + sheet slide-rule probe for 🧮/slide-rule and
// 📱/toys-in-the-column (app.phone.flow.face).
//
// The probe builds the slide rule on a fresh page the session owns.
// It does not visit @thumb/slide-rule: a stranger's visit runs the
// page but the livelit face cannot resolve the img kit (the
// Img-scope hole, market improvement 1ee4361a), so a visit could
// never see the face whatever the column does.
//
// Leg A (390x844, touch, phone flow): the rule face mounts inline in
// its code card inside the column, and a touch drag on the C strip
// rewrites the `let` at the column's scale.
//
// Leg B (1024x900, the sheet): the pin floats beside its `let`; a
// mouse drag on the C strip and one on the hairline both land, and
// the read is 2x3 — "C 3.00 over D 6.00".
//
// Drags press a `.vizpoke` region (its `title` is the region's `on`
// name) and move by picturePx * k client px, where k is the pin's
// displayed scale — the pin's declared frame has margins the face
// itself does not (575x230 vs the 460x216 frame), so the probe reads
// the body's own size instead of hard-coding the picture.
//
//   node e2e/phone_sliderule_try.js
//
// LIT_PROBE_BASE overrides the app URL (default the dev server).
// LIT_SHOTS=<dir> keeps the screenshots (tmpdir otherwise).
// r[verify app.phone.flow.face]
import { Driver } from './drive.js';
import { mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '../../..');
const SRC = readFileSync(join(root, 'bots/society/thumb/slide-rule.lina'), 'utf8');
const BASE = process.env.LIT_PROBE_BASE ?? 'http://localhost:5173/';
const SHOTS = process.env.LIT_SHOTS ?? join(tmpdir(), 'phone-sliderule');
mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ok = true;
const check = (n, c, det = '') => {
    console.log(`  ${c ? 'ok' : 'FAIL'} ${n}${c ? '' : ` — ${det}`}`);
    if (!c) ok = false;
};
const info = (n, v) => console.log(`  info ${n}: ${v}`);

const L = 400; // one decade of scale, picture px
const OX = 30; // D's 1, picture px from the frame's left
const lg = (v) => Math.log(v) / Math.LN10;

const shot = async (d, name) => {
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    const out = join(SHOTS, `${name}.png`);
    writeFileSync(out, Buffer.from(s.data, 'base64'));
    console.log(`    shot: ${out}`);
};
const pinSel = `(() => {
    const el = document.querySelector('.cardpin[data-scene="rule"] .vizbody')
        ?? [...document.querySelectorAll('.vizpin')]
            .find((e) => e.querySelector('.vizpinhead span')?.textContent === 'rule')
            ?.querySelector('.vizbody')
        ?? document.querySelector('[data-scene="rule"] .vizbody');
    return el;
})()`;
const pinRect = async (d) =>
    await d.eval(
        `(() => {
            const el = ${pinSel};
            if (!el) return null;
            const r = el.getBoundingClientRect();
            const flow = !!document.querySelector('.cards.phoneflow');
            const col = document.querySelector('.cards');
            const colR = col ? col.getBoundingClientRect() : null;
            const card = el.closest('.card');
            const face = !!card?.classList.contains('flowface');
            return { left: r.left, top: r.top, w: r.width, h: r.height,
                     pw: parseFloat(el.style.width) || 0, ph: parseFloat(el.style.height) || 0,
                     flow, face, inCol: colR ? r.left >= colR.left - 1 && r.right <= colR.right + 1 : null,
                     onScreen: r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth };
        })()`,
        true,
    );
// The client box of a named poke region plus the pin's displayed
// scale k (client px per picture px) from the body's own style size.
const pokeBox = async (d, on) =>
    await d.eval(
        `(() => {
            const pin = ${pinSel};
            if (!pin) return null;
            const poke = pin.querySelector('.vizpoke[title="${on}"]');
            if (!poke) return null;
            const r = poke.getBoundingClientRect();
            const pw = parseFloat(pin.style.width) || 0;
            return { left: r.left, top: r.top, w: r.width, h: r.height,
                     k: pw ? r.width === 0 ? 0 : pin.getBoundingClientRect().width / pw : 0 };
        })()`,
        true,
    );
const cardText = async (d) =>
    (await d.eval(`(__lit.cards.find((c) => c.kind === 'code' && c.text.includes('let rule')) ?? {}).text ?? ''`, true)) ?? '';
// On the sheet the pin floats on the plane — scrollIntoView can't
// reach it, only the camera can. The pin element unmounts and remounts
// while the flow→sheet transition settles, so center until the body's
// rect is really inside the viewport (or give up after a few tries).
const centerPin = async (d, label) => {
    for (let i = 0; i < 10; i++) {
        const on = await d.eval(
            `(() => { const el = ${pinSel}; if (!el) return null;
                      const r = el.getBoundingClientRect();
                      __lit.centerOn(...__lit.s2p(r.left + r.width / 2, r.top + r.height / 2));
                      return true; })()`,
            true,
        );
        await sleep(800);
        if (on) {
            const inside = await d.eval(
                `(() => { const el = ${pinSel}; if (!el) return false;
                          const r = el.getBoundingClientRect();
                          return r.width > 0 && r.top > -40 && r.bottom < innerHeight + 40 &&
                                 r.left > -40 && r.right < innerWidth + 40; })()`,
                true,
            );
            if (inside) return true;
        }
    }
    check(`${label}: pin centered in the viewport`, false, 'pin never settled on-screen');
    return false;
};
const ruleState = async (d) => {
    const txt = await cardText(d);
    const line = txt.split('\n').find((l) => l.includes('let rule')) ?? '';
    const m = /rule\s*=\s*Rule\s*\{\s*off\s*=\s*([-\d.]+),\s*cur\s*=\s*([-\d.]+)/.exec(line);
    return { off: m ? Number(m[1]) : undefined, cur: m ? Number(m[2]) : undefined, line };
};
// A fresh page the session owns, the slide rule as its one card, then
// wait for the live pass to pin the face. The devwasm live pass is
// slow, so the pin wait is generous.
const makeRule = async (d, label) => {
    const name = `flowface-e2e-${Date.now() % 1000000}`;
    await d.openPage(name, { timeout: 60000 });
    await d.eval(
        `(() => { const id = __lit.doc.addCard(40, 40, 500, 'code', ${JSON.stringify(SRC)});
                  __lit.doc.dirty(); __lit.syncCards(); return id; })()`,
        true,
    );
    let pin = null;
    for (let i = 0; i < 90 && !(pin && pin.w > 0); i++) {
        pin = await pinRect(d);
        if (!(pin && pin.w > 0)) await sleep(1000);
    }
    info(`${label} pin`, JSON.stringify(pin));
    return pin;
};
const touch = (d, type, pts) => d.send('Input.dispatchTouchEvent', { type, touchPoints: pts });
// Drag inside a named poke region by `picDx` picture px: press the
// region at `fx`/`fy` fractions of its box, move to fx + picDx*k.
// Touch for the phone leg, pointer dispatch for the sheet: a drag's
// preview re-renders the pin under the pointer, so CDP hit-testing
// loses the region mid-gesture — every event goes to the element that
// was pressed, the way drag_try.js scripts it.
const pokeDrag = async (d, on, picDx, mode, label) => {
    const b = await pokeBox(d, on);
    if (!b || !b.k) {
        check(`${label}: poke region '${on}' found`, false, JSON.stringify(b));
        return;
    }
    const steps = 6;
    const x0 = b.left + b.w * 0.6;
    const y0 = b.top + b.h * 0.5;
    const x1 = x0 + picDx * b.k;
    const top = await d.eval(
        `(() => { const e = document.elementFromPoint(${x0}, ${y0});
                  return e ? e.tagName + '.' + e.className + ' title=' + (e.title ?? '') + ' poke=' + (e.closest('.vizpoke')?.title ?? 'none') : 'none'; })()`,
        true,
    );
    console.log(`    ${label}: press (${x0.toFixed(0)},${y0.toFixed(0)}) topmost = ${top}`);
    if (mode === 'touch') {
        await touch(d, 'touchStart', [{ x: x0, y: y0, id: 1 }]);
        for (let i = 1; i <= steps; i++) {
            await touch(d, 'touchMove', [{ x: x0 + ((x1 - x0) * i) / steps, y: y0, id: 1 }]);
            await sleep(350); // the respond pump sends one event in flight
        }
        await touch(d, 'touchEnd', []);
    } else {
        const sent = await d.eval(
            `(async () => {
                const pin = ${pinSel};
                const h = pin?.querySelector('.vizpoke[title="${on}"]');
                if (!h) return 'no region';
                const r = h.getBoundingClientRect();
                const pw = parseFloat(pin.style.width) || 0;
                const k = pw ? pin.getBoundingClientRect().width / pw : 1;
                const x0 = r.x + r.width * 0.6, y0 = r.y + r.height * 0.5;
                const fire = (t, x, y) => h.dispatchEvent(new PointerEvent(t, {
                    bubbles: true, cancelable: true, pointerId: 7, isPrimary: true,
                    button: 0, buttons: t === 'pointerup' ? 0 : 1, clientX: x, clientY: y }));
                fire('pointerdown', x0, y0);
                for (let i = 1; i <= ${steps}; i++) {
                    await new Promise((res) => setTimeout(res, 60));
                    fire('pointermove', x0 + ${picDx} * k * i / ${steps}, y0);
                }
                await new Promise((res) => setTimeout(res, 80));
                fire('pointerup', x0 + ${picDx} * k, y0);
                return 'sent';
            })()`,
            true,
        );
        if (sent !== 'sent') console.log(`    ${label}: dispatch: ${sent}`);
    }
    await sleep(1500); // the 'up' + splice + live pass
    console.log(`    ${label}: '${on}' +${picDx.toFixed(1)} picture px (k=${b.k.toFixed(3)})`);
};

const d = await Driver.launch({ headless: true });
try {
    // ---- Leg A: the phone ------------------------------------------
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await d.send('Emulation.setUserAgentOverride', {
        userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1',
    });
    await d.boot(BASE);
    await sleep(1500);
    const phonePin = await makeRule(d, 'phone');
    const faceInColumn = !!(phonePin && phonePin.flow && phonePin.face && phonePin.inCol && phonePin.w > 0 && phonePin.h > 0 && phonePin.onScreen);
    check('the rule face rides the phone column', faceInColumn, JSON.stringify(phonePin));
    // r[verify app.phone.flow.face.caption] the face's let-name over its
    // picture floors at 12 CSS px on screen at the column's scale.
    if (faceInColumn) {
        const capPx = await d.eval(
            `(() => { const el = ${pinSel}.querySelector('.cardpinhead'); if (!el) return 0;
                let z = 1; for (let n = el; n && n.nodeType === 1; n = n.parentElement) z *= parseFloat(getComputedStyle(n).zoom) || 1;
                return parseFloat(getComputedStyle(el).fontSize) * z; })()`,
        );
        check('the face caption reads >= 12px', capPx >= 12, `caption on-screen ${capPx}px`);
    }
    await shot(d, 'phone-sliderule-open');

    // A drag on the column's face must reach the toy at the column's
    // scale: pull the C strip so C's 1 covers D's 2 — lg(2)*L = 120.4
    // picture px — then read the rewritten `let` in the card text.
    if (faceInColumn) {
        await d.eval(`(() => { const el = ${pinSel}; el?.scrollIntoView({ block: 'center' }); })()`);
        await sleep(600);
        const stripDx = lg(2) * L;
        await pokeDrag(d, 'strip', stripDx, 'touch', 'phone strip drag');
        const st = await ruleState(d);
        check('phone-flow strip drag landed (off ~ 120.4)', st.off !== undefined && Math.abs(st.off - stripDx) < 6, st.line);
        await shot(d, 'phone-sliderule-drag');
    }

    // ---- Leg B: the sheet, drags -----------------------------------
    await d.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    await d.send('Emulation.setUserAgentOverride', { userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36' });
    await d.send('Emulation.clearDeviceMetricsOverride');
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1024, height: 900, deviceScaleFactor: 1, mobile: false });
    // Leaving the column re-floats the pin beside its `let`.
    let pin = null;
    for (let i = 0; i < 30; i++) {
        pin = await pinRect(d);
        if (pin && !pin.flow && pin.w > 0) break;
        await sleep(1000);
    }
    check('the rule pin floats on the sheet', !!(pin && !pin.flow && pin.w > 0), JSON.stringify(pin));
    await shot(d, 'sheet-sliderule-open');

    if (pin && pin.w > 0) {
        // The flip already proved the pin re-floats. The drags below
        // run on a fresh page — leg A's gesture state (a held pen, a
        // spent pointer id) must not leak into the press.
        const sheetPin = await makeRule(d, 'sheet-fresh');
        check('fresh sheet pin mounts', !!(sheetPin && sheetPin.w > 0), JSON.stringify(sheetPin));
        await centerPin(d, 'sheet');

        // 1) drag the C strip so C's 1 covers D's 2.
        const stripDx = lg(2) * L;
        await pokeDrag(d, 'strip', stripDx, 'mouse', 'strip drag');
        let st = await ruleState(d);
        check('strip drag landed (off ~ lg(2)*L = 120.4)', st.off !== undefined && Math.abs(st.off - stripDx) < 6, st.line);

        // 2) drag the hairline to C's 3: cur = off + lg(3)*L.
        // The strip's rewrite re-ran the live pass and re-placed the
        // pin — center again so the press lands on the face.
        await centerPin(d, 'hairline');
        // hx = OX + cur: the hairline's picture-x is OX beyond `cur`,
        // so the 2x3 read wants cur = off + lg(3)*L (= lg(6)*L on D).
        const curTo = (st.off ?? stripDx) + lg(3) * L;
        await pokeDrag(d, 'cursor', curTo - 0, 'mouse', 'hairline drag');
        st = await ruleState(d);
        check('hairline drag landed (cur ~ off+lg(3)*L = 311.2)', st.cur !== undefined && Math.abs(st.cur - curTo) < 8, st.line);
        await shot(d, 'sheet-sliderule-2x3');

        // 3) the 2x3 read: D under the hairline reads 6, C reads 3.
        if (st.off !== undefined && st.cur !== undefined) {
            const dRead = Math.exp((st.cur / L) * Math.LN10);
            const cRead = Math.exp(((st.cur - st.off) / L) * Math.LN10);
            check('the 2x3 read: C ~3.00 over D ~6.00', Math.abs(cRead - 3) < 0.06 && Math.abs(dRead - 6) < 0.08,
                `C ${cRead.toFixed(2)} over D ${dRead.toFixed(2)}`);
        }
        await shot(d, 'sheet-sliderule-read');
    }

    const errs = (d.consoleErrors ?? []).filter((e) => !/favicon|ERR_CONNECTION_REFUSED|127\.0\.0\.1:\d+|__diff\/health/.test(e));
    check('no app console errors', errs.length === 0, errs.slice(0, 3).join(' | '));
} finally {
    await d.close();
}
process.exit(ok ? 0 : 1);
