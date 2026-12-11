// Bridge auth for a thin body's /agent/* bridge (🔒/bridge-auth).
//
// A thin refuses every request except `GET /agent/health` that does not
// carry its bridge token, and every POST whose content-type is not
// application/json. The thin writes the token to
// `$NINA_BRIDGE_DIR/<port>.token` (default `~/.nina/bridge/<port>.token`);
// `NINA_BRIDGE_TOKEN` is the fallback when that file is unreadable. A
// browser body's bridge ignores the header, so callers send it to every
// bridge.
import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

export function bridgeTokenDir() {
    return process.env.NINA_BRIDGE_DIR || join(homedir(), '.nina', 'bridge');
}

/// The bridge token for a port, or '' when none is readable.
export function bridgeToken(port) {
    try {
        return readFileSync(join(bridgeTokenDir(), `${Number(port)}.token`), 'utf8').trim();
    } catch {
        return process.env.NINA_BRIDGE_TOKEN || '';
    }
}

/// Headers for one bridge request. `port` may be a number or a bridge URL.
export function bridgeHeaders(port, json = true) {
    if (typeof port === 'string' && port.includes('://')) port = new URL(port).port || 80;
    const h = {};
    const t = bridgeToken(port);
    if (t) h['x-nina-bridge-token'] = t;
    if (json) h['content-type'] = 'application/json';
    return h;
}
