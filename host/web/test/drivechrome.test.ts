// node test/drivechrome.test.ts. Two e2e harness papercuts from the
// vannevar night (docs/devlog/bridge-papercuts-2026-12-03.md):
// - e2e/drive.js `findChrome` named a fixed list of Playwright revisions.
//   The cache held only chromium-1248, so every run fell back to the
//   owner's own Chrome. It now takes the newest `chromium-*` in the cache.
// - e2e/live.js left Chrome running when its boot timed out. Its boot now
//   runs inside `closeOnFail`, which closes the driver on any throw.
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildChromeArgs, closeOnFail, Driver, findChrome, findShell, newestFirst, parseChromeArgs } from '../e2e/drive.js';

let fails = 0;
const ok = (name: string, cond: boolean, detail = '') => {
    console.log(`${cond ? 'ok  ' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) fails++;
};

// ── newestFirst ───────────────────────────────────────────────────
const cache = ['ffmpeg-1013', 'chromium-1208', 'chromium_headless_shell-1248', 'chromium-1248', 'chromium-999', 'chromium-1234', 'chromium-next'];
ok('newest chromium first, by number', JSON.stringify(newestFirst(cache, 'chromium-')) === JSON.stringify(['chromium-1248', 'chromium-1234', 'chromium-1208', 'chromium-999']), JSON.stringify(newestFirst(cache, 'chromium-')));
ok('the headless shell is its own prefix', JSON.stringify(newestFirst(cache, 'chromium_headless_shell-')) === JSON.stringify(['chromium_headless_shell-1248']));

// ── findChrome / findShell against a fake Playwright cache ─────────
const home = mkdtempSync(join(tmpdir(), 'drivechrome-'));
const pw = join(home, 'Library/Caches/ms-playwright');
const chromeIn = (rev: string) => join(pw, `chromium-${rev}`, 'chrome-mac-arm64', 'Google Chrome for Testing.app', 'Contents/MacOS/Google Chrome for Testing');
const shellIn = (rev: string) => join(pw, `chromium_headless_shell-${rev}`, 'chrome-headless-shell-mac-arm64', 'chrome-headless-shell');
const touch = (p: string) => {
    mkdirSync(dirname(p), { recursive: true });
    writeFileSync(p, '');
};
touch(chromeIn('1248'));
touch(chromeIn('1300'));
mkdirSync(join(pw, 'chromium-1350'), { recursive: true }); // a half-installed revision: no binary
touch(shellIn('999'));
touch(shellIn('1248'));
const saved = { HOME: process.env.HOME, CHROME: process.env.LITERATE_E2E_CHROME, SHELL: process.env.LITERATE_E2E_SHELL_BIN };
try {
    process.env.HOME = home;
    delete process.env.LITERATE_E2E_CHROME;
    delete process.env.LITERATE_E2E_SHELL_BIN;
    ok('findChrome takes the newest revision that has a binary', findChrome() === chromeIn('1300'), findChrome());
    ok('findShell sorts by number, not by text', findShell() === shellIn('1248'), findShell());
    const own = join(home, 'my-chrome');
    touch(own);
    process.env.LITERATE_E2E_CHROME = own;
    ok('LITERATE_E2E_CHROME still wins', findChrome() === own, findChrome());
} finally {
    process.env.HOME = saved.HOME;
    if (saved.CHROME === undefined) delete process.env.LITERATE_E2E_CHROME;
    else process.env.LITERATE_E2E_CHROME = saved.CHROME;
    if (saved.SHELL !== undefined) process.env.LITERATE_E2E_SHELL_BIN = saved.SHELL;
    rmSync(home, { recursive: true, force: true });
}

// On a machine whose cache holds a Chrome for Testing, the real lookup
// must find it (this one fell back to /Applications for weeks).
const realPw = join(process.env.HOME ?? '', 'Library/Caches/ms-playwright');
let realHas = false;
try {
    realHas = newestFirst(readdirSync(realPw), 'chromium-').length > 0;
} catch {}
if (realHas && !process.env.LITERATE_E2E_CHROME)
    ok('the real cache gives Chrome for Testing', findChrome().endsWith('/Google Chrome for Testing'), findChrome());

// ── closeOnFail ───────────────────────────────────────────────────
const fakeDriver = () => {
    const d = { closed: 0, close: async () => void d.closed++ };
    return d;
};
let alsoRan = 0;
const d1 = fakeDriver();
let err = '';
try {
    await closeOnFail(d1, async () => {
        throw new Error('waitFor timed out after 240000ms');
    }, () => void alsoRan++);
} catch (e) {
    err = String((e as Error).message);
}
ok('a failed boot closes the driver', d1.closed === 1, String(d1.closed));
ok('…runs the extra cleanup (vite)', alsoRan === 1, String(alsoRan));
ok('…and passes the error on', err === 'waitFor timed out after 240000ms', err);
const d2 = fakeDriver();
const v = await closeOnFail(d2, async () => 42, () => void alsoRan++);
ok('a boot that works keeps the driver open', v === 42 && d2.closed === 0 && alsoRan === 1);
const d3 = { close: async () => { throw new Error('Browser.close refused'); } };
let err3 = '';
try {
    await closeOnFail(d3, async () => { throw new Error('boot'); });
} catch (e) {
    err3 = String((e as Error).message);
}
ok('a close that throws does not hide the boot error', err3 === 'boot', err3);

// live.js runs its boot through closeOnFail and exits after it.
const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const live = readFileSync(join(web, 'e2e/live.js'), 'utf8');
const boot = live.slice(live.indexOf('await closeOnFail(driver'), live.indexOf('}, close).catch('));
ok('live.js boots inside closeOnFail', boot.includes("driver.waitFor('window.__lit && __lit.cards !== undefined'") && boot.includes('driver.navigate(appUrl)'), boot.slice(0, 120));
ok('live.js parses LIT_CHROME_ARGS with parseChromeArgs', live.includes('parseChromeArgs(process.env.LIT_CHROME_ARGS'), 'raw split');

// ── space-containing Chrome profile / user-data-dir args ──────────
{
    const winProfile = 'C:\\Work\\alice\\my workspace\\dsa\\host\\web\\.liveprofile\\';
    const argv = buildChromeArgs({ headless: true, shell: false, profile: winProfile, extra: ['--window-size=1600,1200'] });
    const want = '--user-data-dir=C:\\Work\\alice\\my workspace\\dsa\\host\\web\\.liveprofile';
    ok('buildChromeArgs preserves spaces and trims trailing backslash in --user-data-dir', argv.includes(want), JSON.stringify(argv));
    ok('buildChromeArgs does not split space-containing profile into stray args', !argv.includes('workspace\\dsa\\host\\web\\.liveprofile'), JSON.stringify(argv));

    const parsed = parseChromeArgs('--force-webrtc-ip-handling-policy=default --user-data-dir="C:\\Work\\alice\\my workspace\\prof" \'--flag=two words\'');
    ok(
        'parseChromeArgs keeps quoted space-containing flags intact',
        JSON.stringify(parsed) ===
            JSON.stringify(['--force-webrtc-ip-handling-policy=default', '--user-data-dir=C:\\Work\\alice\\my workspace\\prof', '--flag=two words']),
        JSON.stringify(parsed),
    );

    const echoed = spawnSync(
        process.execPath,
        ['-e', 'process.stdout.write(JSON.stringify(process.argv.slice(1)))', '--', ...argv],
        { encoding: 'utf8', shell: false },
    );
    const received = echoed.status === 0 ? JSON.parse(echoed.stdout) : [];
    ok('spawn(shell: false) delivers space-containing --user-data-dir intact as one argv item', received.includes(want), JSON.stringify(received));
}

// ── waitForApp fail-fast & filtered boot ────────────────────────────────────
{
    const d = new Driver();
    d.uncaughtExceptions = [];
    d.eval = async () => false;
    setTimeout(() => {
        d.uncaughtExceptions.push({ at: Date.now(), desc: 'ReferenceError: boom is not defined\n    at App.svelte:1:1' });
    }, 60);
    const t0 = Date.now();
    let msg = '';
    try {
        await d.waitForApp({ timeout: 5000, exceptionGrace: 100 });
    } catch (e) {
        msg = String((e as Error).message);
    }
    const elapsed = Date.now() - t0;
    ok('waitForApp aborts fast on uncaught JS exception', elapsed < 1500 && msg.includes('ReferenceError: boom'), `${elapsed}ms: ${msg}`);

    // Respects failFast: false (falls through to normal timeout)
    const d2 = new Driver();
    d2.uncaughtExceptions = [{ at: Date.now() - 5000, desc: 'TypeError: ignored' }];
    d2.eval = async () => false;
    let msg2 = '';
    try {
        await d2.waitForApp({ timeout: 150, failFast: false });
    } catch (e) {
        msg2 = String((e as Error).message);
    }
    ok('waitForApp failFast:false preserves timeout behavior', msg2.includes('waitFor timed out'), msg2);

    // boot() with filtered bundle array appends ?bundle=... and waits for only those names
    const calls: string[] = [];
    const d3 = new Driver();
    d3.navigate = async (u: string) => void calls.push(`nav:${u}`);
    d3.waitForApp = async () => void calls.push('app');
    d3.waitForBundle = async (opts?: { names?: string[] }) => void calls.push(`bundle:${JSON.stringify(opts?.names ?? null)}`);
    await d3.boot('http://127.0.0.1:5173/', { bundle: ['rec-kit', 'recursion-schemes-guide'] });
    ok(
        'boot({ bundle: [...] }) passes ?bundle=... and waits only for those names',
        calls[0] === 'nav:http://127.0.0.1:5173/?bundle=rec-kit%2Crecursion-schemes-guide' &&
            calls[1] === 'app' &&
            calls[2] === 'bundle:["rec-kit","recursion-schemes-guide"]',
        JSON.stringify(calls),
    );

    const calls2: string[] = [];
    const d4 = new Driver();
    d4.navigate = async (u: string) => void calls2.push(`nav:${u}`);
    d4.waitForApp = async () => void calls2.push('app');
    d4.waitForBundle = async () => void calls2.push('bundle');
    await d4.boot('http://127.0.0.1:5173/', { nomint: true });
    ok(
        'boot({ nomint: true }) appends ?nomint=1 and skips waitForBundle',
        calls2[0] === 'nav:http://127.0.0.1:5173/?nomint=1' && calls2.length === 2,
        JSON.stringify(calls2),
    );
}

console.log(`drivechrome: ${fails === 0 ? 'all ok' : `${fails} FAILURES`}`);
process.exit(fails ? 1 : 0);
