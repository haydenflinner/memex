// Live glasses fiducial detector. Consumes decoded JPEG contract frames
// from the spike relay, runs the same js-aruco detector as livecards,
// decodes printed sight-word ranks to words, and rewards first evidence
// with exactly two spaced PCM dings through the reverse relay path.
import http from 'node:http';
import { readFileSync, appendFileSync, mkdirSync } from 'node:fs';
import aruco from 'js-aruco';
import jpeg from 'jpeg-js';

const RELAY = process.env.GLASSES_RELAY ?? 'http://localhost:5198';
const LIST = process.env.GLASSES_CARD_LIST ?? 'dolch-prek';
const LOG = process.env.GLASSES_ARUCO_LOG ?? '/tmp/glasses-aruco.log';
mkdirSync('/tmp', { recursive: true });

class SmallMarkerDetector extends aruco.AR.Detector {
    detect(image) {
        aruco.CV.grayscale(image, this.grey);
        aruco.CV.adaptiveThreshold(this.grey, this.thres, 2, 7);
        this.contours = aruco.CV.findContours(this.thres, this.binary);
        this.candidates = this.findCandidates(this.contours, image.width * 0.03, 0.05, 6);
        this.candidates = this.clockwiseCorners(this.candidates);
        this.candidates = this.notTooNear(this.candidates, 10);
        return this.findMarkers(this.grey, this.candidates, 49);
    }
}
const detector = new SmallMarkerDetector();

const words = new Map();
for (const line of readFileSync(new URL('../lessons/typesetting/sightwords.csv', import.meta.url), 'utf8').trim().split('\n').slice(1)) {
    const [list, label, word, rank] = line.split(',');
    if (list === LIST) words.set(Number(rank), { word, label });
}
function decodeMarkerId(id) {
    const rank = id & 255;
    if (!Number.isInteger(id) || id < 1 || id > 1023 || rank < 1) return null;
    return { rank, face: id & 512 ? 'back' : 'front', role: id & 256 ? 'bottom' : 'top' };
}

function post(path, body = '') {
    return new Promise((resolve) => {
        const u = new URL(path, RELAY);
        const req = http.request({ method: 'POST', hostname: u.hostname, port: u.port, path: u.pathname + u.search, headers: { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body) } }, (res) => {
            res.resume();
            res.on('end', resolve);
        });
        req.on('error', resolve);
        req.end(body);
    });
}
const ding = () => post('/ding');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let firstRewarded = false;
let rewarding = false;
const lastDingByWord = new Map();
let lastGlobalDing = 0;
async function rewardFirst() {
    if (firstRewarded || rewarding) return;
    rewarding = true;
    await ding();
    await sleep(650);
    await ding();
    firstRewarded = true;
    rewarding = false;
}
async function rewardNewWord(key) {
    const now = Date.now();
    if (!firstRewarded || now - lastGlobalDing < 3000 || now - (lastDingByWord.get(key) ?? 0) < 15000) return;
    lastGlobalDing = now;
    lastDingByWord.set(key, now);
    await ding();
}

function logRow(row) {
    const line = JSON.stringify(row);
    console.log(line);
    appendFileSync(LOG, line + '\n');
}

function handleMessage(raw, receivedAt) {
    if (raw.type !== 'video' || raw.frame?.codec !== 'jpeg' || !raw.frame.bytes) return;
    const frame = raw.frame;
    const decodeT0 = performance.now();
    let img;
    try {
        img = jpeg.decode(Buffer.from(frame.bytes, 'base64'), { useTArray: true, maxMemoryUsageInMB: 32 });
    } catch (e) {
        logRow({ type: 'jpeg-error', error: String(e.message ?? e), seq: frame.seq, at: new Date().toISOString() });
        return;
    }
    const detectT0 = performance.now();
    let found = [];
    try {
        found = detector.detect({ width: img.width, height: img.height, data: img.data });
    } catch (e) {
        logRow({ type: 'detect-error', error: String(e.message ?? e), seq: frame.seq, at: new Date().toISOString() });
        return;
    }
    const done = performance.now();
    const markers = [];
    const seenKeys = new Set();
    for (const m of found) {
        const d = decodeMarkerId(m.id);
        if (!d) continue;
        const w = words.get(d.rank);
        const key = `${d.rank}:${d.face}`;
        markers.push({
            id: m.id,
            rank: d.rank,
            face: d.face,
            role: d.role,
            word: w?.word ?? `rank-${d.rank}`,
            corners: m.corners?.map((p) => [Math.round(p.x), Math.round(p.y)]),
        });
        seenKeys.add(key);
    }
    const sourceAt = frame.sourceRelayAtMs ?? frame.relayAtMs ?? null;
    const latencyMs = sourceAt ? Math.round(Date.now() - sourceAt) : null;
    const row = {
        type: 'frame',
        at: new Date().toISOString(),
        seq: frame.seq,
        markers,
        count: markers.length,
        detectMs: Math.round((done - detectT0) * 10) / 10,
        jpegDecodeMs: Math.round((detectT0 - decodeT0) * 10) / 10,
        relayToDetectMs: latencyMs,
        sseToDetectMs: Math.round(Date.now() - receivedAt),
    };
    if (markers.length) {
        logRow(row);
        if (!firstRewarded) {
            logRow({ type: 'first-fiducial', ...row, reward: 'two-dings-posted' });
            void rewardFirst();
        } else {
            for (const key of seenKeys) {
                const any = markers.find((m) => `${m.rank}:${m.face}` === key);
                if (any) void rewardNewWord(`${key}:${any.word}`);
            }
        }
    }
}

function connect() {
    const u = new URL('/events', RELAY);
    const req = http.get({ hostname: u.hostname, port: u.port, path: u.pathname }, (res) => {
        console.log(`glasses-aruco connected to ${RELAY}; log ${LOG}; list ${LIST}`);
        let buf = '';
        res.setEncoding('utf8');
        res.on('data', (chunk) => {
            buf += chunk;
            for (;;) {
                const end = buf.indexOf('\n\n');
                if (end < 0) break;
                const event = buf.slice(0, end);
                buf = buf.slice(end + 2);
                const line = event.split('\n').find((x) => x.startsWith('data: '));
                if (!line) continue;
                const at = Date.now();
                try { handleMessage(JSON.parse(line.slice(6)), at); } catch {}
            }
        });
        res.on('end', () => setTimeout(connect, 500));
    });
    req.on('error', () => setTimeout(connect, 1000));
}
connect();
