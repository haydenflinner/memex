// diag: measure adv-room's prose bake. Bake px vs display px
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { writeFileSync } from 'node:fs';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await ev(`if (__lit.game.on()) __lit.game.stop()`);
    await ev(`__lit.openPage('adv-room')`);
    await d.waitFor(`__lit.doc.name() === 'adv-room'`, { timeout: 30000 });
    await ev(`__lit.setView(262, 169, 0.6)`);
    await sleep(2500);
    // what did the live layer get? engine objects on the live layer
    console.log(
        'live layer:',
        JSON.stringify(await ev(`(() => {
            const info = __lit.liveInfo ? __lit.liveInfo() : null;
            return info ? Object.keys(info) : 'no hook';
        })()`)),
    );
    // inspect the live layer objects through the engine, via __lit hooks
    const probe = await ev(`(() => {
        const eng = __lit.engine;
        if (!eng) return 'no engine';
        const ll = __lit.liveInfo?.();
        return JSON.stringify({ live: ll ? 'yes' : 'no' });
    })()`);
    console.log(probe);
    // screenshot the prose region
    const s = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/adv-room-dpi.png', Buffer.from(s.data, 'base64'));
    // where on screen is the prose (80,700)-(680,780)?
    console.log('prose tl:', JSON.stringify(await ev(`__lit.p2s(80,700)`)));
    console.log('prose br:', JSON.stringify(await ev(`__lit.p2s(680,780)`)));
    console.log('zoom:', await ev(`__lit.zoom`), 'dpr:', await ev(`devicePixelRatio`));
} finally {
    await d.close();
    await closeVite();
}
