import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

// start-presence.sh runs on the Linux hosts and uses GNU flags (`stat -c`,
// `mv -T`). On a Mac, put GNU coreutils' g-prefixed tools first on PATH.
function gnuCoreutilsPath(): string | null {
    const path = process.env.PATH ?? '';
    if (process.platform !== 'darwin') return path;
    const which = (name: string) => spawnSync('/bin/sh', ['-c', `command -v ${name}`], { encoding: 'utf8' }).stdout.trim();
    const tools = ['stat', 'mv'].map((t) => [t, which(`g${t}`)] as const);
    if (tools.some(([, at]) => !at)) return null;
    const shim = mkdtempSync(join(tmpdir(), 'gnu-shim-'));
    for (const [t, at] of tools) symlinkSync(at, join(shim, t));
    return `${shim}:${path}`;
}
const gnuPath = gnuCoreutilsPath();

// r[verify society.webhook.host]
test('a managed body restores its own state once and starts without a bridge', { skip: gnuPath === null && 'needs GNU coreutils (gstat, gmv) on macOS' }, () => {
    const root = mkdtempSync(join(tmpdir(), 'managed-presence-'));
    try {
        const person = 'a'.repeat(64);
        const config = join(root, person);
        const stateDir = join(root, 'state');
        const importDir = join(config, 'import');
        const seed = join(importDir, 'thin-state.json');
        const state = join(stateDir, 'thin-state.json');
        const thin = join(root, 'thin');
        mkdirSync(config);
        mkdirSync(stateDir, { mode: 0o700 });
        mkdirSync(importDir, { mode: 0o700 });
        const credentials = join(root, 'credentials');
        mkdirSync(credentials, { mode: 0o700 });
        const initialState = 'a'.repeat(1024 * 1024 + 1);
        writeFileSync(seed, initialState, { mode: 0o600 });
        writeFileSync(thin, '#!/bin/sh\nprintf "%s\\n" "$NINA_WEBHOOK_PERSON" "$@"\n', { mode: 0o700 });
        const launcher = readFileSync(new URL('../../deploy/start-presence.sh', import.meta.url), 'utf8')
            .replace('/etc/nina/presences', root)
            .replace('/srv/lit/nina/presences/literate-thin', thin)
.replace('setpriv --reuid="$uid" --regid="$gid" --clear-groups', '');
        const run = (...args: string[]) => {
            const result = spawnSync('/bin/sh', ['-s', '--', person, ...args], {
                input: launcher,
                encoding: 'utf8',
                env: {
                    PATH: gnuPath!,
                    STATE_DIRECTORY: stateDir,
                    NINA_KEEPER_ID: 'keeper',
                    NINA_KEEPER_TICKET: 'ticket',
                    NINA_NOTE_WEBHOOK_URL: 'https://receiver.example/',
                    NINA_REQUEST_WEBHOOK_AUTH: 'bearer',
                    // systemd's LoadCredential directory: the PIN-spliced request handler (1f08e8a85)
                    CREDENTIALS_DIRECTORY: credentials,
                },
            });
            assert.equal(result.status, 0, result.stderr);
            return result.stdout;
        };
        const launch = () => {
            assert.deepEqual(run().trimEnd().split('\n'), [
                person, '--no-bridge', '--state', state, '--host', 'keeper', '--ticket', 'ticket',
                '--note-webhook', join(config, 'on-note.lina'), '--request-webhook', join(credentials, 'request-handler'),
            ]);
        };
        run('--seed');
        launch();
        assert.equal(readFileSync(state, 'utf8'), initialState);
        assert.equal(statSync(state).mode & 0o777, 0o600);
        writeFileSync(state, 'updated state');
        rmSync(seed);
        run('--seed');
        launch();
        assert.equal(readFileSync(state, 'utf8'), 'updated state');
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
});
