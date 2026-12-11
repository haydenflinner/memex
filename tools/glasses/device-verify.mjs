#!/usr/bin/env node
// Device-side verification and measurement harness for the merged Nina/glasses app.
// The script owns adb choreography and relay sampling; it does not interpret camera
// content and it does not press the Meta AI consent button for the person.
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { execFileSync, spawn } from 'node:child_process';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const adbPath = process.env.ADB ?? path.join(os.homedir(), 'Library/Android/sdk/platform-tools/adb');
const pkg = 'family.nina.app';
const glassesActivity = 'family.nina.glassesbridge.MainActivity';
const component = `${pkg}/${glassesActivity}`;
const defaultRelay = 'http://127.0.0.1:5198';

function usage() {
    console.error(`usage:
  node tools/glasses/device-verify.mjs setup --apk host/android/out/nina-debug.apk [--registration] [--adb SERIAL]
  node tools/glasses/device-verify.mjs measure [--relay ${defaultRelay}] [--steps glance,reflex,hfp,battery] [--out FILE]
         [--glances 5] [--reflex-sec 45] [--battery-sec 120] [--adb SERIAL]
  node tools/glasses/device-verify.mjs ui [--adb SERIAL]       dump UI text/bounds
  node tools/glasses/device-verify.mjs battery [--adb SERIAL]  one phone battery sample
`);
    process.exit(2);
}

function parseArgs(argv) {
    const out = { _: [] };
    for (let i = 0; i < argv.length; i++) {
        const a = argv[i];
        if (!a.startsWith('--')) { out._.push(a); continue; }
        const key = a.slice(2);
        if (key === 'registration' || key === 'no-start-relay') out[key] = true;
        else out[key] = argv[++i];
    }
    return out;
}

function run(file, args, opts = {}) {
    try {
        return execFileSync(file, args, {
            encoding: 'utf8',
            stdio: ['ignore', 'pipe', 'pipe'],
            timeout: opts.timeoutMs ?? 10_000,
            maxBuffer: opts.maxBuffer ?? 8 * 1024 * 1024,
        }).trim();
    } catch (e) {
        if (opts.optional) return '';
        const stderr = e.stderr ? String(e.stderr) : '';
        throw new Error(`${file} ${args.join(' ')} failed: ${stderr || e.message}`);
    }
}

function adb(args, opts = {}) {
    const all = opts.serial ? ['-s', opts.serial, ...args] : args;
    return run(adbPath, all, opts);
}

function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
}

function nowJson() {
    return new Date().toISOString();
}

function wirelessAdbCandidates() {
    const rows = run(adbPath, ['mdns', 'services'], { optional: true }).split('\n');
    return rows.map((x) => x.trim().split(/\s+/).at(-1)).filter((x) => /^\d+\.\d+\.\d+\.\d+:\d+$/.test(x ?? ''));
}

function ensureDevice(serial) {
    let lines = run(adbPath, ['devices', '-l'], { optional: true }).split('\n').slice(1)
        .map((x) => x.trim()).filter((x) => x && !x.startsWith('*'));
    let devices = lines.filter((x) => x.includes(' device')).map((x) => x.split(/\s+/)[0]);
    if (!devices.length || lines.some((x) => x.includes(' offline'))) {
        for (const endpoint of wirelessAdbCandidates()) {
            run(adbPath, ['connect', endpoint], { optional: true, timeoutMs: 8000 });
        }
        lines = run(adbPath, ['devices', '-l'], { optional: true }).split('\n').slice(1)
            .map((x) => x.trim()).filter((x) => x && !x.startsWith('*'));
        devices = lines.filter((x) => x.includes(' device')).map((x) => x.split(/\s+/)[0]);
    }
    if (serial) {
        if (!devices.includes(serial)) throw new Error(`adb device ${serial} is not connected; adb devices shows: ${devices.join(', ') || 'none'}`);
        return serial;
    }
    if (devices.length !== 1) throw new Error(`expected exactly one adb device, found ${devices.length}: ${devices.join(', ') || 'none'}`);
    return devices[0];
}

function wakeScreen(serial) {
    adb(['shell', 'input', 'keyevent', 'KEYCODE_WAKEUP'], { serial, optional: true });
    adb(['shell', 'input', 'keyevent', 'KEYCODE_MENU'], { serial, optional: true });
}

function pokeScreen(serial) {
    adb(['shell', 'input', 'keyevent', 'KEYCODE_WAKEUP'], { serial, optional: true });
}

function installAndGrant(serial, apk) {
    if (!fs.existsSync(apk)) throw new Error(`APK not found: ${apk}`);
    console.log(`installing ${apk}`);
    console.log(adb(['install', '-r', apk], { serial, timeoutMs: 120_000 }));
    for (const perm of [
        'android.permission.BLUETOOTH_CONNECT',
        'android.permission.BLUETOOTH_SCAN',
        'android.permission.RECORD_AUDIO',
        'android.permission.CAMERA',
        'android.permission.POST_NOTIFICATIONS',
    ]) {
        adb(['shell', 'pm', 'grant', pkg, perm], { serial, optional: true });
    }
}

function launchGlasses(serial) {
    wakeScreen(serial);
    adb(['shell', 'am', 'start', '-W', '-n', component], { serial, timeoutMs: 15_000 });
}

function stopApp(serial) {
    adb(['shell', 'am', 'force-stop', pkg], { serial, optional: true });
}

function clearLogcat(serial) {
    adb(['logcat', '-c'], { serial, optional: true });
}

function logcat(serial) {
    return adb(['logcat', '-d', '-v', 'threadtime'], { serial, timeoutMs: 15_000, maxBuffer: 24 * 1024 * 1024, optional: true });
}

function ninaLogcat(serial) {
    return logcat(serial).split('\n').filter((line) =>
        line.includes('NinaGlasses') || line.includes('NinaGlassesRelay') || line.includes('AndroidRuntime') || line.includes('family.nina.app')
    ).join('\n');
}

async function waitFor(fn, timeoutMs, label, intervalMs = 250) {
    const start = performance.now();
    let last;
    while (performance.now() - start < timeoutMs) {
        last = await fn();
        if (last) return last;
        await sleep(intervalMs);
    }
    throw new Error(`timed out waiting for ${label}`);
}

async function waitLogcat(serial, re, timeoutMs, label) {
    return waitFor(() => {
        const text = ninaLogcat(serial);
        const m = text.match(re);
        return m ? { match: m, text } : null;
    }, timeoutMs, label, 500);
}

function dumpUiXml(serial) {
    adb(['shell', 'uiautomator', 'dump', '/sdcard/nina-window.xml'], { serial, timeoutMs: 10_000, optional: true });
    return adb(['shell', 'cat', '/sdcard/nina-window.xml'], { serial, timeoutMs: 10_000, maxBuffer: 8 * 1024 * 1024, optional: true });
}

function xmlEntities(s) {
    return String(s).replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/'/g, '&apos;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

function findTextBounds(xml, text) {
    const wanted = xmlEntities(text).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const re = new RegExp(`<node[^>]*text="${wanted}"[^>]*bounds="\\[(\\d+),(\\d+)\\]\\[(\\d+),(\\d+)\\]"`, 'i');
    const m = xml.match(re);
    if (!m) return null;
    const [, x1, y1, x2, y2] = m.map(Number);
    return { x: Math.round((x1 + x2) / 2), y: Math.round((y1 + y2) / 2), bounds: [x1, y1, x2, y2] };
}

function clickAt(serial, x, y) {
    adb(['shell', 'input', 'tap', String(x), String(y)], { serial });
}

function clickText(serial, text) {
    const xml = dumpUiXml(serial);
    const hit = findTextBounds(xml, text);
    if (!hit) return false;
    clickAt(serial, hit.x, hit.y);
    return true;
}

function summarizeUi(xml) {
    const rows = [];
    const re = /<node[^>]*text="([^"]*)"[^>]*bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/g;
    let m;
    while ((m = re.exec(xml))) {
        if (!m[1]) continue;
        rows.push({ text: m[1], center: [Math.round((Number(m[2]) + Number(m[4])) / 2), Math.round((Number(m[3]) + Number(m[5])) / 2)] });
    }
    return rows;
}

async function fetchJson(url, opts = {}) {
    const res = await fetch(url, { cache: 'no-store', ...opts });
    if (!res.ok) throw new Error(`${url} HTTP ${res.status}`);
    return res.json();
}

async function relayHealth(base) {
    return fetchJson(`${base.replace(/\/$/, '')}/health`);
}

async function ensureRelay(base, startRelay) {
    try {
        const h = await relayHealth(base);
        return { child: null, health: h, started: false };
    } catch {}
    if (!startRelay) throw new Error(`relay is not answering at ${base}`);
    const child = spawn(path.join(repoRoot, 'tools/lina'), ['run', path.join(repoRoot, 'host/web/scripts/glasses-relay.lina')], {
        cwd: repoRoot,
        stdio: ['ignore', 'pipe', 'pipe'],
        env: { ...process.env, GLASSES_RELAY_PORT: String(new URL(base).port || 5198) },
    });
    child.stdout.on('data', (x) => process.stdout.write(`[relay] ${x}`));
    child.stderr.on('data', (x) => process.stderr.write(`[relay] ${x}`));
    await waitFor(async () => {
        try { return await relayHealth(base); } catch { return null; }
    }, 5000, 'relay startup', 150);
    return { child, health: await relayHealth(base), started: true };
}

function phoneBattery(serial) {
    const dump = adb(['shell', 'dumpsys', 'battery'], { serial, optional: true, maxBuffer: 1024 * 1024 });
    const grab = (re) => {
        const m = dump.match(re);
        return m ? Number(m[1]) : null;
    };
    const sysfsText = adb(['shell', 'for f in /sys/class/power_supply/battery/charge_counter /sys/class/power_supply/battery/current_now /sys/class/power_supply/battery/voltage_now /sys/class/power_supply/battery/capacity /sys/class/power_supply/battery/temp; do printf "%s=" "$f"; cat "$f" 2>/dev/null || echo missing; done'], { serial, optional: true });
    const sysfs = {};
    for (const line of sysfsText.split('\n')) {
        const [file, value] = line.split('=');
        if (!file || value === 'missing' || value == null || value === '') continue;
        const n = Number(String(value).trim());
        sysfs[path.basename(file)] = Number.isFinite(n) ? n : String(value).trim();
    }
    const dumpChargeCounterUaH = grab(/charge counter:\s*(-?\d+)/);
    const dumpCurrentNowMa = grab(/current now:\s*(-?\d+)/);
    const dumpVoltageMv = grab(/^\s{2}voltage:\s*(\d+)/m);
    // Samsung exposes the cumulative counter in BatteryService's dump even when
    // /sys/class/power_supply/battery/* is not readable/visible to shell. Its
    // "current now" print is milliamps on the S24 Ultra; kernel sysfs uses microamps.
    const currentUa = typeof sysfs.current_now === 'number' ? sysfs.current_now : dumpCurrentNowMa != null ? dumpCurrentNowMa * 1000 : null;
    const voltageUv = typeof sysfs.voltage_now === 'number' ? sysfs.voltage_now : dumpVoltageMv != null ? dumpVoltageMv * 1000 : null;
    return {
        atMs: Date.now(),
        level: grab(/level:\s*(\d+)/),
        status: grab(/status:\s*(\d+)/),
        health: grab(/health:\s*(\d+)/),
        present: /present:\s*true/.test(dump),
        plugged: grab(/plugged:\s*(\d+)/) ?? (/AC powered:\s*true/.test(dump) ? 1 : /USB powered:\s*true/.test(dump) ? 2 : /Wireless powered:\s*true/.test(dump) ? 4 : 0),
        acPowered: /AC powered:\s*true/.test(dump),
        usbPowered: /USB powered:\s*true/.test(dump),
        wirelessPowered: /Wireless powered:\s*true/.test(dump),
        voltageMv: dumpVoltageMv,
        temperatureDeciC: grab(/temperature:\s*(\d+)/),
        chargeCounterUaH: typeof sysfs.charge_counter === 'number' ? sysfs.charge_counter : dumpChargeCounterUaH,
        chargeCounterSource: typeof sysfs.charge_counter === 'number' ? 'sysfs-uah' : dumpChargeCounterUaH != null ? 'dumpsys-uah-inferred' : null,
        currentNowUa: currentUa,
        currentNowSource: typeof sysfs.current_now === 'number' ? 'sysfs-ua' : dumpCurrentNowMa != null ? 'dumpsys-ma-times-1000' : null,
        dumpCurrentNowMa,
        voltageNowUv: voltageUv,
        instantaneousPowerUw: currentUa != null && voltageUv != null ? Math.round((currentUa * voltageUv) / 1e6) : null,
        sysfsCapacity: typeof sysfs.capacity === 'number' ? sysfs.capacity : null,
    };
}

function latestGlassesTelemetry(health) {
    const rows = (health.recentTelemetry ?? []).filter((x) => x.name === 'glasses-device');
    return rows.at(-1)?.fields ?? null;
}

function audioRoutes(health) {
    return (health.recentTelemetry ?? []).filter((x) => x.name === 'audio-route');
}

function compactHealth(health) {
    return {
        videoPosts: health.videoPosts,
        audioPosts: health.audioPosts,
        lastVideo: health.lastVideo ? {
            seq: health.lastVideo.seq,
            width: health.lastVideo.width,
            height: health.lastVideo.height,
            codec: health.lastVideo.codec,
            compressed: health.lastVideo.compressed,
            bytes: health.lastVideo.bytes,
            atMs: health.lastVideo.atMs,
            postReadMs: health.lastVideo.postReadMs,
        } : null,
        lastAudio: health.lastAudio ? {
            seq: health.lastAudio.seq,
            deviceId: health.lastAudio.deviceId,
            bytes: health.lastAudio.bytes,
            levels: health.lastAudio.levels,
            atMs: health.lastAudio.atMs,
            postReadMs: health.lastAudio.postReadMs,
        } : null,
        traffic: health.traffic,
        audioLevels: health.audioLevels,
        metrics: health.metrics,
        recentMetrics: health.recentMetrics,
        glasses: latestGlassesTelemetry(health),
        audioRoutes: audioRoutes(health).slice(-4).map((x) => x.fields),
        decoderError: health.decoderError,
    };
}

async function postRelay(base, pathName) {
    const startedWall = Date.now();
    const startedMono = performance.now();
    const res = await fetch(`${base}${pathName}`, { method: 'POST' });
    const body = await res.json().catch(() => ({}));
    return { ok: res.ok, status: res.status, body, startedWall, startedMono, endedMono: performance.now() };
}

function metricValues(health, name, sinceRelayMs = 0) {
    return (health.recentMetrics ?? [])
        .filter((m) => m.name === name && (m.relayAtMs ?? 0) >= sinceRelayMs)
        .map((m) => m.value);
}

async function measureGlances(base, count, out) {
    const rows = [];
    for (let i = 0; i < count; i++) {
        await postRelay(base, '/rest');
        await sleep(1600);
        const before = await relayHealth(base);
        const beforeKey = before.lastVideo ? `${before.lastVideo.seq}:${before.lastVideo.atMs}` : '';
        const command = await postRelay(base, '/look');
        const deadline = performance.now() + 25_000;
        let first = null;
        let finalHealth = null;
        while (performance.now() < deadline) {
            const h = await relayHealth(base);
            finalHealth = h;
            const lv = h.lastVideo;
            const key = lv ? `${lv.seq}:${lv.atMs}` : '';
            if (!first && lv && key !== beforeKey && lv.atMs >= command.startedWall - 500) {
                first = {
                    seq: lv.seq,
                    codec: lv.codec,
                    compressed: lv.compressed,
                    bytes: lv.bytes,
                    width: lv.width,
                    height: lv.height,
                    relayAtMs: lv.atMs,
                    relayObservedMs: lv.atMs - command.startedWall,
                    postReadMs: lv.postReadMs,
                };
            }
            const endToEnd = metricValues(h, 'glance.request-to-first-frame', command.startedWall - 500).at(-1);
            const phoneOnly = metricValues(h, 'glance.phone-receive-to-first-frame', command.startedWall - 500).at(-1);
            if (first && endToEnd != null && phoneOnly != null) {
                rows.push({
                    index: i + 1,
                    commandId: command.body?.command?.id ?? null,
                    commandAtMs: command.startedWall,
                    first,
                    relayObservedMs: first.relayObservedMs,
                    phoneMetricRequestToFirstFrameMs: endToEnd,
                    phoneMetricReceiveToFirstFrameMs: phoneOnly,
                    phoneMinusRelayObservedMs: endToEnd != null ? endToEnd - first.relayObservedMs : null,
                });
                break;
            }
            await sleep(25);
        }
        if (!rows[i]) {
            rows.push({
                index: i + 1,
                commandId: command.body?.command?.id ?? null,
                error: 'no first frame or metric within 25s',
                first,
                lastVideo: finalHealth?.lastVideo ?? null,
                decoderError: finalHealth?.decoderError ?? null,
            });
        }
        await postRelay(base, '/rest');
        await sleep(1100);
    }
    out.glance = rows;
    return rows;
}

async function measureReflex(base, seconds, out) {
    await postRelay(base, '/rest');
    await sleep(1000);
    const startWall = Date.now();
    await postRelay(base, '/look');
    console.log(`reflex: collecting for ${seconds}s; hold the printed marker squarely in the glasses view`);
    const deadline = performance.now() + seconds * 1000;
    let lastHealth = null;
    while (performance.now() < deadline) {
        lastHealth = await relayHealth(base);
        await sleep(250);
    }
    const names = ['reflex.receive-to-detect', 'reflex.receive-to-beep-start', 'reflex.beep-invoke'];
    const metrics = {};
    for (const name of names) metrics[name] = metricValues(lastHealth, name, startWall - 500);
    const video = compactHealth(lastHealth).lastVideo;
    await postRelay(base, '/rest');
    out.reflex = {
        startedAtMs: startWall,
        seconds,
        metrics,
        detectionCount: metrics['reflex.receive-to-detect'].length,
        beepCount: metrics['reflex.receive-to-beep-start'].length,
        lastVideo: video,
        note: 'receive-to-beep-start ends when AudioTrack.play() returned on the phone; it is not an acoustic earpiece latency measurement',
    };
    return out.reflex;
}

function interestingDumpLines(text) {
    const keep = [];
    const re = /(sco|a2dp|codec|bluetooth|communication device|mode=|MODE_|AudioTrack|playback)/i;
    for (const line of text.split('\n')) {
        if (re.test(line)) {
            const trimmed = line.trim();
            if (trimmed && !keep.includes(trimmed)) keep.push(trimmed);
        }
        if (keep.length >= 240) break;
    }
    return keep;
}

function audioDump(serial) {
    const audio = adb(['shell', 'dumpsys', 'audio'], { serial, optional: true, timeoutMs: 15_000, maxBuffer: 12 * 1024 * 1024 });
    const bt = adb(['shell', 'dumpsys', 'bluetooth_manager'], { serial, optional: true, timeoutMs: 15_000, maxBuffer: 20 * 1024 * 1024 });
    return {
        atMs: Date.now(),
        audioLines: interestingDumpLines(audio),
        bluetoothLines: interestingDumpLines(bt),
        audioRaw: audio,
        bluetoothRaw: bt,
    };
}

async function measureHfp(base, serial, seconds, out) {
    console.log('hfp: capturing a no-Nina baseline, then ambient HFP active');
    stopApp(serial);
    await sleep(3500);
    const inactiveDump = audioDump(serial);
    const inactiveBattery = phoneBattery(serial);
    launchGlasses(serial);
    const before = await relayHealth(base).catch(() => null);
    await waitFor(async () => {
        const h = await relayHealth(base).catch(() => null);
        return h?.lastAudio?.deviceId === 'bluetooth-hfp' && Date.now() - h.lastAudio.atMs < 1500 ? h : null;
    }, 20_000, 'ambient HFP audio posts', 300);
    await sleep(seconds * 1000);
    const activeHealth = compactHealth(await relayHealth(base));
    const activeDump = audioDump(serial);
    const activeBattery = phoneBattery(serial);
    out.hfp = {
        seconds,
        inactiveDump,
        activeDump,
        inactiveBattery,
        activeBattery,
        activeHealth,
        interpretationBoundary: 'These are measured Android/Bluetooth route and codec lines plus PCM levels. They do not claim acoustic frequency response without a microphone-in-ear measurement.',
    };
    return out.hfp;
}

function batteryDelta(start, end) {
    const dtSec = (end.atMs - start.atMs) / 1000;
    const chargeStart = start.chargeCounterUaH;
    const chargeEnd = end.chargeCounterUaH;
    const chargeDelta = chargeStart != null && chargeEnd != null ? chargeEnd - chargeStart : null;
    return {
        seconds: Math.round(dtSec * 10) / 10,
        levelStart: start.level,
        levelEnd: end.level,
        levelDelta: start.level != null && end.level != null ? end.level - start.level : null,
        chargeCounterStartUaH: chargeStart,
        chargeCounterEndUaH: chargeEnd,
        chargeCounterDeltaUaH: chargeDelta,
        chargeCounterDischargeMah: chargeDelta != null && chargeDelta < 0 ? -chargeDelta / 1000 : null,
        meanCurrentNowUaEndWindow: end.currentNowUa,
        instantaneousPowerUwEndWindow: end.instantaneousPowerUw,
        temperatureStartDeciC: start.temperatureDeciC,
        temperatureEndDeciC: end.temperatureDeciC,
        pluggedStart: start.plugged,
        pluggedEnd: end.plugged,
    };
}

async function measurePhase(base, serial, name, seconds, prepare) {
    console.log(`battery/${name}: preparing`);
    await prepare();
    console.log(`battery/${name}: measuring ${seconds}s`);
    const startBattery = phoneBattery(serial);
    const startHealth = compactHealth(await relayHealth(base));
    const startGlasses = startHealth.glasses;
    const samples = [];
    const endMono = performance.now() + seconds * 1000;
    while (performance.now() < endMono) {
        await sleep(Math.min(5000, Math.max(250, endMono - performance.now())));
        try {
            samples.push({
                battery: phoneBattery(serial),
                health: compactHealth(await relayHealth(base)),
            });
        } catch (e) {
            samples.push({ error: String(e.message ?? e) });
        }
    }
    const endBattery = phoneBattery(serial);
    const endHealth = compactHealth(await relayHealth(base));
    const endGlasses = endHealth.glasses;
    const trafficRows = samples.map((x) => x.health?.traffic).filter(Boolean);
    const meanOf = (key) => trafficRows.length ? trafficRows.reduce((a, x) => a + (x[key] ?? 0), 0) / trafficRows.length : null;
    return {
        name,
        requestedSeconds: seconds,
        phone: batteryDelta(startBattery, endBattery),
        glassesBatteryStart: startGlasses?.batteryLevel ?? null,
        glassesBatteryEnd: endGlasses?.batteryLevel ?? null,
        glassesBatteryDelta: startGlasses?.batteryLevel != null && endGlasses?.batteryLevel != null ? endGlasses.batteryLevel - startGlasses.batteryLevel : null,
        glassesThermalStart: startGlasses?.thermalLevel ?? null,
        glassesThermalEnd: endGlasses?.thermalLevel ?? null,
        meanTraffic: {
            videoBytesPerSec: meanOf('videoBytesPerSec'),
            audioBytesPerSec: meanOf('audioBytesPerSec'),
            videoPostsPerSec: meanOf('videoPostsPerSec'),
            audioPostsPerSec: meanOf('audioPostsPerSec'),
        },
        audioLevelsEnd: endHealth.audioLevels,
        sampleCount: samples.length,
    };
}

async function measureBattery(base, serial, seconds, out) {
    const phases = [];
    phases.push(await measurePhase(base, serial, 'resting-no-hfp', seconds, async () => {
        stopApp(serial);
        await sleep(1200);
        launchGlasses(serial);
        await sleep(2500);
        if (!clickText(serial, 'Rest everything')) console.log('battery: warning: could not find Rest everything; baseline may include HFP');
        await sleep(3000);
    }));
    phases.push(await measurePhase(base, serial, 'ambient-hfp', seconds, async () => {
        stopApp(serial);
        await sleep(1200);
        launchGlasses(serial);
        const before = await relayHealth(base).catch(() => null);
        await waitFor(async () => {
            const h = await relayHealth(base).catch(() => null);
            return h?.lastAudio?.deviceId === 'bluetooth-hfp' && Date.now() - h.lastAudio.atMs < 1500 ? h : null;
        }, 20_000, 'ambient HFP audio for battery phase', 300);
    }));
    phases.push(await measurePhase(base, serial, 'glance-video-audio', seconds, async () => {
        await postRelay(base, '/look');
        await waitFor(async () => {
            const h = await relayHealth(base).catch(() => null);
            return h?.lastVideo && Date.now() - h.lastVideo.atMs < 3000 ? h : null;
        }, 25_000, 'active glance for battery phase', 250);
    }));
    await postRelay(base, '/rest');
    out.battery = {
        secondsPerPhase: seconds,
        phases,
        caveat: 'Phone charge_counter is device-provided cumulative charge when present; level is 1% quantized. Glasses battery is DAT metadata and also 1% quantized. Keep charger state constant or the numbers are not comparable.',
    };
    return out.battery;
}

function stats(xs) {
    if (!xs.length) return null;
    const sorted = [...xs].sort((a, b) => a - b);
    return {
        n: xs.length,
        mean: xs.reduce((a, x) => a + x, 0) / xs.length,
        median: sorted[Math.floor((sorted.length - 1) / 2)],
        min: sorted[0],
        max: sorted.at(-1),
        p90: sorted[Math.min(sorted.length - 1, Math.floor(0.9 * (sorted.length - 1)))],
    };
}

function summarize(out) {
    const s = {};
    if (out.glance) {
        const relay = out.glance.map((x) => x.relayObservedMs).filter((x) => typeof x === 'number');
        const phone = out.glance.map((x) => x.phoneMetricReceiveToFirstFrameMs).filter((x) => typeof x === 'number');
        const endToEnd = out.glance.map((x) => x.phoneMetricRequestToFirstFrameMs).filter((x) => typeof x === 'number');
        s.glance = {
            relayObservedMs: stats(relay),
            phoneReceiveToFirstFrameMs: stats(phone),
            phoneRequestToFirstFrameMs: stats(endToEnd),
            failures: out.glance.filter((x) => x.error).length,
        };
    }
    if (out.reflex) {
        s.reflex = Object.fromEntries(Object.entries(out.reflex.metrics).map(([k, xs]) => [k, stats(xs)]));
        s.reflex.detectionCount = out.reflex.detectionCount;
        s.reflex.beepCount = out.reflex.beepCount;
    }
    if (out.battery) {
        s.battery = out.battery.phases.map((p) => ({
            name: p.name,
            phone: p.phone,
            glassesBatteryStart: p.glassesBatteryStart,
            glassesBatteryEnd: p.glassesBatteryEnd,
            glassesBatteryDelta: p.glassesBatteryDelta,
            glassesThermalStart: p.glassesThermalStart,
            glassesThermalEnd: p.glassesThermalEnd,
            meanTraffic: p.meanTraffic,
        }));
    }
    return s;
}

async function cmdSetup(opts) {
    const serial = ensureDevice(opts.adb);
    console.log(`adb device: ${serial}`);
    if (opts.apk) installAndGrant(serial, opts.apk);
    clearLogcat(serial);
    launchGlasses(serial);
    const boot = await waitLogcat(serial, /bridge booted|DAT SDK initialized/, 15_000, 'glasses activity boot');
    console.log('boot witness:', boot.match[0]);
    await sleep(2500);
    const logs = ninaLogcat(serial);
    let registration = [...logs.matchAll(/registration state: (\w+)/g)].at(-1)?.[1] ?? 'unknown';
    console.log(`registration state: ${registration}`);
    if (opts.registration && registration !== 'REGISTERED') {
        console.log('opening registration inside Nina; Meta AI consent itself remains the one human tap');
        if (!clickText(serial, 'Connect my glasses')) {
            console.log('warning: could not find “Connect my glasses”; dumping UI text:');
            console.log(JSON.stringify(summarizeUi(dumpUiXml(serial)), null, 2));
        } else {
            await sleep(2500);
            const xml = dumpUiXml(serial);
            fs.writeFileSync('/tmp/nina-registration-ui.json', JSON.stringify(summarizeUi(xml), null, 2));
            fs.writeFileSync('/tmp/nina-registration-ui.xml', xml);
            console.log('META TAP NEEDED NOW: confirm Nina in the Meta AI sheet on the phone. UI text was written to /tmp/nina-registration-ui.json.');
        }
        try {
            await waitLogcat(serial, /registration state: REGISTERED/, 180_000, 'Meta AI registration completion', 700);
            registration = 'REGISTERED';
            console.log('registration completed: REGISTERED');
        } catch (e) {
            console.log(`registration did not complete within 180s: ${e.message}`);
        }
    }
    const finalLogs = ninaLogcat(serial);
    console.log(JSON.stringify({ serial, registration, logcat: finalLogs.split('\n').slice(-40) }, null, 2));
}

async function cmdMeasure(opts) {
    const serial = ensureDevice(opts.adb);
    const base = String(opts.relay ?? defaultRelay).replace(/\/$/, '');
    const steps = new Set(String(opts.steps ?? 'glance,reflex,hfp,battery').split(',').map((x) => x.trim()).filter(Boolean));
    const relay = await ensureRelay(base, !opts['no-start-relay']);
    const health = await relayHealth(base);
    if (!('metrics' in health) || !('telemetry' in health) || !('audioLevels' in health)) {
        throw new Error(`relay at ${base} is an older build without metrics/telemetry/audioLevels; restart it from this worktree`);
    }
    wakeScreen(serial);
    launchGlasses(serial);
    const awakeTimer = setInterval(() => pokeScreen(serial), 20_000);
    awakeTimer.unref();
    await sleep(2500);
    const out = {
        createdAt: nowJson(),
        serial,
        relay: base,
        steps: [...steps],
        device: {
            model: adb(['shell', 'getprop', 'ro.product.model'], { serial, optional: true }),
            build: adb(['shell', 'getprop', 'ro.build.display.id'], { serial, optional: true }),
        },
    };
    try {
        if (steps.has('glance')) await measureGlances(base, Number(opts.glances ?? 5), out);
        if (steps.has('reflex')) await measureReflex(base, Number(opts['reflex-sec'] ?? 45), out);
        if (steps.has('hfp')) await measureHfp(base, serial, Number(opts['hfp-sec'] ?? 12), out);
        if (steps.has('battery')) await measureBattery(base, serial, Number(opts['battery-sec'] ?? 120), out);
        out.finalHealth = compactHealth(await relayHealth(base));
        out.finalBattery = phoneBattery(serial);
        out.logcatTail = ninaLogcat(serial).split('\n').slice(-120);
        out.summary = summarize(out);
    } finally {
        clearInterval(awakeTimer);
        if (relay.child) relay.child.kill('SIGTERM');
    }
    const outPath = opts.out ?? `/tmp/glasses-device-verify-${new Date().toISOString().replace(/[:.]/g, '-')}.json`;
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, JSON.stringify(out, null, 2));
    console.log(JSON.stringify(out.summary, null, 2));
    console.log(`wrote ${outPath}`);
}

async function main() {
    const [cmd, ...rest] = process.argv.slice(2);
    if (!cmd) usage();
    const opts = parseArgs(rest);
    if (cmd === 'setup') return cmdSetup(opts);
    if (cmd === 'measure') return cmdMeasure(opts);
    if (cmd === 'ui') {
        const serial = ensureDevice(opts.adb);
        console.log(JSON.stringify(summarizeUi(dumpUiXml(serial)), null, 2));
        return;
    }
    if (cmd === 'battery') {
        const serial = ensureDevice(opts.adb);
        console.log(JSON.stringify(phoneBattery(serial), null, 2));
        return;
    }
    usage();
}

main().catch((e) => {
    console.error(`device-verify: ${e.message ?? e}`);
    process.exit(1);
});
