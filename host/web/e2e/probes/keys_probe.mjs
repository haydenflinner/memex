// keys_probe.mjs. Diagnose the keys.lina lighting bug live.
// Splices a debug text prim into draw() reporting held/contains state,
// runs the game, holds `z`, dumps the DBG text + lit-key counts.
import { spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const { base: BASE, close: closeVite } = await serve();

const d = await Driver.launch();
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await d.eval(`__lit.openPage("keys")`, true);
    await d.waitFor(`__lit.doc.name()==="keys"`, { timeout: 15000 });

    // splice a DBG readout line into draw(), before the piano section
    const r = await d.eval(`(() => {
        const page = __lit.doc;
        const c = page.cards().find((c) => c.text.includes('fn draw'));
        if (!c) return 'no code card';
        const i = c.text.indexOf('// whites first');
        if (i < 0) return 'anchor missing';
        const nl = i;
        const dbg = '\\n    let c48 = if w.held.contains(48) { 1 } else { 0 };'
            + '\\n    let c50 = if w.held.contains(50) { 1 } else { 0 };'
            + '\\n    let h0 = if w.held.len() > 0 { w.held[0] } else { -9 };'
            + '\\n    game::text(60.0, 430.0,'
            + ' f"DBG len={w.held.len()} h0={h0} c48={c48} c50={c50} mn={w.mouseNote}",'
            + ' 16.0, "#ff0000");\\n    ';
        page.spliceCard(c.id, nl, 0, dbg);
        page.dirty();
        return 'spliced';
    })()`, true);
    console.log('splice:', r);
    await sleep(800);

    await d.eval(`__lit.game.start()`, true);
    await sleep(2000);
    console.log('status:', await d.eval(`__lit.status`, true));
    console.log('gameOn:', await d.eval(`__lit.game.on()`, true));

    const dump = async (tag) => {
        const rep = await d.eval(`__lit.game.rep()`, true);
        if (!rep) return console.log(tag, 'rep null');
        const dbg = rep.prims.filter((p) => p.kind === 'text' && (p.text || '').includes('DBG')).map((p) => p.text);
        const rects = rep.prims.filter((p) => p.kind === 'rect');
        const paths = rep.prims.filter((p) => p.kind === 'path');
        const fills = (ps) =>
            ps.reduce((m, p) => {
                const k = JSON.stringify(p.fill);
                m[k] = (m[k] || 0) + 1;
                return m;
            }, {});
        console.log(tag, 'dbg:', JSON.stringify(dbg));
        console.log(tag, 'rect fills:', JSON.stringify(fills(rects)));
        console.log(tag, 'path fills:', JSON.stringify(fills(paths)));
    };

    await dump('idle:');
    await d.send('Input.dispatchKeyEvent', { type: 'keyDown', windowsVirtualKeyCode: 90, key: 'z', text: 'z' });
    await sleep(350);
    console.log('host held:', JSON.stringify(await d.eval(`__lit.game.held()`, true)));
    await dump('z held:');
    await d.send('Input.dispatchKeyEvent', { type: 'keyUp', windowsVirtualKeyCode: 90, key: 'z' });
    await sleep(120);
    await dump('z up (recent glow):');
    await d.eval(`__lit.game.stop()`, true);
} finally {
    d.proc.kill('SIGKILL');
    closeVite();
}
