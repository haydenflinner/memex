// Boot veil: while wasm/GPU/doc are still coming up the plane shows a
// big centered "Loading…", not the starter square. The app chrome
// stays live the whole time. The network is throttled so the ~31MB
// module streams over ~10s and the progress readout is observable
// instead of a race against warm caches.
import { Driver } from './drive.js';
import { serve } from './serve.js';
const { base: BASE, close } = await serve();
const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
try {
    // ~3MB/s: the literate module takes seconds, not milliseconds.
    await d.send('Network.enable');
    await d.send('Network.emulateNetworkConditions', {
        offline: false,
        latency: 20,
        downloadThroughput: 3 * 1024 * 1024,
        uploadThroughput: -1,
    });
    await d.navigate(BASE);

    await d.waitFor(`!!document.querySelector('.bootveil')`, {
        timeout: 30000,
        label: 'boot veil mounts',
    });
    check("veil reads 'Loading…'", await ev(`document.querySelector('.bootveil .boottitle')?.textContent === 'Loading…'`));
    check(
        'veil shows a progress bar',
        await ev(`!!document.querySelector('.bootveil .bootbar')`),
    );
    // Wait for bytes to actually be streaming, then sample the list:
    // each boot download shows by name with its bytes and live rate.
    const items = `[...document.querySelectorAll('.bootveil .bootitems li')].map((li) => li.textContent.trim()).join(' | ')`;
    await d.waitFor(
        `[...document.querySelectorAll('.bootveil .bootitems li:not(.done) .bootsize')].some((s) => /\\/s/.test(s.textContent))`,
        { timeout: 30000, label: 'download progress appears' },
    );
    const listed = await ev(items);
    check('veil names each piece', /\bapp\b/.test(listed) && /drawing engine/.test(listed), `items: ${listed}`);
    check('veil counts downloaded bytes', /\d+(\.\d+)?[KM]B/.test(listed), `items: ${listed}`);
    check('veil shows a live rate', /\/s/.test(listed), `items: ${listed}`);
    check(
        'bar is partway (not empty, not done)',
        await ev(`(() => { const w = parseFloat(document.querySelector('.bootbar > div').style.width); return w > 0 && w < 100; })()`),
        `width: ${await ev(`document.querySelector('.bootbar > div')?.style.width`)}`,
    );
    // Throttle off, let boot finish at full speed.
    await d.send('Network.emulateNetworkConditions', {
        offline: false, latency: -1, downloadThroughput: -1, uploadThroughput: -1,
    });
    check(
        'veil covers the whole canvas wrap',
        await ev(`(() => {
            const v = document.querySelector('.bootveil')?.getBoundingClientRect();
            const w = document.querySelector('.canvas-wrap')?.getBoundingClientRect();
            return !!v && !!w && v.width >= w.width - 1 && v.height >= w.height - 1;
        })()`),
    );
    check('veil text is big', await ev(`parseFloat(getComputedStyle(document.querySelector('.bootveil')).fontSize) >= 28`));
    check('chrome still mounted', await ev(`!!document.querySelector('.pgbtn')`));
    check(
        'no card content painted yet under the veil',
        await ev(`document.querySelectorAll('.cards .card').length === 0`),
        `found ${await ev(`document.querySelectorAll('.cards .card').length`)} cards`,
    );

    // Released: boot finishes, veil lifts, real page content arrives.
    await d.waitFor('window.__lit && __lit.pages && __lit.pages.length > 10', { timeout: 240000 });
    await d.waitFor(`!document.querySelector('.bootveil')`, { timeout: 15000, label: 'veil lifts after boot' });
    check('cards rendered after boot', await ev(`document.querySelectorAll('.cards > *').length > 0`));
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    if (d.consoleErrors?.length) console.log(`  console: ${d.consoleErrors.slice(0, 5).join(' | ')}`);
    ok = false;
}
await d.close();
await close();
console.log(ok ? 'all checks passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
