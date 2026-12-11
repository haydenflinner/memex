/** chrono3d's gray-box vertical-time slice, with real input.
 *  The page is static (tools/chrono3d/index.html); this suite serves it
 *  locally, then proves the teaching line through keyboard input: hold
 *  the plate, step out of the shaft, descend nine ticks, take the upper
 *  lane, cross while the earlier copy's reservation is live.
 *
 *    node e2e/chrono3d_try.js
 */
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

process.env.LITERATE_E2E_SHELL ??= '1';
const { Driver } = await import('./drive.js');

const root = normalize(join(dirname(fileURLToPath(import.meta.url)), '../../../tools/chrono3d'));
const types = new Map([['.html', 'text/html'], ['.js', 'text/javascript'], ['.mjs', 'text/javascript'], ['.css', 'text/css']]);
async function serve() {
    const server = createServer(async (req, res) => {
        try {
            const path = normalize(join(root, decodeURIComponent(new URL(req.url, 'http://x').pathname)));
            if (!path.startsWith(root)) throw new Error('outside root');
            const file = path.endsWith('/') ? join(path, 'index.html') : path;
            const body = await readFile(file);
            res.writeHead(200, { 'content-type': types.get(extname(file)) ?? 'application/octet-stream' });
            res.end(body);
        } catch {
            res.writeHead(404); res.end('not found');
        }
    });
    await new Promise((res) => server.listen(0, '127.0.0.1', res));
    return { base: `http://127.0.0.1:${server.address().port}/`, close: () => new Promise((res) => server.close(res)) };
}

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

const { base, close } = await serve();
const d = await Driver.launch();
const ev = (expr) => d.eval(expr, true);
try {
    console.log('chrono3d static slice');
    await d.navigate(base);
    await d.waitFor('!!window.__chrono3d', { label: 'chrono3d booted' });
    check('the slice boots', await ev('__chrono3d.state().t') === 0);

    // The whole teaching line is keyboard input: d, nine waits, a,
    // nine descents, the upper lane, and two final steps right.
    await d.key('d');
    for (let i = 0; i < 9; i++) await d.key(' ');
    await d.key('a');
    for (let i = 0; i < 9; i++) await d.key('ArrowDown');
    await d.key('w');
    await d.key('d'); await d.key('d'); await d.key('d');
    await d.key('s');
    await d.key('d'); await d.key('d');
    await d.waitFor('__chrono3d.state().won === true', { timeout: 5000, label: 'the schedule closes' });
    const st = await ev('JSON.parse(JSON.stringify((() => { const g = __chrono3d.state(); return { t: g.t, proper: g.proper, hazards: g.hazards, links: g.links.length, active: g.active, last: g.last }; })()))');
    check('real input closes the schedule', st.hazards === 0 && st.t === 9 && st.links === 9, JSON.stringify(st));
    check('the reservation is live at the crossing', await ev('__chrono3d.gateOpenAt(8)') === true);
    check('the earlier future remains written', await ev('__chrono3d.positionsAt(11).some((p) => p.seg === 0)') === true);

    // Reset with a real press, then prove the shaft is physical.
    await d.clickQuery(`document.getElementById('reset')`);
    await d.key('d'); await d.key(' '); await d.key(' ');
    await d.key('ArrowDown');
    const shaft = await ev('JSON.parse(JSON.stringify((() => { const g = __chrono3d.state(); return { t: g.t, hazards: g.hazards, last: g.last }; })()))');
    check('your earlier copy blocks the time shaft', shaft.t === 3 && shaft.hazards === 1 && /structural hazard/.test(shaft.last), JSON.stringify(shaft));

    // Reset again: the gate gives a data hazard when no reservation exists.
    await d.clickQuery(`document.getElementById('reset')`);
    await d.key('w'); await d.key('d'); await d.key('d'); await d.key('d'); await d.key('s'); await d.key('d');
    const gate = await ev('JSON.parse(JSON.stringify((() => { const g = __chrono3d.state(); return { hazards: g.hazards, last: g.last, x: g.pos.x, y: g.pos.y }; })()))');
    check('the closed gate reports a data hazard', gate.hazards === 1 && /data hazard/.test(gate.last) && gate.x === 4 && gate.y === 2, JSON.stringify(gate));

    const errs = d.consoleErrors.filter((x) => !/favicon/.test(x));
    check('no console errors', errs.length === 0, errs.join(' | '));
} catch (e) {
    check('the browser run completed', false, String(e?.message ?? e));
} finally {
    await d.close();
    await close();
}
console.log(ok ? 'chrono3d: all ok' : 'chrono3d: FAILED');
process.exit(ok ? 0 : 1);
