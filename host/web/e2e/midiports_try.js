// Permissioned MIDI ports: the grant is reader-mediated and bytes loop
// back through the real host/browser/OS boundary. `midiloop.swift` is a
// tiny CoreMIDI virtual destination/source pair, so Chrome's real
// `navigator.requestMIDIAccess`, real MIDIAccess endpoints and a real OS
// byte round-trip are under test. Chrome's own headless test switch
// `--disable-features=BlockMidiByDefault` stands in for the browser
// permission prompt that no automation can answer; Nina's trusted-click
// grant remains required and is the flow tested here. Hardware timing,
// hotplug behaviour, SysEx and physical USB failure modes remain untested
// without a device.
//
// r[verify device.port.security]
// r[verify device.midi.object]
// r[verify device.midi.state]
// r[verify device.midi.input-event]
// r[verify device.midi.input-feed]
// r[verify device.midi.send]
// r[verify device.midi.sugar]

import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { spawn, execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const { base: BASE, close: closeVite } = await serve();

// Compile once per source content into the temp dir. The helper is
// deliberately outside the app: the test proves bytes through the OS MIDI
// stack, not a JavaScript stand-in for `MIDIAccess`.
function startMidiLoop() {
    if (process.platform !== 'darwin') throw new Error('midiports_try currently needs macOS CoreMIDI');
    const name = `Nina MIDI loop ${process.pid}-${Date.now()}`;
    const srcPath = new URL('./midiloop.swift', import.meta.url).pathname;
    const src = readFileSync(srcPath, 'utf8');
    const bin = join(tmpdir(), `nina-midiloop-${createHash('sha256').update(src).digest('hex').slice(0, 16)}`);
    if (!existsSync(bin)) execFileSync('swiftc', [srcPath, '-o', bin], { stdio: 'pipe' });
    const proc = spawn(bin, [name], { stdio: ['ignore', 'pipe', 'pipe'] });
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('midiloop did not become ready')), 5000);
        proc.stdout.once('data', () => { clearTimeout(timer); resolve({ proc, name }); });
        proc.once('exit', (code) => { clearTimeout(timer); reject(new Error(`midiloop exited ${code}`)); });
        proc.stderr.on('data', () => {});
    });
}

const midiLoop = await startMidiLoop();
const midiName = midiLoop.name;
// Browser test hook: headless Chrome cannot answer the MIDI permission
// prompt. This keeps the rest of the browser path real.
const d = await Driver.launch({ args: ['--disable-features=BlockMidiByDefault'] });
const ev = (e) => d.eval(e, true);
let ok = true;
let keyPt = null;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const texts = `((__lit.game.rep()?.prims ?? []).filter((p) => p.kind === 'text').map((p) => p.text).join('|'))`;

try {
    await d.boot(BASE);

    // Negative control: a program can *ask* all it likes. Without the
    // reader's click, the host refuses before the browser API and no
    // access opens. This is the replication/self-grant case.
    await d.openPage('zz-midi-gate');
    await ev(`(() => { const doc = __lit.doc; for (const c of doc.cards()) doc.deleteCard(c.id); doc.addCard(48, 48, 640, 'code', 'use game;\\nuse midi;\\nloop {\\n    midi::send("out:loop-out", [144, 60, 100]);\\n    game::yield_frame();\\n}\\n'); doc.dirty(); __lit.syncCards(); __lit.kick(); return 1; })()`);
    await ev(`__lit.game.on() || __lit.game.start()`);
    await d.waitFor(`__lit.game.frames() > 4`, { timeout: 20000, label: 'ungranted sender running' });
    await d.waitFor(`__lit.mod('midi').then((m) => m.midiHealth('out:loop-out') === 'not-granted')`, { timeout: 10000, label: 'ungranted send refused' });
    const pre = await ev(`__lit.mod('midi').then((m) => ({ access: m.midiFrame().access, health: m.midiHealth('out:loop-out') }))`);
    check('a page cannot grant itself by asking', pre.access === 'off' && pre.health === 'not-granted', JSON.stringify(pre));
    await ev(`__lit.game.stop()`);

    await d.openPage('midiports', { listed: true });
    // Orphaned virtual endpoints can survive a killed test long enough
    // to make a wildcard honestly ambiguous. Name this run's endpoints
    // uniquely, then edit the document cards to those exact names: the
    // trusted-click flow under test is unchanged.
    await ev(`(() => { const cs = __lit.cards.filter((c) => c.kind === 'device'); for (const c of cs) { const out = c.text.startsWith('midi out:'); __lit.doc.spliceCard(c.id, 0, (c.text ?? '').length, out ? 'midi out:name=${midiName}' : 'midi in:name=${midiName}'); __lit.doc.setCardRect(c.id, 1120, out ? 180 : 40, 380, 116); } __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); return cs.length; })()`);
    const outSel = `out:name=${midiName}`;
    const inSel = `in:name=${midiName}`;
    const outCss = `[data-midi-port="${outSel}"]`;
    const inCss = `[data-midi-port="${inSel}"]`;
    await ev(`(() => { const c = __lit.cards.find((c) => c.kind === 'device'); if (c) __lit.centerOn(c.x + c.w / 2, c.y + c.h / 2); })()`);
    await elapse(350, 'the card rewrite settles before the trusted clicks');
    // Opening the page starts its game, and the "Opening midiports" load
    // panel stands over the device cards until the build lands (seconds
    // on a debug pkg-lite). A reader waits for it; so does the press.
    await d.waitFor(`!document.querySelector('.loadpanel')`, { timeout: 60000, label: 'game load panel closed' });
    // The page's own steps are "click connect on the device card, then
    // press ▶". The auto-started game's panel floats over the cards, so
    // stop it first; it starts again after the grants.
    await ev(`__lit.game.on() && __lit.game.stop()`);
    await d.waitFor(`!__lit.game.on() && !document.querySelector('.loadpanel')`, { timeout: 10000, label: 'game stopped for the grants' });
    await ev(`(() => { const c = __lit.cards.find((c) => c.kind === 'device'); if (c) __lit.centerOn(c.x + c.w / 2, c.y + c.h / 2); })()`);
    await elapse(350, 'the view settles on the device cards');
    await d.clickEl(`${outCss} .midibtn.primary`);
    await d.waitFor(`document.querySelector(${JSON.stringify(outCss)})?.textContent.includes('granted for you on this device')`, { label: 'output object granted' });
    await d.clickEl(`${inCss} .midibtn.primary`);
    await d.waitFor(`document.querySelector(${JSON.stringify(inCss)})?.textContent.includes('granted for you on this device')`, { label: 'input object granted' });
    check('trusted clicks grant the document-visible input and output ports', true);

    await ev(`__lit.game.on() || __lit.game.start()`);
    await d.waitFor(`__lit.game.frames() > 5 && ${texts}.includes('output: out:')`, { timeout: 30000, label: 'midi demo running' });
    check('midi::ports frame snapshot names the granted output', true);

    // First white key: game x 70..134, y 230..500 (KY 230, KH 270; y
    // grows down). Aim at its middle, through the same game/canvas
    // mapping a player sees, then use real mouse input.
    keyPt = await ev(`__lit.game.g2s(100, 365)`);
    if (!keyPt) throw new Error('no game canvas point');
    const hit = await ev(`(() => { const el = document.elementFromPoint(${keyPt[0]}, ${keyPt[1]}); return { tag: el?.tagName, rect: __lit.game.rootRect() }; })()`);
    if (hit?.tag !== 'CANVAS') throw new Error(`key point reaches ${hit?.tag ?? 'nothing'}, not the game canvas`);
    await d.mouse('mousePressed', keyPt[0], keyPt[1]);
    await elapse(120, 'a real key press spans at least one game frame');
    await d.mouse('mouseReleased', keyPt[0], keyPt[1]);
    await d.waitFor(`${texts}.includes('notes sent 1')`, { timeout: 15000, label: 'note sent' });
    check('clicking the keyboard emits one explicit MIDI output ask', true);
    await d.waitFor(`${texts}.includes('last input note 60') && ${texts}.includes('frame 144/60/104')`, { timeout: 15000, label: 'looped note returned' });
    check('the exact output bytes looped back as a timestamped input event', true);

    const health = await ev(`document.querySelector('.mididev')?.textContent ?? ''`);
    check('device health stays ok', health.includes('ok'), health.slice(0, 180));
} catch (e) {
    check('run completed', false, String(e?.message ?? e).slice(0, 300));
    const dbg = await ev(`JSON.stringify({game: {on: __lit.game.on(), frames: __lit.game.frames(), err: __lit.game.rep()?.error}, texts: ${texts}, keyPt: ${JSON.stringify(keyPt)}, dev: document.querySelector('.mididev')?.textContent})`).catch((x) => String(x));
    console.log(`  debug ${dbg}`);
    for (const err of (d.consoleErrors ?? []).slice(0, 8)) console.log(`  [console] ${err}`);
} finally {
    await d.close().catch(() => {});
    midiLoop.proc.kill();
    await closeVite();
}
process.exit(ok ? 0 : 1);
