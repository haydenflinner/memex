// post-rebuild recheck: the `live:` pills on the previously-flagged pages
import { Driver } from '../drive.js';
import { writeFileSync } from 'node:fs';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(900);
    for (const name of ['tidy-tables-prql', 'tidy-tables', 'wicki', 'treepos-0', 'treepos-1', 'treepos-2', 'treepos-3', 'treepos-kit', 'treepos', 'tour', 'tour-menu']) {
        await ev(`__lit.openPage(${JSON.stringify(name)})`);
        await d.waitFor(`__lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000 });
        if (await ev('__lit.game.on()')) await ev('__lit.game.stop()');
        // wait long enough for the live eval to settle
        await sleep(2200);
        console.log(name, '→', JSON.stringify(await ev('__lit.status')));
    }
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
} finally {
    await d.close();
}
