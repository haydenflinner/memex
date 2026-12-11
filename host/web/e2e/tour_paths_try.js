// The tour-* driver pages: each `use host` script must compile, come
// up in the tour slot, narrate, and advance. tour-code gets the deep
// walk. Bug page → user fix → new page → failing check → fix →
// simhunt → pong run/stop → links page → hand-off to tour-draw.
// The rest are smoke: start, first beats, land on their first page.
//
//     node e2e/tour_paths_try.js
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const here = dirname(fileURLToPath(import.meta.url));
const gameSrc = (n) => readFileSync(join(here, `../games/${n}.lina`), 'utf8');

const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const say = () => ev(`__lit.tour.say()`);
const dbg = async () => JSON.stringify({ say: await say(), err: await ev(`__lit.tour.err()`), page: await ev(`__lit.doc.name()`), status: await ev(`__lit.status`) });
const page = () => ev(`__lit.doc.name()`);
const sayMatches = (re) => `(() => { const s = __lit.tour.say(); return typeof s === 'string' && new RegExp(${JSON.stringify(re.source)}, ${JSON.stringify(re.flags)}).test(s) ? s : null; })()`;
const waitSay = async (re, ms = 20000) => (await d.poll(sayMatches(re), Boolean, { timeout: ms })).value || null;
// Enter-acks are edge-triggered and only land when a driver session is
// actually listening. One pressed into an inter-driver gap is lost and
// stalls the walk. Re-press on a slow cadence until the target beat's
// line (or timeout). An ack on a non-ack beat is harmless. The 2.5s
// cadence is a retry interval, not a settle: each window polls the line.
const ackUntil = async (re, ms = 30000, key = 'Enter') => {
    const end = Date.now() + ms;
    for (;;) {
        const r = await d.poll(sayMatches(re), Boolean, { timeout: Math.max(0, Math.min(2500, end - Date.now())) });
        if (r.ok) return r.value;
        if (Date.now() >= end) return null;
        await d.key(key);
    }
};

try {
    await d.boot(BASE, { bundle: true });

    // ── tour-code, walked end to end ──
    await ev(`__lit.tour.start(${JSON.stringify(gameSrc('tour-code'))})`);
    check('code tour session up', await d.waitFor(`__lit.tour.on()`, { timeout: 15000 }).then(() => true).catch(() => false));

    check('code tour narrates', !!(await waitSay(/code tour/)), JSON.stringify(await say()));
    check('intro acked → bug page', !!(await ackUntil(/a page with a bug/)));
    check('arrives at the bug page', !!(await d.waitFor(`__lit.doc.name() === 'tour-bug'`, { timeout: 20000 }).then(() => true).catch(() => false)));
    check('bug beat narrates the fix', !!(await waitSay(/change `a` to `x`/)), JSON.stringify(await say()));
    check('buggy source seeded', !!(await ev(`__lit.doc.source().then(s => s.includes('a + 2'))`).catch(() =>
        ev(`__lit.agentOp('source', {}).then(r => JSON.stringify(r).includes('a + 2'))`)
    )));

    // the user's fix, same edit a person would type
    await ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: 0, text: 'fn add2(x: int) -> int {\\n    x + 2\\n}', kind: 'code' })`);
    check('fix lands the success beat', !!(await waitSay(/it compiled/, 30000)), JSON.stringify(await say()));

    check('make-a-page beat', !!(await ackUntil(/page switcher/, 30000, '1')), JSON.stringify(await say()));
    await ev(`__lit.openPage('my-first-page')`);
    check('lands on the new page', !!(await d.waitFor(`__lit.doc.name() === 'my-first-page'`, { timeout: 20000 }).then(() => true).catch(() => false)));
    check('lying check seeded', !!(await waitSay(/fn that lies/, 15000)), JSON.stringify(await say()));
    check('fix-it beat narrates', !!(await waitSay(/make it honest/, 15000)), JSON.stringify(await say()));

    // fix the lie: x + 4 → x + 2
    await ev(`__lit.agentOp('write', { page: __lit.doc.name(), card: 0, text: 'fn add2(x: int) -> int {\\n    x + 2\\n}\\n\\ncheck add2(2) == 4', kind: 'code' })`);
    check('checks-pass gate opens', !!(await waitSay(/the whole loop/, 30000)),
        JSON.stringify(await say()) + ' src=' + JSON.stringify(await ev(`__lit.doc.page.source()`).catch(() => null)));

    check('simhunt beat', !!(await ackUntil(/simhunt/, 30000, '1')), JSON.stringify(await say()));
    check('navigates to simhunt', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'simhunt'`, { timeout: 25000 }).then(() => true).catch(() => false)));
    check('pong beat', !!(await ackUntil(/a program can be a view/)), JSON.stringify(await say()));
    check('navigates to pong', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'pong'`, { timeout: 25000 }).then(() => true).catch(() => false)));
    check('driver starts pong', !!(await d.waitFor(`__lit.game.on()`, { timeout: 20000 }).then(() => true).catch(() => false)));
    check('esc beat narrates', !!(await ackUntil(/esc stops it/)), JSON.stringify(await say()));
    check('driver stops pong', !!(await d.waitFor(`!__lit.game.on()`, { timeout: 15000 }).then(() => true).catch(() => false)));
    check('links-out beat', !!(await waitSay(/dimensional analysis|links/)), JSON.stringify(await say()));
    check('navigates to tour-more', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'tour-more'`, { timeout: 25000 }).then(() => true).catch(() => false)));
    check('features beat acked → hand-off', !!(await ackUntil(/chaining you to the drawing tour/)), JSON.stringify(await say()));
    check('hands off to tour-draw', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'tour-draw'`, { timeout: 25000 }).then(() => true).catch(() => false)));

    // The hand-off pressed g, the tour-draw driver should be live now.
    // CAREFUL: `tour.on()` and a loose say-match both report the *old*
    // driver, the code tour's outro line itself says "drawing tour".
    // Wait for the new driver's unique intro before acking, or the
    // Enter lands on the dead session and every later beat lags one key.
    check('tour-draw narrates', !!(await waitSay(/same infinite sheet/, 30000)), await dbg());

    check('draw intro acked → blank page', !!(await ackUntil(/blank page first/, 25000)));
    check('draw tour opens a blank page', !!(await d.waitFor(`__lit.doc.name() === 'tour-canvas'`, { timeout: 25000 }).then(() => true).catch(() => false)));
    check('tab flips to draw mode', !!(await d.waitFor(`__lit.mode === 'draw'`, { timeout: 20000 }).then(() => true).catch(() => false)));
    check('brush beat narrates', !!(await waitSay(/toolbar holds brushes/)), await dbg());

    // read beats: brushes/undo/layers/text, four acks, self-healing
    for (const beat of [/mistakes: z undoes/, /strokes land on layers/, /t places text/, /one more hand on this sheet/]) {
        check(`draw beat ${beat}`, !!(await ackUntil(beat)), await dbg());
    }
    check('ghost portal rides the canvas', !!(await d.waitFor(
        `(__lit.tour.portals() || []).some(p => p.name === 'tour-ghost')`,
        { timeout: 20000 }).then(() => true).catch(() => false)),
        JSON.stringify(await ev(`__lit.tour.portals()`)));

    // ghost beat self-advances at 9s → portals beat → cards-as-layers beat
    check('multiplayer beat narrates', !!(await waitSay(/real person/, 25000)), await dbg());
    check('cards-as-layers beat', !!(await ackUntil(/cards are layers/)), await dbg());
    check('draw→games ack sent', !!(await ackUntil(/chaining you to the games tour/), 30000));
    check('hands off to tour-games', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'tour-games'`, { timeout: 25000 }).then(() => true).catch(() => false)));

    // ── tour-games, walked end to end (auto-started by the hand-off g) ──
    // Same trap: "games tour" appears in the draw tour's outro. Match
    // the new driver's intro line itself.
    check('tour-games narrates', !!(await waitSay(/every game here is a page/, 30000)), await dbg());

    check('games intro acked → pong', !!(await ackUntil(/pong first/)));
    check('games tour reaches pong', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'pong'`, { timeout: 25000 }).then(() => true).catch(() => false)), await dbg());
    check('games tour starts pong', !!(await d.waitFor(`__lit.game.on()`, { timeout: 30000 }).then(() => true).catch(() => false)), await dbg());
    check('play beat narrates', !!(await waitSay(/arrows move/)), await dbg());
    check('live-mod beat narrates', !!(await ackUntil(/SPEEDUP/)), await dbg());
    check('SPEEDUP rewritten live', !!(await d.waitFor(
        `__lit.doc.source().includes('SPEEDUP = 1.6')`,
        { timeout: 15000 }).then(() => true).catch(() => false)));
    check('put-it-back beat', !!(await ackUntil(/putting it back/), 40000));
    check('SPEEDUP restored', !!(await d.waitFor(
        `__lit.doc.source().includes('SPEEDUP = 1.05')`,
        { timeout: 15000 }).then(() => true).catch(() => false)));
    check('games tour stops pong', !!(await d.waitFor(`!__lit.game.on()`, { timeout: 20000 }).then(() => true).catch(() => false)));

    check('tape beat narrates', !!(await waitSay(/recorded tape/), 20000), await dbg());
    check('simhunt aside narrates', !!(await ackUntil(/desyncs/)), await dbg());
    check('brickbreaker beat narrates', !!(await ackUntil(/a faster one/)), await dbg());
    check('games tour reaches brickbreaker', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'brickbreaker'`, { timeout: 25000 }).then(() => true).catch(() => false)), await dbg());
    check('games tour starts brickbreaker', !!(await d.waitFor(`__lit.game.on()`, { timeout: 30000 }).then(() => true).catch(() => false)), await dbg());
    check('brickbreaker esc beat', !!(await ackUntil(/one more thing worth knowing/)), await dbg());
    check('brickbreaker stopped', !!(await d.waitFor(`!__lit.game.on()`, { timeout: 20000 }).then(() => true).catch(() => false)));
    check('reaches pong-mp', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'pong-mp'`, { timeout: 25000 }).then(() => true).catch(() => false)), await dbg());
    check('pong-mp beat narrates', !!(await waitSay(/on your own it spectates/)), await dbg());
    check('hand-off beat narrates', !!(await ackUntil(/chaining you to the music tour/)), await dbg());
    check('hands off to tour-music', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'tour-music'`, { timeout: 25000 }).then(() => true).catch(() => false)));

    // ── tour-music (auto-started by the hand-off g) ──
    check('tour-music narrates', !!(await waitSay(/everything audible here is code/, 30000)), await dbg());

    check('music intro acked → piano', !!(await ackUntil(/a piano first/)));
    check('music tour reaches piano', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'piano'`, { timeout: 25000 }).then(() => true).catch(() => false)), await dbg());
    check('piano runs', !!(await d.waitFor(`__lit.game.on()`, { timeout: 30000 }).then(() => true).catch(() => false)), await dbg());
    check('piano esc beat', !!(await ackUntil(/esc out/)), await dbg());
    check('piano stopped', !!(await d.waitFor(`!__lit.game.on()`, { timeout: 20000 }).then(() => true).catch(() => false)));
    check('reaches seq', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'seq'`, { timeout: 25000 }).then(() => true).catch(() => false)), await dbg());
    check('seq plays', !!(await d.waitFor(`__lit.game.on()`, { timeout: 30000 }).then(() => true).catch(() => false)), await dbg());
    check('seq esc beat', !!(await ackUntil(/esc if it.s still playing/)), await dbg());
    check('seq stopped', !!(await d.waitFor(`!__lit.game.on()`, { timeout: 20000 }).then(() => true).catch(() => false)));
    check('reaches techno', !!(await d.waitFor(`__lit.doc.name()?.split('/').pop() === 'techno'`, { timeout: 25000 }).then(() => true).catch(() => false)), await dbg());
    check('techno plays', !!(await d.waitFor(`__lit.game.on()`, { timeout: 30000 }).then(() => true).catch(() => false)), await dbg());
    check('techno esc beat', !!(await ackUntil(/esc…|esc\.\.\./), 30000), await dbg());
    check('techno stopped', !!(await d.waitFor(`!__lit.game.on()`, { timeout: 20000 }).then(() => true).catch(() => false)));
    check('music tour links out', !!(await waitSay(/fur-elise/)), await dbg());
    check('music tour signs off', !!(await ackUntil(/go make noise/)), await dbg());
    check('music tour ends', !!(await d.waitFor(`!__lit.tour.on()`, { timeout: 20000 }).then(() => true).catch(() => false)));
} catch (e) {
    check('no exception', false, e?.stack ?? String(e));
} finally {
    console.log('  last state:', await dbg().catch(() => '(unreachable)'));
    for (const line of d.consoleAll ?? []) console.log('  [log]', line);
    for (const err of d.consoleErrors ?? []) console.log('  console.error:', err);
    await d.close().catch(() => {});
    await close();
}
process.exit(ok ? 0 : 1);
