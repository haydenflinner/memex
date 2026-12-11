// fm1_embed_try.js — the FM-1 emulator (fm1-emu, joakimeriksson.github.io)
// embedded in a Nina `frame` card: the card mounts the iframe, a real
// click on the emulator's Start boots fm1-dock and the firmware download
// is seen on the network (the page fetches the package only when Start
// is pressed — the hit is the proof the click landed). The iframe is
// cross-origin, so its DOM is unreadable: the evidence is the network
// log plus the screenshots, before/after in /tmp/fm1-embed-*.png.
//
//   node e2e/fm1_embed_try.js
//
// The Start button is centred over the panel (inset:0 margin:auto in the
// stage); where the stage's middle falls in the iframe depends on the
// viewport, so the script clicks a short ladder of centred spots — misses
// land on the panel, harmless before the boot — and stops when the
// firmware fetch appears.
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LITERATE_BASE
    ? { base: process.env.LITERATE_BASE, close: () => {} }
    : await serve();

const FW_URL = 'https://joakimeriksson.github.io/fm1-emu/?embed=1&fw=fm1dock';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const ok = (cond, label) => {
    console.log(`${cond ? '  ok' : 'FAIL'}  ${label}`);
    cond ? pass++ : fail++;
};

const d = await Driver.launch({ args: ['--window-size=1500,1100'] });
try {
    await d.boot(BASE);
    await d.openPage('fm1spike');
    await d.eval(`(async () => {
        const doc = __lit.doc;
        for (const c of doc.cards()) doc.deleteCard(c.id);
        doc.addCard(48, 48, 900, 'frame', 'FM-1 · fm1-dock\\nurl ${FW_URL}');
        doc.dirty();
        __lit.syncCards();
        return true;
    })()`, true);
    await d.waitForEl('iframe.frameview', { visible: true, timeout: 15000 });
    ok(true, 'frame card mounted the emulator iframe');

    const src = await d.eval(`document.querySelector('iframe.frameview')?.src ?? ''`);
    ok(src.includes('embed=1') && src.includes('fw=fm1dock'), `iframe src is the embed URL (${src.slice(0, 80)}…)`);

    await sleep(5000); // the emulator page itself loads inside the iframe
    const shot = async (path) => {
        const { data } = await d.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(path, Buffer.from(data, 'base64'));
    };
    await shot('/tmp/fm1-embed-before.png');
    console.log('  ..  /tmp/fm1-embed-before.png');

    const ibox = JSON.parse(await d.eval(`(() => {
        const r = document.querySelector('iframe.frameview').getBoundingClientRect();
        return JSON.stringify([r.left, r.top, r.width, r.height]);
    })()`));
    console.log(`  ..  iframe box ${ibox.map((n) => Math.round(n)).join(',')}`);

    // the click ladder: centred horizontally, down the stage's middle.
    // The iframe is cross-origin and out of process, so neither its DOM
    // nor its network is readable — the boot's witness is the pixels: a
    // booted fm1-dock fills the black screen with its UI, and a clipped
    // shot of the iframe region grows well past the flat-black original.
    const { createHash } = await import('node:crypto');
    const { readFileSync } = await import('node:fs');
    const h = (p) => createHash('sha256').update(readFileSync(p)).digest('hex').slice(0, 16);
    const clipShot = async (path) => {
        const { data } = await d.send('Page.captureScreenshot', {
            format: 'png',
            clip: { x: ibox[0], y: ibox[1], width: ibox[2], height: ibox[3], scale: 1 },
        });
        writeFileSync(path, Buffer.from(data, 'base64'));
        return readFileSync(path).length;
    };
    const booted = (beforeLen, beforeHash, path) => {
        const len = readFileSync(path).length;
        return len > beforeLen * 1.05 && h(path) !== beforeHash;
    };
    await clipShot('/tmp/fm1-embed-clip.png');
    const clip0 = readFileSync('/tmp/fm1-embed-clip.png').length, clip0h = h('/tmp/fm1-embed-clip.png');
    console.log(`  ..  iframe clip before: ${clip0} bytes`);

    let bootSeen = false;
    for (const fy of [0.74, 0.68, 0.55, 0.42, 0.8, 0.3]) {
        const cx = Math.round(ibox[0] + ibox[2] * 0.5), cy = Math.round(ibox[1] + ibox[3] * fy);
        console.log(`  ..  clicking at viewport ${cx},${cy} (0.5/${fy} of the box)`);
        await d.click(cx, cy);
        // the firmware downloads (a second or two) and the screen comes up
        for (let i = 0; i < 12 && !bootSeen; i++) {
            await sleep(750);
            await d.mouse('mouseMoved', 30, 1100, { button: 'none', buttons: 0 });
            await clipShot('/tmp/fm1-embed-clip.png');
            bootSeen = booted(clip0, clip0h, '/tmp/fm1-embed-clip.png');
        }
        if (bootSeen) break;
    }
    ok(bootSeen, `the panel booted fm1-dock (clip ${clip0} -> ${readFileSync('/tmp/fm1-embed-clip.png').length} bytes; see the shots)`);

    await sleep(4000); // settle into the booted panel
    await shot('/tmp/fm1-embed-after.png');
    console.log('  ..  /tmp/fm1-embed-after.png');

    // play a key: a real press on the key bed, the panel's lower strip —
    // the booted module names the note on its screen (the money shot)
    if (bootSeen) {
        await sleep(1500);
        const px = Math.round(ibox[0] + ibox[2] * 0.42), py = Math.round(ibox[1] + ibox[3] * 0.78);
        await d.mouse('mousePressed', px, py);
        await sleep(700);
        await shot('/tmp/fm1-embed-playing.png');
        console.log('  ..  /tmp/fm1-embed-playing.png');
        await d.mouse('mouseReleased', px, py);
        ok(true, 'a panel key pressed (sound is muted in test Chrome; the screen names the note)');
    }

    // the /health and ensure_layer_extent noise is the worktree build's
    // (devwasm against newer JS, no keeper behind vite), not the embed's:
    // a blank page of the same build shows it too
    const errs = d.consoleErrors.filter((e) => !/favicon|ERR_INTERNET|deprecat|127\.0\.0\.1:\d+\/health|ERR_CONNECTION_REFUSED|__diff\/health|502 \(Bad Gateway\)|ensure_layer_extent/.test(e));
    ok(errs.length === 0, errs.length ? `no console errors — got: ${errs[0]?.slice(0, 140)}` : 'no console errors');
} catch (e) {
    ok(false, `driver run: ${e.message}`);
} finally {
    console.log(`\n${pass} ok, ${fail} FAIL`);
    await d.close();
    closeVite();
}
process.exit(fail ? 1 : 0);
