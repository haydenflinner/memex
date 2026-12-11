// diag: why does a game session sit at frames=0?
import { Driver } from '../drive.js';
import { serve } from '../serve.js';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const page = process.argv[2] ?? 'pong';
try {
    await d.navigate(BASE);
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
    await sleep(1000);
    await ev(`__lit.openPage('${page}')`);
    await d.waitFor(`__lit.doc.name() === '${page}'`, { timeout: 30000 });
    await sleep(600);
    if (!(await ev(`__lit.game.on()`))) await ev(`__lit.game.start()`);
    await sleep(3000);
    console.log(
        'state:',
        JSON.stringify(
            await ev(`({
                on: __lit.game.on(), frames: __lit.game.frames(),
                auto: __lit.game.auto(), canvas: __lit.game.canvas(),
                fs: __lit.game.fs(), tiles: __lit.game.tiles(),
                log: __lit.game.log().slice(0, 10),
                status: __lit.status, raf: __lit.rafAlive?.(),
            })`),
        ),
    );
    // is the rAF loop alive? count ticks over 500ms
    const ticks = await ev(`new Promise((res) => {
        let n = 0; const h = () => { n++; requestAnimationFrame(h); };
        requestAnimationFrame(h);
        setTimeout(() => res(n), 500);
    })`);
    console.log('raf ticks in 500ms:', ticks);
    // does the littlejs canvas exist?
    console.log(
        'ljs:',
        JSON.stringify(
            await ev(`(() => {
                const r = document.getElementById('littlejs-root');
                return { root: !!r, kids: r ? r.childElementCount : -1,
                         cnv: r ? !!r.querySelector('canvas') : false };
            })()`),
        ),
    );
    const errs = (d.consoleErrors ?? []).filter((e) => !/fetch|network|CORS/i.test(e));
    console.log('console errors:', errs.length ? errs.join('\n---\n') : '(none)');
} finally {
    await d.close();
    await closeVite();
}
