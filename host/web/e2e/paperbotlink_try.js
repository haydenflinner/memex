// paperbotlink: real cross-process browser→companion proof. The page runs
// in Nina, the endpoint runs in a separate Node companion process, and all
// control crosses the loopback WebSocket. This is software evidence only:
// no ESP32, motor, radio, or camera hardware is measured.
// r[verify device.paperbot]
import { execFileSync, spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';

const tcpPort = 47000 + (process.pid % 700);
const wsPort = tcpPort + 1000;
const companion = spawn(process.execPath, ['scripts/paperbot-companion.mjs', '--port', String(tcpPort), '--ws-port', String(wsPort)], {
    cwd: new URL('..', import.meta.url).pathname,
    stdio: ['ignore', 'pipe', 'pipe'],
});
let companionLog = '';
companion.stdout.on('data', (d) => companionLog += d);
companion.stderr.on('data', (d) => companionLog += d);

const { base: BASE, close } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};

try {
    const protoOut = execFileSync(process.execPath, ['test/paperbotproto.test.ts'], { cwd: new URL('..', import.meta.url).pathname, encoding: 'utf8' });
    check('endpoint enforcement unit checks stay green', protoOut.includes('paperbotproto ok'));
    await elapse(350, 'companion listening');
    await d.boot(BASE, { bundle: true });
    const ev = (e) => d.eval(e, true);
    check('paperbotlink page seeded', await ev(`__lit.pages.some(p => p.name === 'paperbotlink' || p.name.endsWith('/paperbotlink'))`));
    await d.openPage('paperbotlink');

    // Edit the document-visible endpoint object to this run's port, then use
    // a real trusted click. The game itself cannot open the socket.
    await ev(`(() => { const c = __lit.cards.find((c) => c.kind === 'device'); if (!c) throw new Error('no device card'); __lit.doc.spliceCard(c.id, 0, (c.text ?? '').length, 'paperbot ws://127.0.0.1:${wsPort}/paperbot'); __lit.doc.setCardRect(c.id, 1040, 40, 430, 128); __lit.doc.dirty(); __lit.syncCards(); __lit.kick(); return 1; })()`);
    await ev(`(() => { const c = __lit.cards.find((c) => c.kind === 'device'); if (c) __lit.centerOn(c.x + c.w / 2, c.y + c.h / 2); })()`);
    // Opening the page starts the game behind a load panel; when the build
    // lands the canvas covers the document cards. A reader would stop the
    // game, connect the device object, then press play — do exactly that,
    // after the panel closes, rather than clicking through the canvas.
    await d.waitFor(`!document.querySelector('.loadpanel')`, { timeout: 60000, label: 'load panel closed' });
    await ev(`__lit.game.on() && __lit.game.stop()`);
    await d.waitFor(`!__lit.game.on() && !document.querySelector('.game canvas')`, { timeout: 10000, label: 'game stopped before permission click' });
    await elapse(250, 'device card settles unobstructed');
    const ambientConnected = await ev(`__lit.mod('paperbot').then((m) => m.paperbotDebug().connected)`);
    check('page load does not ambiently connect the effect port', ambientConnected === false);
    await d.clickEl('.pbbtn.primary');
    const granted = await d.waitFor(`__lit.mod('paperbot').then((m) => m.paperbotDebug().connected)`, { timeout: 8000, label: 'companion connected' }).catch(() => false);
    check('trusted device-card click opens the permissioned local socket', !!granted, companionLog.slice(-300));

    await ev(`__lit.game.on() || __lit.game.start()`);
    await d.waitFor(`__lit.game.frames() > 8`, { timeout: 20000, label: 'paperbotlink running' });
    const sample = async (paths) => await ev(`__lit.game.simCall('gameSample', 0, ${JSON.stringify(JSON.stringify(paths))})`);
    const state = async () => {
        const vals = await sample(['w.sent', 'w.accepted', 'w.cmd_seq', 'w.x', 'w.v', 'w.obs_value', 'w.obs_age', 'w.ack_rtt', 'w.state_age', 'w.lease', 'w.estop']);
        return { sent: vals[0], accepted: vals[1], seq: vals[2], x: vals[3], v: vals[4], obs: vals[5], obsAge: vals[6], ackRtt: vals[7], stateAge: vals[8], lease: vals[9], estop: vals[10] };
    };

    const preLease = await state();
    check('no commands are issued before the page asks for a lease', preLease.sent === 0 && preLease.accepted === 0, JSON.stringify(preLease));

    // Press L through real key input. The page requests the lease; the host
    // attaches writer/lease/deadline, and the separate endpoint owns admission.
    await d.key('l');
    const leased = await d.waitFor(`(async () => (await __lit.game.simCall('gameSample', 0, '["w.lease"]'))[0] > 0)()`, { timeout: 8000, label: 'lease granted' }).catch(() => false);
    check('the page inspects a live lease granted by the companion', !!leased);

    const moving = await d.waitFor(`(async () => { const v = await __lit.game.simCall('gameSample', 0, '["w.sent","w.accepted","w.v"]'); return v[0] > 10 && v[1] > 5 && Math.abs(v[2]) > 0.01; })()`, { timeout: 9000, label: 'cross-process control active' }).catch(() => false);
    check('Nina emits lease-scoped commands and the endpoint accepts them', !!moving);
    const s1 = await state();
    check('timestamped observations are fresh', s1.obsAge >= 0 && s1.obsAge < 180, JSON.stringify(s1));
    check('endpoint state telemetry is fresh', s1.stateAge >= 0 && s1.stateAge < 250, JSON.stringify(s1));
    check('command acknowledgements carry measured round trips', s1.ackRtt > 0 && s1.ackRtt < 120, JSON.stringify(s1));
    check('actuator state truthfully moves in the separate companion', Number.isFinite(s1.x) && s1.x >= 0 && s1.x <= 1, JSON.stringify(s1));

    // Endpoint authority: a real Z key asserts estop through the same seam;
    // the machine endpoint zeroes motion even while observations continue.
    await d.key('z');
    const stopped = await d.waitFor(`(async () => { const v = await __lit.game.simCall('gameSample', 0, '["w.estop","w.v"]'); return !!v[0] && Math.abs(v[1]) < 0.0001; })()`, { timeout: 5000, label: 'estop enforced' }).catch(() => false);
    check('estop wins at the endpoint', !!stopped);
    const seqBefore = (await state()).seq;
    await elapse(260, 'continued observation and stopped actuator');
    const seqAfter = (await state()).seq;
    check('the control law refuses fresh motion under estop', seqAfter - seqBefore <= 3, `${seqBefore}→${seqAfter}`);
    await d.key('c');
    const cleared = await d.waitFor(`(async () => (await __lit.game.simCall('gameSample', 0, '["w.estop"]'))[0] === 0)()`, { timeout: 5000, label: 'estop clear' }).catch(() => false);
    check('lease owner can clear estop', !!cleared);

    await ev(`__lit.perfReset()`);
    // Measure the visible cross-process reaction in the browser. The sampler
    // waits for a new observation sequence inside Nina, then for the endpoint
    // x state to move in the observation's direction, plus one paint. This is
    // quantized by the 50Hz game pump and the companion's 10Hz state telemetry;
    // capture→browser ingest is reported separately below rather than hidden
    // inside this span.
    const reaction = await ev(`(async () => {
        const mod = await __lit.mod('paperbot');
        const dbg0 = mod.paperbotDebug();
        const initialObs = Number(dbg0.latestObs?.value ?? -1);
        const now = Date.now();
        const edge = (Math.floor(now / 1800) + 1) * 1800;
        await new Promise((r) => setTimeout(r, Math.max(0, edge - Date.now() - 30)));
        const paths = '["w.obs_value","w.x"]';
        const start = Date.now();
        let cap = null;
        let ninaAt = 0;
        let x0 = 0;
        let preX = 0;
        let polls = 0;
        while (Date.now() - start < 5000) {
            const dbg = mod.paperbotDebug();
            const obs = dbg.latestObs ?? {};
            const captured = Number(obs.captured ?? 0);
            const value = Number(obs.value ?? -1);
            if (!cap && value !== initialObs && captured >= edge - 40) {
                cap = { captured, value, dir: Math.sign(value - initialObs), from: initialObs };
            }
            const vals = await __lit.game.simCall('gameSample', 0, paths);
            polls++;
            // Yield to real browser tasks: WebSocket observation delivery,
            // the game pump, and paint are the system under measurement.
            preX = vals[1];
            await new Promise((r) => setTimeout(r, 5));
            if (cap && !ninaAt && vals[0] === cap.value) {
                ninaAt = Date.now();
                x0 = preX || vals[1];
            } else if (ninaAt) {
                const dx = vals[1] - x0;
                if (Math.abs(dx) > 0.025 && Math.sign(dx) === cap.dir) {
                    await new Promise((r) => requestAnimationFrame(r));
                    const visibleAt = Date.now();
                    return {
                        spanMs: visibleAt - cap.captured,
                        captureToNinaMs: ninaAt - cap.captured,
                        ninaToVisibleMs: visibleAt - ninaAt,
                        from: cap.from,
                        to: cap.value,
                        dx,
                        polls,
                        samples: true,
                    };
                }
            }
        }
        return { spanMs: -1, captureToNinaMs: -1, ninaToVisibleMs: -1, from: initialObs, to: cap?.value ?? -1, dx: 0, polls, samples: false };
    })()`);
    check('observation→actuator-state→visible feedback is measured', reaction.spanMs > 0 && reaction.spanMs < 900, JSON.stringify(reaction));

    const end = await state();
    const perf = await ev(`__lit.perf()`);
    const debug = await ev(`__lit.mod('paperbot').then((m) => m.paperbotDebug())`);
    const met = debug.metrics ?? {};
    check('companion observation ingest measured', met.observationIngestMs >= 0 && met.observationIngestMs < 120, JSON.stringify(met));
    check('lease acquisition measured', met.leaseAcquireMs >= 0 && met.leaseAcquireMs < 300, JSON.stringify(met));
    check('heartbeat visibility measured', met.heartbeatVisibleMs >= 0 && met.heartbeatVisibleMs < 350, JSON.stringify(met));
    check('Nina observation-to-command dispatch measured', met.observationIngestToCommandDispatchMs >= 0 && met.observationIngestToCommandDispatchMs < 250, JSON.stringify(met));
    check('endpoint ack-to-state application visibility measured', met.ackToStateVisibleMs >= 0 && met.ackToStateVisibleMs < 250, JSON.stringify(met));
    check('journal readback is populated and rendered by the page', (debug.journal ?? []).length > 0 && await ev(`__lit.game.prims() > 20`));
    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/paperbotlink-e2e.png', Buffer.from(shot.data, 'base64'));
    const artifact = {
        measured: {
            companionObservationIngestMs: met.observationIngestMs,
            leaseAcquisitionMs: met.leaseAcquireMs,
            heartbeatVisibleMs: met.heartbeatVisibleMs,
            ninaControlFrameEvalAvgMs: perf.sim?.avg ?? -1,
            ninaControlFrameEvalMaxMs: perf.sim?.max ?? -1,
            ninaObservationIngestToCommandDispatchMs: met.observationIngestToCommandDispatchMs,
            commandDispatchToEndpointAckMs: met.commandToAckMs,
            endpointAckToStateVisibleMs: met.ackToStateVisibleMs,
            currentObservationAgeMs: end.obsAge,
            endpointStateTelemetryAgeMs: end.stateAge,
            observationCaptureToNinaVisibleMs: reaction.captureToNinaMs,
            ninaVisibleToActuatorStateVisibleMs: reaction.ninaToVisibleMs,
            observationToActuatorStateToVisibleMs: reaction.spanMs,
            journalEvents: debug.journal?.length ?? 0,
            sent: end.sent,
            accepted: end.accepted,
            lease: end.lease,
            actuatorX: end.x,
        },
        transport: `browser WebSocket ws://127.0.0.1:${wsPort}/paperbot to a separate Node companion process`,
        endpointAuthority: ['no lease rejects', 'expired lease rejects', 'estop wins', 'stale heartbeat/input refusal', 'repeated sequence rejects', 'missed deadline rejects', 'foreign writer/lease conflict rejects'],
        permissionProof: 'the effect port stayed disconnected after page load until a real trusted click on the document device card; no synthetic click or click-through was used',
        measurementCaveat: 'Browser-local loopback software spans; game sampling and 10Hz telemetry quantize several spans. ninaControlFrameEval is the whole wasm frame including draw, so it is an upper bound on the editable control decision rather than a isolated control-law timer.',
        notMeasured: 'ESP32, motor driver, radio, camera hardware',
        screenshot: '/tmp/paperbotlink-e2e.png',
    };
    writeFileSync('/tmp/paperbotlink-proof.json', JSON.stringify(artifact, null, 2));
    console.log(`  proof /tmp/paperbotlink-proof.json; shot /tmp/paperbotlink-e2e.png; ingest ${met.observationIngestMs.toFixed(1)}ms, lease ${met.leaseAcquireMs.toFixed(1)}ms, cmd-ack ${met.commandToAckMs.toFixed(1)}ms, visible reaction ${reaction.spanMs.toFixed(1)}ms`);
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    const dbg = await d.eval(`JSON.stringify({game:{on:__lit.game.on(),frames:__lit.game.frames(),err:__lit.game.rep()?.error}, cards:__lit.cards.filter(c=>c.kind==='device').map(c=>c.text)})`, true).catch((x) => String(x));
    console.log(`  debug ${dbg}; companion ${companionLog.slice(-500)}`);
    if (d.consoleErrors?.length) console.log(`  console: ${d.consoleErrors.slice(0, 6).join(' | ')}`);
    ok = false;
} finally {
    await d.close().catch(() => {});
    companion.kill();
    try { await close(); } catch {}
}
console.log(ok ? 'paperbotlink browser proof passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
