// Every man-kit deck, every slide: no text run leaves the stage. The
// decks draw bullets with `game::text` (no wrap), so a long line walks
// off the right edge silently, this measures each run with the game
// renderer's font and reports any that cross the field (40..1000 px).
// `→` advances; a deck is done when its status line says so.
// r[verify app.deck.fits]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = await serve();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const DECKS = (process.env.DECKS ?? 'man-why,man-square,man-transform,man-orbit,man-plot,tidy-tables,tidy-tables-prql,nina-lang').split(',');
const FIELD = { x0: 40, x1: 1000, y0: 40, y1: 760 };
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/// Text prims of the current frame, measured in the game's font.
const runs = () => ev(`(() => {
    const all = __lit.game.rep()?.prims ?? [];
    const ps = all.filter((p) => p.kind === 'text' && p.text);
    const g = document.createElement('canvas').getContext('2d');
    const runs = ps.map((p) => {
        g.font = (p.size ?? 12) + 'px arial';
        const w = g.measureText(p.text).width;
        const x0 = p.align === 'center' ? p.x - w / 2 : p.align === 'right' ? p.x - w : p.x;
        return { text: p.text, size: p.size, x0: Math.round(x0), x1: Math.round(x0 + w), y: Math.round(p.y) };
    });
    // Typeset blocks arrive as image bakes (the full module) with their
    // size, or as prose specs (lite) whose bake we can't measure here,
    // count the bakes; the title is the tallest block's markup head.
    const setLine = new RegExp('^#set[^' + String.fromCharCode(10) + ']*' + String.fromCharCode(10), 'gm');
    const head = new RegExp('^#align[(](\\w+), (?:text|raw)[(]"');
    const sizeRe = new RegExp('size: ([0-9.]+)pt');
    for (const p of all) {
        if (p.kind === 'image' && p.markup && p.w) runs.push({ text: p.markup.replace(setLine, '').replace(head, '').replace(/"[)]$/, '').slice(0, 60), size: Number(sizeRe.exec(p.markup)?.[1] ?? 0), x0: Math.round(p.x), x1: Math.round(p.x + p.w), y: Math.round(p.y), bake: true });
    }
    return JSON.stringify(runs);
})()`).then(JSON.parse);
try {
    await d.boot(BASE, { bundle: true });
    for (const deck of DECKS) {
        await d.openPage(deck, { listed: true, timeout: 120000 });
        await ev(`__lit.game.start()`);
        await d.waitFor(`__lit.game.frames() > 10`, { timeout: 60000, label: `${deck} runs` });
        const over = [];
        const seen = new Set();
        let slides = 0;
        let lastRuns = [];
        for (let i = 0; i < 24; i++) {
            await sleep(1500); // the fade-in
            const rs = await runs();
            lastRuns = rs;
            const title = rs.find((r) => r.size >= 50)?.text ?? `slide ${i}`;
            if (!seen.has(title)) {
                seen.add(title);
                slides++;
            }
            for (const r of rs) {
                if (r.x1 > FIELD.x1 + 1 || r.x0 < FIELD.x0 - 1 || r.y < FIELD.y0 - 1 || r.y > FIELD.y1)
                    if (!over.some((o) => o.text === r.text)) over.push({ slide: title, ...r });
            }
            if (rs.some((r) => /done — r replays/.test(r.text))) break;
            await d.key('ArrowRight');
        }
        check(`${deck}: ${slides} slides, every text run on the stage (${lastRuns.filter((r) => r.bake).length} typeset blocks on the last)`, over.length === 0,
            over.map((o) => `[${o.slide}] "${o.text}" x ${o.x0}..${o.x1} y ${o.y}`).join('\n      '));
        await ev(`__lit.game.stop()`);
    }
} catch (e) {
    ok = false;
    console.log('  FAIL threw —', e?.stack ?? e);
} finally {
    await d.close();
    await closeVite();
}
console.log(`exit=${ok ? 0 : 1}`);
process.exit(ok ? 0 : 1);
