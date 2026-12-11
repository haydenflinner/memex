// boot timeline: cold (fresh profile, seeds run) vs warm (reload)
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { createServer } from 'node:net';

const web = join(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
const dump = async (label) => {
    const marks = await driver.eval(`JSON.stringify(__lit.boot)`);
    const nav = await driver.eval(
        `Math.round(performance.getEntriesByType('navigation')[0]?.responseEnd ?? -1)`,
    );
    console.log(`\n== ${label} == (nav responseEnd ${nav}ms)`);
    const m = JSON.parse(marks);
    let prev = 0;
    for (const [n, t] of m) {
        console.log(`  ${String(t).padStart(6)}ms  +${String(t - prev).padStart(5)}  ${n}`);
        prev = t;
    }
};
const driver = await Driver.launch();
try {
    await driver.navigate(BASE);
    await driver.waitFor(`window.__lit && __lit.cards !== undefined`, { timeout: 90000 });
    // let the claim sweep finish too
    await sleep(4000);
    await dump('COLD (fresh profile — seeds run)');

    await driver.eval(`location.reload()`, true);
    await sleep(300);
    await driver.waitFor(`window.__lit && __lit.cards !== undefined`, { timeout: 90000 });
    await sleep(4000);
    await dump('WARM (reload — seeds skipped)');

    // warm again for a steadier number
    await driver.eval(`location.reload()`, true);
    await sleep(300);
    await driver.waitFor(`window.__lit && __lit.cards !== undefined`, { timeout: 90000 });
    await sleep(4000);
    await dump('WARM 2');
    console.log('errors:', JSON.stringify(driver.consoleErrors.slice(0, 6)));
} finally {
    driver.proc.kill('SIGKILL');
    closeVite();
}
