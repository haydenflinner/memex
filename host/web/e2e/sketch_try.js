// Sketch boxes in a prose card (src/sketchbox.ts): a stroke inside the box
// lands on the box's layer, follows the box when text is put in above it,
// the corner grip writes the new height, and the memo print shows the
// ink as darkly drew it (the layer's own pixels, cut from an isolated
// readback). Deleting the `#sketch` line hides the layer.
// r[verify prose.sketch] r[verify prose.sketch.resize] r[verify prose.sketch.print]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const json = async (body) => JSON.parse(await ev(`(async () => JSON.stringify(await (async () => { ${body} })()))()`));
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
try {
    await d.boot(BASE);
    await json(`
        await __lit.openPage("sketch-e2e"); await new Promise(r => setTimeout(r, 1500));
        for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        __lit.doc.addCard(300, 200, 500, "prose", "= Sketch\\n\\nA paragraph above the box.\\n\\n#sketch(\\"s1\\", height: 120pt)\\n\\nText below.");
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        await new Promise(r => setTimeout(r, 4000));
        const p = __lit.pan; __lit.setView(p[0], p[1], 1.0); __lit.centerOn(550, 330);
        await new Promise(r => setTimeout(r, 800));
        return 1`);
    // the box's middle-left, in screen px
    const box = await json(`const c = __lit.cards[0]; const l = __lit.proseBmp[c.id].links.find(l => l.dest === "lit-sketch:s1");
        const r = document.querySelector(".card.prose").getBoundingClientRect(), z = __lit.zoom;
        return { a: [r.left + (l.x + 40) * z, r.top + (l.y + 40) * z], l }`);
    check('the box is laid out', box.l && box.l.h === 120, JSON.stringify(box));
    await ev(`__lit.tool = "draw"`);
    const [x0, y0] = box.a;
    await d.stroke(Array.from({ length: 21 }, (_, i) => [x0 + i * 15, y0 + (i % 5) * 10]));
    await wait(1500);
    const ink = await json(`__lit.tool = "cursor"; return __lit.doc.strokes().map(s => [s.layer, s.points[0][0], s.points[0][1]])`);
    check('the stroke is on the box layer', ink.length === 1 && ink[0][0].startsWith('sketch:') && ink[0][0].endsWith(':s1'), JSON.stringify(ink));
    check('stored relative to the box', ink.length === 1 && Math.abs(ink[0][1] - 40) < 2 && Math.abs(ink[0][2] - 40) < 2, JSON.stringify(ink));
    const moved = await json(`const c = __lit.cards[0];
        __lit.doc.spliceCard(c.id, 10, 0, "A new paragraph put in above the box, long enough to wrap onto a second line of the card.\\n\\n");
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); await new Promise(r => setTimeout(r, 3500));
        const l = __lit.proseBmp[c.id].links[0]; const lay = __lit.doc.layers().find(x => x.id.startsWith("sketch:"));
        return { box: [c.x + l.x, c.y + l.y], off: lay.offset }`);
    check('the layer follows the box', Math.abs(moved.box[0] - moved.off[0]) < 0.1 && Math.abs(moved.box[1] - moved.off[1]) < 0.1, JSON.stringify(moved));
    // the corner grip
    const g = await json(`const r = document.querySelector(".sketchgrip").getBoundingClientRect(); return [r.left + 6, r.top + 6]`);
    await d.mouse('mousePressed', g[0], g[1]);
    for (let i = 1; i <= 6; i++) await d.mouse('mouseMoved', g[0], g[1] + i * 10);
    await d.mouse('mouseReleased', g[0], g[1] + 60);
    await wait(3000);
    const h = await json(`const c = __lit.cards[0]; return __lit.doc.cards().find(x => x.id === c.id).text.match(/#sketch\\([^)]*\\)/)[0]`);
    check('the grip writes the height', h === '#sketch("s1", height: 180pt)', h);
    // the memo print: the prose block carries the ink's pixels
    const memo = await json(`window.print = () => {}; await __lit.printMemo(); await new Promise(r => setTimeout(r, 1000));
        const cv = [...document.querySelectorAll("canvas")].find(c => c.closest("[class*=memo]"));
        if (!cv) return null;
        const g = cv.getContext("2d").getImageData(0, 0, cv.width, cv.height).data;
        let green = 0; for (let i = 0; i < g.length; i += 4) if (g[i + 1] > 150 && g[i] < 120 && g[i + 3] > 200) green++;
        return { green, w: cv.width, h: cv.height }`);
    check('the memo prints the sketch ink', memo && memo.green > 1000, JSON.stringify(memo));
    const hid = await json(`const c = __lit.cards[0]; const t = __lit.doc.cards().find(x => x.id === c.id).text;
        const i = t.indexOf("#sketch"), j = t.indexOf(")", i) + 1;
        __lit.doc.spliceCard(c.id, [...t.slice(0, i)].length, j - i, ""); __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        await new Promise(r => setTimeout(r, 3000)); return __lit.doc.layers().find(x => x.id.startsWith("sketch:")).visible`);
    check('deleting the line hides the layer', hid === false);

    // ---- the same box inside a code card: `/// sketch "name"` --------
    // r[verify code.sketch] r[verify code.sketch.resize]
    await json(`for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        __lit.doc.addCard(300, 200, 500, "code", 'let y = 2\\ny * 3\\n/// sketch "cs" height: 160\\n');
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        await new Promise(r => setTimeout(r, 4000));
        __lit.centerOn(550, 330); await new Promise(r => setTimeout(r, 800));
        return __lit.cards[0].id`);
    await d.waitForEl('.codesketch', { timeout: 30000 });
    check('the code card mounts its slot', true);
    const cbox = await json(`const el = document.querySelector('.codesketch').getBoundingClientRect();
        return [el.left + 30, el.top + 30, el.height]`);
    check('the slot is the marker height', Math.abs(cbox[2] - 160) < 30, cbox[2]);
    await ev(`__lit.tool = "draw"`);
    await d.stroke(Array.from({ length: 15 }, (_, i) => [cbox[0] + i * 12, cbox[1] + (i % 4) * 8]));
    await wait(1500);
    const cink = await json(`__lit.tool = "cursor"; return __lit.doc.strokes().map(s => s.layer)`);
    check('the stroke is on the code sketch layer', cink.at(-1)?.endsWith(':cs'), JSON.stringify(cink));
    // grow the code above — the slot moves, the layer follows
    const follow = await json(`const c = __lit.cards[0];
        __lit.doc.spliceCard(c.id, 0, 0, 'let a = 1\\nlet b = 2\\n'); __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        await new Promise(r => setTimeout(r, 3000));
        const el = document.querySelector('.codesketch'); const lay = __lit.doc.layers().find(x => x.id.endsWith(':cs'));
        const r = el.getBoundingClientRect(); const card = document.querySelector('.card').getBoundingClientRect(); const z = __lit.zoom;
        return { slotY: card.top/z + __lit.pan[1]/z - 0, ly: lay.offset[1], cardY: __lit.cards[0].y, offTop: (r.top - card.top) / z }`);
    check('the layer follows the slot', Math.abs(follow.ly - (follow.cardY + follow.offTop)) < 2, JSON.stringify(follow));
    // the corner grip writes the marker height back — recenter so it's on screen
    await json(`const c = __lit.cards[0];
        const r = document.querySelector('.codesketch').getBoundingClientRect();
        const card = document.querySelector('.card').getBoundingClientRect(); const z = __lit.zoom;
        __lit.centerOn(c.x + 250, c.y + (r.top - card.top) / z + r.height / z / 2);
        await new Promise(r2 => setTimeout(r2, 900)); return true`);
    const cg = await json(`const r = document.querySelector('.codesketch .sketchgrip').getBoundingClientRect();
        return [r.left + 6, r.top + 6]`);
    await d.mouse('mousePressed', cg[0], cg[1]);
    for (let i = 1; i <= 6; i++) await d.mouse('mouseMoved', cg[0], cg[1] + i * 10);
    await d.mouse('mouseReleased', cg[0], cg[1] + 60);
    await wait(3000);
    const ch = await json(`const c = __lit.doc.cards().find(x => x.id === __lit.cards[0].id);
        return c ? (c.text.match(/\\/\\/\\/ sketch[^\\n]*/) || ['<marker gone>'])[0] : '<card gone>'`);
    check('the grip writes the marker', /height: 220/.test(ch), ch);
    const chid = await json(`const c = __lit.cards[0]; const t = __lit.doc.cards().find(x => x.id === c.id).text;
        const i = t.indexOf('/// sketch'), j = t.indexOf('\\n', i) + 1;
        __lit.doc.spliceCard(c.id, [...t.slice(0, i)].length, j - i, ""); __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        await new Promise(r => setTimeout(r, 3000));
        const lay = __lit.doc.layers().find(x => x.id.endsWith(':cs'));
        return lay ? lay.visible : '<no layer>'`);
    check('deleting the marker hides the layer', chid === false, chid);

    // ---- the same box inside a ``` island in a code card --------------
    // Prose islands already typeset through the comment bake; a
    // `#sketch` inside one surfaces its lit-sketch: link and mounts the
    // same ink layer — write code, island, sketch, more code.
    // r[verify code.sketch.island]
    await json(`for (const c of [...__lit.cards]) __lit.doc.deleteCard(c.id);
        __lit.doc.addCard(300, 200, 500, "code", 'let y = 2\\n\`\`\`\\n#sketch("isle", height: 100pt)\\n\`\`\`\\ny * 3\\n');
        __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        await new Promise(r => setTimeout(r, 5000));
        __lit.centerOn(550, 330); await new Promise(r => setTimeout(r, 800));
        return 1`);
    await d.waitForEl('.cm-island canvas', { timeout: 60000 });
    check('the island bakes inside the editor', true);
    const ibox = await json(`const el = document.querySelector('.cm-island').getBoundingClientRect();
        return [el.left + el.width / 2, el.top + el.height / 2]`);
    await ev(`__lit.tool = "draw"`);
    await d.stroke(Array.from({ length: 15 }, (_, i) => [ibox[0] + i * 8 - 50, ibox[1] + (i % 4) * 6 - 10]));
    await wait(1500);
    const iink = await json(`__lit.tool = "cursor"; return __lit.doc.strokes().map(s => s.layer)`);
    check('the stroke is on the island sketch layer', iink.at(-1)?.endsWith(':isle'), JSON.stringify(iink));
    const ifollow = await json(`const c = __lit.cards[0];
        __lit.doc.spliceCard(c.id, 0, 0, 'let a = 1\\nlet b = 2\\n'); __lit.doc.dirty(); __lit.syncCards(); __lit.kick();
        await new Promise(r => setTimeout(r, 3000));
        const el = document.querySelector('.cm-island .cm-baked-body'); const lay = __lit.doc.layers().find(x => x.id.endsWith(':isle'));
        const r = el.getBoundingClientRect(); const card = document.querySelector('.card').getBoundingClientRect(); const z = __lit.zoom;
        return { ly: lay.offset[1], cardY: __lit.cards[0].y, offTop: (r.top - card.top) / z }`);
    check('the layer follows the island', Math.abs(ifollow.ly - (ifollow.cardY + ifollow.offTop)) < 8, JSON.stringify(ifollow));
} catch (e) {
    console.error(e);
    ok = false;
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'sketch: all passed' : 'sketch: FAILED');
process.exit(ok ? 0 : 1);
