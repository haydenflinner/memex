// Micro-probe: the real uchart.ts (tsc-transpiled fresh each run, real
// uPlot beside it) mounts crowded and uncrowded categorical bar charts
// in a bare browser. Verifies the tilt mechanism with real fonts and
// real canvas metrics — no vite, no nina app, no wasm, so the machine
// admits it under memory pressure that blocks the full harness.
import { writeFileSync, readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { execSync } from 'node:child_process';
import { Driver } from './drive.js';

// transpile the real module fresh — the probe must test what the source
// says now, not a stale build
execSync(
    'node node_modules/typescript/bin/tsc src/uchart.ts --outDir /tmp/tiltmicro --module esnext --target es2022 --moduleResolution bundler --skipLibCheck --ignoreConfig || true', // the css side-effect import errors but emits
    { cwd: new URL('..', import.meta.url).pathname, stdio: 'pipe' },
);
// the css side-effect import cannot load as a browser module; the tilt
// mechanism does not depend on uPlot's stylesheet
writeFileSync(
    '/tmp/tiltmicro/uchart.js',
    readFileSync('/tmp/tiltmicro/uchart.js', 'utf8')
        .split('\n')
        .filter((l) => !l.includes('uPlot.min.css'))
        .join('\n'),
);

const plans = Array.from({ length: 19 }, (_, i) => `Ambetter Balanced Care Plan Number ${i}`);
writeFileSync('/tmp/tiltmicro/page.html', `<!DOCTYPE html><html><head>
<script type="importmap">{ "imports": { "uplot": "/uplot.esm.js" } }</script>
</head><body style="margin:0">
<div id="crowded" style="width:620px"></div>
<div id="sparse" style="width:620px;margin-top:30px"></div>
<script type="module">
import { uchart } from '/uchart.js';
const plans = ${JSON.stringify(plans)};
const crowded = {
    mark: 'bar', title: 'crowded healthcare shape', xlabel: '', ylabel: 'USD', x_name: 'label', y_name: 'v', color: '',
    lo_name: '', hi_name: '', x_cat: true,
    x: plans, y: plans.map((_, i) => 200 + (i * 37) % 900), cls: [], lo: [], hi: [],
};
const sparse = { ...crowded, title: 'sparse', x: ['jan', 'feb', 'mar', 'apr'], y: [3, 4, 5, 2] };
for (const [id, data] of [['crowded', crowded], ['sparse', sparse]]) {
    uchart(document.getElementById(id), { d: data, w: 616 });
}
window.__ready = true;
</script></body></html>`);

const server = createServer((req, res) => {
    const file = req.url === '/uchart.js' ? '/tmp/tiltmicro/uchart.js' : req.url === '/uplot.esm.js' ? '/tmp/tiltmicro/uplot.esm.js' : '/tmp/tiltmicro/page.html';
    try {
        const body = readFileSync(file);
        res.writeHead(200, { 'content-type': file.endsWith('.js') ? 'text/javascript' : 'text/html' });
        res.end(body);
    } catch { res.writeHead(404); res.end(); }
});
await new Promise((r) => server.listen(0, r));
const port = server.address().port;

let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const d = await Driver.launch({ args: ['--window-size=750,1100'] });
try {
    await d.navigate(`http://127.0.0.1:${port}/`);
    await d.waitFor('window.__ready === true', { timeout: 15000, label: 'charts mounted' });
    await d.frames(3);
    const crowdedTilt = await d.eval(`document.getElementById('crowded').dataset.xTilt`);
    const sparseTilt = await d.eval(`document.getElementById('sparse').dataset.xTilt`);
    console.log(`  crowded tilt ${crowdedTilt} · sparse tilt ${sparseTilt}`);
    check('crowded categorical labels tilt 45°', crowdedTilt === '45', `got ${crowdedTilt}`);
    check('uncrowded stay horizontal', sparseTilt === '0', `got ${sparseTilt}`);
    // canvas-drawn axes have no DOM to measure: the crowded chart's plot
    // area must shrink to make room for the tilted labels below it
    const heights = await d.eval(`(() => {
        const m = (id) => { const el = document.getElementById(id).querySelector('.u-over'); return el ? el.getBoundingClientRect().height : -1; };
        return { crowded: m('crowded'), sparse: m('sparse') };
    })()`, true);
    console.log('  plot area heights', JSON.stringify(heights));
    check('the plot shrinks to make room for the tilted axis', heights.crowded > 0 && heights.sparse > 0 && heights.crowded < heights.sparse - 40, JSON.stringify(heights));
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/tiltmicro/shot.png', Buffer.from(shot.data, 'base64'));
    check('screenshot evidence written', true);
} catch (e) {
    console.log('  FAIL harness —', e?.message ?? e);
    ok = false;
} finally {
    await d.close();
    server.close();
}
console.log(ok ? 'tiltmicro ok' : 'tiltmicro FAILED');
process.exit(ok ? 0 : 1);
