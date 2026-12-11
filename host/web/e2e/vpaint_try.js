/** Vannevar Paint (vannevar/public/paint/) in the browser, with real input.
 *
 *  The surface starts as Paint and nothing more. Three strokes and a fill
 *  go in through the pointer; three Ctrl+Z presses reveal History; a drag
 *  on History reveals Replay; a replay run to its end reveals the size
 *  meter and Paint together; Paint together opens a second window on the
 *  same canvas, both windows paint at once, and both end with the same
 *  operation set and the same pixels; the proof panel's shuffle test
 *  draws the same pixels from every delivery order.
 *
 *    ../../tools/build-lock node e2e/vpaint_try.js [shot.png]
 */
import { createServer } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Driver } from './drive.js';

const root = fileURLToPath(new URL('../../../vannevar/public/', import.meta.url));
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.webp': 'image/webp' };
const server = createServer(async (req, res) => {
    let path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname));
    if (path.endsWith('/')) path += 'index.html';
    try {
        const body = await readFile(join(root, path));
        res.writeHead(200, { 'content-type': TYPES[extname(path)] ?? 'application/octet-stream' });
        res.end(body);
    } catch {
        res.writeHead(404).end();
    }
});
await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
const base = `http://127.0.0.1:${server.address().port}`;

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const d = await Driver.launch();
const ev = (e) => d.eval(e, true);
const st = () => ev('__vpaint.state()');
const visible = (sel) => ev(`(() => { const e = document.querySelector(${JSON.stringify(sel)}); return !!e && !e.hidden && e.offsetParent !== null; })()`);
const box = async (sel) => ev(`JSON.parse(JSON.stringify(document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect()))`);
// canvas pixel (x, y) -> page point
let cb;
const pt = (x, y) => [cb.x + (x / 960) * cb.width, cb.y + (y / 600) * cb.height];
// every press must land on the canvas, not on the palette over it
async function onCanvas(x, y) {
    const hit = await ev(`document.elementFromPoint(${x}, ${y})?.id === 'canvas'`);
    if (!hit) throw new Error(`the point ${Math.round(x)}, ${Math.round(y)} is not on the canvas`);
}
async function stroke(pts) {
    for (const p of pts) await onCanvas(...pt(...p));
    const [x0, y0] = pt(...pts[0]);
    await d.mouse('mouseMoved', x0, y0);
    await d.mouse('mousePressed', x0, y0);
    for (const p of pts.slice(1)) {
        const [x, y] = pt(...p);
        await d.mouse('mouseMoved', x, y);
    }
    const [x1, y1] = pt(...pts.at(-1));
    await d.mouse('mouseReleased', x1, y1);
}
const pixel = (x, y) => ev(`Array.from(__vpaint.head.slice(${(y * 960 + x) * 4}, ${(y * 960 + x) * 4 + 4}))`);

try {
    await d.navigate(`${base}/paint/#c=e2e-${Date.now().toString(36)}`);
    await d.waitFor('!!window.__vpaint', { timeout: 15000, label: 'the page boots' });
    await d.frames(3);
    cb = await box('#canvas');

    console.log('(1) Paint, and nothing more');
    for (const sel of ['[data-history]', '[data-replay]', '[data-meter]', '[data-together]', '[data-proofchip]', '[data-proof]']) {
        check(`${sel} is not on screen at first`, !(await visible(sel)));
    }
    check('the tools, sizes and palette are', (await visible('[data-tool="pencil"]')) && (await visible('[data-palette]')));

    console.log('(2) strokes and a fill are operations');
    await stroke([[100, 100], [200, 110], [300, 130], [400, 160]]);
    await stroke([[100, 300], [500, 300]]);
    await stroke([[50, 450], [150, 500], [250, 450]]);
    check('three strokes, three operations', (await st()).length === 3, JSON.stringify(await st()));
    check('the brush put black where it went', (await pixel(300, 300)).join() === '0,0,0,255', JSON.stringify(await pixel(300, 300)));
    await d.clickEl('[data-tool="fill"]');
    await d.clickEl('[data-palette] button[data-c="#ed1c24"]');
    const [fx, fy] = pt(800, 50);
    await onCanvas(fx, fy);
    await d.mouse('mouseMoved', fx, fy);
    await d.mouse('mousePressed', fx, fy);
    await d.mouse('mouseReleased', fx, fy);
    check('the fill is the fourth operation', (await st()).length === 4, JSON.stringify(await st()));
    check('the fill flooded the open paper', (await pixel(900, 590)).join() === '237,28,36,255', JSON.stringify(await pixel(900, 590)));

    console.log('(3) undo three times: History appears');
    await d.clickEl('[data-tool="brush"]');
    for (let i = 0; i < 3; i++) await d.key('z', { modifiers: 2 });
    await d.frames(2);
    const s3 = await st();
    check('undo appends operations, it deletes none', s3.length === 7, JSON.stringify(s3));
    check('the undone fill and strokes are gone from now', (await pixel(300, 300)).join() === '0,0,0,0' && (await pixel(900, 590)).join() === '0,0,0,0');
    check('History is on screen', await visible('[data-history]'));
    check('Replay is not yet', !(await visible('[data-replay]')));

    console.log('(4) drag History back: the past shows, Replay appears');
    await ev(`document.querySelector('[data-scrub]').scrollIntoView({ block: 'center', behavior: 'instant' })`);
    await d.frames(2);
    const sb = await box('[data-scrub]');
    check('the History slider is inside the window', await ev(`document.elementFromPoint(${sb.x + sb.width / 2}, ${sb.y + sb.height / 2}) === document.querySelector('[data-scrub]')`));
    const sy = sb.y + sb.height / 2;
    await d.mouse('mouseMoved', sb.x + sb.width - 4, sy);
    await d.mouse('mousePressed', sb.x + sb.width - 4, sy);
    // a native range input drags only on moves that report the left button held
    for (let i = 1; i <= 8; i++) await d.mouse('mouseMoved', sb.x + sb.width - 4 - i * (sb.width / 16), sy, { button: 'left' });
    const back = await st();
    check('the canvas shows an earlier operation', back.view < back.length, JSON.stringify(back));
    await d.mouse('mouseMoved', sb.x + 2, sy, { button: 'left' });
    await d.mouse('mouseReleased', sb.x + 2, sy);
    await d.frames(2);
    check('Replay is on screen', await visible('[data-replay]'));

    console.log('(5) replay to the end: the size meter and Paint together appear');
    await d.clickEl('[data-replay]');
    await ev(`document.querySelector('#canvas').scrollIntoView({ block: 'nearest', behavior: 'instant' })`);
    cb = await box('#canvas');
    await d.waitFor(`__vpaint.revealed.has('meter')`, { timeout: 20000, label: 'the replay ends' });
    await d.waitFor(`/as strokes/.test(document.querySelector('[data-meter]').textContent)`, { timeout: 5000, label: 'the meter measures' });
    const meter = await ev(`document.querySelector('[data-meter]').textContent`);
    console.log(`     meter: ${meter}`);
    check('the meter is on screen', await visible('[data-meter]'));
    check('Paint together is on screen', await visible('[data-together]'));
    check('the replay ends at now', (await st()).view === (await st()).length);

    console.log('(6) two windows paint at once and converge');
    await d.clickEl('[data-together]');
    await d.waitFor('!!window.__second && !!__second.__vpaint && __second.__vpaint.state().length === __vpaint.state().length', { timeout: 15000, label: 'the second window catches up' });
    check('the second window got every operation', true);
    // concurrent: the second window paints while the first window's pen is down
    const [ax, ay] = pt(600, 400);
    await onCanvas(ax, ay);
    await d.mouse('mouseMoved', ax, ay);
    await d.mouse('mousePressed', ax, ay);
    await ev(`__second.__vpaint.draw({ tool: 'brush', color: '#3f48cc', size: 8, pts: [450, 250, 0, 750, 450, 30] })`);
    for (let i = 1; i <= 6; i++) { const [x, y] = pt(600 + i * 30, 400 - i * 20); await d.mouse('mouseMoved', x, y); }
    const [ex, ey] = pt(780, 280);
    await d.mouse('mouseReleased', ex, ey);
    await d.waitFor(`(() => { const a = __vpaint.state(), b = __second.__vpaint.state(); return a.length === b.length && a.length === 9; })()`, { timeout: 10000, label: 'both windows hold 9 operations' });
    const a = await st();
    const b = await ev('__second.__vpaint.state()');
    check('same operation set', a.digest === b.digest, `${a.digest} vs ${b.digest}`);
    check('same pixels', a.pix === b.pix, `${a.pix} vs ${b.pix}`);
    await d.waitFor(`__vpaint.revealed.has('proof')`, { timeout: 5000, label: 'the proof chip' });
    check('✓ same picture is on screen', await visible('[data-proofchip]'));

    console.log('(7) the proof panel');
    await d.clickEl('[data-proofchip]');
    await d.waitFor(`document.querySelectorAll('[data-proof-rows] tr').length >= 2`, { timeout: 8000, label: 'two rows' });
    await d.clickQuery(`document.querySelector('[data-act="shuffle"]')`);
    await d.waitFor(`/of 12/.test(document.querySelector('[data-shuffle]').textContent)`, { timeout: 20000, label: 'the shuffle test' });
    const sh = await ev(`document.querySelector('[data-shuffle]').textContent`);
    console.log(`     ${sh}`);
    check('12 of 12 delivery orders draw the same pixels', sh.startsWith('12 of 12'), sh);
    // the second window reports its digests on a timer, which a background window runs at 1 Hz
    await d.waitFor(`!document.querySelector('[data-proof-rows]').textContent.includes('…')`, { timeout: 8000, label: 'the second window reports' });
    const rows = await ev(`document.querySelector('[data-proof-rows]').textContent`);
    check('the panel shows no disagreement', !rows.includes('✗'), rows);

    const out = process.argv[2];
    if (out) {
        const shot = await d.send('Page.captureScreenshot', { format: 'png' });
        await writeFile(out, Buffer.from(shot.data, 'base64'));
        console.log(`     screenshot: ${out}`);
    }
} catch (e) {
    check('the script ran to the end', false, String(e?.message ?? e));
} finally {
    await d.close();
    server.close();
}
console.log(ok ? 'vpaint: ok' : 'vpaint: FAIL');
process.exit(ok ? 0 : 1);
