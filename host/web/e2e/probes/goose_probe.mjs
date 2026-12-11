// Probe: open a gpu page, report the view's rect + status, full screenshot.
import { writeFileSync } from 'node:fs';
import { Driver } from '../drive.js';
import { serve } from '../serve.js';
const { base, close } = await serve();
const d = await Driver.launch({ args: ['--enable-unsafe-webgpu'] });
const ev = (e) => d.eval(e, true);
const out = process.argv[3] ?? '/tmp/goose-probe.png';
try {
    await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 2000, deviceScaleFactor: 1, mobile: false });
    await d.boot(base);
    await d.openPage(process.argv[2] ?? 'gpu-mandel', { listed: true, timeout: 60000 });
    await d.waitFor(`!!document.querySelector('.gpuview canvas')`, { timeout: 60000 });
    await new Promise((r) => setTimeout(r, 3000));
    console.log(JSON.stringify(await ev(`(() => { const c = document.querySelector('.gpuview canvas'); const b = c.getBoundingClientRect();
      return { rect: [b.left, b.top, b.width, b.height], win: [innerWidth, innerHeight, devicePixelRatio], status: document.querySelector('.gpustatus').textContent, cw: c.width, ch: c.height, disp: getComputedStyle(c).display }; })()`)));
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(out, Buffer.from(shot.data, 'base64'));
} finally {
    await d.close();
    await close();
}
