import { Driver } from '../drive.js';

// Boot check for the `lit` deploy build: serves dist-lit at /lit/ via
// `vite preview --mode lit` (start it separately) and verifies the app
// mounts. The gzipped wasm path is the thing under test.
const BASE = process.argv[2] ?? 'http://localhost:4173/lit/';
const driver = await Driver.launch();
try {
    await driver.navigate(BASE);
    try {
        await driver.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
        console.log('mounted; cards:', await driver.eval('__lit.cards.length'));
        console.log('status:', JSON.stringify(await driver.eval('__lit.status')));
    } catch (e) {
        console.log('MOUNT FAILED:', String(e));
        console.log('body:', await driver.eval('document.body.innerText.slice(0,300)'));
        console.log('resources:', await driver.eval(
            `performance.getEntriesByType('resource').map(r => r.initiatorType + ' ' + r.name).join('\\n')`));
        console.log('lit:', await driver.eval('typeof window.__lit'));
    }
    const errs = (driver.consoleErrors ?? []).filter((e) => !/favicon/i.test(e));
    if (errs.length) console.log('CONSOLE:', errs.slice(0, 8));
    else console.log('no console errors');
} finally {
    driver.close();
}
