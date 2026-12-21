// node test/taglease.test.ts [--cross-machine] [--hits 24] [--vps big-vps] [--json]
//
// Thin Node integration & cross-machine latency harness for the Multi-Device
// AprilTag Desk-Dispenser Demo. All lease, dispenser-hit, particle-burst, CSV,
// and percentile logic comes from pure Mimas (`host/web/memex/taglease.lina` ->
// `src/taglease.gen.ts`), AprilTag detection from `host/web/memex/tagdetect.lina`
// (`src/tagdetect.ts`), and CRDT sync from `PageHandle` (`host/wasm/pkg-lite`).
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { detectTags, type TagHit } from '../src/tagdetect.ts';
import {
    defaultDispenserConfig,
    dispenserEngineNew,
    dispenserStepFrame,
    hitRowToCsv,
    leaseAcquireOrRenew,
    leaseCanEmit,
    leaseEmpty,
    leaseHandoff,
    leaseMerge,
    leaseRelease,
    percentileSorted,
    spawnBurst,
    stepParticles,
    type CameraLease,
    type HitRow,
    type TagObs,
} from '../src/taglease.gen.ts';
import { place, render, reseed } from './tagrender.ts';

const here = path.dirname(fileURLToPath(import.meta.url));
const webDir = path.resolve(here, '..');
const rootDir = path.resolve(webDir, '../..');

const argv = process.argv.slice(2);
const crossMachine = argv.includes('--cross-machine') || process.env.DISPENSER_CROSS_MACHINE === '1';
const jsonOut = argv.includes('--json');
const hitsFlagIdx = argv.indexOf('--hits');
const benchHits = hitsFlagIdx >= 0 ? Math.max(20, Number(argv[hitsFlagIdx + 1]) || 24) : 24;
const vpsIdx = argv.indexOf('--vps');
const vpsHost = vpsIdx >= 0 ? argv[vpsIdx + 1] : (process.env.DISPENSER_VPS_HOST ?? 'big-vps');
const vpsAddrIdx = argv.indexOf('--vps-ip');
const vpsIp = vpsAddrIdx >= 0 ? argv[vpsAddrIdx + 1] : (process.env.DISPENSER_VPS_IP ?? '');
if (crossMachine && !vpsIp) {
    console.error('--cross-machine needs --vps-ip or DISPENSER_VPS_IP: the tailnet address of the VPS');
    process.exit(2);
}

let failed = 0;
let passed = 0;
function ok(name: string, cond: boolean, detail = ''): void {
    if (cond) {
        passed++;
        if (!jsonOut) console.log(`ok   ${name}`);
    } else {
        failed++;
        console.error(`FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
}

function tagHitToObs(h: TagHit): TagObs {
    const [c0, c1, c2, c3] = h.corners;
    const cx = (c0.x + c1.x + c2.x + c3.x) / 4;
    const cy = (c0.y + c1.y + c2.y + c3.y) / 4;
    const side =
        (Math.hypot(c1.x - c0.x, c1.y - c0.y) +
            Math.hypot(c2.x - c1.x, c2.y - c1.y) +
            Math.hypot(c3.x - c2.x, c3.y - c2.y) +
            Math.hypot(c0.x - c3.x, c0.y - c3.y)) /
        4;
    return { id: h.id, cx, cy, side, hamming: h.hamming };
}

type WasmMod = {
    default: (arg: { module_or_path: Buffer }) => Promise<unknown>;
    PageHandle: {
        empty(): PageHandleLike;
        load(bytes: Uint8Array): PageHandleLike;
    };
};

interface PageHandleLike {
    addCard(x: number, y: number, w: number, kind: string, text: string): string;
    cardsJson(): string;
    spliceCard(id: string, index: number, del: number, text: string): void;
    vvBytes(): Uint8Array;
    exportSince(vv: Uint8Array): Uint8Array;
    importUpdate(bytes: Uint8Array): void;
    save(): Uint8Array;
    free(): void;
}

async function loadLiteWasm(): Promise<WasmMod> {
    const wasmDir = path.join(rootDir, 'host/wasm/pkg-lite');
    const mod = (await import(pathToFileURL(path.join(wasmDir, 'literate_wasm.js')).href)) as WasmMod;
    await mod.default({ module_or_path: fs.readFileSync(path.join(wasmDir, 'literate_wasm_bg.wasm')) });
    return mod;
}

function getCardText(page: PageHandleLike, cardId: string): string {
    const cards = JSON.parse(page.cardsJson()) as Array<{ id: string; text: string }>;
    return cards.find((c) => c.id === cardId)?.text ?? '';
}

function countTableRows(cardText: string): number {
    const lines = cardText
        .split('\n')
        .map((l) => l.trim())
        .filter((l) => l.length > 0);
    // Line 0 = table name, line 1 = header, lines 2.. = data rows
    return Math.max(0, lines.length - 2);
}

// ── Synthetic Desk-Dispenser Camera Frames (320x240, Tag 0 & Tag 1) ─────────

const FRAME_W = 320;
const FRAME_H = 240;

function buildFixtureFrames() {
    reseed(90210);
    const restA = place(0, 96, 120, 62, 4);
    const restB = place(1, 224, 120, 62, -5);
    const joltA = place(0, 108, 124, 62, 7); // ~20% side shift
    const joltB = place(1, 212, 114, 62, -9); // ~21% side shift
    const squashA = place(0, 96, 120, 57.5, 4); // ~7.2% side squash

    const restFrame = render(FRAME_W, FRAME_H, [restA, restB], { blur: 1, noise: 2 });
    const occludeAFrame = render(FRAME_W, FRAME_H, [restB], { blur: 1, noise: 2 });
    const occludeBFrame = render(FRAME_W, FRAME_H, [restA], { blur: 1, noise: 2 });
    const joltAFrame = render(FRAME_W, FRAME_H, [joltA, restB], { blur: 1, noise: 2 });
    const joltBFrame = render(FRAME_W, FRAME_H, [restA, joltB], { blur: 1, noise: 2 });
    const squashAFrame = render(FRAME_W, FRAME_H, [squashA, restB], { blur: 1, noise: 2 });
    const blindFrame = render(FRAME_W, FRAME_H, [], { blur: 1, noise: 2 });

    // Also render one 640x480 desk frame for higher-res detector verification
    const hdFrame = render(640, 480, [place(0, 190, 240, 92, 4), place(1, 450, 240, 92, -5)], { blur: 1, noise: 3 });

    return { restFrame, occludeAFrame, occludeBFrame, joltAFrame, joltBFrame, squashAFrame, blindFrame, hdFrame };
}

function summarize(samples: number[]) {
    const sorted = [...samples].sort((a, b) => a - b);
    const sum = sorted.reduce((a, b) => a + b, 0);
    return {
        n: sorted.length,
        min: Number(sorted[0].toFixed(2)),
        p50: Number(percentileSorted(sorted, 0.5).toFixed(2)),
        p95: Number(percentileSorted(sorted, 0.95).toFixed(2)),
        p99: Number(percentileSorted(sorted, 0.99).toFixed(2)),
        max: Number(sorted[sorted.length - 1].toFixed(2)),
        mean: Number((sum / sorted.length).toFixed(2)),
    };
}

// ── Length-Prefixed Binary Frame Transport (TCP_NODELAY) ────────────────────

function writeFrame(sock: net.Socket, header: Record<string, unknown>, payload: Uint8Array): void {
    const hBuf = Buffer.from(JSON.stringify(header), 'utf8');
    const frame = Buffer.allocUnsafe(8 + hBuf.length + payload.byteLength);
    frame.writeUInt32BE(hBuf.length, 0);
    frame.writeUInt32BE(payload.byteLength, 4);
    hBuf.copy(frame, 8);
    Buffer.from(payload.buffer, payload.byteOffset, payload.byteLength).copy(frame, 8 + hBuf.length);
    sock.write(frame);
}

function createFrameReader(sock: net.Socket, onMsg: (header: Record<string, unknown>, payload: Uint8Array) => void): void {
    let buf: Buffer = Buffer.alloc(0);
    sock.on('data', (chunk: Buffer) => {
        buf = buf.length === 0 ? chunk : Buffer.concat([buf, chunk]);
        while (buf.length >= 8) {
            const hLen = buf.readUInt32BE(0);
            const pLen = buf.readUInt32BE(4);
            const total = 8 + hLen + pLen;
            if (buf.length < total) break;
            const header = JSON.parse(buf.subarray(8, 8 + hLen).toString('utf8')) as Record<string, unknown>;
            const payload = new Uint8Array(buf.subarray(8 + hLen, total));
            buf = buf.subarray(total);
            onMsg(header, payload);
        }
    });
}

// ── Remote Peer/Relay Script (runs on big-vps or local loopback) ────────────

function buildRemoteRelayScript(wasmDirExpr: string, tagleaseCode: string): string {
    return `
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { performance } from 'node:perf_hooks';

// Pure-Mimas ejected taglease helpers loaded directly on remote machine
const tagleaseB64 = ${JSON.stringify(Buffer.from(tagleaseCode, 'utf8').toString('base64'))};
const tmpModPath = path.join(os.tmpdir(), 'nina-taglease-remote-' + process.pid + '.ts');
fs.writeFileSync(tmpModPath, Buffer.from(tagleaseB64, 'base64'));
const taglease = await import(pathToFileURL(tmpModPath).href);

const wasmDir = ${wasmDirExpr};
const wasm = await import(pathToFileURL(path.join(wasmDir, 'literate_wasm.js')).href);
await wasm.default({ module_or_path: fs.readFileSync(path.join(wasmDir, 'literate_wasm_bg.wasm')) });

let remotePage = null;
let tableCardId = '';
let remoteParticles = [];
const subscribers = new Set();

function writeFrame(sock, header, payload) {
    const hBuf = Buffer.from(JSON.stringify(header), 'utf8');
    const frame = Buffer.allocUnsafe(8 + hBuf.length + payload.byteLength);
    frame.writeUInt32BE(hBuf.length, 0);
    frame.writeUInt32BE(payload.byteLength, 4);
    hBuf.copy(frame, 8);
    Buffer.from(payload.buffer, payload.byteOffset, payload.byteLength).copy(frame, 8 + hBuf.length);
    sock.write(frame);
}

function attachReader(sock, onMsg) {
    let buf = Buffer.alloc(0);
    sock.on('data', (chunk) => {
        buf = buf.length === 0 ? chunk : Buffer.concat([buf, chunk]);
        while (buf.length >= 8) {
            const hLen = buf.readUInt32BE(0);
            const pLen = buf.readUInt32BE(4);
            const total = 8 + hLen + pLen;
            if (buf.length < total) break;
            const header = JSON.parse(buf.subarray(8, 8 + hLen).toString('utf8'));
            const payload = new Uint8Array(buf.subarray(8 + hLen, total));
            buf = buf.subarray(total);
            onMsg(header, payload);
        }
    });
}

function rowCountOf(page, cardId) {
    const cards = JSON.parse(page.cardsJson());
    const text = cards.find((c) => c.id === cardId)?.text ?? '';
    const lines = text.split('\\n').map((l) => l.trim()).filter((l) => l.length > 0);
    return Math.max(0, lines.length - 2);
}

const server = net.createServer((sock) => {
    sock.setNoDelay(true);
    let role = 'unknown';
    sock.on('close', () => { subscribers.delete(sock); });
    attachReader(sock, (header, payload) => {
        if (header.op === 'sub') {
            role = 'sub';
            subscribers.add(sock);
            writeFrame(sock, { op: 'sub_ok', host: os.hostname() }, new Uint8Array(0));
            return;
        }
        if (header.op === 'init') {
            if (remotePage) remotePage.free();
            remotePage = wasm.PageHandle.load(payload);
            tableCardId = String(header.tableCardId || '');
            remoteParticles = [];
            writeFrame(sock, { op: 'init_ok', host: os.hostname(), rows: rowCountOf(remotePage, tableCardId) }, new Uint8Array(0));
            return;
        }
        if (header.op === 'hit_delta') {
            const t0 = performance.now();
            // 1. Relay delta immediately to all subscribed peers (e.g., iPad viewer)
            for (const s of subscribers) {
                writeFrame(s, { op: 'relay_delta', seq: header.seq, dispenser: header.dispenser, reader: header.reader, remoteHost: os.hostname() }, payload);
            }
            // 2. Import real Loro CRDT update into big-vps subscriber replica
            remotePage.importUpdate(payload);
            const rows = rowCountOf(remotePage, tableCardId);
            // 3. Spawn & step synced in-page particle burst frame on remote machine
            const originX = header.dispenser === 'Dispenser A' ? 185 : 515;
            const spawned = taglease.spawnBurst(originX, 160, String(header.dispenser), 28, Number(header.seq) * 17 + 5, 600);
            remoteParticles = taglease.stepParticles(spawned, 16.6);
            const applyMs = performance.now() - t0;
            writeFrame(sock, {
                op: 'ack',
                seq: header.seq,
                host: os.hostname(),
                rows,
                particles: remoteParticles.length,
                applyMs,
            }, new Uint8Array(0));
            return;
        }
        if (header.op === 'shutdown') {
            writeFrame(sock, { op: 'bye', host: os.hostname() }, new Uint8Array(0));
            server.close(() => {
                try { fs.unlinkSync(tmpModPath); } catch {}
                if (remotePage) remotePage.free();
                process.exit(0);
            });
        }
    });
});

const bindHost = process.env.RELAY_BIND || '0.0.0.0';
const bindPort = Number(process.env.RELAY_PORT || 0);
server.listen(bindPort, bindHost, () => {
    const addr = server.address();
    console.log(JSON.stringify({ ready: true, host: os.hostname(), port: addr.port }));
});
setTimeout(() => {
    try { fs.unlinkSync(tmpModPath); } catch {}
    process.exit(0);
}, 45000);
`;
}

// ── Pipeline Runner (works against loopback OR live big-vps!) ───────────────

type BenchReport = {
    mode: 'loopback' | 'cross-machine';
    localHost: string;
    remoteHost: string;
    hits: number;
    suppressedNonHolderFrames: number;
    failoverVerified: boolean;
    convergedReplicas: number;
    detectMs: ReturnType<typeof summarize>;
    encodeMs: ReturnType<typeof summarize>;
    oneWayNetMs: ReturnType<typeof summarize>;
    remoteApplyMs: ReturnType<typeof summarize>;
    subApplyMs: ReturnType<typeof summarize>;
    totalOneWayMs: ReturnType<typeof summarize>;
    rttNetMs: ReturnType<typeof summarize>;
    totalRttMs: ReturnType<typeof summarize>;
    illusionOneWayUnder150ms: boolean;
    illusionOneWayUnder100ms: boolean;
    hdDetectMs: number;
};

async function runPipelineBench(
    mode: 'loopback' | 'cross-machine',
    wasm: WasmMod,
    fixtures: ReturnType<typeof buildFixtureFrames>,
    numHits: number,
): Promise<BenchReport> {
    const tagleaseCode = fs.readFileSync(path.join(webDir, 'src/taglease.gen.ts'), 'utf8');
    let child: ReturnType<typeof spawn>;
    let connectHost: string;
    let connectPort: number;
    let remoteHost = '';

    if (mode === 'loopback') {
        const script = buildRemoteRelayScript(JSON.stringify(path.join(rootDir, 'host/wasm/pkg-lite')), tagleaseCode);
        const tmpFile = path.join(os.tmpdir(), `nina-loopback-relay-${process.pid}.mjs`);
        fs.writeFileSync(tmpFile, script);
        child = spawn(process.execPath, [tmpFile], {
            env: { ...process.env, RELAY_BIND: '127.0.0.1', RELAY_PORT: '0' },
            stdio: ['ignore', 'pipe', 'pipe'],
        });
        const ready = await new Promise<{ port: number; host: string }>((resolve, reject) => {
            let errBuf = '';
            child.stderr?.on('data', (d: Buffer) => (errBuf += d.toString()));
            child.stdout?.on('data', (d: Buffer) => {
                for (const line of d.toString().split('\n')) {
                    if (line.includes('"ready":true')) {
                        resolve(JSON.parse(line) as { port: number; host: string });
                    }
                }
            });
            child.on('exit', (code) => reject(new Error(`loopback relay exited ${code}: ${errBuf}`)));
        });
        connectHost = '127.0.0.1';
        connectPort = ready.port;
        remoteHost = ready.host;
        child.on('exit', () => {
            try {
                fs.unlinkSync(tmpFile);
            } catch {}
        });
    } else {
        const script = buildRemoteRelayScript("'/persist/dsa/host/wasm/pkg-lite'", tagleaseCode);
        const scriptB64 = Buffer.from(script, 'utf8').toString('base64');
        const remoteCmd = [
            'NODE=$(ls -d /nix/store/*nodejs-26*/bin/node 2>/dev/null | tail -1)',
            'TMP=$(mktemp /tmp/nina-dispenser-relay-XXXXXX.mjs)',
            `echo ${JSON.stringify(scriptB64)} | base64 -d > "$TMP"`,
            'RELAY_BIND=0.0.0.0 RELAY_PORT=0 "$NODE" "$TMP"; RC=$?; rm -f "$TMP"; exit $RC',
        ].join('; ');
        child = spawn('ssh', ['-o', 'ConnectTimeout=8', '-o', 'BatchMode=yes', vpsHost, remoteCmd], {
            stdio: ['ignore', 'pipe', 'pipe'],
        });
        const ready = await new Promise<{ port: number; host: string }>((resolve, reject) => {
            let errBuf = '';
            const timer = setTimeout(() => reject(new Error(`timeout starting remote relay on ${vpsHost}: ${errBuf}`)), 15000);
            child.stderr?.on('data', (d: Buffer) => (errBuf += d.toString()));
            child.stdout?.on('data', (d: Buffer) => {
                for (const line of d.toString().split('\n')) {
                    if (line.includes('"ready":true')) {
                        clearTimeout(timer);
                        resolve(JSON.parse(line) as { port: number; host: string });
                    }
                }
            });
            child.on('exit', (code) => {
                clearTimeout(timer);
                reject(new Error(`remote relay exited ${code}: ${errBuf}`));
            });
        });
        connectHost = vpsIp;
        connectPort = ready.port;
        remoteHost = ready.host;
    }

    const senderSock = net.createConnection({ host: connectHost, port: connectPort });
    const subSock = net.createConnection({ host: connectHost, port: connectPort });
    senderSock.setNoDelay(true);
    subSock.setNoDelay(true);

    await Promise.all([
        new Promise<void>((res, rej) => {
            senderSock.once('connect', () => res());
            senderSock.once('error', rej);
        }),
        new Promise<void>((res, rej) => {
            subSock.once('connect', () => res());
            subSock.once('error', rej);
        }),
    ]);

    const pendingAcks = new Map<number, (h: Record<string, unknown>) => void>();
    const pendingRelays = new Map<number, (ev: { header: Record<string, unknown>; payload: Uint8Array; at: number }) => void>();
    let resolveInit: ((h: Record<string, unknown>) => void) | null = null;
    let resolveSubOk: (() => void) | null = null;

    createFrameReader(senderSock, (header) => {
        if (header.op === 'init_ok' && resolveInit) {
            const fn = resolveInit;
            resolveInit = null;
            fn(header);
        } else if (header.op === 'ack') {
            const seq = Number(header.seq);
            const fn = pendingAcks.get(seq);
            if (fn) {
                pendingAcks.delete(seq);
                fn(header);
            }
        }
    });

    createFrameReader(subSock, (header, payload) => {
        if (header.op === 'sub_ok' && resolveSubOk) {
            const fn = resolveSubOk;
            resolveSubOk = null;
            fn();
        } else if (header.op === 'relay_delta') {
            const seq = Number(header.seq);
            const fn = pendingRelays.get(seq);
            if (fn) {
                pendingRelays.delete(seq);
                fn({ header, payload, at: performance.now() });
            }
        }
    });

    // Subscribe iPad viewer replica on Machine 1
    const subReady = new Promise<void>((res) => (resolveSubOk = res));
    writeFrame(subSock, { op: 'sub', device: 'ipad-viewer' }, new Uint8Array(0));
    await subReady;

    // Create real Loro CRDT Nina page with `dispenser_hits` data card
    const camPage = wasm.PageHandle.empty();
    const tableHeader = 'dispenser_hits\ntime_ms,dispenser,tag_id,reader_device,detect_ms,sync_ms\n';
    const tableCardId = camPage.addCard(40, 40, 620, 'data', tableHeader);
    const snap = camPage.save();
    const ipadPage = wasm.PageHandle.load(snap);

    const initReady = new Promise<Record<string, unknown>>((res) => (resolveInit = res));
    writeFrame(senderSock, { op: 'init', tableCardId }, snap);
    await initReady;

    // Warm up AprilTag detector once (JIT compile) & measure 640x480 HD frame cost
    detectTags(fixtures.restFrame, FRAME_W, FRAME_H);
    const tHd0 = performance.now();
    const hdHits = detectTags(fixtures.hdFrame, 640, 480);
    const hdDetectMs = Number((performance.now() - tHd0).toFixed(2));
    ok(`${mode}: 640x480 HD frame detects both Tag 0 and Tag 1`, hdHits.length === 2, `found ${hdHits.length}`);

    // Initialize exclusive camera lease + 2-tag dispenser engine
    let lease: CameraLease = leaseAcquireOrRenew(leaseEmpty(3000), 'iphone-cam', 'iPhone', 1000, 3000).lease;
    let engine = dispenserEngineNew(defaultDispenserConfig());
    let simClock = 1000;

    // Calibrate on 2 rest frames
    for (let c = 0; c < 2; c++) {
        simClock += 50;
        const obs = detectTags(fixtures.restFrame, FRAME_W, FRAME_H).map(tagHitToObs);
        engine = dispenserStepFrame(engine, lease, 'iphone-cam', 'iPhone', obs, simClock, 0).engine;
    }
    ok(`${mode}: calibrated both dispensers from real AprilTag frames`, engine.track_a.calibrated && engine.track_b.calibrated);

    const detectSamples: number[] = [];
    const encodeSamples: number[] = [];
    const oneWayNetSamples: number[] = [];
    const remoteApplySamples: number[] = [];
    const subApplySamples: number[] = [];
    const totalOneWaySamples: number[] = [];
    const rttNetSamples: number[] = [];
    const totalRttSamples: number[] = [];

    let failoverVerified = false;
    let activeDeviceId = 'iphone-cam';
    let activeDeviceLabel = 'iPhone';
    let lastRemoteRows = 0;
    let lastRemoteParticles = 0;

    for (let i = 0; i < numHits; i++) {
        // Halfway through: verify stale-lease failover from iPhone -> MacBook!
        if (i === Math.floor(numHits / 2)) {
            simClock += 3500; // exceed 3000 ms TTL
            const staleTry = dispenserStepFrame(
                engine,
                lease,
                'iphone-cam',
                'iPhone',
                detectTags(fixtures.occludeAFrame, FRAME_W, FRAME_H).map(tagHitToObs),
                simClock,
                0,
            );
            ok(`${mode}: expired iPhone lease suppresses hits`, staleTry.suppressed && staleTry.emitted.length === 0);
            const takeover = leaseAcquireOrRenew(lease, 'macbook-cam', 'MacBook', simClock, 3000);
            ok(`${mode}: MacBook automatically takes over stale lease`, takeover.admitted && takeover.outcome === 'taken_over');
            lease = takeover.lease;
            activeDeviceId = 'macbook-cam';
            activeDeviceLabel = 'MacBook';
            failoverVerified = takeover.admitted && takeover.outcome === 'taken_over';
        } else {
            simClock += 600; // past 450 ms debounce window
            lease = leaseAcquireOrRenew(lease, activeDeviceId, activeDeviceLabel, simClock, 3000).lease;
        }

        // First feed a calm rest frame so track clears `stirred`
        const restObs = detectTags(fixtures.restFrame, FRAME_W, FRAME_H).map(tagHitToObs);
        engine = dispenserStepFrame(engine, lease, activeDeviceId, activeDeviceLabel, restObs, simClock, 0).engine;
        simClock += 33;

        // Verify non-lease device (`ipad-viewer`) is strictly suppressed on a real hit frame
        const hitFrame =
            i % 4 === 0
                ? fixtures.occludeAFrame
                : i % 4 === 1
                  ? fixtures.occludeBFrame
                  : i % 4 === 2
                    ? fixtures.joltAFrame
                    : fixtures.joltBFrame;

        const supCheck = dispenserStepFrame(
            engine,
            lease,
            'ipad-viewer',
            'iPad',
            detectTags(hitFrame, FRAME_W, FRAME_H).map(tagHitToObs),
            simClock,
            0,
        );
        if (!supCheck.suppressed || supCheck.emitted.length !== 0) {
            throw new Error(`non-lease device emitted on hit ${i}`);
        }
        engine = supCheck.engine;

        // (a) Real AprilTag detection + (b) pure-Mimas hit state machine
        const tDetect0 = performance.now();
        const rawHits = detectTags(hitFrame, FRAME_W, FRAME_H);
        const obs = rawHits.map(tagHitToObs);
        const step = dispenserStepFrame(engine, lease, activeDeviceId, activeDeviceLabel, obs, simClock, 0);
        const detectMs = performance.now() - tDetect0;
        engine = step.engine;
        if (step.emitted.length !== 1) {
            throw new Error(`expected exactly 1 hit on iteration ${i}, got ${step.emitted.length}`);
        }
        const hitRow: HitRow = { ...step.emitted[0], detect_ms: detectMs };

        // (c) Append row to real Loro CRDT PageHandle and export incremental delta
        const tEnc0 = performance.now();
        const prevVv = camPage.vvBytes();
        const curText = getCardText(camPage, tableCardId);
        const csvLine = `${hitRowToCsv(hitRow)}\n`;
        camPage.spliceCard(tableCardId, curText.length, 0, csvLine);
        const delta = camPage.exportSince(prevVv);
        const encodeMs = performance.now() - tEnc0;

        // (d) Send Loro delta over real network to remote peer/relay (big-vps or loopback)
        const seq = i + 1;
        const ackPromise = new Promise<Record<string, unknown>>((res) => pendingAcks.set(seq, res));
        const relayPromise = new Promise<{ header: Record<string, unknown>; payload: Uint8Array; at: number }>((res) =>
            pendingRelays.set(seq, res),
        );

        const tSend = performance.now();
        writeFrame(
            senderSock,
            {
                op: 'hit_delta',
                seq,
                dispenser: hitRow.dispenser,
                tagId: hitRow.tag_id,
                reader: hitRow.reader_device,
                epoch: lease.epoch,
            },
            delta,
        );

        const [ack, relayed] = await Promise.all([ackPromise, relayPromise]);
        const ackAt = performance.now();
        const fullAckMs = ackAt - tSend;
        const remoteApplyMs = Number(ack.applyMs ?? 0);
        const rttNetMs = Math.max(0.05, fullAckMs - remoteApplyMs);
        const oneWayNetMs = rttNetMs / 2;

        // (e) iPad subscriber imports relayed Loro delta & spawns synced in-page particle burst
        const tSub0 = performance.now();
        ipadPage.importUpdate(relayed.payload);
        const subBurst = stepParticles(
            spawnBurst(hitRow.dispenser === 'Dispenser A' ? 185 : 515, 160, hitRow.dispenser, 28, seq * 17 + 5, 600),
            16.6,
        );
        const subApplyMs = performance.now() - tSub0;
        const relayWallMs = Math.max(0.05, relayed.at - tSend);

        if (subBurst.length !== 28) {
            throw new Error(`expected 28 burst particles on subscriber, got ${subBurst.length}`);
        }
        lastRemoteRows = Number(ack.rows ?? 0);
        lastRemoteParticles = Number(ack.particles ?? 0);

        const totalOneWay = detectMs + encodeMs + oneWayNetMs + remoteApplyMs;
        const totalRtt = detectMs + encodeMs + relayWallMs + subApplyMs;

        detectSamples.push(detectMs);
        encodeSamples.push(encodeMs);
        oneWayNetSamples.push(oneWayNetMs);
        remoteApplySamples.push(remoteApplyMs);
        subApplySamples.push(subApplyMs);
        totalOneWaySamples.push(totalOneWay);
        rttNetSamples.push(rttNetMs);
        totalRttSamples.push(totalRtt);
    }

    // Verify 3-replica Loro CRDT convergence: iphone-cam === ipad-viewer === big-vps row count
    const camText = getCardText(camPage, tableCardId);
    const ipadText = getCardText(ipadPage, tableCardId);
    const camRows = countTableRows(camText);
    const ipadRows = countTableRows(ipadText);
    ok(
        `${mode}: all 3 Loro replicas converged on ${numHits} hit rows (cam=${camRows}, vps=${lastRemoteRows}, ipad=${ipadRows})`,
        camRows === numHits && ipadRows === numHits && lastRemoteRows === numHits && camText === ipadText,
        `cam=${camRows} vps=${lastRemoteRows} ipad=${ipadRows}`,
    );
    ok(`${mode}: remote machine emitted full 28-particle burst frame`, lastRemoteParticles === 28, `particles=${lastRemoteParticles}`);

    // Cleanly shut down remote relay
    writeFrame(senderSock, { op: 'shutdown' }, new Uint8Array(0));
    senderSock.end();
    subSock.end();
    await new Promise<void>((res) => {
        const t = setTimeout(() => {
            child.kill('SIGTERM');
            res();
        }, 2500);
        child.once('exit', () => {
            clearTimeout(t);
            res();
        });
    });
    camPage.free();
    ipadPage.free();

    const totalOneWaySummary = summarize(totalOneWaySamples);
    return {
        mode,
        localHost: os.hostname(),
        remoteHost,
        hits: numHits,
        suppressedNonHolderFrames: engine.suppressed_frames,
        failoverVerified,
        convergedReplicas: 3,
        detectMs: summarize(detectSamples),
        encodeMs: summarize(encodeSamples),
        oneWayNetMs: summarize(oneWayNetSamples),
        remoteApplyMs: summarize(remoteApplySamples),
        subApplyMs: summarize(subApplySamples),
        totalOneWayMs: totalOneWaySummary,
        rttNetMs: summarize(rttNetSamples),
        totalRttMs: summarize(totalRttSamples),
        illusionOneWayUnder150ms: totalOneWaySummary.p95 < 150,
        illusionOneWayUnder100ms: totalOneWaySummary.p95 < 100,
        hdDetectMs,
    };
}

// ── Main Test Entry ─────────────────────────────────────────────────────────

async function main() {
    const wasm = await loadLiteWasm();
    const fixtures = buildFixtureFrames();

    // 1. Unit tests on pure-Mimas ejected lease protocol
    {
        const l0 = leaseEmpty(3000);
        const a1 = leaseAcquireOrRenew(l0, 'iphone', 'iPhone', 1000, 3000);
        ok('lease: first device acquires epoch 1', a1.admitted && a1.outcome === 'acquired' && a1.lease.epoch === 1);
        const r1 = leaseAcquireOrRenew(a1.lease, 'ipad', 'iPad', 1500, 3000);
        ok('lease: rival denied while active', !r1.admitted && r1.outcome === 'denied');
        ok('lease: holder can emit, rival cannot', leaseCanEmit(a1.lease, 'iphone', 1500) && !leaseCanEmit(a1.lease, 'ipad', 1500));
        const ren = leaseAcquireOrRenew(a1.lease, 'iphone', 'iPhone', 2500, 3000);
        ok('lease: holder renews same epoch with extended expiry', ren.admitted && ren.outcome === 'renewed' && ren.lease.epoch === 1 && ren.lease.lease_expires_ms === 5500);
        const stale = leaseAcquireOrRenew(ren.lease, 'laptop', 'MacBook', 5600, 3000);
        ok('lease: stale lease taken over cleanly', stale.admitted && stale.outcome === 'taken_over' && stale.lease.holder_id === 'laptop' && stale.lease.epoch === 2);
        const badHo = leaseHandoff(stale.lease, 'iphone', 'ipad', 'iPad', 6000, 3000);
        ok('lease: non-holder cannot hand off', !badHo.admitted && badHo.outcome === 'denied');
        const goodHo = leaseHandoff(stale.lease, 'laptop', 'ipad', 'iPad', 6000, 3000);
        ok('lease: active holder hands off explicitly', goodHo.admitted && goodHo.outcome === 'handed_off' && goodHo.lease.holder_id === 'ipad' && goodHo.lease.epoch === 3);
        const rel = leaseRelease(goodHo.lease, 'ipad', 6200);
        ok('lease: release clears holder', rel.admitted && rel.outcome === 'released' && rel.lease.holder_id === '');

        // CRDT merge commutativity & idempotency
        const mAB = leaseMerge(a1.lease, stale.lease);
        const mBA = leaseMerge(stale.lease, a1.lease);
        ok('lease: CRDT merge picks higher epoch commutatively', mAB.holder_id === 'laptop' && mBA.holder_id === 'laptop');
    }

    // 2. Real AprilTag detection + debounce + squash + blind-camera unit checks
    {
        const lease = leaseAcquireOrRenew(leaseEmpty(5000), 'iphone', 'iPhone', 1000, 5000).lease;
        let eng = dispenserEngineNew(defaultDispenserConfig());
        const restObs = detectTags(fixtures.restFrame, FRAME_W, FRAME_H).map(tagHitToObs);
        ok('apriltag: detects both Tag 0 and Tag 1 at rest', restObs.length === 2);
        eng = dispenserStepFrame(eng, lease, 'iphone', 'iPhone', restObs, 1050, 3.0).engine;
        eng = dispenserStepFrame(eng, lease, 'iphone', 'iPhone', restObs, 1100, 3.0).engine;
        ok('dispenser: calibrated after 2 rest frames', eng.track_a.calibrated && eng.track_b.calibrated);

        // Blind frame (both tags occluded) -> 0 false hits
        const blindStep = dispenserStepFrame(eng, lease, 'iphone', 'iPhone', detectTags(fixtures.blindFrame, FRAME_W, FRAME_H).map(tagHitToObs), 1200, 2.0);
        ok('dispenser: blind camera produces 0 hits', blindStep.emitted.length === 0);

        // Occlude Tag 0 -> 1 hit, followed by chatter within cooldown -> 0 extra hits
        const occObs = detectTags(fixtures.occludeAFrame, FRAME_W, FRAME_H).map(tagHitToObs);
        const hit1 = dispenserStepFrame(eng, lease, 'iphone', 'iPhone', occObs, 1300, 3.5);
        ok('dispenser: Tag 0 occlusion emits exactly 1 hit', hit1.emitted.length === 1 && hit1.emitted[0].tag_id === 0);
        const chatter1 = dispenserStepFrame(hit1.engine, lease, 'iphone', 'iPhone', occObs, 1340, 3.5);
        const calm1 = dispenserStepFrame(chatter1.engine, lease, 'iphone', 'iPhone', restObs, 1400, 3.5);
        const chatter2 = dispenserStepFrame(calm1.engine, lease, 'iphone', 'iPhone', occObs, 1500, 3.5);
        ok('dispenser: debounce suppresses hold & rapid chatter (<450 ms)', chatter1.emitted.length === 0 && chatter2.emitted.length === 0);

        // Scale-squash on Tag 0 after cooldown -> 1 hit
        const calm2 = dispenserStepFrame(chatter2.engine, lease, 'iphone', 'iPhone', restObs, 1850, 3.5);
        const sqObs = detectTags(fixtures.squashAFrame, FRAME_W, FRAME_H).map(tagHitToObs);
        const sqHit = dispenserStepFrame(calm2.engine, lease, 'iphone', 'iPhone', sqObs, 1900, 3.5);
        ok('dispenser: Tag 0 physical press squash emits 1 hit', sqHit.emitted.length === 1 && sqHit.emitted[0].trigger === 'squash');

        // Particle burst lifecycle
        const p0 = spawnBurst(185, 160, 'Dispenser A', 28, 7, 600);
        const pMid = stepParticles(p0, 300);
        const pEnd = stepParticles(pMid, 320);
        ok('particles: 28 spawn -> 28 alive at 300ms -> 0 at 620ms', p0.length === 28 && pMid.length === 28 && pEnd.length === 0);
    }

    // 3. Local LAN/loopback full pipeline benchmark (always runs in unit suite)
    const loopbackReport = await runPipelineBench('loopback', wasm, fixtures, benchHits);
    ok(
        `loopback: p95 total one-way ${loopbackReport.totalOneWayMs.p95} ms < 50 ms`,
        loopbackReport.totalOneWayMs.p95 < 50,
        `${loopbackReport.totalOneWayMs.p95} ms`,
    );

    let crossReport: BenchReport | null = null;
    if (crossMachine) {
        crossReport = await runPipelineBench('cross-machine', wasm, fixtures, benchHits);
        ok(
            `cross-machine (${crossReport.localHost} <-> ${crossReport.remoteHost}): verified distinct machines`,
            crossReport.localHost !== crossReport.remoteHost,
            `${crossReport.localHost} vs ${crossReport.remoteHost}`,
        );
        ok(
            `cross-machine: p95 total one-way ${crossReport.totalOneWayMs.p95} ms < 150 ms real-time illusion threshold`,
            crossReport.illusionOneWayUnder150ms,
            `p95=${crossReport.totalOneWayMs.p95} ms`,
        );
    }

    if (jsonOut) {
        console.log(JSON.stringify({ passed, failed, loopback: loopbackReport, crossMachine: crossReport }, null, 2));
    } else {
        console.log('\n=== Latency Summary ===');
        const printRep = (r: BenchReport) => {
            console.log(
                `[${r.mode}] ${r.localHost} <-> ${r.remoteHost} (${r.hits} hits, ${r.suppressedNonHolderFrames} non-holder frames suppressed, failover=${r.failoverVerified}, replicas=${r.convergedReplicas})`,
            );
            console.log(`  detect (320x240):    p50=${r.detectMs.p50} ms  p95=${r.detectMs.p95} ms  p99=${r.detectMs.p99} ms  (640x480 HD=${r.hdDetectMs} ms)`);
            console.log(`  loro encode:         p50=${r.encodeMs.p50} ms  p95=${r.encodeMs.p95} ms  p99=${r.encodeMs.p99} ms`);
            console.log(`  net 1-way (RTT/2):   p50=${r.oneWayNetMs.p50} ms  p95=${r.oneWayNetMs.p95} ms  p99=${r.oneWayNetMs.p99} ms`);
            console.log(`  remote apply+burst:  p50=${r.remoteApplyMs.p50} ms  p95=${r.remoteApplyMs.p95} ms  p99=${r.remoteApplyMs.p99} ms`);
            console.log(`  TOTAL 1-WAY (hit->remote particle): p50=${r.totalOneWayMs.p50} ms  p95=${r.totalOneWayMs.p95} ms  p99=${r.totalOneWayMs.p99} ms`);
            console.log(`  net full RTT:        p50=${r.rttNetMs.p50} ms  p95=${r.rttNetMs.p95} ms  p99=${r.rttNetMs.p99} ms`);
            console.log(`  TOTAL RTT (Mac->VPS->Mac iPad):     p50=${r.totalRttMs.p50} ms  p95=${r.totalRttMs.p95} ms  p99=${r.totalRttMs.p99} ms`);
        };
        printRep(loopbackReport);
        if (crossReport) printRep(crossReport);
        console.log(`\ntaglease: ${passed} passed, ${failed} failed`);
    }

    if (failed > 0) process.exit(1);
}

main().catch((err) => {
    console.error(err);
    process.exit(1);
});
