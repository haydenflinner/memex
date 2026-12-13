// Build the site's videos from the Nina promo renders of 7 November 2026.
//
//   node scripts/video.mjs [caption] [demo] [text] [loops] [json] [--promo DIR] [--work DIR] [--out DIR]
//
// --out writes the films, posters and text somewhere other than
// public/video, to check that a rebuild matches the committed files.
//
// With no step named, it runs all five in order:
//
//   caption  render the corrected first caption of the two-browser clip
//            as transparent PNGs. This step runs headless Chrome, so run
//            it under the build lock: ../tools/build-lock node scripts/video.mjs caption
//   demo     cut the demo film from four promo clips, then write the MP4,
//            the WebM and the poster
//   text     write the demo's WebVTT captions and its transcript
//   loops    cut three short muted loops from the raw takes and one clip
//   json     measure every file and write src/data/videos.json
//
// The sources are outside this repo: ~/code/nina-promo (Remotion
// compositions over real captures of the app). `out/` holds the rendered
// clips and `public/clips/` the raw takes. The cut, the crops and every
// word a video carries are in this file, so a rebuild gives the same
// files. ffmpeg runs at nice 10. FFMPEG and FFPROBE override the binaries.
//
// What this cut changes in the promo, and why:
//   - It keeps four clips that match the app today and the ledger:
//     scrub, units, values and the two-browser clip.
//   - It drops the groovebox clip (the step grid is now a `sequencer`
//     card, drawn differently) and the code-drag clip (its title, its
//     caption and the demo code say "still works", and the ledger row
//     `code-drags` says "still type-check").
//   - The first caption of the two-browser clip said "Two laptops". The
//     capture ran two browser windows on one computer, so the cut lays
//     "Two browsers" over those frames, in the clip's own type.
//   - It has no sound. The promo's music bed plays drum samples from
//     TidalCycles Dirt-Samples, and that repository states no licence.
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const argv = process.argv.slice(2);
const opt = (name, dflt) => {
    const i = argv.indexOf(name);
    return i >= 0 ? argv[i + 1] : dflt;
};
const steps = argv.filter((a, i) => !a.startsWith('--') && !(i > 0 && argv[i - 1].startsWith('--')));
const run = (s) => steps.length === 0 || steps.includes(s);

const PROMO = opt('--promo', path.join(os.homedir(), 'code/nina-promo'));
const WORK = opt('--work', path.join(os.tmpdir(), 'hb-video'));
const OUT = opt('--out', path.join(root, 'public/video'));
const JSON_OUT = path.join(root, 'src/data/videos.json');
const FFMPEG = process.env.FFMPEG ?? '/opt/local/bin/ffmpeg';
const FFPROBE = process.env.FFPROBE ?? '/opt/local/bin/ffprobe';
const FPS = 30;
const rendered = (name) => path.join(PROMO, 'out', name);
const take = (name) => path.join(PROMO, 'public/clips', name);
fs.mkdirSync(WORK, { recursive: true });
fs.mkdirSync(OUT, { recursive: true });

function ffmpeg(args) {
    const r = spawnSync('nice', ['-n', '10', FFMPEG, '-hide_banner', '-loglevel', 'error', '-y', ...args], { stdio: 'inherit' });
    if (r.status !== 0) throw new Error(`ffmpeg failed: ${args.join(' ').slice(0, 300)}`);
}
const probe = (file, entries) =>
    execFileSync(FFPROBE, ['-v', 'error', '-show_entries', entries, '-of', 'json', file], { encoding: 'utf8' });

// ---------------------------------------------------------------------------
// The clips, as nina-promo/src/clips.ts and FeatureClip.tsx define them.
// A clip shows its title card for 1.7 s; its video time is
// vt = (t - 0.935) * speed, and a line shows while at <= vt < at + dur.

const LEAD = 1.7 * 0.55;
const CLIPS = {
    scrub: {
        file: 'clip-scrub.mp4', frames: 499, speed: 1,
        kicker: 'change the past', title: 'Drag a number. Replay the game you already played.',
        shows: 'Left: the code of the pong page. Right: a pong game that replays a recorded session. Below the code: the tape of that session.',
        lines: [
            { at: 0.4, dur: 2.6, text: 'This game of pong was recorded. Now it is replaying.' },
            { at: 3.2, dur: 5.6, text: 'Drag PADDLE_H and the same game re-runs with new paddles.', shows: 'A pointer drags the paddle height in the line const PADDLE_(W, H). The paddles in the replaying game grow and shrink.' },
            { at: 9, text: 'Same inputs, new rules, a different score.' },
        ],
    },
    units: {
        file: 'clip-units.mp4', frames: 725, speed: 1.15,
        kicker: 'correct the first time', title: 'Wrong code turns red before it runs.',
        // The kicker is burned into the picture and says more than the ledger
        // backs, so the captions leave it out and the transcript says why.
        kickerNote: 'A small heading above it reads "correct the first time". That says more than the film shows: the checker marks unit and type errors while you type, before the code runs.',
        shows: 'A code card on a blank page. Someone types into it.',
        lines: [
            { at: 0.3, dur: 3.2, text: 'Numbers carry units: 25kW is power, 8h is time.' },
            { at: 3.6, dur: 5.5, text: 'Add power to time and the line goes red while you type.', shows: 'The line let bill = pv + hours turns red. Its message reads: cannot add power (W) and time (s).' },
            { at: 9.3, dur: 3.6, text: 'Multiply instead: kW × h × usd/kWh comes out in dollars.' },
            { at: 13, dur: 4.6, text: 'check lines are the tests. They run as you work.', shows: 'The line check bill == 28usd gets a green tick.' },
            { at: 17.8, dur: 4.6, text: 'Rows and columns are different types…' },
            { at: 22.5, text: '…so a swapped call is caught before it ever runs.', shows: 'The call cell(g, Col { … }, Row { … }) turns red: mismatched types, expected Row but found Col.' },
        ],
    },
    cards: {
        file: 'clip-cards.mp4', frames: 379, speed: 1,
        kicker: 'see your data', title: 'Values draw themselves.',
        shows: 'Code that deals playing cards. Beside it, each value is drawn: a fanned hand, three blank cards, one card face down.',
        lines: [
            { at: 0.2, dur: 2.6, text: 'A value draws itself beside its let.' },
            { at: 2.9, dur: 6, text: 'Deal 7, then 10. The hand you see is the real value, live.', shows: 'A pointer drags the number in deal(deck(), 7). The drawn hand grows to ten cards.' },
            { at: 9, text: 'Structs and lists draw too, as boxes and arrows.' },
        ],
    },
    mp: {
        file: 'clip-mp.mp4', frames: 716, speed: 1.2,
        kicker: 'with your friends', title: 'Send a link. Edit the same game, live.',
        shows: 'Two browser windows on one pong page. Left, labelled Bob, editing: the code, with a permission prompt that the capture left open. Right, labelled Alice, playing: the game.',
        lines: [
            // The burned-in caption says "Two laptops"; the caption step lays this over it.
            { at: 0.3, dur: 1.8, text: 'Two browsers, one page. Bob is editing. Alice is playing.' },
            { at: 2.1, dur: 6.6, text: 'Bob drags the paddle size. The edit lands in Alice’s copy of the page.', shows: 'In the left window a pointer drags the paddle height. In the right window the game keeps its old paddles until it restarts.' },
            { at: 8.8, dur: 6.4, text: 'Alice restarts, and plays with Bob’s paddles.' },
            { at: 15.5, text: 'Then he makes the ball bigger. No files, no merge, no save button.', shows: 'The ball in the right window gets bigger after the next restart.' },
        ],
    },
};

// The demo: the teaser's intro, four clips, the teaser's outro.
// A clip is cut 12 frames before its end, where it starts to fade to
// black, and the next clip fades in over 15 frames, as the teaser does.
// Teaser frame 2408 is the frame after clip-mp frame 700, so the outro
// follows with a plain cut.
const XF = 15;
const INTRO_FRAMES = 81;
const OUTRO = { from: 2408, frames: 150 };
const ORDER = ['scrub', 'units', 'cards', 'mp'];

function demoTimeline() {
    const segs = [{ kind: 'intro', frames: INTRO_FRAMES, start: 0 }];
    let end = INTRO_FRAMES;
    for (const id of ORDER) {
        const c = CLIPS[id];
        const frames = id === 'mp' ? 701 : c.frames - 12;
        const start = end - XF;
        segs.push({ kind: 'clip', id, frames, start });
        end = start + frames;
    }
    segs.push({ kind: 'outro', frames: OUTRO.frames, start: end });
    end += OUTRO.frames;
    return { segs, frames: end };
}

/// The cues, in demo seconds: what the picture says, in order.
function demoCues() {
    const { segs } = demoTimeline();
    const cues = [];
    const add = (from, to, text, shows) => cues.push({ from, to, text, shows });
    for (const s of segs) {
        const t0 = s.start / FPS;
        if (s.kind === 'intro') add(0.2, (INTRO_FRAMES - XF) / FPS + 0.1, 'nina\nThe program is a page.\nlive · multiplayer · literate');
        if (s.kind === 'outro')
            add(t0 + 0.1, t0 + s.frames / FPS - 0.1, 'Send a link.\nYour friends are on the same page, live.\napp.vannevar.tech\nRuns in your browser. Nothing to install. No save button.');
        if (s.kind !== 'clip') continue;
        const c = CLIPS[s.id];
        const segEnd = s.id === 'mp' ? s.frames / FPS + 0.1 : (s.frames - XF) / FPS + 0.1;
        if (c.kickerNote) add(t0 + 0.1, t0 + 1.4, c.title, `${c.kickerNote} ${c.shows}`);
        else add(t0 + 0.1, t0 + 1.4, `${c.kicker}\n${c.title}`, c.shows);
        for (const l of c.lines) {
            const from = Math.max(1.4, LEAD + l.at / c.speed);
            const to = l.dur == null ? segEnd : Math.min(segEnd, LEAD + (l.at + l.dur) / c.speed);
            add(t0 + from, t0 + to, l.text, l.shows);
        }
    }
    return cues;
}

const stamp = (t, sep = '.') => {
    const ms = Math.round(t * 1000);
    const h = Math.floor(ms / 3600000), m = Math.floor((ms % 3600000) / 60000), s = Math.floor((ms % 60000) / 1000);
    return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}${sep}${String(ms % 1000).padStart(3, '0')}`;
};
const clock = (t) => `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, '0')}`;

function writeVtt(file) {
    const lines = [
        'WEBVTT',
        '',
        'NOTE',
        'The same lines are burned into the picture. The cue times come from the',
        'Remotion clip specs (nina-promo/src/clips.ts) at 30 frames a second.',
        '',
    ];
    demoCues().forEach((c, i) => lines.push(String(i + 1), `${stamp(c.from)} --> ${stamp(c.to)}`, c.text, ''));
    fs.writeFileSync(file, lines.join('\n'));
}

function writeTranscript(file, seconds) {
    const out = [
        `Nina, filmed from the app (${Math.round(seconds)} seconds, no sound)`,
        '',
        'We made this film on 7 November 2026 from screen captures of the Nina app in headless Chrome.',
        'We cut it again on 3 December 2026 for vannevar.tech.',
        'Each timed line below is a caption in the picture. A line in brackets says what the picture shows.',
        '',
    ];
    for (const c of demoCues()) {
        out.push(`${clock(c.from).padStart(5)}  ${c.text.split('\n').join(' / ')}`);
        if (c.shows) out.push(`       [${c.shows}]`);
    }
    out.push(
        '',
        'How we filmed it: a script drove the app and recorded the screen. The drags and the typing are pointer and key input from that script.',
        "The script also played both pong games, pressed the run checks button once, and restarted Alice's game.",
        'Bob and Alice are two browser windows on one computer. A keeper and a relay (the servers that sync pages) ran on the same computer.',
    );
    fs.writeFileSync(file, out.join('\n') + '\n');
}

// ---------------------------------------------------------------------------
// caption: the corrected first line of clip-mp, drawn with the CSS of
// FeatureClip.tsx in the clip's own font, as transparent 1920x1080 PNGs.
// Frame 40 is half under the lifting title card, frames 40 to 43 fade
// in, and frames 44 to 80 hold the settled caption.

const MP_OLD = 'Two laptops, one page. Bob is editing. Alice is playing.';
const MP_NEW = CLIPS.mp.lines[0].text;
const CAP_DIR = path.join(WORK, 'caption');
const CAP_FRAMES = [40, 41, 42, 43];

const bezier = (x1, y1, x2, y2) => (x) => {
    const X = (s) => 3 * (1 - s) ** 2 * s * x1 + 3 * (1 - s) * s * s * x2 + s ** 3;
    const Y = (s) => 3 * (1 - s) ** 2 * s * y1 + 3 * (1 - s) * s * s * y2 + s ** 3;
    let lo = 0, hi = 1;
    for (let i = 0; i < 60; i++) {
        const m = (lo + hi) / 2;
        if (X(m) < x) lo = m;
        else hi = m;
    }
    return Y((lo + hi) / 2);
};

async function caption() {
    const { Driver } = await import(path.join(root, '../host/web/e2e/drive.js'));
    fs.mkdirSync(CAP_DIR, { recursive: true });
    const ease = bezier(0.45, 0, 0.2, 1);
    const c01 = (v) => Math.max(0, Math.min(1, v));
    const lineK = (f) => ease(c01(((f / FPS - LEAD) * CLIPS.mp.speed - CLIPS.mp.lines[0].at) / 0.35));
    const lift = (f) => ease(c01((f / FPS - 1.25) / 0.45));
    const font = 'file://' + path.join(PROMO, 'public/fonts/fraunces/Fraunces-VF.ttf');
    const html = `<!doctype html><meta charset="utf-8"><style>
@font-face { font-family: Fraunces; src: url('${font}'); font-weight: 100 900; font-style: normal; }
html, body { margin: 0; width: 1920px; height: 1080px; overflow: hidden; background: transparent; }
#wrap { position: absolute; left: 0; right: 0; bottom: 53.125px; display: flex; justify-content: center; }
#box { max-width: 1500px; padding: 16px 36px 20px; border-radius: 20px; background: rgba(255,253,248,.96);
  border: 3px solid #e2554a; box-shadow: 0 18px 50px rgba(0,0,0,.18); color: #1c1b18;
  font-family: Fraunces, Georgia, serif; font-size: 46px; line-height: 1.15; text-align: center; font-weight: 500; }
#box.patch { background: rgb(255,253,247); box-shadow: none; color: rgba(28,27,24,var(--a)); border-color: rgba(226,85,74,var(--a)); }
</style><div id="clip"><div id="wrap"><div id="box"></div></div></div><script>
window.setState = ({ text, a = 1, dy = 0, clipTop = 0, patch = false }) => {
  const box = document.getElementById('box'); box.textContent = text; box.className = patch ? 'patch' : '';
  box.style.setProperty('--a', String(a));
  // a patch box stays opaque so no trace of the old line shows; its text and border fade
  const wrap = document.getElementById('wrap'); wrap.style.opacity = patch ? '1' : String(a); wrap.style.transform = 'translateY(' + dy + 'px)';
  document.getElementById('clip').style.cssText = 'position:absolute;inset:0;clip-path:inset(' + clipTop + 'px 0 0 0)';
  return document.fonts.ready.then(() => document.fonts.check('500 46px Fraunces'));
};</script>`;
    const page = path.join(CAP_DIR, 'caption.html');
    fs.writeFileSync(page, html);
    // the patch box is opaque and has no shadow: it covers the old box, and the old shadow stays
    const states = [
        { name: 'old-final', text: MP_OLD },
        { name: 'new-final', text: MP_NEW, patch: true },
        ...CAP_FRAMES.map((f) => ({ name: `new-f${f}`, text: MP_NEW, patch: true, a: lineK(f), dy: (1 - lineK(f)) * 24, clipTop: Math.max(0, 1080 * (1 - lift(f))) })),
    ];
    const d = await Driver.launch({ headless: true });
    try {
        await d.send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false });
        await d.send('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } });
        await d.navigate('file://' + page);
        await d.waitFor(`typeof window.setState === 'function'`);
        for (const s of states) {
            if (!(await d.eval(`setState(${JSON.stringify(s)})`, true))) throw new Error('Fraunces did not load');
            await new Promise((r) => setTimeout(r, 150));
            const shot = await d.send('Page.captureScreenshot', { format: 'png' });
            fs.writeFileSync(path.join(CAP_DIR, `${s.name}.png`), Buffer.from(shot.data, 'base64'));
        }
    } finally {
        await d.close();
    }
    // the old line drawn this way must match the burned-in one, or the patch would show
    const frame = path.join(CAP_DIR, 'mp-f60.png');
    ffmpeg(['-i', rendered(CLIPS.mp.file), '-vf', `select='eq(n,60)'`, '-vsync', '0', '-frames:v', '1', frame]);
    const r = spawnSync(FFMPEG, ['-hide_banner', '-i', frame, '-i', path.join(CAP_DIR, 'old-final.png'), '-filter_complex',
        '[0][1]overlay=format=auto[o];[o][0]blend=all_mode=difference,crop=1920:200:0:880,format=gray,signalstats,metadata=print:key=lavfi.signalstats.YAVG', '-f', 'null', '-'], { encoding: 'utf8' });
    const avg = Number(/YAVG=([\d.]+)/.exec(r.stderr)?.[1] ?? NaN);
    console.log(`caption: PNGs in ${CAP_DIR}; old line against frame 60, mean difference ${avg.toFixed(2)} of 255`);
    if (!(avg < 8)) throw new Error('the drawn caption does not match the burned-in one');
}

// ---------------------------------------------------------------------------
// demo

// poster: the master frame and the WebP quality of each committed poster
const DEMO = { w: 1280, h: 720, crf264: 23, crf9: 36, poster: { frame: 334, quality: 82 } };

function demo() {
    const { segs, frames } = demoTimeline();
    for (const n of ['new-final', ...CAP_FRAMES.map((f) => `new-f${f}`)])
        if (!fs.existsSync(path.join(CAP_DIR, `${n}.png`))) throw new Error(`run the caption step first: ${n}.png is missing`);
    // two decoder threads for each input: five 1080p decoders with the default
    // count reach 1.6 GB, which earlyoom kills. The decoded frames do not change.
    const inputs = ['Teaser.mp4', ...ORDER.map((id) => CLIPS[id].file)].flatMap((f) => ['-threads', '2', '-i', rendered(f)]);
    for (const n of [...CAP_FRAMES.map((f) => `new-f${f}`), 'new-final']) inputs.push('-loop', '1', '-framerate', String(FPS), '-t', '30', '-i', path.join(CAP_DIR, `${n}.png`));
    const fit = `scale=${DEMO.w}:${DEMO.h}:flags=lanczos,fps=${FPS},format=yuv420p,setsar=1`;
    const g = [`[0:v]split=2[tA][tB]`];
    // Each fade is its own piece: the tail of one segment blended with the
    // head of the next. (ffmpeg 4.4's xfade leaves a gap that the MP4
    // muxer fills with a repeated frame.)
    const pieces = [];
    segs.forEach((s, i) => {
        let src, from = 0;
        if (s.kind === 'intro') src = '[tA]';
        else if (s.kind === 'outro') { src = '[tB]'; from = OUTRO.from; }
        else {
            src = `[${ORDER.indexOf(s.id) + 1}:v]`;
            if (s.id === 'mp') {
                // lay the corrected caption over frames 40 to 80 of clip-mp
                const caps = [...CAP_FRAMES.map((f) => `eq(n,${f})`), 'between(n,44,80)'];
                caps.forEach((en, k) => {
                    g.push(`${src}[${5 + k}:v]overlay=format=auto:enable='${en}'[mp${k}]`);
                    src = `[mp${k}]`;
                });
            }
        }
        const fadeIn = i > 0 && s.kind !== 'outro';
        const fadeOut = i < segs.length - 1 && segs[i + 1].kind !== 'outro';
        const outs = [fadeIn && `[h${i}]`, `[b${i}]`, fadeOut && `[t${i}]`].filter(Boolean);
        g.push(`${src}trim=start_frame=${from}:end_frame=${from + s.frames},setpts=PTS-STARTPTS,${fit},split=${outs.length}${outs.map((o) => o.replace(']', 'x]')).join('')}`);
        const cut = (o, a, b) => g.push(`${o.replace(']', 'x]')}trim=start_frame=${a}:end_frame=${b},setpts=PTS-STARTPTS${o}`);
        if (fadeIn) cut(`[h${i}]`, 0, XF);
        cut(`[b${i}]`, fadeIn ? XF : 0, s.frames - (fadeOut ? XF : 0));
        if (fadeOut) cut(`[t${i}]`, s.frames - XF, s.frames);
        if (fadeIn) {
            g.push(`[t${i - 1}][h${i}]blend=all_expr='A*(1-(N+1)/${XF + 1})+B*((N+1)/${XF + 1})'[m${i}]`);
            pieces.push(`[m${i}]`);
        }
        pieces.push(`[b${i}]`);
    });
    g.push(`${pieces.join('')}concat=n=${pieces.length}:v=1:a=0[out]`);
    const master = path.join(WORK, 'demo-master.mp4');
    ffmpeg([...inputs, '-filter_complex', g.join(';'), '-map', '[out]', '-an', '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '8', master]);
    const n = Number(JSON.parse(probe(master, 'stream=nb_frames')).streams[0].nb_frames);
    if (n !== frames) throw new Error(`demo master has ${n} frames, the timeline says ${frames}`);
    encode(master, 'demo', DEMO);
    // the poster: the scrub clip under its second caption, when the dragged paddles are long
    poster(master, 'demo', DEMO.poster);
    console.log(`demo: ${frames} frames, ${(frames / FPS).toFixed(2)} s`);
}

function encode(master, slug, { crf264, crf9 }) {
    const mp4 = path.join(OUT, `${slug}.mp4`), webm = path.join(OUT, `${slug}.webm`);
    ffmpeg(['-i', master, '-an', '-c:v', 'libx264', '-preset', 'slow', '-tune', 'animation', '-crf', String(crf264), '-profile:v', 'high', '-level:v', '4.0',
        '-pix_fmt', 'yuv420p', '-g', String(2 * FPS), '-movflags', '+faststart', mp4]);
    const log = path.join(WORK, `${slug}-vp9`);
    const vp9 = ['-an', '-c:v', 'libvpx-vp9', '-b:v', '0', '-crf', String(crf9), '-row-mt', '1', '-tile-columns', '1', '-deadline', 'good', '-pix_fmt', 'yuv420p', '-g', String(4 * FPS), '-passlogfile', log];
    ffmpeg(['-i', master, ...vp9, '-pass', '1', '-cpu-used', '4', '-f', 'webm', '/dev/null']);
    ffmpeg(['-i', master, ...vp9, '-pass', '2', '-cpu-used', '2', webm]);
}

function poster(master, slug, { frame, quality }) {
    ffmpeg(['-i', master, '-vf', `select='eq(n,${frame})'`, '-vsync', '0', '-frames:v', '1', '-c:v', 'libwebp', '-quality', String(quality), '-compression_level', '6', path.join(OUT, `${slug}.webp`)]);
}

// ---------------------------------------------------------------------------
// loops: muted, 960 wide. Each ends by fading into its own first frames,
// so the loop has no jump.

const LOOPS = [
    {
        // the rendered clip's panels (code, game, tape), without its chip and caption
        // poster: 224 px in the code, long paddles in the game
        slug: 'scrub', src: () => rendered('clip-scrub.mp4'), from: 1.75, to: 13.0, crop: [1880, 724, 20, 110], crf264: 24, crf9: 38, poster: { frame: 200, quality: 80 },
    },
    {
        // the raw take: power plus time turns red, the fix, a check that passes
        // poster: the red line at the peak of its pulse
        slug: 'units', src: () => take('units.mp4'), from: 1.0, to: 16.9, crop: [1066, 411, 100, 120], crf264: 24, crf9: 38, poster: { frame: 111, quality: 86 },
    },
    {
        // the raw take: the hand of cards redraws as its number is dragged
        // poster: the hand at ten cards
        slug: 'values', src: () => take('cards.mp4'), from: 1.2, to: 14.4, crop: [1564, 880, 60, 100], crf264: 24, crf9: 38, poster: { frame: 240, quality: 82 },
    },
];

function loops() {
    for (const L of LOOPS) {
        const [cw, ch, cx, cy] = L.crop;
        const h = Math.round((960 * ch) / cw / 2) * 2;
        const f0 = Math.round(L.from * FPS), frames = Math.round((L.to - L.from) * FPS);
        // body, then the last 15 frames blended into the first 15
        const g = [
            `[0:v]trim=start_frame=${f0}:end_frame=${f0 + frames},setpts=PTS-STARTPTS,crop=${cw}:${ch}:${cx}:${cy},scale=960:${h}:flags=lanczos,fps=${FPS},format=yuv420p,setsar=1,split=3[a][b][c]`,
            `[a]trim=start_frame=${XF}:end_frame=${frames - XF},setpts=PTS-STARTPTS[body]`,
            `[b]trim=start_frame=${frames - XF}:end_frame=${frames},setpts=PTS-STARTPTS[tail]`,
            `[c]trim=start_frame=0:end_frame=${XF},setpts=PTS-STARTPTS[head]`,
            `[tail][head]blend=all_expr='A*(1-(N+1)/${XF + 1})+B*((N+1)/${XF + 1})'[mix]`,
            `[body][mix]concat=n=2:v=1:a=0[out]`,
        ];
        const master = path.join(WORK, `${L.slug}-master.mp4`);
        ffmpeg(['-i', L.src(), '-filter_complex', g.join(';'), '-map', '[out]', '-an', '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '8', master]);
        const n = Number(JSON.parse(probe(master, 'stream=nb_frames')).streams[0].nb_frames);
        if (n !== frames - XF) throw new Error(`loop ${L.slug} has ${n} frames, want ${frames - XF}`);
        encode(master, L.slug, L);
        poster(master, L.slug, L.poster);
        console.log(`loop ${L.slug}: 960x${h}, ${((frames - XF) / FPS).toFixed(2)} s`);
    }
}

// ---------------------------------------------------------------------------
// json: what the site needs to place each video. Words for people are
// here; the claims behind them are the ledger rows named in `keys`.

const META = {
    demo: {
        role: 'demo',
        title: 'Nina, filmed from the app',
        alt: 'A screen recording of the Nina app, with captions in the picture. A recorded pong game replays while someone drags a number in its code, and the paddles change size. A unit error turns a line of code red. A drawn hand of playing cards grows when its number changes. Two browser windows share one pong page, and an edit in one window reaches the game in the other.',
        source: '~/code/nina-promo/out/: clip-scrub.mp4, clip-units.mp4, clip-cards.mp4, clip-mp.mp4, and the intro and outro of Teaser.mp4',
        made: '2026-11-07',
        keys: ['scrub', 'replay', 'live', 'units', 'checks', 'diagrams', 'netplay', 'share-roles'],
        captions: '/video/demo.vtt',
        transcript: '/video/demo.txt',
        notes: 'Cut on 2026-12-03 from promo clips that Remotion rendered on 2026-11-07 over real captures of the app. There is no sound track. The captions are in the picture, so add demo.vtt without the default attribute. demo.txt is the text alternative for the page. The first caption of the two-browser clip said "Two laptops". The capture ran two browser windows on one computer, so this cut shows "Two browsers" in the same type. A script played both pong games, restarted Alice\'s game and pressed run checks once. The drags and the typing are pointer and key input that the capture script sent. Bob\'s window shows a permission prompt that the capture left open. This cut leaves out the teaser\'s groovebox and code-drag clips. The groovebox grid looks different today, and the code-drag text says "still works" where the ledger row says "still type-check". The units title card has a small heading, "correct the first time", burned into the picture. It says more than the ledger backs, so the captions leave it out and the transcript says why.',
    },
    scrub: {
        role: 'loop',
        title: 'Drag a number while the game replays',
        alt: 'The code of a pong game beside the game. A pointer drags the paddle height in the code while a recorded game replays, and the paddles grow and shrink.',
        source: '~/code/nina-promo/out/clip-scrub.mp4 (the panels, without the chip and the caption)',
        made: '2026-11-07',
        keys: ['scrub', 'replay'],
        notes: 'Muted loop. The last half second fades into the first, so it loops without a jump. A script played the recorded game.',
    },
    units: {
        role: 'loop',
        title: 'A unit error turns the line red',
        alt: 'Someone types a line that adds kilowatts to hours. The line turns red with the message: cannot add power (W) and time (s). They change it to multiply by a price per kilowatt hour, and a check line below gets a green tick.',
        source: '~/code/nina-promo/public/clips/units.mp4 (the raw take, real speed)',
        made: '2026-11-07',
        keys: ['units', 'checks', 'live'],
        notes: 'Muted loop at real typing speed. The capture pressed the run checks button once. Today the app reruns checks as you type (host/web/src/app/prose.ts).',
    },
    values: {
        role: 'loop',
        title: 'Values draw themselves',
        alt: 'Code that deals playing cards. A pointer drags the number of cards in the code, and the drawn hand beside it grows and shrinks. Below, a list of two cards shows as boxes and arrows.',
        source: '~/code/nina-promo/public/clips/cards.mp4 (the raw take)',
        made: '2026-11-07',
        keys: ['live', 'diagrams'],
        notes: 'Muted loop. The last half second fades into the first, so it loops without a jump.',
    },
};

function json() {
    const out = [];
    for (const [slug, m] of Object.entries(META)) {
        const mp4 = path.join(OUT, `${slug}.mp4`);
        const p = JSON.parse(probe(mp4, 'stream=width,height:format=duration'));
        const bytes = (f) => fs.statSync(path.join(OUT, f)).size;
        out.push({
            slug,
            role: m.role,
            mp4: `/video/${slug}.mp4`,
            webm: `/video/${slug}.webm`,
            poster: `/video/${slug}.webp`,
            ...(m.captions ? { captions: m.captions } : {}),
            ...(m.transcript ? { transcript: m.transcript } : {}),
            w: p.streams[0].width,
            h: p.streams[0].height,
            seconds: Math.round(Number(p.format.duration) * 10) / 10,
            title: m.title,
            alt: m.alt,
            source: m.source,
            made: m.made,
            keys: m.keys,
            notes: m.notes,
            bytes: { mp4: bytes(`${slug}.mp4`), webm: bytes(`${slug}.webm`), poster: bytes(`${slug}.webp`) },
        });
    }
    fs.writeFileSync(JSON_OUT, JSON.stringify(out, null, 2) + '\n');
    for (const v of out) console.log(`${v.slug}: ${v.w}x${v.h} ${v.seconds}s mp4 ${(v.bytes.mp4 / 1e6).toFixed(2)} MB, webm ${(v.bytes.webm / 1e6).toFixed(2)} MB, poster ${(v.bytes.poster / 1e3).toFixed(0)} KB`);
}

if (run('caption')) await caption();
if (run('demo')) demo();
if (run('text')) {
    writeVtt(path.join(OUT, 'demo.vtt'));
    writeTranscript(path.join(OUT, 'demo.txt'), demoTimeline().frames / FPS);
}
if (run('loops')) loops();
if (run('json')) json();
