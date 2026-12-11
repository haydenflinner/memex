// Scratch: screenshot game-fx bursts + an audio card.
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();

const driver = await Driver.launch({ headless: true });
try {
    await driver.navigate(BASE);
    await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await driver.eval(`__lit.openPage('asteroids')`, true);
    await driver.waitFor(`__lit.doc.name() === 'asteroids'`, { timeout: 15000 });

    // An audio card with a tiny recorded WAV payload + waveform.
    const wavB64 = await driver.eval(`(() => {
        const n = 400, hz = 220, sr = 8000;
        const buf = new Uint8Array(44 + n);
        const dv = new DataView(buf.buffer);
        const s = (o, t) => { for (let i = 0; i < t.length; i++) buf[o + i] = t.charCodeAt(i); };
        s(0, 'RIFF'); dv.setUint32(4, 36 + n, true); s(8, 'WAVE');
        s(12, 'fmt '); dv.setUint32(16, 16, true); dv.setUint16(20, 1, true);
        dv.setUint16(22, 1, true); dv.setUint32(24, sr, true);
        dv.setUint32(28, sr, true); dv.setUint16(32, 1, true);
        dv.setUint16(34, 8, true); s(36, 'data'); dv.setUint32(40, n, true);
        for (let i = 0; i < n; i++)
            buf[44 + i] = 128 + Math.round(90 * Math.sin((2 * Math.PI * hz * i) / sr) * (1 - i / n));
        let bin = '';
        for (const b of buf) bin += String.fromCharCode(b);
        return btoa(bin);
    })()`);
    await driver.eval(`(() => {
        const id = __lit.doc.addCard(1120, 560, 200, 'audio', 'thud');
        __lit.doc.setCardRect(id, 1120, 560, 200, 90);
        __lit.doc.spliceCard(id, 0, 4, 'thud\\nsample audio/wav ${wavB64}');
        __lit.doc.dirty();
        __lit.syncCards();
    })()`, true);
    await sleep(400);
    // A burst-heavy game so particles are mid-flight in the shot.
    const fxGame = [
        'use game;',
        'let n = 0;',
        'while !game::quitting() {',
        '    if n mod 12 == 0 {',
        '        game::burst(300.0 + float::random(400.0), 250.0 + float::random(200.0),',
        '            30.0, 220.0, 5.0, 1.1, 240.0, ["#f0a03c", "#38bdf8", "#f87171", "#ffffff"]);',
        '    }',
        '    n += 1;',
        '    game::yield_frame();',
        '}',
    ].join('\n');
    await driver.eval(
        `__lit.game.startTiles(${JSON.stringify([{ name: 'asteroids', src: fxGame }])})`,
        true,
    );
    await driver.waitFor(`__lit.game.frames() > 20`, { timeout: 10000, label: 'fx stepping' });
    await sleep(300);
    const shot = await driver.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/fx.png', Buffer.from(shot.data, 'base64'));
    console.log('bursts:', await driver.eval('__lit.game.bursts()', true));
    console.log('log:', JSON.stringify(await driver.eval('__lit.game.log()', true)));
} finally {
    await driver?.close();
    closeVite();
}
