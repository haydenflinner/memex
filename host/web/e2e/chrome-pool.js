// Standing Chrome / chrome-headless-shell pool for E2E suites.
//
// Instead of cold-launching Chrome (~1.4s + ~900 MB admission spike) on every
// test, keeps one standing browser per kind (`chrome` or `shell`) with an idle
// auto-shutdown (default 10 min). Each test acquires a completely isolated
// `Target.createBrowserContext({ disposeOnDetach: true })` in ~30-50ms and
// disposes it on close() — zero disk profile wiping, zero cross-test storage
// bleed, and automatic context cleanup even if a test crashes mid-run.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, renameSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { admission } from '../scripts/machine-admit.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export function poolStatePath(kind) {
    return join(tmpdir(), `literate-e2e-pool-${kind}.json`);
}

function pidAlive(pid) {
    if (!Number.isInteger(pid) || pid <= 0) return false;
    try {
        process.kill(pid, 0);
        return true;
    } catch {
        return false;
    }
}

async function fetchJson(url, timeoutMs = 1000) {
    const ctl = new AbortController();
    const t = setTimeout(() => ctl.abort(), timeoutMs);
    try {
        const r = await fetch(url, { signal: ctl.signal });
        return r.ok ? await r.json() : null;
    } catch {
        return null;
    } finally {
        clearTimeout(t);
    }
}

export async function readPoolEntry(kind) {
    const file = poolStatePath(kind);
    if (!existsSync(file)) return null;
    try {
        const entry = JSON.parse(readFileSync(file, 'utf8'));
        if (!entry?.port || !entry?.wsUrl || !pidAlive(entry.chromePid)) return null;
        const ver = await fetchJson(`http://127.0.0.1:${entry.port}/json/version`, 800);
        if (!ver?.webSocketDebuggerUrl) return null;
        return { ...entry, wsUrl: ver.webSocketDebuggerUrl };
    } catch {
        return null;
    }
}

function touchPool(kind) {
    try {
        const now = new Date();
        utimesSync(poolStatePath(kind), now, now);
    } catch {}
}

/** Ensure a standing browser daemon for `kind` ('chrome' | 'shell') is running
 *  and return `{ port, wsUrl, chromePid, keeperPid, kind }`. */
export async function ensurePooledBrowser({ kind, chromeBin, idleMs = Number(process.env.LIT_E2E_IDLE_MS ?? 600000) }) {
    const existing = await readPoolEntry(kind);
    if (existing) {
        touchPool(kind);
        return existing;
    }
    const child = spawn(
        process.execPath,
        [fileURLToPath(import.meta.url), '--daemon', '--kind', kind, '--bin', chromeBin, '--idle-ms', String(idleMs)],
        { detached: true, stdio: 'ignore' },
    );
    child.unref();
    const deadline = Date.now() + 25000;
    while (Date.now() < deadline) {
        const ready = await readPoolEntry(kind);
        if (ready) {
            touchPool(kind);
            return ready;
        }
        await sleep(80);
    }
    throw new Error(`standing ${kind} pool did not become ready within 25s`);
}

/** Create an isolated BrowserContext + about:blank target on a pooled browser.
 *  Keeps `browserWs` open so `disposeOnDetach: true` automatically cleans up
 *  the context even if the caller dies with SIGKILL. */
export async function openPooledTarget({ kind, chromeBin }) {
    const entry = await ensurePooledBrowser({ kind, chromeBin });
    const browserWs = new WebSocket(entry.wsUrl);
    await new Promise((res, rej) => {
        const t = setTimeout(() => rej(new Error(`pooled ${kind} browser WS timeout`)), 5000);
        browserWs.onopen = () => { clearTimeout(t); res(); };
        browserWs.onerror = (e) => { clearTimeout(t); rej(e?.error ?? new Error(`pooled ${kind} browser WS error`)); };
    });
    let seq = 0;
    const pending = new Map();
    browserWs.onmessage = (ev) => {
        const msg = JSON.parse(ev.data);
        if (msg.id && pending.has(msg.id)) {
            const { res, rej } = pending.get(msg.id);
            pending.delete(msg.id);
            msg.error ? rej(new Error(msg.error.message)) : res(msg.result);
        }
    };
    const sendBrowser = (method, params = {}, timeout = 5000) => {
        const id = ++seq;
        browserWs.send(JSON.stringify({ id, method, params }));
        return new Promise((res, rej) => {
            const t = setTimeout(() => {
                pending.delete(id);
                rej(new Error(`pooled CDP ${method} timed out`));
            }, timeout);
            pending.set(id, {
                res: (v) => { clearTimeout(t); res(v); },
                rej: (e) => { clearTimeout(t); rej(e); },
            });
        });
    };
    try {
        const { browserContextId } = await sendBrowser('Target.createBrowserContext', { disposeOnDetach: true });
        const { targetId } = await sendBrowser('Target.createTarget', { url: 'about:blank', browserContextId });
        const targetWsUrl = `ws://127.0.0.1:${entry.port}/devtools/page/${targetId}`;
        const dispose = async () => {
            touchPool(kind);
            try {
                if (browserWs.readyState === WebSocket.OPEN) {
                    await sendBrowser('Target.disposeBrowserContext', { browserContextId }, 2000);
                }
            } catch {}
            try {
                browserWs.close();
            } catch {}
        };
        return { targetWsUrl, dispose, entry };
    } catch (e) {
        try { browserWs.close(); } catch {}
        throw e;
    }
}

export async function stopPooledBrowsers() {
    const stopped = [];
    for (const kind of ['chrome', 'shell']) {
        const file = poolStatePath(kind);
        if (!existsSync(file)) continue;
        try {
            const entry = JSON.parse(readFileSync(file, 'utf8'));
            for (const pid of [entry.chromePid, entry.keeperPid]) {
                try { if (pid) process.kill(-pid, 'SIGKILL'); } catch {}
                try { if (pid) process.kill(pid, 'SIGKILL'); } catch {}
            }
            if (entry.profile) rmSync(entry.profile, { recursive: true, force: true });
            rmSync(file, { force: true });
            stopped.push(kind);
        } catch {}
    }
    return stopped;
}

// ── Daemon entrypoint ───────────────────────────────────────────────────────
async function runDaemon() {
    const arg = (name, def = null) => {
        const i = process.argv.indexOf(name);
        return i >= 0 ? process.argv[i + 1] : def;
    };
    const kind = arg('--kind', 'chrome');
    const chromeBin = arg('--bin');
    const idleMs = Number(arg('--idle-ms', '600000'));
    if (!chromeBin) process.exit(2);

    // If another daemon beat us to it, exit cleanly.
    if (await readPoolEntry(kind)) process.exit(0);

    const shell = kind === 'shell';
    const adm = await admission(shell ? 'chrome-headless-shell' : 'chrome-for-testing', shell ? 150 : 900);
    if (!adm.ok) process.exit(1);

    const profile = mkdtempSync(join(tmpdir(), `literate-e2e-pool-${kind}-`));
    const args = [
        shell ? '--headless' : '--headless=new',
        '--no-first-run',
        '--no-default-browser-check',
        `--user-data-dir=${profile}`,
        '--remote-debugging-port=0',
        '--disable-background-timer-throttling',
        '--disable-backgrounding-occluded-windows',
        '--disable-renderer-backgrounding',
        '--mute-audio',
        'about:blank',
    ];
    const proc = spawn(chromeBin, args, { detached: true, stdio: 'ignore' });
    const stateFile = poolStatePath(kind);

    let cleaned = false;
    const cleanup = () => {
        if (cleaned) return;
        cleaned = true;
        try { if (proc.pid) process.kill(-proc.pid, 'SIGKILL'); } catch {}
        try { proc.kill('SIGKILL'); } catch {}
        try {
            if (existsSync(stateFile)) {
                const cur = JSON.parse(readFileSync(stateFile, 'utf8'));
                if (cur.keeperPid === process.pid) rmSync(stateFile, { force: true });
            }
        } catch {}
        try { rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 120 }); } catch {}
    };
    process.on('exit', cleanup);
    for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(sig, () => { cleanup(); process.exit(0); });
    proc.on('exit', () => { cleanup(); process.exit(0); });

    const portFile = join(profile, 'DevToolsActivePort');
    let port = 0;
    for (let i = 0; i < 200 && !port; i++) {
        if (proc.exitCode !== null) { cleanup(); process.exit(1); }
        await sleep(80);
        if (existsSync(portFile)) port = parseInt(readFileSync(portFile, 'utf8').split('\n')[0], 10);
    }
    if (!port) { cleanup(); process.exit(1); }

    let ver = null;
    for (let i = 0; i < 60 && !ver?.webSocketDebuggerUrl; i++) {
        ver = await fetchJson(`http://127.0.0.1:${port}/json/version`, 800);
        if (!ver?.webSocketDebuggerUrl) await sleep(80);
    }
    if (!ver?.webSocketDebuggerUrl) { cleanup(); process.exit(1); }

    const tmpState = `${stateFile}.${process.pid}.tmp`;
    writeFileSync(
        tmpState,
        JSON.stringify({
            keeperPid: process.pid,
            chromePid: proc.pid,
            port,
            wsUrl: ver.webSocketDebuggerUrl,
            kind,
            profile,
            startedAt: Date.now(),
        }),
    );
    renameSync(tmpState, stateFile);

    let lastActive = Date.now();
    const timer = setInterval(async () => {
        if (!pidAlive(proc.pid)) { cleanup(); process.exit(0); }
        try {
            const mt = statSync(stateFile).mtimeMs;
            if (mt > lastActive) lastActive = mt;
        } catch {
            // State file removed externally (e.g. tools/e2e-vite stop)
            cleanup();
            process.exit(0);
        }
        const list = await fetchJson(`http://127.0.0.1:${port}/json/list`, 1000);
        if (!list) { cleanup(); process.exit(0); }
        const pages = list.filter((t) => t.type === 'page');
        const active = pages.length > 1 || pages.some((p) => p.url && p.url !== 'about:blank');
        if (active) lastActive = Date.now();
        if (Date.now() - lastActive >= idleMs) {
            clearInterval(timer);
            cleanup();
            process.exit(0);
        }
    }, 15000);
}

if (process.argv.includes('--daemon')) {
    void runDaemon();
}
