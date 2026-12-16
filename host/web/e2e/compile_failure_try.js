import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base, close } = await serve();
const shots = process.env.LIT_SHOTS;
const before = process.env.LIT_COMPILE_BEFORE === '1';
const chromeArgs = (process.env.LIT_CHROME_ARGS ?? '').split(' ').filter(Boolean);
const page = 'compile-error-demo';
const src = 'use game;\n\nlet score: int = "ten";\n\ngame::yield_frame();';

try {
    const d = await Driver.launch({ pooled: false, headless: process.env.LIT_HEADED !== '1', args: chromeArgs });
    try {
        const viewport = (width, height, mobile = false) =>
            d.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
        const shot = async (name) => {
            if (!shots) return;
            mkdirSync(shots, { recursive: true });
            const png = await d.send('Page.captureScreenshot', { format: 'png' });
            writeFileSync(join(shots, name + '.png'), Buffer.from(png.data, 'base64'));
        };
        await viewport(1280, 850);
        await d.boot(base + '?demo&bb=thr_compile_test', { timeout: 120000 });
        await d.openPage(page);
        await d.eval(`__lit.doc.addCard(40, 40, 400, 'code', ${JSON.stringify(src)}); __lit.syncCards()`);
        await d.eval('void __lit.game.start()');
        await d.waitFor(`!!document.querySelector('.loadpanel li.error')`, { timeout: 60000, label: 'page compile failed' });
        const prefix = before ? 'before' : 'after';
        await shot(prefix + '-desktop');
        await viewport(390, 844, true);
        await d.eval('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))', true);
        await shot(prefix + '-phone');
        if (!before) {
            // The panel's error row can draw a frame before the full
            // report lands in ide.compileErrorFull; wait for the report.
            await d.waitFor(`typeof __lit.compileError === 'string' && __lit.compileError.length > 0`, { timeout: 30000, label: 'full compile report' });
            const raw = await d.eval('__lit.compileError');
            assert.match(raw, /mismatched types/);
            assert.match(raw, /<compile>:\d+:\d+/);
            assert.match(raw, /\n.*│.*let score/);
            assert.match(raw, /\n.*╰──/);
            const pre = await d.eval(`(() => {
                const node = document.querySelector('.loadpanel pre');
                const bounds = node.getBoundingClientRect();
                return { text: node.textContent, whitespace: getComputedStyle(node).whiteSpace,
                    overflow: getComputedStyle(node).overflowX, fits: bounds.left >= 0 && bounds.right <= innerWidth };
            })()`);
            assert.equal(pre.text, raw.replace(/^(?:[ \t]*\r?\n)+/, ''));
            assert.equal(pre.whitespace, 'pre');
            assert.equal(pre.overflow, 'auto');
            assert.ok(pre.fits);

            const origin = new URL(base).origin;
            await d.send('Browser.grantPermissions', { origin, permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'] });
            const click = (label) =>
                d.clickQuery(`[...document.querySelectorAll('.loadpanel button')].find(b => b.textContent.trim() === ${JSON.stringify(label)})`);
            await click('Copy error');
            const openPage = await d.eval('__lit.doc.name()');
            assert.ok(openPage === page || openPage.endsWith('/' + page));
            const fullReport = `Compilation failed on ${openPage}\n\n${raw}`;
            assert.equal(await d.eval('navigator.clipboard.readText()', true), fullReport);
            console.log('copy preserves the complete report and page name');

            const received = new Map();
            d.ws.addEventListener('message', (ev) => {
                const msg = JSON.parse(ev.data);
                if (msg.method !== 'Fetch.requestPaused') return;
                const { request, requestId } = msg.params;
                const path = new URL(request.url).pathname;
                received.set(path, JSON.parse(request.postData));
                // A local receipt at the transport boundary; never wake a real
                // thread or post a test note to the real operator.
                void d.send('Fetch.fulfillRequest', {
                    requestId, responseCode: 200,
                    responseHeaders: [{ name: 'Content-Type', value: 'application/json' }],
                    body: Buffer.from('{"ok":true}').toString('base64'),
                });
            });
            await d.send('Fetch.enable', {
                patterns: [{ urlPattern: origin + '/__bb-wake/wake' }, { urlPattern: origin + '/__feedback' }],
            });
            await click('Send to my agent');
            await d.waitFor(`document.querySelector('.loadpanel').textContent.includes('Sent to your agent.')`, { label: 'the agent receipt' });
            assert.equal(await d.eval(`[...document.querySelectorAll('.loadpanel button')].some((b) => b.textContent.trim() === 'Send to operator')`), false,
                'no "Send to operator" button (removed 2026-12-10)');
            assert.equal(received.get('/__bb-wake/wake')?.thread, 'thr_compile_test');
            assert.equal(received.get('/__bb-wake/wake')?.body, fullReport);
            assert.equal(received.get('/__bb-wake/wake')?.href, base);
            assert.equal(received.has('/__feedback'), false);
            console.log('the agent transport received the complete report; nothing went to the operator');
            await shot('after-phone-receipts');
            await click('Dismiss');
            await d.waitFor(`!document.querySelector('.loadpanel')`, { label: 'dismiss removes the panel' });
            console.log('dismiss closes the compile panel');
        }
    } catch (e) {
        for (const error of d.consoleErrors) console.error(error);
        throw e;
    } finally {
        await d.close();
    }
} finally {
    await close();
}
