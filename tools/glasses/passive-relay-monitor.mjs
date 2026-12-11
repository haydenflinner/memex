#!/usr/bin/env node
// Passive latency probe for the live glasses relay. It never posts input and
// never changes relay state beyond one SSE client plus cheap health polling.
// JSONL output: one line per observed contract event or frame counter change.
import fs from 'node:fs';

const base = process.env.RELAY_URL ?? 'http://127.0.0.1:5198';
const outPath = process.env.OUT ?? '/tmp/glasses-relay-passive.jsonl';
const out = fs.createWriteStream(outPath, { flags: 'a' });
const t0 = performance.now();
const mono = () => performance.now() - t0;
function log(kind, obj = {}) {
    out.write(JSON.stringify({ kind, wallMs: Date.now(), monoMs: +mono().toFixed(3), ...obj }) + '\n');
}

let last = {};
async function pollHealth() {
    for (;;) {
        const started = performance.now();
        try {
            const res = await fetch(`${base}/health`, { cache: 'no-store' });
            const h = await res.json();
            const changed = {};
            for (const k of ['received', 'sent', 'videoPosts', 'audioPosts', 'jpegFrames', 'jpegBytes', 'lastJpegAt', 'clients']) {
                if (last[k] !== h[k]) changed[k] = [last[k], h[k]];
            }
            const lastVideoKey = h.lastVideo ? `${h.lastVideo.seq}:${h.lastVideo.atMs}` : '';
            const lastAudioKey = h.lastAudio ? `${h.lastAudio.seq}:${h.lastAudio.atMs}` : '';
            if (last.lastVideoKey !== lastVideoKey) changed.lastVideo = h.lastVideo;
            if (last.lastAudioKey !== lastAudioKey) changed.lastAudio = h.lastAudio;
            if (Object.keys(changed).length) {
                log('health-change', {
                    pollMs: +(performance.now() - started).toFixed(3),
                    ...changed,
                    decoderError: h.decoderError,
                    repliesQueued: h.repliesQueued,
                });
            }
            last = { ...h, lastVideoKey, lastAudioKey };
        } catch (e) {
            log('health-error', { error: String(e?.message ?? e) });
        }
        await new Promise((r) => setTimeout(r, 25));
    }
}

async function events() {
    for (;;) {
        try {
            const res = await fetch(`${base}/events`);
            if (!res.ok || !res.body) throw new Error(`events HTTP ${res.status}`);
            log('events-open');
            const reader = res.body.getReader();
            const decoder = new TextDecoder();
            let pending = '';
            for (;;) {
                const { done, value } = await reader.read();
                if (done) throw new Error('events EOF');
                pending += decoder.decode(value, { stream: true });
                let at;
                while ((at = pending.indexOf('\n\n')) >= 0) {
                    const rawEvent = pending.slice(0, at);
                    pending = pending.slice(at + 2);
                    const data = rawEvent.split('\n').filter((l) => l.startsWith('data: ')).map((l) => l.slice(6)).join('\n');
                    if (!data) continue;
                    const arrivalMono = mono();
                    try {
                        const msg = JSON.parse(data);
                        const f = msg.frame;
                        log('sse', {
                            type: msg.type,
                            seq: f?.seq,
                            atUs: f?.atUs,
                            codec: f?.codec,
                            codecConfig: f?.codecConfig,
                            width: f?.width,
                            height: f?.height,
                            encodedBytes: f?.bytes?.length ?? 0,
                            rawEventBytes: rawEvent.length,
                            event: msg.event ? { type: msg.event.type, atMs: msg.event.atMs, reason: msg.event.reason } : undefined,
                            sseMonoMs: +arrivalMono.toFixed(3),
                        });
                    } catch {
                        log('sse-unparsed', { rawEventBytes: rawEvent.length });
                    }
                }
            }
        } catch (e) {
            log('events-error', { error: String(e?.message ?? e) });
            await new Promise((r) => setTimeout(r, 500));
        }
    }
}

log('monitor-start', { base });
events();
pollHealth();
