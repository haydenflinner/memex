import { Driver } from '../../web/e2e/drive.js';
const d = await Driver.launch({ headless: true, args: ['--force-webrtc-ip-handling-policy=default'] });
try {
    // Non-secure origin over tailscale, the shape a Windows browser sees.
    const host = process.env.PROBE_TAILNET_HOST;
    if (!host) throw new Error('set PROBE_TAILNET_HOST to the tailnet address that serves the probe');
    await d.navigate('http://' + host + ':8321/probe/index.html?relay=https%3A%2F%2Fnina.family%2F%3Ftoken%3D313bbf53c4645cf2c1cae2f98b4cdb5a055ff99d&ice=1&role=host');
    await d.waitFor('window.__probe && (__probe.ticket || __probe.err)', { timeout: 60000 });
    await new Promise(r => setTimeout(r, 7000));
    const lines = await d.eval('__probe.lines');
    console.log(lines.join('\n'));
    console.log('--- consoleAll ---');
    for (const l of d.consoleAll ?? []) console.log(l);
} finally { await d.close(); }
