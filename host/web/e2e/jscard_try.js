// js cards: a card whose text is one PsychoScript program, run in its
// own worker — `js::call` reaches its exports through the keyed io
// lane, `emit` from `lit` pushes `Ev::JsNote` events the running
// session drains as `js·card name` log lines, `view()` prims draw the
// face and a click calls `click()`. Sibling js cards import each
// other's exports by module name, as async functions. Run it with
// LIT_CSP=1 too: nothing here needs `eval`, `blob:` or same-realm
// imports.
// Usage: node e2e/jscard_try.js   (and LIT_CSP=1 node e2e/jscard_try.js)
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const { base: BASE, close: closeVite } = await serve();
const driver = await Driver.launch();
let fails = 0;
const check = (label, ok, detail = '') => {
    if (!ok) fails++;
    console.log(`${ok ? 'ok' : 'FAIL'} ${label}${ok ? '' : `: ${detail}`}`);
};
try {
    await driver.boot(BASE, { bundle: true });
    const L = (e) => driver.eval(`window.__lit.${e}`);
    await driver.openPage('jscard-try');

    // r[verify game.js]
    // The js card: name on line 1. `noteName` is the callable export;
    // `saw`/`what` is a recorder the game's reply path round-trips
    // through; `view` draws the face as prims, and a click on the face
    // calls `click`, which emits a note.
    const jsSrc = `// midi-util
import { emit as litEmit } from 'lit';
let last = '';
export function noteName(n) {
  const names = ['c','c#','d','d#','e','f','f#','g','g#','a','a#','b'];
  const v = parseInt(n, 10);
  return names[v % 12] + (Math.floor(v / 12) - 1);
}
export function saw(t) { last = String(t); return last; }
export function what() { return last; }
let lastNote = '';
export function sawNote(t) { lastNote = String(t); return lastNote; }
export function whatNote() { return lastNote; }
export function relit() { litEmit('relit', '{}'); return 'ok'; }
export function view() {
  return [
    { kind: 'rect', x: 0, y: 0, w: 220, h: 36, fill: [225, 235, 250, 255] },
    { kind: 'text', x: 8, y: 10, text: 'midi-util live', size: 16, fill: [20, 20, 20, 255] },
  ];
}
export function click(x, y) { litEmit('ping', '{"n":1}'); }
`;
    const sibSrc = `// midi-check
import { noteName } from 'midi-util';
export async function a4() { return 'sibling import: noteName(69) = ' + await noteName(69); }
export async function view() { return [{ kind: 'text', x: 0, y: 0, text: await a4(), size: 14, fill: [20, 20, 20, 255] }]; }
`;
    // The game: calls the export, hands its reply back through `saw`,
    // counts emitted notes.
    const gameSrc = `use game;
use io;
use js;
use "game-kit";

struct W { said: str, notes: [str] }

fn init() -> W {
  W { said = "…", notes = [] }
}

fn tick(w: W, inp: Input, evs: [Ev]) -> W {
  let r = js::call("nm", "midi-util", "noteName", "60");
  if r != null {
    w.said = "replied";
    let r2 = js::call("sv", "midi-util", "saw", r!.body);
    if r2 != null { io::clear("sv"); }
    io::clear("nm");
  }
  for e in evs {
    match e {
      Ev::JsNote { card = c, name = n } => {
        w.notes.push(c + " " + n);
        // Echo the note back through js::call — whatNote() reads it,
        // so a browser check sees the VM consumed the event, not just
        // the host-side queue label. sawNote is its own store: the
        // tick's nm/sv cycle rewrites last every frame.
        let seen = js::call(n, "midi-util", "sawNote", c + " " + n);
        if seen != null { io::clear(n); }
      },
      _ => {},
    }
  }
  w
}

fn draw(w: W) {
  game::ctext(100.0px↔, 100.0px↕, w.said + " notes:" + w.notes.len().to_str(), 24.0px, 0xffffff);
}

game_loop(init(), tick, draw);
`;
    await L(`doc.addCard(48, 48, 700, 'js', ${JSON.stringify(jsSrc)})`);
    await L(`doc.addCard(48, 220, 700, 'js', ${JSON.stringify(sibSrc)})`);
    await L(`doc.addCard(48, 400, 700, 'code', ${JSON.stringify(gameSrc)})`);
    await L('doc.dirty()');
    await L('doc.flush()');
    await L('syncCards()');

    // js cards draw their view() prims in draw mode.
    await driver.waitFor(
        `[...document.querySelectorAll('.jscard svg')].some(e => e.textContent.includes('midi-util live'))`,
        { timeout: 20000, label: 'js card drew its view' },
    );
    check('view painted', true);
    const sibSeen = await driver
        .waitFor(`[...document.querySelectorAll('.jscard')].some(e => e.textContent.includes('= a4'))`, { timeout: 15000, label: 'sibling view' })
        .then(() => true)
        .catch(() => false);
    const sib = await driver.eval(`[...document.querySelectorAll('.jscard')].map(e=>e.textContent).join(' ')`, false);
    check('sibling import noteName(69)=a4', sibSeen, sib.slice(0, 200));
    // r[verify app.jscard.worker]: the cards run in workers, not in the
    // page's realm, and no js card left a blob: module behind.
    const realm = await driver.eval(`JSON.stringify({ blobs: performance.getEntriesByType('resource').filter(e => e.name.startsWith('blob:')).length, lit: typeof globalThis.__ninajs_lit })`, false);
    check('no blob: modules, host hook present', realm === '{"blobs":0,"lit":"object"}', realm);

    // Run the page's game source — game.start expands `use "x"`
    // includes through fetchPageSource itself.
    {
        await driver.eval('__lit.game.start()', true);
        const running = await driver
            .waitFor('__lit.game.frames() > 10', { timeout: 8000, label: 'running' })
            .then(() => true)
            .catch(() => false);
        if (!running) console.log('  status:', await L('status'));
        check('game runs', running);
        if (running) {
            // r[verify game.js.call] — js::call's reply rode back into
            // the VM: tick passed r.body into `saw`, what() returns it.
            const r = await driver.eval(
                `globalThis.__ninajs_lit.call('midi-util', 'what', '')`,
                true,
            );
            check('reply reached VM (c4)', r && r.ok && String(r.body).includes('c4'), JSON.stringify(r));

            // r[verify game.js.note] — emit through the lit import,
            // fired after the session is up. The VM echoes the note
            // back through `saw`, so `what` reading it proves the
            // event crossed into the running session.
            await driver.eval(`globalThis.__ninajs_lit.call('midi-util', 'relit', '')`, true);
            const litSeen = await driver
                .waitFor(
                    `globalThis.__ninajs_lit.call('midi-util', 'whatNote', '').then(r => String(r.body).includes('relit'))`,
                    { timeout: 8000, label: 'lit note drained' },
                )
                .then(() => true)
                .catch(() => false);
            if (!litSeen) {
                const log = await driver.eval(`JSON.stringify(__lit.game.log())`, true);
                check('lit emit -> JsNote', false, `log=${log}`);
            } else check('lit emit -> JsNote', true);

            // A click on the face calls `click()`, which emits a note.
            // DOM click — card placement puts it under the status bar,
            // and hit-test coverage is the frame card's job anyway.
            const clicked = await driver.eval(
                `(() => { const b=[...document.querySelectorAll('.jscard.clicks')].find(x=>x.textContent.includes('midi-util live')); if(!b) return false; b.click(); return true })()`,
                true,
            );
            if (clicked) {
                const ctxSeen = await driver
                    .waitFor(
                        `globalThis.__ninajs_lit.call('midi-util', 'whatNote', '').then(r => String(r.body).includes('ping'))`,
                        { timeout: 8000, label: 'click emit drained' },
                    )
                    .then(() => true)
                    .catch(() => false);
                if (!ctxSeen) {
                    const log = await driver.eval(`JSON.stringify(__lit.game.log())`, true);
                    check('click -> emit -> JsNote', false, `log=${log}`);
                } else check('click -> emit -> JsNote', true);
            } else check('clickable face found', false);
        }
    }
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/jscard_try.png', Buffer.from(shot.data, 'base64'));
} finally {
    console.log(fails ? `${fails} FAIL` : 'all ok');
    await driver.close();
    await closeVite();
}
// vite keeps handles open after close; exit as the other e2e scripts do
process.exit(fails ? 1 : 0);
