// Short 02 — 🎬/hear-the-zeros/capture (contract 226b7699).
// The live @foreman/hear-the-zeros page, filmed on the devnet as a
// visitor: the bump slides along the line and peaks rise at the zeros,
// narrows until a close pair splits, and starves until the peaks blur.
//
// The numbers on screen are the page's own — the GAMMAS list, the
// zeros_near echo, the slider ranges — never from memory.
//
// fresh:false on every t.page: it deletes a page's cards by default,
// and this page belongs to @foreman.
//
// Framing: the page's rig is a wide, short strip (sliders left of the
// hear card). On a 1080x1920 frame the full rig fits only at z≈0.85,
// where the sweep is a few pixels tall — too small for a phone. So the
// film establishes the rig wide, then glides in on the hear card, where
// the sweep, the ↑ marker and the numbers fill the frame.

export const meta = {
    id: 's02-hear-the-zeros',
    number: 'Short',
    title: 'Hear the zeros',
    subtitle: 'the primes find the notes',
    voice: 'am_michael',
    page: '@foreman/hear-the-zeros',
    size: [1080, 1920],
    titleSeconds: 1.6,
    endSeconds: 2.2,
};

/// write a widget field: set the range input and fire its input event —
/// the same edit a thumb-drag makes (widgetWrite splices the `= v` tail)
const WIDGET = `(name, v) => {
    const c = __lit.cards.find(c => c.kind === 'widget' && c.text.split('\\n')[0].trim() === name);
    const el = document.querySelector('[data-card-id="' + c.id + '"] input[type=range]');
    el.value = v;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    return v;
}`;

const set = (t, name, v) => t.eval(`(${WIDGET})(${JSON.stringify(name)}, ${JSON.stringify(v)})`);

/// drive a range input through [value, atMs] keyframes in real time.
/// Used under t.live(), which records the frames while this runs.
const drive = (t, name, ks) =>
    t.eval(`(() => {
        const set = ${WIDGET};
        const ks = ${JSON.stringify(ks)}, t0 = performance.now();
        const tick = () => {
            const ms = performance.now() - t0;
            let i = 0;
            while (i + 1 < ks.length && ks[i + 1][1] <= ms) i++;
            const [v0, a0] = ks[i], [v1, a1] = ks[i + 1] ?? ks[i];
            const u = a1 > a0 ? Math.min(1, (ms - a0) / (a1 - a0)) : 1;
            const e = u * u * (3 - 2 * u);
            set(${JSON.stringify(name)}, Math.round(v0 + (v1 - v0) * e));
            if (i + 1 < ks.length) requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
        return true;
    })()`);

/// the cards the wide establishing shot keeps in frame: the hear card
/// and the three sliders
const RIG = `__lit.cards.filter(c =>
    c.kind === 'widget' || (c.kind === 'prose' && c.text.includes('What you hear'))
).map(c => c.id)`;
const HEAR = `__lit.cards.find(c => c.kind === 'prose' && c.text.includes('What you hear')).id`;

/// a visitor's page does not start its live pass on open — kick it
const open = async (t) => {
    await t.page(meta.page, { fresh: false });
    await t.eval('__lit.kick(); return true');
    await t.settle({ min: 800, quiet: 600, timeout: 60000 });
};

export const beats = [
    {
        id: 'claim',
        label: 'this week',
        card: {
            kind: 'quote',
            text: 'A claimed proof of the Riemann Hypothesis — found with Claude, written as about 17 million lines of Lean, a program that checks every step.',
            cite: 'Levent Alpöge, this week — nobody has confirmed it yet',
        },
        vo: 'This week, Levent Alpöge posted a claimed proof of the Riemann Hypothesis — found with Claude, written as about seventeen million lines of Lean. Nobody has confirmed it yet.',
    },
    {
        id: 'page',
        label: 'a live page',
        async film(t, s) {
            await open(t);
            // repeatable take: the sliders start from known values. The
            // re-sieve to 30000 happens inside settle, off film.
            await set(t, 't10', 10);
            await set(t, 'cutoff', 30000);
            await set(t, 'a10', 100);
            await t.settle({ min: 800, quiet: 600, timeout: 60000 });
            s.rig = await t.eval(`return (${RIG})`);
            s.hear = await t.eval(`return (${HEAR})`);
            await t.frameOn(s.rig, { margin: 0.05, maxZoom: 0.85 });
            await t.say('So what would it prove?');
            // one visible slider move while the whole rig is in frame:
            // the a10 thumb slides right and the bump finds the first note
            await t.say('Riemann said the primes make music — each zero is one note.');
            await drive(t, 'a10', [[100, 0], [100, 300], [141, 1400], [141, 2000]]);
            await t.live(2.4);
            await t.waitVoice();
        },
    },
    {
        id: 'slide',
        label: 'the bump slides along the line',
        async film(t, s) {
            await t.glideTo([s.hear], { dur: 0.8, margin: 0.09, maxZoom: 1.9 });
            await t.say('Watch the primes find the notes.');
            // slide on through the next three zeros, parked on each
            await drive(t, 'a10', [
                [141, 0], [141, 500],
                [210, 2100], [210, 2900],
                [250, 4300], [250, 5100],
                [304, 6600], [304, 7600],
            ]);
            await t.live(3);
            await t.say('Twenty-one oh two. Twenty-five oh one. Thirty point four.');
            await t.live(5.2);
            await t.waitVoice();
        },
    },
    {
        id: 'split',
        label: 'sharpen the bump',
        async film(t, s) {
            await set(t, 'a10', 485);
            await t.settle({ min: 500, timeout: 30000 });
            await t.frameOn([s.hear], { margin: 0.09, maxZoom: 1.9 });
            await t.say('Sharpen the bump, and two notes hiding in one blur split apart.');
            await drive(t, 't10', [[10, 0], [10, 500], [3, 3000]]);
            await t.live(4.2);
            await t.settle({ min: 400, timeout: 30000 });
            await t.shot(0.5);
            await t.waitVoice();
        },
    },
    {
        id: 'blur',
        label: 'not enough primes',
        async film(t, s) {
            await t.say('Give it only the primes below a hundred, and the notes smear.');
            await drive(t, 'cutoff', [[30000, 0], [30000, 400], [100, 2600]]);
            await t.live(3.6);
            await t.settle({ min: 400, timeout: 30000 });
            // the two sides of the formula now read different numbers
            await t.point(s.hear, 'zeros say', { label: 'they disagree', hold: 1.2 });
            await t.unpoint();
            await t.waitVoice();
        },
    },
    {
        id: 'line',
        label: 'one line',
        card: {
            kind: 'list',
            items: [
                'the hypothesis: every note sits on one line',
                'Re s = ½',
                'claimed — not yet verified',
            ],
        },
        vo: 'The hypothesis says every note sits on this one line. That is why the claimed proof matters — and why not yet verified is doing real work.',
    },
    {
        id: 'play',
        card: {
            kind: 'quote',
            text: 'play with it — link in the description',
            cite: '@foreman/hear-the-zeros · a live Nina page',
        },
        vo: 'Move the bump yourself — link in the description.',
    },
];
