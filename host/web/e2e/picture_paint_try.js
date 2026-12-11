/** Card pictures (the paint papercuts). (1) A faded `Img::Group`
 *  composites as one layer, so two overlapping children read the same
 *  colour where they overlap as where they do not (no seam). (2) A
 *  pressed interactive picture has the keyboard: a key reaches its
 *  `respond` as `Gesture::Key`. (3) `Img::View` fixes a picture's frame
 *  and clips at its edges, its origin respected; a picture with no view
 *  still fits its content. */
// r[verify page.scene.layer]
// r[verify program.livelit.key]
// r[verify program.picture.view]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LITERATE_BASE
    ? { base: process.env.LITERATE_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const LAYER = `struct Fade { a: float }
impl Draw for Fade {
    fn draw(self) -> [Img] {
        [
            Img::Rect { x: 0px, y: 0px, w: 60px, h: 40px, fill: "#000000", stroke: "", stroke_w: 0px },
            Img::Group { at: (0px, 0px), alpha: self.a, children: [
                Img::Rect { x: 0px, y: 0px, w: 40px, h: 40px, fill: "#ffffff", stroke: "", stroke_w: 0px },
                Img::Rect { x: 20px, y: 0px, w: 40px, h: 40px, fill: "#ffffff", stroke: "", stroke_w: 0px },
            ] },
        ]
    }
}
let fade = Fade { a: 0.5 }`;

const KEYS = `struct Pad { tool: str, taps: int }
impl Draw for Pad {
    fn draw(self) -> [Img] {
        [Img::Poke { on: "pad", at: (0px, 0px), children: [
            Img::Rect { x: 0px, y: 0px, w: 120px, h: 60px, fill: "#336699", stroke: "", stroke_w: 0px },
        ] }]
    }
}
impl Respond for Pad {
    fn respond(self, ev: LitEv) -> Pad {
        if ev.kind == Gesture::Key { return Pad { tool: ev.key, taps: self.taps } }
        if ev.kind == Gesture::Down { return Pad { tool: self.tool, taps: self.taps + 1 } }
        self
    }
}
let pad = Pad { tool: "r", taps: 0 }`;

const VIEWS = `struct Win { x0: float }
impl Draw for Win {
    fn draw(self) -> [Img] {
        [Img::View { x: self.x0 * 1px, y: 0px, w: 100px, h: 60px, children: [
            Img::Rect { x: self.x0 * 1px, y: 0px, w: 100px, h: 60px, fill: "#ffffff", stroke: "", stroke_w: 0px },
            Img::Rect { x: self.x0 * 1px + 80px, y: 10px, w: 60px, h: 40px, fill: "#ff0000", stroke: "", stroke_w: 0px },
        ] }]
    }
}
struct Fit { n: int }
impl Draw for Fit {
    fn draw(self) -> [Img] {
        [
            Img::Rect { x: 0px, y: 0px, w: 100px, h: 60px, fill: "#ffffff", stroke: "", stroke_w: 0px },
            Img::Rect { x: 80px, y: 10px, w: 60px, h: 40px, fill: "#ff0000", stroke: "", stroke_w: 0px },
        ]
    }
}
let win = Win { x0: 0.0 }
let moved = Win { x0: 50.0 }
let fit = Fit { n: 0 }`;

const letLine = (n) => `(__lit.cards.find((c) => c.text.includes('let ${n} =')) ?? { text: '' }).text.match(/let ${n} = [^\\n]*/)?.[0] ?? ''`;

/** The pixel of pinned picture `name` at spec point (x, y), as [r, g, b]. */
const pinPixel = (name, x, y) =>
    driver.eval(`(() => {
        const pin = __lit.vizPinned.find((p) => p.name === ${JSON.stringify(name)});
        const el = [...document.querySelectorAll('.vizpin')].find((e) => e.querySelector('.vizpinhead span')?.textContent === ${JSON.stringify(name)});
        const cnv = el?.querySelector('.vizbody canvas');
        if (!pin || !cnv) return 'null';
        const k = cnv.width / pin.w;
        const px = Math.round((${x} - pin.vx) * k), py = Math.round((${y} - pin.vy) * k);
        const d = cnv.getContext('2d').getImageData(px, py, 1, 1).data;
        return JSON.stringify([d[0], d[1], d[2]]);
    })()`).then(JSON.parse);

async function page(src) {
    const name = `pic-${Date.now() % 100000}`;
    await driver.eval(`__lit.agentOp('goto', { page: ${JSON.stringify(name)}, create: true })`, true);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: 'fresh page' });
    await driver.eval(`(() => { const d = __lit.doc; for (const c of d.cards()) d.deleteCard(c.id); d.addCard(48, 48, 640, 'code', ${JSON.stringify(src)}); d.dirty(); __lit.syncCards(); __lit.kick(); })()`);
}

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });

    // (1) a faded group in a card picture is one layer
    await page(LAYER);
    await driver.waitFor(`(__lit.vizPinned ?? []).some((p) => p.name === 'fade')`, { timeout: 60000, label: 'fade pinned' });
    await sleep(800);
    const single = await pinPixel('fade', 10, 20);
    const overlap = await pinPixel('fade', 30, 20);
    console.log(`fade single ${single} overlap ${overlap}`);
    ok(single && single[0] > 100 && single[0] < 160, `a faded child reads half grey (${single})`);
    ok(single && overlap && Math.abs(single[0] - overlap[0]) <= 3, `the overlap reads the same, no seam (${single} / ${overlap})`);

    // (2) a pressed picture hears keys
    await page(KEYS);
    await driver.waitFor(`document.querySelector('.vizpoke[title="pad"]')`, { timeout: 60000, label: 'pad region' });
    await sleep(500);
    await driver.clickEl('.vizpoke[title="pad"]');
    await driver.waitFor(`/taps\\s*[:=]\\s*1\\b/.test(${letLine('pad')})`, { timeout: 30000, label: 'the press wrote back' }).catch(() => {});
    ok(/taps\s*[:=]\s*1\b/.test(await driver.eval(letLine('pad'))), `the press reached respond (${await driver.eval(letLine('pad'))})`);
    ok((await driver.eval('__lit.vizFocus')) === 'pad', 'the pressed picture has the keyboard');
    await driver.waitFor(`document.querySelector('.vizpoke[title="pad"]')`, { timeout: 30000, label: 'pad region back' });
    await sleep(500);
    await driver.key('c');
    await driver.waitFor(`/tool\\s*[:=]\\s*"c"/.test(${letLine('pad')})`, { timeout: 30000, label: 'the key wrote back' }).catch(() => {});
    const afterKey = await driver.eval(letLine('pad'));
    ok(/tool\s*[:=]\s*"c",\s*taps\s*[:=]\s*1\b/.test(afterKey), `the key reached respond as Gesture::Key ("${afterKey}")`);
    await driver.eval(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))`);
    ok((await driver.eval('__lit.vizFocus')) === null, 'a press outside the picture takes the keyboard back');

    // (3) a view fixes the frame and clips; no view fits the content
    await page(VIEWS);
    await driver.waitFor(`['win', 'moved', 'fit'].every((n) => (__lit.vizPinned ?? []).some((p) => p.name === n))`, { timeout: 60000, label: 'views pinned' });
    await sleep(800);
    const pin = (n) => driver.eval(`JSON.stringify((({ vx, vy, w, h }) => ({ vx, vy, w, h }))(__lit.vizPinned.find((p) => p.name === ${JSON.stringify(n)})))`).then(JSON.parse);
    const win = await pin('win'), moved = await pin('moved'), fit = await pin('fit');
    console.log(`frames win ${JSON.stringify(win)} moved ${JSON.stringify(moved)} fit ${JSON.stringify(fit)}`);
    ok(win.vx === 0 && win.vy === 0 && win.w === 100 && win.h === 60, 'a view is the picture\'s frame, exactly');
    ok(moved.vx === 50 && moved.w === 100, 'the view\'s origin is respected');
    ok(fit.w > 140, `with no view the picture still fits its content (${fit.w})`);
    const red = await pinPixel('win', 90, 30);
    const white = await pinPixel('win', 40, 30);
    ok(red && red[0] > 200 && red[1] < 60, `the shape inside the view draws (${red})`);
    ok(white && white[0] > 200 && white[1] > 200, `the view's own backdrop draws (${white})`);
    const movedRed = await pinPixel('moved', 135, 30);
    ok(movedRed && movedRed[0] > 200 && movedRed[1] < 60, `a moved view shows what lies in it (${movedRed})`);
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
} finally {
    await driver.close();
    closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
