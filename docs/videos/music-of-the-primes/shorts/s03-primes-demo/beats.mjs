// Short 03 — 🎬/music-of-the-primes/demo (contract 428f5b13).
// Shared beats for the two cuts: the portrait short
// (s03-primes-demo, 1080x1920) and the landscape demo
// (s03-primes-demo-wide, 1920x1080). One shoot, two cuts.
//
// The film needs write access on @moose/prime-piano, so the live
// session recovers as @moose first (self recover with the escrowed
// keycard — the episode runner passes it through MOOSE_TICKET; the
// session is legitimately moose's own second device).
//
// fresh:false on the piano page: it belongs to @moose and t.page would
// clear its cards otherwise.

export const PIANO = '@moose/prime-piano';
export const STAGE = 'film-s03-stage';

/// a real, trusted click through live.js /mouse — capability asks
/// (readgrant) refuse synthetic clicks (`e.isTrusted`).
const click = async (t, x, y) => {
    for (const type of ['mousePressed', 'mouseReleased'])
        await fetch(`${t.base}/mouse`, { method: 'POST', body: JSON.stringify({ type, x, y }) });
};

/// answer every pending consent: Allow on a .readask, not-now on a
/// friend toast. Asks need real clicks; toasts take any click. Also
/// hide the keycard nudge (.famjoin) the filmstyle doesn't cover.
export const consents = async (t) => {
    for (let i = 0; i < 6; i++) {
        const r = await t.eval(`const b=[...document.querySelectorAll('.readask button')][0];
            if (!b) return null; const r=b.getBoundingClientRect();
            return [r.left+r.width/2, r.top+r.height/2]`);
        if (!r) break;
        await click(t, ...r);
        await new Promise((r2) => setTimeout(r2, 400));
    }
    await t.eval(`for (const b of [...document.querySelectorAll('button')])
        if (b.textContent.trim() === 'not now') b.click();
        const s = document.getElementById('filmstyle');
        if (s && !/famjoin/.test(s.textContent)) s.textContent += '.famjoin{display:none!important}';
        return true`);
};

/// the piano stage in game coords (960x720, y up).
const SL = { x: 60, w: 740, y: 315, n: 30 };
const KEY_Y = 515; // keys span 380..650
const keyX = (i) => 60 + i * 76 + 37;
const railY = (gamma) => 80 + (gamma / 105) * 580;

/// queue mouse events on the stage: a drag on the slider row from zero
/// `from` to `to` over `dur` ms, run inside t.live so the strums film.
export const dragSlider = (t, from, to, dur) =>
    t.eval(`(async () => {
        const q = (k, x, y) => __lit.game.queue({ kind: k, x, y });
        const at = (n) => ${SL.x} + (n / ${SL.n}) * ${SL.w};
        const t0 = performance.now();
        q('mouse_down', at(${from}), ${SL.y});
        while (true) {
            const u = Math.min(1, (performance.now() - t0) / ${dur});
            q('mouse_move', at(${from} + (${to} - ${from}) * u), ${SL.y});
            if (u >= 1) break;
            await new Promise((r) => setTimeout(r, 60));
        }
        q('mouse_up', at(${to}), ${SL.y});
        return true;
    })()`);

/// one tap on the stage at (x, y).
export const tap = (t, x, y, hold = 80) =>
    t.eval(`(async () => {
        const q = (k) => __lit.game.queue({ kind: k, x: ${x}, y: ${y} });
        q('mouse_down'); await new Promise((r) => setTimeout(r, ${hold})); q('mouse_up');
        return true;
    })()`);

export const tapKey = (t, i, hold) => tap(t, keyX(i), KEY_Y, hold);
export const tapZero = (t, gamma, hold) => tap(t, 860, railY(gamma), hold);

const open = async (t, page, { fresh = false } = {}) => {
    await t.page(page, { fresh });
    await t.eval('__lit.kick(); return true');
    await t.settle({ min: 800, quiet: 600, timeout: 60000 });
    await consents(t);
};

const gameUp = async (t) => {
    await t.eval('if (!__lit.game.on()) await __lit.game.start(); return true');
    await t.settle({ min: 600, timeout: 30000 });
};

/// the game floats in its own screen-space window, not in the page's
/// plane — the camera can't frame it. Fullscreen fills the film frame
/// with the stage, letterboxed, which reads great at phone size.
const stageOn = async (t) => {
    await gameUp(t);
    // A cold start compiles the page's game source first — tens of
    // seconds — and our start() can be swallowed by the ambient start
    // already in flight from openPage. `on` flips only when a session
    // is real, so wait for it before asking for fullscreen.
    const t0 = Date.now();
    for (let i = 0; !(await t.eval('return __lit.game.on()')); i++) {
        if (Date.now() - t0 > 90000) throw new Error('game never came on');
        if (i === 15) await t.eval('await __lit.game.start(); return true');
        await new Promise((r) => setTimeout(r, 1000));
    }
    for (let i = 0; i < 24; i++) {
        if (await t.eval('if (!__lit.game.fs()) await __lit.game.fullscreen(); return __lit.game.fs()')) break;
        await new Promise((r) => setTimeout(r, 500));
    }
    if (!(await t.eval('return __lit.game.fs()'))) throw new Error('game stage never went fullscreen');
    await new Promise((r) => setTimeout(r, 700));
};
const stageOff = (t) => t.eval('if (__lit.game.fs()) await __lit.game.fullscreen(); return true');

export const beats = [
    {
        id: 'question',
        card: {
            kind: 'quote',
            text: 'Do the primes hide music?',
            cite: 'a live page, played',
        },
        vo: 'Do the primes hide music?',
    },
    {
        id: 'line',
        label: 'one line, a live answer',
        async film(t, s) {
            await open(t, STAGE, { fresh: !s.staged });
            s.staged = true;
            const id = await t.card(80, 140, 640, '', { hold: 0 });
            s.line = id;
            await t.frameFor(id, '2*3*5*7*11', { margin: 0.14 });
            await t.say('Type one line of Mimas,');
            await t.type(id, '2*3*5*7*11', { cps: 9 });
            await t.say('and the answer lands live beside it.');
            await t.point(id, '2310', { label: 'live', hold: 1.0 });
            await t.unpoint();
            await t.waitVoice();
        },
    },
    {
        id: 'piano',
        label: 'the prime piano',
        async film(t, s) {
            await open(t, PIANO);
            await stageOn(t);
            await t.say('This is the prime piano — every key is one prime’s orbit.');
            const tapThenLive = async (fn, dur) => {
                const lv = t.live(dur);
                await fn();
                await lv;
            };
            await tapThenLive(() => tapKey(t, 0), 1.6); // 2: the loud fundamental
            await tapThenLive(() => tapKey(t, 3), 1.6); // 7: the same series, quiet
            await t.waitVoice();
            // the slider: true zeros strum into the chord
            await dragSlider(t, 0, 0, 300); // settle at 0, off-script
            await t.say('Drag the slider, and true zeros of zeta strum into the chord.');
            const drag = dragSlider(t, 0, 14, 4200); // not awaited: the cast films the drag
            await t.live(4.6);
            await drag;
            await t.waitVoice();
            // one zero on the critical line, tapped alone
            await t.say('Tap a zero on the critical line, and it rings alone.');
            await tapThenLive(() => tapZero(t, 14.134725), 1.8);
            await t.waitVoice();
        },
    },
    {
        id: 'staircase',
        label: 'the staircase counts primes',
        async film(t, s) {
            await t.say('The staircase counts the primes — and the wave on it is the zeros’ own sum.');
            await t.live(3.2);
            await t.waitVoice();
        },
    },
    {
        id: 'formula',
        label: 'the formula typesets',
        async film(t, s) {
            await stageOff(t);
            await open(t, STAGE, { fresh: false });
            const text = `$ psi(x) = x - sum_(|gamma| < T) x^rho / rho - ln 2 pi - 1 / 2 ln(1 - x^(-2)) $`;
            const id = await t.card(80, 520, 700, '', { kind: 'prose', hold: 0 });
            await t.frameFor(id, text, { others: s.line ? [s.line] : [], margin: 0.12 });
            await t.say('Type the formula, and it typesets while you watch.');
            await t.type(id, text, { cps: 16, settleHold: 1.2 });
            await t.say('Weil’s explicit formula — classical math, from 1952.');
            await t.rest(0.8);
            await t.waitVoice();
        },
    },
    {
        id: 'phone',
        label: 'one thumb',
        async film(t, s) {
            await open(t, PIANO);
            await stageOn(t);
            await t.say('The same page, one thumb.');
            const lv = t.live(1.6);
            await tapKey(t, 6); // 13, mid-keyboard
            await lv;
            await t.waitVoice();
            await stageOff(t);
        },
    },
    {
        id: 'honest',
        card: {
            kind: 'quote',
            text: 'The staircase and the tones are classical math — Weil’s explicit formula. The proof in the news is claimed, not yet verified.',
            cite: '@moose/prime-piano · a live Nina page',
        },
        vo: 'The math on this page is classical — and you can play it. The proof in the news is claimed, not yet verified. Play with it — link in the description.',
    },
];
