// paperbot: real-input browser proof of the Nina tight-loop control page.
// The page runs the editable control law at its declared 50Hz cadence;
// this script drives it through Chrome input, samples the live VM state,
// measures the browser frame pump it actually observed, and saves a shot.
// r[verify game.paperbot]
import { Driver, elapse } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'node:fs';

const { base: BASE, close } = await serve();
const d = await Driver.launch();
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const keydef = (key) => {
    const defs = {
        ArrowLeft: { windowsVirtualKeyCode: 37, key: 'ArrowLeft', code: 'ArrowLeft' },
        ArrowRight: { windowsVirtualKeyCode: 39, key: 'ArrowRight', code: 'ArrowRight' },
    };
    return defs[key] ?? { windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0), key, code: `Key${key.toUpperCase()}`, text: key };
};
const keyDown = async (key) =>
    d.send('Input.dispatchKeyEvent', { type: 'keyDown', ...keydef(key) });
const keyUp = async (key) =>
    d.send('Input.dispatchKeyEvent', { type: 'keyUp', ...keydef(key) });
const tap = async (key) => {
    await keyDown(key);
    await keyUp(key);
};
const hold = async (key, ms) => {
    await keyDown(key);
    await elapse(ms, `${key} held`);
    await keyUp(key);
};

try {
    await d.boot(BASE, { bundle: true });
    const ev = (e) => d.eval(e, true);
    check('paperbot page seeded', await ev(`__lit.pages.some(p => p.name === 'paperbot' || p.name.endsWith('/paperbot'))`));
    await d.openPage('paperbot');
    await ev(`__lit.game.start()`);
    const running = await d.waitFor(`__lit.game.frames() > 10`, { timeout: 15000, label: 'paperbot running' }).catch(() => false);
    check('paperbot runs', !!running);
    check('paperbot draws', await ev(`__lit.game.prims() > 20`));

    const sample = async (paths) => {
        const json = JSON.stringify(paths);
        return await ev(`__lit.game.simCall('gameSample', 0, ${JSON.stringify(json)})`);
    };
    const state = async () => {
        const vals = await sample(['w.t', 'w.knob', 'w.obs.t', 'w.bot.x', 'w.bot.v', 'w.bot.last_seq']);
        return { t: vals[0], knob: vals[1], obsT: vals[2], x: vals[3], v: vals[4], seq: vals[5] };
    };
    const s0 = await state();
    check('live VM state samples', Number.isFinite(s0.t) && Number.isFinite(s0.x), JSON.stringify(s0));

    // Real pointer input sets the paper slider as a position. Start an
    // in-browser recorder first; it samples the live VM once per paint.
    // These are measured browser/mock spans, quantized by rAF and including
    // the small gameSample inspection cost. They say nothing about ESP or
    // camera hardware.
    await d.eval(`window.__pbm = (async () => {
        const t0 = performance.now();
        const out = { start: t0, inputAt: 0, knobAt: 0, obsAtKnob: -1, obsAt: 0, actuatorAt: 0, visibleAt: 0, samples: 0 };
        const raf = () => new Promise(r => requestAnimationFrame(r));
        while (performance.now() - t0 < 1600) {
            const vals = await __lit.game.simCall('gameSample', 0, '["w.t","w.knob","w.obs.t","w.bot.x"]');
            const now = performance.now() - t0;
            out.samples++;
            if (!out.knobAt && vals[1] > 0.8) {
                out.knobAt = now;
                out.obsAtKnob = vals[2];
            }
            if (out.knobAt && !out.obsAt && vals[2] > out.obsAtKnob) out.obsAt = now;
            if (!out.actuatorAt && vals[3] > 0.503) {
                out.actuatorAt = now;
                await raf();
                out.visibleAt = performance.now() - t0;
                break;
            }
            await raf();
        }
        return out;
    })()`, false);
    // The rail's active span is game x 168..832 at y 126; click 85% along it.
    const gx = 168 + 0.85 * 664;
    const [sx, sy] = await ev(`__lit.game.g2s(${gx}, 126)`);
    await d.mouse('mouseMoved', sx, sy);
    await d.mouse('mousePressed', sx, sy, { button: 'left', clickCount: 1 });
    await elapse(80, 'the pointer-down frame');
    await d.mouse('mouseReleased', sx, sy, { button: 'left', clickCount: 1 });
    const pipeline = await d.eval(`window.__pbm`, true);
    await elapse(520, 'the loop tracks the moved slider');
    const s1 = await state();
    check('measured input reached control input', pipeline.knobAt > 0 && pipeline.knobAt < 120, `${pipeline.knobAt?.toFixed?.(1)}ms`);
    check('measured input reached detection', pipeline.obsAt > 0 && pipeline.obsAt < 160, `${pipeline.obsAt?.toFixed?.(1)}ms`);
    check('measured input reached actuator state', pipeline.actuatorAt > 0 && pipeline.actuatorAt < 200, `${pipeline.actuatorAt?.toFixed?.(1)}ms`);
    check('measured visible feedback followed', pipeline.visibleAt >= pipeline.actuatorAt && pipeline.visibleAt < 240, `${pipeline.visibleAt?.toFixed?.(1)}ms`);
    check('paper slider moved', s1.knob > s0.knob + 0.2, `${s0.knob} → ${s1.knob}`);
    check('robot followed the position input', s1.x > s0.x + 0.08, `${s0.x} → ${s1.x}`);
    check('commands sequence forward', s1.seq > s0.seq, `${s0.seq} → ${s1.seq}`);

    // Estop is a real keypress and wins even while the input keeps moving.
    await tap('z');
    await keyDown('ArrowLeft');
    await elapse(300, 'input during estop');
    await keyUp('ArrowLeft');
    const se = await state();
    await elapse(180, 'estop settle');
    const se2 = await state();
    check('estop stops motion', se2.v === 0 && Math.abs(se2.x - se.x) < 0.002, `${se.x} → ${se2.x}, v ${se2.v}`);
    await tap('c');

    // Lease release means the same input cannot move the actuator.
    await tap('l');
    const sl0 = await state();
    await hold('ArrowRight', 240);
    await elapse(220, 'leaseless settle');
    const sl1 = await state();
    check('no motion without lease', sl1.knob !== sl0.knob && Math.abs(sl1.x - sl0.x) < 0.002, `x ${sl0.x} → ${sl1.x}, knob ${sl0.knob} → ${sl1.knob}`);
    await tap('l');

    // Camera loss turns observations stale; the control law emits stop.
    await tap('o');
    await elapse(180, 'camera stale timeout');
    const sc0 = await state();
    await hold('ArrowLeft', 220);
    await elapse(160, 'stale-camera settle');
    const sc1 = await state();
    check('stale observations cannot drive motion', Math.abs(sc1.x - sc0.x) < 0.002, `x ${sc0.x} → ${sc1.x}`);
    await tap('o');

    // Measure the browser pump actually observed. This is not an ESP or
    // hardware latency claim: it is the measured local browser/mock loop.
    const pump = await ev(`(async () => {
        const f0 = __lit.game.frames();
        const s0 = await __lit.game.simCall('gameSample', 0, '["w.t","w.bot.last_seq"]');
        const t0 = performance.now();
        await new Promise(r => setTimeout(r, 1000));
        const s1 = await __lit.game.simCall('gameSample', 0, '["w.t","w.bot.last_seq"]');
        return { frames: __lit.game.frames() - f0, ms: performance.now() - t0, t0: s0[0], seq0: s0[1], t1: s1[0], seq1: s1[1] };
    })()`);
    const frameMs = pump.ms / pump.frames;
    const controlHz = (pump.seq1 - pump.seq0) / (pump.t1 - pump.t0);
    check('browser display pump runs', frameMs > 10 && frameMs < 35, `${frameMs.toFixed(2)}ms/host frame (${pump.frames} frames in ${pump.ms.toFixed(0)}ms)`);
    check('control cadence near 50Hz', controlHz > 45 && controlHz < 55, `${controlHz.toFixed(2)}Hz (${pump.seq1 - pump.seq0} steps over ${(pump.t1 - pump.t0).toFixed(2)}s logical)`);
    const end = await state();
    const obsAge = (end.t - end.obsT) * 1000;
    check('detected observation age visible', obsAge >= 35 && obsAge < 120, `${obsAge.toFixed(1)}ms logical age`);

    const shot = await d.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/paperbot-e2e.png', Buffer.from(shot.data, 'base64'));
    const artifact = {
        measured: {
            browserHostFrameMs: frameMs,
            controlHz,
            inputToKnobMs: pipeline.knobAt,
            inputToDetectionMs: pipeline.obsAt,
            inputToActuatorStateMs: pipeline.actuatorAt,
            inputToVisibleFeedbackMs: pipeline.visibleAt,
            pipelineSamples: pipeline.samples,
            pumpFrames: pump.frames,
            pumpWindowMs: pump.ms,
        },
        simTimeline: {
            perceptionDelayMs: 40,
            controlPeriodMs: 20,
            observationAgeMs: obsAge,
        },
        state: end,
        screenshot: '/tmp/paperbot-e2e.png',
        notMeasured: 'ESP32, motor driver, radio, camera hardware',
    };
    writeFileSync('/tmp/paperbot-proof.json', JSON.stringify(artifact, null, 2));
    console.log(`  proof /tmp/paperbot-proof.json; shot /tmp/paperbot-e2e.png; host pump ${frameMs.toFixed(2)}ms/frame, control ${controlHz.toFixed(2)}Hz; logical obs age ${obsAge.toFixed(1)}ms`);
} catch (e) {
    console.log(`  FAIL exception — ${e.message}`);
    if (d.consoleErrors?.length) console.log(`  console: ${d.consoleErrors.slice(0, 5).join(' | ')}`);
    ok = false;
}
await d.close();
await close();
console.log(ok ? 'paperbot browser proof passed' : 'FAILURES');
process.exit(ok ? 0 : 1);
