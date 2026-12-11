// Voice controls end to end, one browser, Chrome's fake mic (a beep
// about once a second). No keeper: the panel's mic check runs the real
// encoder worker and gate without a call, and a made-up hello gives a
// peer tile with its volume slider.
//   · voice activation is the default, and the panel opens on it
//   · the mic check moves the meter; automatic opens on the beeps
//   · a set sensitivity of 0 dB keeps the gate shut, −80 dB opens it,
//     both from the keyboard (End / Home on the slider)
//   · mic volume 0% silences the meter and the gate; 200% reads louder
//   · a peer tile always shows a labelled volume slider; arrows move it,
//     the audio graph follows, Home mutes (🔇)
//   · the choices are settings rows and survive a reload
//
//   node e2e/voicecontrols_try.js     (VOICE_SHOT=<png> for the picture)
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { writeFileSync } from 'node:fs';
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { elapse } from './drive.js';

const { base: BASE, close: closeVite } = await serve();
const d = await Driver.launch({
    args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--autoplay-policy=no-user-gesture-required', '--mute-audio'],
});
const ev = (e) => d.eval(e, true);
let ok = true;
const check = (name, cond, detail = '') => {
    console.log(`  ${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
    if (!cond) ok = false;
};
const lvl = () => ev(`__lit.net().micLevel()`);
/// Meter readings over `ms`: the loudest level and whether the gate opened.
async function watch(ms) {
    let max = -Infinity;
    let open = false;
    let clip = 0;
    let n = 0;
    const end = Date.now() + ms;
    while (Date.now() < end) {
        const l = await lvl();
        if (l) {
            max = Math.max(max, l.db);
            open ||= l.open;
            clip += l.clip;
            n++;
        }
        await elapse(50, 'meter tick');
    }
    return { max, open, clip, n };
}
const focus = (sel) => ev(`(document.querySelector(${JSON.stringify(sel)})?.focus(), document.activeElement?.matches(${JSON.stringify(sel)}))`);
const ls = (k) => ev(`localStorage.getItem(${JSON.stringify(k)})`);

try {
    await d.boot(BASE);

    // r[verify app.voice.default]
    check('voice activation is the default mode', (await ev(`__lit.net().media().voiceMode`)) === 'vad');
    await ev(`__lit.net().voicePanel(true)`);
    await d.waitForEl('.voiceset', { visible: true });
    // r[verify app.voice.panel]
    const panel = await ev(`(() => {
        const p = document.querySelector('.voiceset');
        const checked = p.querySelector('input[name="voice-mode"]:checked');
        return { label: p.getAttribute('aria-label'), mode: checked?.value, focused: document.activeElement === checked,
                 sensDisabled: p.querySelector('#voice-sens').disabled, gainLabel: p.querySelector('label[for="voice-gain"]')?.textContent.trim() };
    })()`);
    check('the panel is a labelled dialog that opens on voice activation, focused', panel.label === 'Voice settings' && panel.mode === 'vad' && panel.focused, JSON.stringify(panel));
    check('automatic sensitivity by default (the slider waits)', panel.sensDisabled && panel.gainLabel === 'Mic volume', JSON.stringify(panel));

    // r[verify app.voice.mic-check]
    await d.clickEl('.vstest');
    await d.waitFor(`__lit.net().micLevel()?.testing && __lit.net().micLevel().db > -100`, { timeout: 20000, label: 'mic check meter' });
    const auto = await watch(2500);
    check('the mic check moves the meter', auto.n > 10 && auto.max > -70, JSON.stringify(auto));
    check('automatic opens on the fake mic', auto.open, JSON.stringify(auto));
    const fill = await ev(`parseFloat(document.querySelector('.vsfill').style.width)`);
    check('the meter bar draws the level', fill > 0, `width ${fill}%`);

    // r[verify app.voice.sensitivity] From the keyboard: Space on the
    // checkbox leaves automatic, End puts the line at 0 dB.
    await focus('.vscheck input');
    await d.key(' ');
    check('Space on Automatic turns it off', (await ev(`__lit.net().media().voiceAuto`)) === false);
    check('the slider takes focus', await focus('#voice-sens'));
    await d.key('End');
    await elapse(800, 'threshold reaches the worker, the hold drains');
    check('End sets the line at 0 dB', (await ev(`__lit.net().media().voiceThreshold`)) === 0);
    const shut = await watch(2000);
    check('a 0 dB line keeps the gate shut', !shut.open && shut.max > -70, JSON.stringify(shut));
    await d.key('Home');
    await elapse(800, 'threshold reaches the worker, the hold drains');
    const opens = await watch(2500);
    check('a −80 dB line opens on the beeps', opens.open, JSON.stringify(opens));
    check('the slider names its value for a screen reader', (await ev(`document.querySelector('#voice-sens').getAttribute('aria-valuetext')`)) === '-80 dB');

    // r[verify app.voice.mic-gain] Mic volume before the gate and meter.
    check('the mic volume slider takes focus', await focus('#voice-gain'));
    await d.key('Home');
    await elapse(800, 'gain reaches the worker, the hold drains');
    const silent = await watch(1500);
    check('mic volume 0% silences the meter and the gate', silent.max <= -90 && !silent.open, JSON.stringify(silent));
    // 50% is ten steps up from 0: about 6 dB under 100%.
    for (let i = 0; i < 10; i++) await d.key('ArrowRight');
    await elapse(800, 'gain reaches the worker, the hold drains');
    const half = await watch(2500);
    check('mic volume 50% reads quieter than 100%', half.max < auto.max - 3, `${half.max} vs ${auto.max}`);
    await d.key('End');
    await elapse(800, 'gain reaches the worker, the hold drains');
    const loud = await watch(2500);
    // The fake beep can sit near full scale, where 200% clips instead.
    check('mic volume 200% reads louder than 100%, or clips', loud.max > auto.max + 1 || loud.clip > 0, `${loud.max} vs ${auto.max}, clip ${loud.clip}`);
    check('the gain readout says 200%', (await ev(`document.querySelector('.voiceset output[for="voice-gain"]').textContent`)) === '200%');
    for (let i = 0; i < 20; i++) await d.key('ArrowLeft');
    check('arrows step the mic volume back to 100%', (await ev(`__lit.net().media().micGain`)) === 1);

    // r[verify app.voice.peer-volume] A peer's tile, its slider visible.
    const key = await ev(`__lit.net().fakeVoicePeer('ana')`);
    await d.waitForEl('.calltile .callvol', { visible: true });
    const tile = await ev(`(() => {
        const s = document.querySelector('.calltile .callvol');
        const r = s.getBoundingClientRect();
        const cs = getComputedStyle(s);
        const b = document.querySelector('.callvolrow .calltgl').getBoundingClientRect();
        return { label: s.getAttribute('aria-label'), h: r.height, opacity: cs.opacity, btn: [b.width, b.height], value: s.value };
    })()`);
    check('the peer volume slider is visible and labelled', tile.label === "ana's volume" && tile.opacity === '1' && tile.value === '100', JSON.stringify(tile));
    // r[verify app.voice.targets]
    check('slider and mute button are 24 px targets', tile.h >= 24 && tile.btn[0] >= 24 && tile.btn[1] >= 24, JSON.stringify(tile));
    check('the panel lists the peer too', await ev(`!!document.querySelector('.voiceset label[for="voice-vol-${key}"]')`));
    check('the tile slider takes focus', await focus('.calltile .callvol'));
    for (let i = 0; i < 4; i++) await d.key('ArrowRight');
    await elapse(300, 'gain glides');
    const v = await ev(`__lit.net().volume(${JSON.stringify(key)})`);
    check('ArrowRight raises their volume, the audio graph follows', Math.abs(v.set - 1.2) < 1e-6 && Math.abs(v.graph - 1.2) < 0.02, JSON.stringify(v));
    await d.key('Home');
    await elapse(200, 'mute');
    check('Home mutes them; the mute button says so', (await ev(`document.querySelector('.callvolrow .calltgl').textContent`)) === '🔇');
    await d.key('End');
    check('End takes them to 200%', (await ev(`__lit.net().volume(${JSON.stringify(key)}).set`)) === 2);
    for (let i = 0; i < 20; i++) await d.key('ArrowLeft');

    if (process.env.VOICE_SHOT !== '0') {
        // Back to a sensible manual line for the picture.
        await ev(`__lit.net().sensitivity(-46)`);
        await ev(`document.activeElement?.blur()`);
        await d.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });
        await elapse(600, 'relayout');
        // Catch a beep, so the picture shows the meter over the line.
        await d.waitFor(`(__lit.net().micLevel()?.db ?? -100) > -40`, { timeout: 5000, label: 'a beep', interval: 10 });
        const out = process.env.VOICE_SHOT || join(tmpdir(), 'voicecontrols.png');
        const png = await d.send('Page.captureScreenshot', { format: 'png' });
        writeFileSync(out, Buffer.from(png.data, 'base64'));
        console.log(`  shot: ${out}`);
    }
    // r[verify app.voice.targets] The panel fits a phone and every control is a 24 px target.
    await d.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 640, deviceScaleFactor: 1, mobile: true });
    await elapse(400, 'relayout');
    const phone = await ev(`(() => {
        const p = document.querySelector('.voiceset').getBoundingClientRect();
        const small = [...document.querySelectorAll('.voiceset input, .voiceset button')]
            .map((el) => [el.id || el.className || el.type, el.getBoundingClientRect()])
            .filter(([, r]) => r.width > 0 && (r.height < 18 || (r.height < 24 && !(r.width >= 18))));
        return { left: p.left, right: p.right, top: p.top, bottom: p.bottom, vw: innerWidth, vh: innerHeight, small: small.map(([n]) => n) };
    })()`);
    check('the panel fits a phone screen', phone.left >= 0 && phone.right <= phone.vw && phone.top >= 0 && phone.bottom <= phone.vh, JSON.stringify(phone));
    check('no control in the panel is under 24 px', phone.small.length === 0, JSON.stringify(phone.small));
    await d.send('Emulation.clearDeviceMetricsOverride');

    // r[verify app.voice.persist]
    const stored = { auto: await ls('nina:voice-auto'), thr: await ls('nina:voice-threshold'), gain: await ls('nina:mic-gain'), vols: JSON.parse((await ls('nina:voice-volumes')) ?? '{}') };
    check('the choices are stored as settings rows', stored.auto === '0' && stored.thr === '-46' && stored.gain === '1' && stored.vols.ana === 1, JSON.stringify(stored));

    // Esc closes the panel and stops the mic check.
    await focus('#voice-gain');
    await d.key('Escape');
    await d.waitForGone('.voiceset');
    check('Esc closes the panel and ends the mic check', (await ev(`__lit.net().micLevel()`)) === null);

    await d.boot(BASE);
    const back = await ev(`__lit.net().media()`);
    check('a reload keeps the sensitivity and mode', back.voiceAuto === false && back.voiceThreshold === -46 && back.voiceMode === 'vad', JSON.stringify(back));
} catch (e) {
    console.log(`  FAIL ${e instanceof Error ? e.stack : e}`);
    ok = false;
} finally {
    await d.close();
    await closeVite();
}
console.log(ok ? 'voicecontrols: all ok' : 'voicecontrols: FAILED');
process.exit(ok ? 0 : 1);
