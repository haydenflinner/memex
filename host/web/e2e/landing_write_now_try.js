// Hold the app's JavaScript until a first-time visitor has clicked Write now.
// Run with LIT_BRAND=nina or LIT_BRAND=vannevar; HEADED=1 and SHOTS keep visual evidence.
// DESKTOP_RAIL=1 exercises the narrow desktop layout with a side rail.
// r[verify app.landing.fast]
import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base, close } = await serve();
const shots = process.env.SHOTS;
const desktopRail = process.env.DESKTOP_RAIL === '1';
const writeButton = '.landing .writenow';

async function shot(d, brand, name) {
    if (!shots) return;
    mkdirSync(shots, { recursive: true });
    const { data } = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(join(shots, `${brand.toLowerCase()}-${name}.png`), Buffer.from(data, 'base64'));
}

try {
    const d = await Driver.launch({
        headless: process.env.HEADED !== '1', reader: true, landing: true, args: ['--window-size=650,1020'],
    });
    try {
        if (desktopRail) await d.send('Page.addScriptToEvaluateOnNewDocument', {
            source: "localStorage.setItem('literate:gpu-reduced', '1')",
        });
        await d.send('Emulation.setDeviceMetricsOverride', { width: desktopRail ? 650 : 600, height: 900, deviceScaleFactor: 1, mobile: false });
        await d.send('Network.enable');
        await d.send('Network.setCacheDisabled', { cacheDisabled: true });
        await d.send('Network.setBypassServiceWorker', { bypass: true });
        await d.send('Fetch.enable', { patterns: [
            { urlPattern: '*/App.svelte*' },
            { urlPattern: '*/App-*.js*' },
            { urlPattern: '*/@vite/lazy*App.svelte*' },
        ] });
        const [paused] = await Promise.all([
            d.waitEvent('Fetch.requestPaused', { timeout: 60000 }),
            d.navigate(base),
            d.waitFor(`!!document.querySelector(${JSON.stringify(writeButton)})`, { label: 'the welcome quiz', timeout: 60000 }),
        ]);
        const brand = await d.eval(`document.querySelector('.landing .brand').textContent`);
        assert.equal(brand, process.env.LIT_BRAND === 'nina' ? 'Nina' : 'Vannevar');
        assert.equal(await d.eval('!!window.__ninaApp'), false, 'the app is not mounted');
        await shot(d, brand, 'app-js-held');
        await d.clickEl(writeButton);
        await d.waitFor(`!document.querySelector('.landing')`, { label: 'the quiz closes before the app loads' });
        const request = new URL(paused.params.request.url);
        console.log(`  ok ${brand}: clicked Write now while ${request.searchParams.get('id')?.split('/').at(-1) ?? request.pathname} was held`);
        await d.send('Fetch.continueRequest', { requestId: paused.params.requestId });
        await d.send('Fetch.disable');

        await d.waitForApp();
        const opened = await d.holds(`(() => {
            const page = __lit.doc?.name?.();
            return (page === 'quick-notes' || page?.endsWith('/quick-notes'))
                && __lit.cards.filter((c) => c.kind === 'markdown' && c.text === '').length === 1
                && document.activeElement?.matches('.card .cm-content[contenteditable="true"]');
        })()`, { timeout: 15000 });
        const frame = opened && await d.eval(`(() => {
            const editor = document.activeElement;
            const { left, right, top, bottom, width } = editor.getBoundingClientRect();
            const canvas = editor.closest('.canvas-wrap').getBoundingClientRect();
            const fontPx = parseFloat(getComputedStyle(editor).fontSize) * width / editor.offsetWidth;
            return { fontPx, left, right, canvasLeft: canvas.left, canvasRight: canvas.right,
                inView: left >= canvas.left && right <= canvas.right && top >= canvas.top && bottom <= canvas.bottom };
        })()`);
        if (opened && shots) await d.typeKeys('This note opened from one click during loading.');
        await shot(d, brand, 'after-boot');
        assert.ok(opened, `Write now opens a focused blank Quick Notes card after boot (landed on ${await d.eval('__lit.doc?.name?.()')})`);
        if (desktopRail) assert.ok(await d.eval("!!document.querySelector('aside[aria-label=tools]:not(.ribbon)')"), 'the desktop side rail is open');
        assert.ok(frame.inView && frame.fontPx >= 14, `the editor sits on screen at readable size (${JSON.stringify(frame)})`);
        assert.ok(await d.eval(`!!document.querySelector('.status .copynote[aria-label="copy this message"] svg path[d]')`));
        if (!desktopRail) {
            assert.ok(await d.eval("!!document.querySelector('.addcellbtn svg path[d]')"));
            assert.equal(await d.eval("document.querySelector('.addcellbtn')?.textContent.trim()"), 'tap to add a card');
        }
        console.log(`  ok ${brand}: Write now opened a focused Quick Notes card after boot`);
        console.log(`  ok ${brand}: the editor is in view at ${frame.fontPx.toFixed(1)} px; ${desktopRail ? 'the side rail is open' : 'both controls use SVG icons'}`);
    } finally {
        await d.close();
    }
} finally {
    await close();
}
