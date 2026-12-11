// Figures in typeset prose (src/figbox.ts): a `#fig("name")` call in a
// prose card lays out a `lit-fig:` hole and the picture `let name`
// binds mounts in it — live, like a pin: the canvas paints the specs,
// a Poke region answers in the text, the hole fits the picture's own
// aspect after one bake, and a name nothing draws shows "no picture".
// r[verify prose.fig]
// r[verify program.livelit.literal.units]: the press writes back `taps = 1`
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LITERATE_BASE
    ? { base: process.env.LITERATE_BASE, close: () => {} }
    : await serve();

let pass = 0,
    fail = 0;
const ok = (cond, label) => {
    if (cond) {
        pass++;
        console.log(`  ok  ${label}`);
    } else {
        fail++;
        console.log(`FAIL  ${label}`);
    }
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const CODE = `struct Fig { taps: int }
impl Draw for Fig {
    fn draw(self) -> [Img] {
        [Img::Poke { on: "pad", at: (0px, 0px), children: [
            Img::Rect { x: 0px, y: 0px, w: 120px, h: 60px, fill: "#336699", stroke: "", stroke_w: 0px },
            Img::Rect { x: 40px, y: 10px, w: 40px, h: 40px, fill: "#ffffff", stroke: "", stroke_w: 0px },
        ] }]
    }
}
impl Respond for Fig {
    fn respond(self, ev: LitEv) -> Fig {
        if ev.kind == Gesture::Down { return Fig { taps: self.taps + 1 } }
        self
    }
}
let fig1 = Fig { taps: 0 }`;

const PROSE = `= Fig test

Words above the figure.

#fig("fig1")

Words below it.

#fig("nothere")`;

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    const name = `fig-${Date.now() % 100000}`;
    await driver.eval(`__lit.agentOp('goto', { page: ${JSON.stringify(name)}, create: true })`, true);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: 'fresh page' });
    await driver.eval(
        `(() => { const d = __lit.doc;
            for (const c of d.cards()) d.deleteCard(c.id);
            d.addCard(48, 48, 520, 'prose', ${JSON.stringify(PROSE)});
            d.addCard(640, 48, 560, 'code', ${JSON.stringify(CODE)});
            d.dirty(); __lit.syncCards(); __lit.kick(); })()`,
    );

    // the holes land; the named one mounts the picture
    const pc = () => driver.eval(`__lit.cards.find((c) => c.kind === 'prose').id`);
    const pid = await pc();
    await driver.waitFor(
        `(__lit.proseBmp[${JSON.stringify(pid)}]?.links ?? []).some((l) => l.dest === 'lit-fig:fig1')`,
        { timeout: 60000, label: 'lit-fig link in the bake' },
    );
    await driver.waitFor(`(__lit.figPins ?? new Map()).has(${JSON.stringify(pid)} + ':fig1')`, {
        timeout: 60000,
        label: 'fig pin mounted',
    });
    await driver.waitFor(`document.querySelector('.figpin[data-scene="fig1"] canvas')`, {
        timeout: 30000,
        label: 'fig canvas',
    });
    await sleep(1200);

    // aspect-fit: the measure-back settles the hole at the picture's
    // own aspect (the specs' bounds, pad included — 72/132 here)
    await driver.waitFor(
        `(__lit.figHt[${JSON.stringify(pid)}]?.fig1 ?? 0) > 0`,
        { timeout: 30000, label: 'fig measure fed back' },
    );
    const ar = await driver.eval(`(() => { const p = (__lit.figPins ?? new Map()).get(${JSON.stringify(pid)} + ':fig1'); return p ? p.h / p.w : -1; })()`);
    await driver.waitFor(
        `(() => { const l = (__lit.proseBmp[${JSON.stringify(pid)}]?.links ?? []).find((l) => l.dest === 'lit-fig:fig1');
            return l && Math.abs(l.h / l.w - ${ar}) < 0.05; })()`,
        { timeout: 30000, label: 'hole aspect-fits the picture' },
    ).catch(() => {});
    const fit = await driver.eval(
        `(() => { const l = (__lit.proseBmp[${JSON.stringify(pid)}]?.links ?? []).find((l) => l.dest === 'lit-fig:fig1');
            return l ? l.h / l.w : -1; })()`,
    );
    ok(Math.abs(fit - ar) < 0.05, `the hole fits the picture's aspect (${fit} vs ${ar})`);

    // the canvas paints the specs — with the hole fit, its centre is
    // the white inner rect, off-centre the blue ground. Fills go
    // through the theme's display transform (dark theme inverts), so
    // assert structure not literals: centre neutral+opaque, edge blue.
    const px = await driver
        .eval(`(() => {
            const cnv = document.querySelector('.figpin[data-scene="fig1"] canvas');
            const d = cnv.getContext('2d').getImageData(Math.floor(cnv.width / 2), Math.floor(cnv.height / 2), 1, 1).data;
            return JSON.stringify([d[0], d[1], d[2], d[3]]);
        })()`)
        .then(JSON.parse);
    ok(px && px[3] > 200 && Math.abs(px[0] - px[1]) < 40 && Math.abs(px[1] - px[2]) < 40, `the figure paints inside the prose (${px})`);
    const edge = await driver
        .eval(`(() => {
            const cnv = document.querySelector('.figpin[data-scene="fig1"] canvas');
            const d = cnv.getContext('2d').getImageData(Math.floor(cnv.width * 0.1), Math.floor(cnv.height / 2), 1, 1).data;
            return JSON.stringify([d[0], d[1], d[2], d[3]]);
        })()`)
        .then(JSON.parse);
    ok(edge && edge[2] > edge[0] + 40, `the figure's own rects, at its own scale (${edge})`);

    // live: a Poke region inside the prose answers, and the respond
    // writes back into the `let` like a pin press does
    await driver.waitFor(`document.querySelector('.figpin[data-scene="fig1"] .vizpoke[title="pad"]')`, {
        timeout: 30000,
        label: 'poke region in the fig',
    });
    await driver.clickEl('.figpin[data-scene="fig1"] .vizpoke[title="pad"]');
    await driver
        .waitFor(`/taps = 1/.test((__lit.cards.find((c) => c.kind === 'code') ?? { text: '' }).text)`, {
            timeout: 30000,
            label: 'the press wrote back',
        })
        .catch(() => {});
    const code = await driver.eval(`(__lit.cards.find((c) => c.kind === 'code') ?? { text: '' }).text`);
    ok(/taps = 1/.test(code), `a Poke region answers inside the typeset text (${code.match(/taps = \d/)?.[0]})`);

    // a name nothing binds shows the placeholder, not silence
    await driver.waitFor(`document.querySelector('.figpin[data-scene="nothere"] .figmiss')`, {
        timeout: 30000,
        label: 'missing-figure placeholder',
    });
    ok(true, 'an unbound name shows "no picture"');
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
} finally {
    await driver.close();
    closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
