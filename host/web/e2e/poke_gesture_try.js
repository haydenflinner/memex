// A press-pull on an Img::Poke whose respond() writes state on `down`
// keeps delivering the pointer's moves and its release. The `down`
// splice re-renders the poke layer and remounts the pressed node;
// Chrome drops the detached node's pointer capture without an event,
// and the gesture used to die there — every drag resolving as a tap at
// the press point, the responder's pen left live (a dangling gesture).
// Driven with real CDP mouse input: the synthetic `dispatchEvent` path
// never saw the bug (it reaches a detached node's own listeners).
//
//   node e2e/poke_gesture_try.js
//
// r[verify program.livelit.gesture.live]
import { readFileSync } from 'node:fs';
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

// One toy: `down` lifts the pen (a state write that re-renders the
// picture and remounts the poke layer), `drag` counts the moves that
// still arrive, `up` drops the pen. `let pen`'s text is the record.
const SRC = `use "img";

struct Pen { down: bool, n: int }

impl Draw for Pen {
    fn draw(self) -> [Img] {
        [Img::Poke { on = "pad", at = (0.0px, 0.0px), children = [
            rect(0.0px, 0.0px, 160.0px, 100.0px, if self.down { "#ffe9a8" } else { "#dfe8ff" }, "#445566", 1.5px),
            ctext(80.0px, 56.0px, f"{self.n}", 22.0px, "#334455"),
        ] }]
    }
}

impl Respond for Pen {
    fn respond(self, ev: LitEv) -> Pen {
        if ev.kind == Gesture::Down { return Pen { down = true, n = self.n }; }
        if ev.kind == Gesture::Drag { return Pen { down = true, n = self.n + 1 }; }
        if ev.kind == Gesture::Up { return Pen { down = false, n = self.n }; }
        self
    }
}

let pen = Pen { down = false, n = 0 };
`;
const PEN = `(__lit.cards.find((c) => c.text.includes('let pen')) ?? { text: '' }).text.match(/let pen = [^\\n]*/)?.[0] ?? ''`;
const penText = (d) => d.eval(PEN, true);
const quiesce = (d) => d.waitFor(`(__lit.evalClient.rpc?.pending?.size ?? 0) === 0`, { timeout: 120000, label: 'eval calls drained' });

const d = await Driver.launch();
try {
    const ev = (e) => d.eval(e, true);
    // The plane pans by transform, not scroll — `scrollIntoView` can't
    // reach a poke region below the fold (the geoboard's source is
    // ~470 lines, its picture mounts far down the card), and CDP drops
    // presses at off-viewport coords. `s2p` an element's centre,
    // `centerOn` it, then measure its rect in the settled view.
    const elRect = (sel) =>
        ev(`(() => { const r = document.querySelector(${JSON.stringify(sel)})?.getBoundingClientRect(); return r ? [r.x, r.y, r.width, r.height] : null; })()`);
    const centerEl = async (sel) => {
        const plane = await ev(`(() => { const el = document.querySelector(${JSON.stringify(sel)});
            if (!el) return null;
            const r = el.getBoundingClientRect();
            const cr = document.querySelector('canvas').getBoundingClientRect();
            return __lit.s2p(r.x + r.width / 2 - cr.x, r.y + r.height / 2 - cr.y); })()`);
        if (!plane) return null;
        await ev(`__lit.centerOn(${plane[0]}, ${plane[1]})`, true);
        await d.frames(2);
        return elRect(sel);
    };
    await d.boot(BASE);
    lap('booted');

    await d.openPage('poke-gesture');
    await ev(`(() => {
        __lit.doc.addCard(60, 60, 360, 'code', ${JSON.stringify(SRC)});
        __lit.doc.dirty();
        __lit.syncCards();
        return true;
    })()`);
    await d.waitForIdle({ timeout: 60000 }).catch(() => {});
    await d.waitFor(`document.querySelector('.vizpoke[title="pad"]')`, { timeout: 120000, label: 'pad region mounted' });
    check('the pen toy mounts a pad region', true);
    check('the pen starts idle', (await penText(d)) === 'let pen = Pen { down = false, n = 0 };', await penText(d));

    // A real pointer drag across the pad: down writes state (remount),
    // moves must still reach `drag`, the release must reach `up`.
    // DIAG: record every pointer event the window sees during the drag.
    await ev(`(() => { window.__evs = [];
        for (const t of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'lostpointercapture'])
            window.addEventListener(t, (e) => __evs.push([t, e.pointerId, Math.round(e.clientX), Math.round(e.clientY), e.target.className ?? e.target.tagName]), true);
        return true; })()`);
    const rect = await centerEl('.vizpoke[title="pad"]');
    check('the pad is in view', !!rect);
    const [rx, ry, rw, rh] = rect ?? [0, 0, 0, 0];
    const cx = rx + rw / 2, cy = ry + rh / 2;
    await d.mouse('mousePressed', cx, cy);
    await d.waitFor(`/${'let pen = Pen \\{ down = true'}/.test(${PEN})`, { timeout: 120000, label: 'down spliced (pen lifted)' }).catch(() => {});
    check('the press wrote state', /down = true/.test(await penText(d)), await penText(d));
    for (let i = 1; i <= 5; i++) {
        await d.mouse('mouseMoved', cx + i * 14, cy + (i % 2 ? -10 : 10));
        await new Promise((r) => setTimeout(r, 60));
    }
    // mid-gesture the pen is still down and moves are landing
    await d.waitFor(`/let pen = Pen \\{ down = true, n = [1-9]/.test(${PEN})`, { timeout: 120000, label: 'drag events arrived' }).catch(() => {});
    const mid = await penText(d);
    const nMid = Number(mid.match(/n = (\d+)/)?.[1] ?? 0);
    console.log('  evs:', JSON.stringify(await ev('window.__evs')));
    console.log('  status:', JSON.stringify(await ev('__lit.status')));
    check('moves after the re-render still reach drag', /down = true/.test(mid) && nMid >= 1, mid);
    await d.mouse('mouseReleased', cx + 70, cy);
    await d.waitFor(`/let pen = Pen \\{ down = false, n = [1-9]/.test(${PEN})`, { timeout: 120000, label: 'release reached respond' }).catch(() => {});
    const end = await penText(d);
    check('the release lifted the pen — no dangling gesture', /down = false/.test(end) && /n = [1-9]/.test(end), end);
    lap('drag done');

    // A second press starts a fresh gesture (the freed pointer id).
    await quiesce(d).catch(() => {});
    const rect2 = await centerEl('.vizpoke[title="pad"]');
    check('the pad region re-mounted', !!rect2);
    if (rect2) {
        await d.mouse('mousePressed', rect2[0] + rect2[2] / 2, rect2[1] + rect2[3] / 2);
        await d.waitFor(`/${'let pen = Pen \\{ down = true'}/.test(${PEN})`, { timeout: 120000, label: 'second press writes' }).catch(() => {});
        check('a second press starts a new gesture', /down = true/.test(await penText(d)), await penText(d));
        await d.mouse('mouseReleased', rect2[0] + rect2[2] / 2, rect2[1] + rect2[3] / 2);
        await d.waitFor(`/${'let pen = Pen \\{ down = false'}/.test(${PEN})`, { timeout: 120000, label: 'second release lands' }).catch(() => {});
        check('the second release still lands', /down = false/.test(await penText(d)), await penText(d));
    }

    // The contract's toy: geoboard. A band starts on one pin and the
    // pull ends on another — only `up` with `on` = the release pin
    // extends it (`respond` reads the region name, not the point), so
    // this gesture needs every fix above: remount-safe delivery AND a
    // hit-tested `on`. `let board`'s text is the record.
    // The society's copy predates `Gesture` (H5): move its string
    // phases to the variants here, as the keeper cleanup will.
    const GEO = readFileSync(new URL('../../../bots/society/georgie/geoboard.lina', import.meta.url), 'utf8')
        .replace(/kind( ?)(==|!=|:|=) "(down|drag|up)"/g, (_m, sp, op, k) => `kind${sp}${op} Gesture::${k[0].toUpperCase()}${k.slice(1)}`);
    const BOARD = `(__lit.cards.find((c) => c.text.includes('let board')) ?? { text: '' }).text.match(/let board = [^\\n]*/)?.[0] ?? ''`;
    const boardText = () => ev(BOARD, true);
    await d.openPage('poke-gesture-geo');
    await ev(`(() => {
        __lit.doc.addCard(40, 40, 760, 'code', ${JSON.stringify(GEO)});
        __lit.doc.dirty();
        __lit.syncCards();
        return true;
    })()`);
    await d.waitForIdle({ timeout: 60000 }).catch(() => {});
    await d.waitFor(`document.querySelector('.vizpoke[title="p60"]')`, { timeout: 120000, label: 'geoboard pins mounted' });
    check('the geoboard mounts its pin regions', true);
    check('the board starts empty', /let board = fresh\(\)/.test(await boardText()), await boardText());

    // Press pin p60, pull four cells right to p64, lift on its pad.
    // Centre the camera on p60 once, then measure both pins in the
    // same view — centring each in turn would stale `from`.
    const r60 = await centerEl('.vizpoke[title="p60"]');
    check('p60 found', !!r60);
    const pinC = async (t) => {
        const r = await elRect(`.vizpoke[title="${t}"]`);
        return r && [r[0] + r[2] / 2, r[1] + r[3] / 2];
    };
    const from = await pinC('p60');
    const to = await pinC('p64');
    check('both pins are hittable', !!from && !!to, JSON.stringify([from, to]));
    if (from && to) {
        await d.mouse('mousePressed', from[0], from[1]);
        await d.waitFor(`/let board = .*wip = \\[\\s*60/.test(${BOARD})`, { timeout: 90000, label: 'down opened the band' }).catch(() => {});
        check('the press opened the band', /wip = \[\s*60\s*\]/.test(await boardText()), await boardText());
        // The `down` splice rewrites `let board` to a ~130-char literal:
        // the card reflows and every pin shifts. `to`, measured
        // pre-press, now misses the board entirely — re-aim at the
        // live p64 before the pull continues (a real finger tracks the
        // pin, not a stale point).
        const to2 = (await centerEl('.vizpoke[title="p64"]')) && (await pinC('p64'));
        for (let i = 1; i <= 6; i++) {
            const tx = to2 ? to2[0] : to[0];
            const ty = to2 ? to2[1] : to[1];
            await d.mouse('mouseMoved', from[0] + ((tx - from[0]) * i) / 6, from[1] + ((ty - from[1]) * i) / 6);
            await new Promise((r) => setTimeout(r, 80));
        }
        const lift = to2 ?? to;
        await d.mouse('mouseReleased', lift[0], lift[1]);
        await d.waitFor(`/let board = .*wip = \\[\\s*60\\s*,\\s*64/.test(${BOARD})`, { timeout: 90000, label: 'up landed on p64' }).catch(() => {});
        const g = await boardText();
        check('the drag stretched the band pin to pin', /wip = \[\s*60\s*,\s*64\s*\]/.test(g), g);
        check('no dangling pen after the lift', /live = false/.test(g), g);
    }

    // `/__diff/health` 502s when the e2e's vite proxies for a diffuser
    // that isn't running here — same filter as corpus_open_try.lina.
    const errs = d.consoleErrors.filter((e) => !/favicon|127\.0\.0\.1:7347|__diff\/health|\/src\/bundle\.ts/i.test(e));
    check('no console errors', !errs.length, errs.slice(0, 2).join(' | '));
} finally {
    await d.close();
    closeVite();
}
process.exitCode = ok ? 0 : 1;
