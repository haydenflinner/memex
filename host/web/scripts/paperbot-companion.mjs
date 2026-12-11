#!/usr/bin/env node
// Local paperbot companion prototype: newline-delimited JSON over TCP and
// browser-accessible JSON WebSocket frames. The simulated endpoint inside
// this process enforces the machine-side safety contract. This is not an
// ESP32 and proves no hardware timing.
//
//   node scripts/paperbot-companion.mjs --port 4319 --ws-port 4320
//
// The WebSocket port is the browser effect-port boundary. A small simulated
// perception source emits timestamped `paper-slider` observations at 20Hz;
// they are simulation input, not camera evidence. The same command/lease
// semantics map to USB serial or UDP on an ESP32; a reflex module pushed to
// wasm3/WAMR would consume observations on the endpoint instead of returning
// actuator commands over the network.
import net from 'node:net';
import crypto from 'node:crypto';
import { SimEndpoint, decodeMsg, encodeMsg } from '../src/paperbotproto.ts';

const args = process.argv.slice(2);
const opt = (name, fallback) => Number(args[args.indexOf(name) + 1] || fallback);
const port = opt('--port', 4319);
const wsPort = opt('--ws-port', 4320);
const endpoint = new SimEndpoint({ name: `host-sim:${port}` });

const clients = new Set();
function broadcast(msg) {
    for (const c of [...clients]) {
        try { c.send(msg); } catch { clients.delete(c); }
    }
}
function endpointIn(msg, now = Date.now()) {
    for (const out of endpoint.receive(msg, now)) broadcast(out);
}

function tcpServer() {
    return net.createServer((sock) => {
        sock.setNoDelay(true);
        const client = { send: (msg) => sock.write(encodeMsg(msg)) };
        clients.add(client);
        sock.write(encodeMsg(endpoint.caps()));
        let buf = '';
        sock.on('data', (data) => {
            buf += data.toString('utf8');
            for (;;) {
                const nl = buf.indexOf('\n');
                if (nl < 0) break;
                const line = buf.slice(0, nl).trim();
                buf = buf.slice(nl + 1);
                if (!line) continue;
                try { endpointIn(decodeMsg(line)); } catch (e) {
                    broadcast(endpoint.error('bad-json', String(e.message ?? e), Date.now()));
                }
            }
        });
        sock.on('error', () => {}); // a dropped thin client must not kill the endpoint
        sock.on('close', () => clients.delete(client));
    });
}

// Minimal RFC6455 server for text frames. Browser clients mask their frames;
// the messages here are small enough that fragmentation is intentionally not
// implemented, and a fragmented frame is closed as unsupported.
const WS_GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';
function wsFrame(text, op = 1) {
    const payload = Buffer.from(text, 'utf8');
    let head;
    if (payload.length < 126) head = Buffer.from([0x80 | op, payload.length]);
    else if (payload.length < 65536) {
        head = Buffer.alloc(4);
        head[0] = 0x80 | op;
        head[1] = 126;
        head.writeUInt16BE(payload.length, 2);
    } else {
        head = Buffer.alloc(10);
        head[0] = 0x80 | op;
        head[1] = 127;
        head.writeBigUInt64BE(BigInt(payload.length), 2);
    }
    return Buffer.concat([head, payload]);
}
function wsClose(sock) {
    try { sock.end(wsFrame('', 8)); } catch {}
}
function originAllowed(origin) {
    // WebSocket has no CORS preflight. This prototype is a loopback device
    // port: browser origins must themselves be loopback Nina development
    // pages (or the deployed Nina origin); non-browser local clients with no
    // Origin are allowed because the machine boundary is already local.
    if (!origin) return true;
    try {
        const u = new URL(origin);
        return u.origin === 'https://nina.family' || u.hostname === 'localhost' || u.hostname === '127.0.0.1' || u.hostname === '[::1]' || u.hostname.endsWith('.localhost');
    } catch {
        return false;
    }
}
function wsServer() {
    return net.createServer((sock) => {
        let upgraded = false;
        let buf = Buffer.alloc(0);
        let client = null;
        const close = () => {
            if (client) clients.delete(client);
            sock.destroy();
        };
        sock.on('data', (chunk) => {
            buf = Buffer.concat([buf, chunk]);
            if (!upgraded) {
                const end = buf.indexOf('\r\n\r\n');
                if (end < 0) {
                    if (buf.length > 8192) close();
                    return;
                }
                const head = buf.slice(0, end).toString('utf8');
                buf = buf.slice(end + 4);
                const lines = head.split('\r\n');
                const headers = Object.fromEntries(lines.slice(1).map((l) => {
                    const i = l.indexOf(':');
                    return i < 0 ? null : [l.slice(0, i).trim().toLowerCase(), l.slice(i + 1).trim()];
                }).filter(Boolean));
                const key = headers['sec-websocket-key'];
                const upgrade = headers.upgrade?.toLowerCase() === 'websocket';
                if (!lines[0].startsWith('GET /') || !upgrade || !key || !originAllowed(headers.origin)) {
                    sock.end('HTTP/1.1 403 Forbidden\r\nconnection: close\r\n\r\n');
                    return;
                }
                const accept = crypto.createHash('sha1').update(key + WS_GUID).digest('base64');
                sock.write(`HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: ${accept}\r\n\r\n`);
                upgraded = true;
                client = { send: (msg) => sock.write(wsFrame(JSON.stringify(msg))) };
                clients.add(client);
                client.send(endpoint.caps());
            }
            if (!upgraded) return;
            for (;;) {
                if (buf.length < 2) return;
                const b0 = buf[0];
                const b1 = buf[1];
                const fin = !!(b0 & 0x80);
                const op = b0 & 0x0f;
                const masked = !!(b1 & 0x80);
                let len = b1 & 0x7f;
                let at = 2;
                if (len === 126) {
                    if (buf.length < at + 2) return;
                    len = buf.readUInt16BE(at);
                    at += 2;
                } else if (len === 127) {
                    if (buf.length < at + 8) return;
                    len = Number(buf.readBigUInt64BE(at));
                    at += 8;
                }
                const maskLen = masked ? 4 : 0;
                if (buf.length < at + maskLen + len) return;
                let payload = buf.slice(at + maskLen, at + maskLen + len);
                if (masked) {
                    const mask = buf.slice(at, at + 4);
                    payload = Buffer.from(payload.map((b, i) => b ^ mask[i % 4]));
                }
                buf = buf.slice(at + maskLen + len);
                if (op === 8) return close();
                if (op === 9) {
                    sock.write(wsFrame(payload.toString('utf8'), 10));
                    continue;
                }
                if (op !== 1 || !fin) {
                    wsClose(sock);
                    return;
                }
                try { endpointIn(decodeMsg(payload.toString('utf8'))); } catch (e) {
                    broadcast(endpoint.error('bad-json', String(e.message ?? e), Date.now()));
                }
            }
        });
        sock.on('error', () => {});
        sock.on('close', () => { if (client) clients.delete(client); });
    });
}

tcpServer().listen(port, '127.0.0.1', () => {
    console.log(`paperbot companion host-sim listening on tcp://127.0.0.1:${port}`);
});
wsServer().listen(wsPort, '127.0.0.1', () => {
    console.log(`paperbot companion browser port listening on ws://127.0.0.1:${wsPort}/paperbot`);
});

// The machine endpoint owns actuator integration and watchdog behavior.
// Telemetry is machine-originated truth, not client input.
setInterval(() => {
    const now = Date.now();
    endpoint.step(20, now);
}, 20);
setInterval(() => broadcast(endpoint.state(Date.now())), 100);

// Simulated paper-control perception. This stands in for a camera/perception
// producer only so the cross-process seam can be exercised; it is not camera
// evidence. The waveform moves continuously enough that capture age,
// network/ingest delay, command latency, and visible feedback are all visible.
let obsSeq = 1;
setInterval(() => {
    const now = Date.now();
    // A held position with occasional step edges, closer to a paper slider
    // than a sine sweep and much easier to attribute in a latency proof.
    const value = Math.floor(now / 1800) % 2 ? 0.78 : 0.22;
    broadcast({
        type: 'obs',
        writer: 'sim-camera',
        lease: 0,
        firstSeq: obsSeq++,
        sent: now,
        obs: [{ id: 'paper-slider', captured: now, value, confidence: 0.95 }],
    });
}, 50);

process.on('SIGTERM', () => process.exit(0));
process.on('SIGINT', () => process.exit(0));
