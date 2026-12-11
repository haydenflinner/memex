// Probe: how many leaked indexedDB.open connections until one stalls?
import { spawn } from 'node:child_process';
import { Driver } from '../drive.js';

const vite = spawn('npx', ['vite', '--port', '5199'], {
    cwd: new URL('../..', import.meta.url).pathname,
    stdio: 'pipe',
});
await new Promise((r) => {
    vite.stdout.on('data', (dd) => dd.toString().includes('Local') && r());
    setTimeout(r, 8000);
});
const d = await Driver.launch();
await d.navigate('http://localhost:5199');
try {
    // Phase 1: sequential raw opens, find the stall point.
    const r = await d.eval(`(async () => {
        const t0 = performance.now();
        let n = 0;
        for (; n < 4000; n++) {
            const per = performance.now();
            await new Promise((res, rej) => {
                const req = indexedDB.open('literate', 1);
                req.onsuccess = () => res(req.result);
                req.onerror = () => rej(req.error);
            });
            if (performance.now() - per > 2000) return { stallAt: n, ms: performance.now() - t0 };
        }
        return { n, ms: performance.now() - t0 };
    })()`, true);
    console.log('sequential opens:', JSON.stringify(r));
    // Phase 2: with interleaved readwrite txns like the app's save path.
    const r2 = await d.eval(`(async () => {
        const t0 = performance.now();
        let n = 0;
        for (; n < 3000; n++) {
            const per = performance.now();
            const db = await new Promise((res, rej) => {
                const req = indexedDB.open('literate', 1);
                req.onsuccess = () => res(req.result);
                req.onerror = () => rej(req.error);
            });
            await new Promise((res, rej) => {
                const q = db.transaction('pages', 'readwrite').objectStore('pages').put(new Uint8Array(256), 'probe');
                q.onsuccess = res; q.onerror = () => rej(q.error);
            });
            if (performance.now() - per > 2000) return { stallAt: n, ms: performance.now() - t0 };
        }
        return { n, ms: performance.now() - t0 };
    })()`, true);
    console.log('open+put loop:', JSON.stringify(r2));
} finally {
    await d.close?.();
    vite.kill('SIGKILL');
}
