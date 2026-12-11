// Thin ES-module shim delegating to pure-Mimas `host/web/scripts/machine-admit.lina`.
import { execFileSync, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptsDir = dirname(fileURLToPath(import.meta.url));
const root = join(scriptsDir, '../../..');
const mimasBin =
    [join(root, 'tools/mimas'), join(root, 'host/target/debug/mimas'), join(root, 'mimas/target/debug/mimas')].find(
        (p) => existsSync(p),
    ) ?? 'mimas';
const admitScript = join(scriptsDir, 'machine-admit.lina');

export function machineState(env = process.env) {
    const out = execFileSync(mimasBin, ['run', admitScript, '--', 'state', '--json'], { env, encoding: 'utf8' });
    return JSON.parse(out.trim());
}

export function admission(
    species,
    estimatedMb,
    {
        env = process.env,
        minFreePercent,
        maxSwapPercent,
        waitMs,
        pollMs,
        log = console.warn,
    } = {},
) {
    const args = ['run', admitScript, '--', 'admit', '--species', String(species), '--mb', String(estimatedMb), '--json'];
    if (minFreePercent !== undefined) args.push('--min-free', String(minFreePercent));
    if (maxSwapPercent !== undefined) args.push('--max-swap', String(maxSwapPercent));
    if (waitMs !== undefined) args.push('--wait-ms', String(waitMs));
    if (pollMs !== undefined) args.push('--poll-ms', String(pollMs));
    return new Promise((resolve, reject) => {
        const p = spawn(mimasBin, args, { env, stdio: ['ignore', 'pipe', 'pipe'] });
        let out = '', err = '';
        p.stdout.on('data', (d) => (out += d));
        p.stderr.on('data', (d) => {
            err += d;
            for (const line of String(d).split('\n')) {
                const clean = line.replace(/\x1b\[[0-9;]*[A-Za-z]/g, '').trim();
                if (clean && !/^\d+ ops$/.test(clean)) log(line);
            }
        });
        p.on('error', reject);
        p.on('exit', (code) => {
            try {
                resolve(JSON.parse(out.trim()));
            } catch (e) {
                reject(new Error(`machine-admit.lina exited ${code}: ${err || out || e.message}`));
            }
        });
    });
}
