// Thin ES-module shim delegating to pure-Mimas `host/web/e2e/owner-reaper.lina`.
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const e2eDir = dirname(fileURLToPath(import.meta.url));
const root = join(e2eDir, '../../..');
const mimasBin =
    [join(root, 'tools/mimas'), join(root, 'host/target/debug/mimas'), join(root, 'mimas/target/debug/mimas')].find(
        (p) => existsSync(p),
    ) ?? 'mimas';
const reaperScript = join(e2eDir, 'owner-reaper.lina');

export function reapWithOwner(proc, { ownerPid = process.pid, group = false } = {}) {
    if (!proc?.pid) return () => {};
    const reaper = spawn(
        mimasBin,
        ['run', reaperScript, '--', String(ownerPid), String(proc.pid), group ? '1' : '0'],
        { detached: true, stdio: 'ignore' },
    );
    reaper.unref();
    const onExit = () => {
        try {
            if (group) process.kill(-proc.pid, 'SIGKILL');
            else proc.kill('SIGKILL');
        } catch {}
    };
    process.once('exit', onExit);
    return () => {
        process.removeListener('exit', onExit);
        try { reaper.kill('SIGKILL'); } catch {}
    };
}
