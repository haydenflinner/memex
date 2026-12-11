import { Driver } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.boot(BASE);
    await d.openPage('factory', { listed: true });
    await ev(`__lit.doc.addCard(300, 300, 400, 'prose', 'anchor'); __lit.mode='edit'; __lit.syncCards(); __lit.doc.dirty(); ''`);
    await d.frames(4);
    for (let i = 0; i < 24; i++) {
        await d.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 640, y: 400, deltaX: 900, deltaY: 900 });
    }
    await d.frames(6);
    console.log(await ev(`JSON.stringify({
        pan: __lit.pan, zoom: __lit.zoom, paperW: __lit.paperW,
        innerW: window.innerWidth, innerH: window.innerHeight,
        lostClass: document.querySelector('.recenterbtn').className,
        camLost: __lit.camLost,
        manual: __lit.camOffScreen ? __lit.camOffScreen() : 'n/a',
        dpr: devicePixelRatio,
    })`));
} finally {
    await d.close();
    await closeVite();
}
process.exit(0);
