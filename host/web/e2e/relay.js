// Thin ES-module adapter delegating relay & keeper supervision to pure-Mimas
// `host/web/e2e/relay.lina` (keeps the `startRelay`/`startKeeper` API for the
// 37 existing e2e `.js` suites).
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const e2eDir = dirname(fileURLToPath(import.meta.url));
const root = join(e2eDir, '../../..');
const mimasBin =
    [join(root, 'tools/mimas'), join(root, 'host/target/debug/mimas'), join(root, 'mimas/target/debug/mimas')].find(
        (p) => existsSync(p),
    ) ?? 'mimas';
const relayScript = join(e2eDir, 'relay.lina');

// The iroh submodule's build, else the one host/ builds (the same bin);
// devnet.lina's pick_relay_bin uses the same order.
export const relayBin =
    [join(root, 'deps/iroh/target/debug/iroh-relay'), join(root, 'host/target/debug/iroh-relay')].find((p) => existsSync(p)) ??
    join(root, 'deps/iroh/target/debug/iroh-relay');
export const keeperBin = join(root, 'host/target/debug/literate-keeper');

function spawnSupervised(subArgs, env = {}, cleanup = () => {}) {
    const proc = spawn(mimasBin, ['run', relayScript, '--', ...subArgs, '--owner-pid', String(process.pid)], {
        stdio: ['ignore', 'pipe', 'pipe'],
        env: { ...process.env, LIT_OWNER_PID: String(process.pid), ...env },
    });
    let out = '';
    const ready = new Promise((res, rej) => {
        let buf = '';
        let settled = false;
        const onOut = (d) => {
            const s = String(d);
            out = (out + s).slice(-200000);
            if (settled) return;
            buf += s;
            let nl;
            while ((nl = buf.indexOf('\n')) >= 0) {
                const line = buf.slice(0, nl);
                buf = buf.slice(nl + 1);
                if (line.startsWith('READY ')) {
                    settled = true;
                    res(JSON.parse(line.slice(6)));
                    return;
                }
            }
        };
        proc.stdout.on('data', onOut);
        proc.stderr.on('data', (d) => {
            out = (out + String(d)).slice(-200000);
        });
        proc.once('error', (e) => {
            if (!settled) { settled = true; cleanup(); rej(e); }
        });
        proc.once('exit', (code) => {
            cleanup();
            if (!settled) {
                settled = true;
                rej(new Error(`relay.lina exited (${code}):\n${out.slice(-800)}`));
            }
        });
    });
    const stop = () => {
        try { proc.kill('SIGTERM'); } catch {}
        cleanup();
    };
    return ready.then((info) => ({ ...info, proc, stop, log: () => out }));
}

export async function startRelay({ bind = '127.0.0.1', advertise, port: askedPort = null, config = '', env = {} } = {}) {
    const args = ['relay', '--bind', bind];
    if (advertise) args.push('--advertise', advertise);
    if (askedPort !== null) args.push('--port', String(askedPort));
    let cfgDir = null;
    if (config) {
        cfgDir = mkdtempSync(join(tmpdir(), 'lit-rcfg-'));
        const cfgFile = join(cfgDir, 'extra.toml');
        writeFileSync(cfgFile, config);
        args.push('--config-file', cfgFile);
    }
    return spawnSupervised(args, env, () => {
        if (cfgDir) {
            try { rmSync(cfgDir, { recursive: true, force: true }); } catch {}
            cfgDir = null;
        }
    });
}

export async function startKeeper(
    relayUrl,
    { name = 'keeper', timeout = 30000, dir: keepDir = null, webrtc = false, advertiseRelay = null, devnet = true, http = null, extra = [], env = {} } = {},
) {
    const args = ['keeper', '--relay', relayUrl, '--name', name, '--timeout', String(timeout)];
    if (keepDir) args.push('--dir', keepDir);
    if (webrtc) args.push('--webrtc');
    if (advertiseRelay) args.push('--advertise-relay', advertiseRelay);
    if (!devnet) args.push('--no-devnet');
    if (http) args.push('--http', http);
    for (const e of extra) args.push('--extra', String(e));
    return spawnSupervised(args, env);
}
