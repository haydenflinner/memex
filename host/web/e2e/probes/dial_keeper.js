// Probe: can a browser endpoint reach the nina.family keeper right now,
// and does the link stay up? Binds a fresh iroh endpoint on the
// library's relay and dials the keeper id from public/library.json —
// the same path a visitor's sessionStart takes, minus the app.
import { Driver } from '../drive.js';

const BASE = process.env.LIT_PROBE_BASE ?? 'http://localhost:5174/';
const KEEPER = '9e4306f89e9fc158a4cf02b7bb01d6f1fb88a6c0af65e8b5538e5e2933537a13';
const RELAY = 'https://nina.family/?token=313bbf53c4645cf2c1cae2f98b4cdb5a055ff99d';
const HOLD_MS = Number(process.env.LIT_PROBE_HOLD ?? 60_000);

const d = await Driver.launch({ headless: true });
try {
    await d.navigate(BASE);
    const r = await d.eval(
        `(async () => {
            const t0 = performance.now();
            const ms = () => Math.round(performance.now() - t0) + 'ms';
            const out = [];
            try {
                const net = await import('/@fs/Users/wow/code/dsa/host/net/pkg/literate_net.js');
                await net.default();
                const ep = await net.Endpoint.bind(${JSON.stringify(RELAY)});
                out.push('bound ' + ep.id().slice(0, 12));
                await Promise.race([ep.online(), new Promise((_, rej) => setTimeout(() => rej(new Error('online() timeout')), 20000))]);
                out.push('online @ ' + ms());
                try {
                    const conn = await Promise.race([
                        ep.connect(${JSON.stringify(KEEPER)}),
                        new Promise((_, rej) => setTimeout(() => rej(new Error('connect timeout 45s')), 45000)),
                    ]);
                    out.push('CONNECTED ' + conn.pathInfo() + ' @ ' + ms());
                    // Hold the link: does it stay up, or does the keeper drop it?
                    const why = await Promise.race([
                        conn.closed().then(() => 'clean close', (e) => String(e?.message ?? e)),
                        new Promise((r) => setTimeout(() => r('STILL UP'), ${HOLD_MS})),
                    ]);
                    out.push(why + ' @ ' + ms());
                } catch (e) {
                    out.push('DIAL FAIL: ' + (e?.message ?? e) + ' @ ' + ms());
                }
            } catch (e) {
                out.push('SETUP FAIL: ' + (e?.message ?? e));
            }
            return out.join('\\n');
        })()`,
        true,
        HOLD_MS + 90000,
    );
    console.log(r);
    while (d.consoleErrors.length) console.log('console.error:', d.consoleErrors.shift());
} finally {
    await d.close().catch(() => {});
}
