// status sweep: open every page, read __lit.status + report after
// settle. Catches seeded pages whose live eval errors at rest.
import { Driver } from '../drive.js';
import { writeFileSync } from 'node:fs';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await d.navigate('http://localhost:5173/');
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 300000 });
    await sleep(1000);
    const names = (await ev(`__lit.pages.map(p => p.name)`)).sort();
    const out = {};
    for (const name of names) {
        try {
            await ev(`__lit.openPage(${JSON.stringify(name)})`);
            await d.waitFor(`__lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000 });
            if (await ev(`__lit.game.on()`)) await ev(`__lit.game.stop()`);
            await sleep(1300);
            const st = await ev(`__lit.status`);
            const rep = await ev(`JSON.stringify(__lit.report)`);
            if (st || (rep && rep !== 'null' && rep !== '{}')) out[name] = { status: st, report: rep?.slice(0, 300) };
        } catch (e) {
            out[name] = { error: e.message.slice(0, 200) };
        }
    }
    writeFileSync('/tmp/sun/status.json', JSON.stringify(out, null, 2));
    for (const [n, v] of Object.entries(out)) console.log(n, '→', JSON.stringify(v).slice(0, 220));
    console.log(`\n${Object.keys(out).length}/${names.length} with status/report`);
    for (const e of d.consoleErrors) console.log('  console.error:', e);
} catch (e) {
    console.log('FAIL', e.message);
} finally {
    await d.close();
}
