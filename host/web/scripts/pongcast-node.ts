// The pong cast as a real game session in node, with no browser: the
// page's own loop (`cast_tick`, `cast_draw`) stepped a frame at a time
// through the wasm game host, the way the app steps it. The checks on
// the page prove the math on known points. This proves the frames: what
// the session hands the painter, and what the commentator's keys and
// clicks do to it.
//
//     node scripts/pongcast-node.ts                 # the checks
//     node scripts/pongcast-node.ts --svg DIR       # and a picture of some frames
//
// `--svg` writes each sampled frame's draw list as an SVG. It is the
// draw list drawn by this script, not by the app's canvas painter, so
// it shows the geometry and the layout, not the app's pixels.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle, sliceImports } from '../../wasm/pkg/literate_wasm.js';
import { assembleSource } from '../src/assemble.ts';
import { litResolver, web } from './pagesrc.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

const svgAt = process.argv.indexOf('--svg');
const svgDir = svgAt >= 0 ? process.argv[svgAt + 1] : '';

// The page's program as the app compiles it: the splice puts each used
// page's text ahead of the page and cuts it down to what `use` imports.
// So `use "pong";` brings pong's definitions and leaves pong's own
// `game_loop` call behind. `sliceImports` on the result changes nothing.
const own = readFileSync(join(web, 'games/pong-cast.lina'), 'utf8');
const spliced = assembleSource([], own, litResolver([join(web, 'games')]));
const missing = spliced.missing;
const src = sliceImports(spliced.src);

interface Prim {
    kind: string;
    x?: number;
    y?: number;
    w?: number;
    h?: number;
    x2?: number;
    y2?: number;
    points?: [number, number][];
    closed?: boolean;
    fill?: unknown;
    stroke?: unknown;
    stroke_w?: number;
    text?: string;
    size?: number;
    align?: string;
    zoom?: number;
    dash?: unknown;
}
interface Fx {
    kind: string;
    x?: number;
    y?: number;
    name?: string;
}
interface Rep {
    prims?: Prim[];
    out?: Fx[];
    error?: string;
    finished?: boolean;
    /// VM ops the session has run so far
    steps?: number;
}

let fails = 0;
const check = (ok: boolean, what: string) => {
    console.log(`${ok ? 'ok' : 'FAIL'} ${what}`);
    if (!ok) fails++;
};

// The page's layout, as its `STAGE` and `tile(slot)` say it.
type Box = [number, number, number, number];
const STAGE: Box = [40, 40, 720, 540];
const tile = (slot: number): Box => [772, 40 + slot * 184.5, 228, 171];
const VIEWS = ['COURT', 'STADIUM', 'LEFT SEAT', 'RIGHT SEAT'];
const inBox = (r: Box, x: number, y: number, slack = 0.5) =>
    x >= r[0] - slack && x <= r[0] + r[2] + slack && y >= r[1] - slack && y <= r[1] + r[3] + slack;

const game = new PageHandle();
const inp = (events: object[] = [], held: string[] = []) =>
    JSON.stringify({ held, mouseX: -1e4, mouseY: -1e4, mouseDown: false, dt: 1 / 60, events, pads: [], touches: [] });
const step = (events: object[] = [], held: string[] = []): Rep => JSON.parse(game.gameFrame(inp(events, held), '#1b1b1b'));

/// The view on the stage, read off the frame: the label drawn at the
/// stage's corner is `"<key> <name>"`.
const labels = (rep: Rep) => (rep.prims ?? []).filter((p) => p.kind === 'text' && /^[1-4] [A-Z ]+$/.test(p.text ?? ''));
const staged = (rep: Rep) => {
    const l = labels(rep).find((p) => inBox(STAGE, p.x ?? -1, p.y ?? -1) && (p.x ?? 0) < 200);
    return l ? Number(l.text![0]) - 1 : -1;
};
/// Where view `k` is drawn this frame.
const boxOf = (rep: Rep, k: number): Box => {
    const big = staged(rep);
    if (k === big) return STAGE;
    return tile([0, 1, 2, 3].filter((v) => v !== big).indexOf(k));
};

// ---------------------------------------------------------------- svg

const css = (c: unknown): string => {
    if (typeof c === 'string') return c || 'none';
    if (Array.isArray(c) && c.length >= 3) return `rgba(${c[0]},${c[1]},${c[2]},${((c[3] ?? 255) / 255).toFixed(3)})`;
    if (c && typeof c === 'object') return css((c as { color?: unknown }).color);
    return 'none';
};
const strokeOf = (p: Prim) => {
    const s = p.stroke as { color?: unknown; width?: number } | null | undefined;
    if (!s) return 'stroke="none"';
    const w = (typeof s === 'object' && !Array.isArray(s) ? s.width : undefined) ?? p.stroke_w ?? 1;
    return `stroke="${css(s)}" stroke-width="${w}"`;
};
const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');
function svgOf(rep: Rep): string {
    const out: string[] = [
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 20 1040 760" width="1040" height="760" font-family="Menlo, monospace">',
        '<rect x="0" y="20" width="1040" height="760" fill="#000"/>',
    ];
    for (const p of rep.prims ?? []) {
        if (p.kind === 'rect')
            out.push(`<rect x="${p.x}" y="${p.y}" width="${Math.max(0, p.w ?? 0)}" height="${Math.max(0, p.h ?? 0)}" fill="${css(p.fill)}" ${strokeOf(p)}/>`);
        else if (p.kind === 'path' && p.points?.length) {
            const d = p.points.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(2)} ${y.toFixed(2)}`).join(' ') + (p.closed ? ' Z' : '');
            const dash = p.dash ? ' stroke-dasharray="6 5"' : '';
            out.push(`<path d="${d}" fill="${p.closed || p.fill ? css(p.fill) : 'none'}" ${strokeOf(p)}${dash}/>`);
        } else if (p.kind === 'line')
            out.push(`<line x1="${p.x}" y1="${p.y}" x2="${p.x2}" y2="${p.y2}" ${strokeOf(p)}/>`);
        else if (p.kind === 'text')
            out.push(
                `<text x="${p.x}" y="${(p.y ?? 0) - (p.size ?? 0) * 0.2}" font-size="${p.size}" fill="${css(p.fill)}"${p.align === 'center' ? ' text-anchor="middle"' : ''}>${esc(p.text ?? '')}</text>`,
            );
    }
    out.push('</svg>');
    return out.join('\n');
}
const shots: [string, Rep][] = [];

// ------------------------------------------------------------ the run

check(missing.length === 0, `the page assembles: no missing include (${missing.join(', ') || 'none'})`);
check(
    spliced.includedNames.includes('pong') &&
        !spliced.src.includes('game_loop(init(), tick, draw);') &&
        src.split('game_loop(cast_init(), cast_tick, cast_draw);').length === 2,
    'the import leaves pong\'s own loop behind: one `game_loop` call runs, the cast\'s',
);
const startErr = game.gameStart(src, JSON.stringify({ who: { id: 'caster', name: 'Caster' } }));
let rep = step();
check(!rep.error, `the session starts and draws a frame (${rep.error ?? `${rep.prims?.length} prims`})`);
if (process.env.PONGCAST_DUMP) writeFileSync(process.env.PONGCAST_DUMP, JSON.stringify({ startErr, rep }, null, 1));

// 1. one frame holds all four views, by name, and opens on the stadium
check(
    VIEWS.every((v, i) => labels(rep).some((p) => p.text === `${i + 1} ${v}`)),
    `a frame names all four views (${labels(rep).map((p) => p.text).join(' | ')})`,
);
check(staged(rep) === 1, `the cast opens with the stadium on the stage (view ${staged(rep) + 1})`);

// 2. half a minute of the match: no fault, and no view paints outside its own box
let worst = '';
let bursts: Fx[] = [];
let sfx = 0;
let burstOff = '';
let camLast = true;
let frames = 1;
// the dearest frame, in VM ops: the host stops a frame at 1,000,000 (`FRAME_OP_BUDGET`)
let dearest = 0;
let stepsBefore = rep.steps ?? 0;
const pathsOutside = (r: Rep) => {
    const boxes = [STAGE, tile(0), tile(1), tile(2)];
    for (const p of r.prims ?? []) {
        if (p.kind !== 'path' || !p.points?.length) continue;
        if (!boxes.some((b) => p.points!.every(([x, y]) => inBox(b, x, y)))) return JSON.stringify(p.points.slice(0, 4));
    }
    return '';
};
const stepChecked = (events: object[] = []) => {
    rep = step(events);
    frames++;
    dearest = Math.max(dearest, (rep.steps ?? 0) - stepsBefore);
    stepsBefore = rep.steps ?? 0;
    if (rep.error && !worst) worst = `frame ${frames}: ${rep.error}`;
    const out = pathsOutside(rep);
    if (out && !worst) worst = `frame ${frames}: a path leaves its view ${out}`;
    const last = rep.prims?.[rep.prims.length - 1];
    if (last?.kind !== 'cam') camLast = false;
    for (const fx of rep.out ?? []) {
        if (fx.kind === 'sfx') sfx++;
        if (fx.kind !== 'burst') continue;
        bursts.push(fx);
        // pong fires the spark at a court point; the frame's last camera
        // must carry that point into the box the flat court is drawn in
        const z = last?.zoom ?? 1;
        const sx = 520 + ((fx.x ?? 0) - (last?.x ?? 0)) * z;
        const sy = 400 + ((fx.y ?? 0) - (last?.y ?? 0)) * z;
        if (!inBox(boxOf(rep, 0), sx, sy, 40 * z) && !burstOff) burstOff = `frame ${frames}: spark at ${sx.toFixed(0)},${sy.toFixed(0)}`;
    }
    return rep;
};
for (let i = 0; i < 1800; i++) {
    stepChecked();
    if (svgDir && (frames === 240 || frames === 1500)) shots.push([`stadium-${frames}`, rep]);
}
check(!worst, `1800 frames run clean and every path stays inside its own view (${worst || 'none outside'})`);
check(dearest > 0 && dearest < 250_000, `a frame of four views costs at most ${dearest} VM ops, a quarter of the host's frame budget or less`);
check(bursts.length > 0 && sfx > 0, `pong's own tick is what plays: its sparks and sounds come out (${bursts.length} bursts, ${sfx} sfx)`);
check(camLast, 'every frame ends by pointing the camera at the flat court');
check(!burstOff, `each spark lands on the flat court's tile (${burstOff || 'all on it'})`);

// 3. the strip and the pictures read one state: the ghost the flat court
// draws is at the y the strip prints
const agree = (r: Rep) => {
    const b = boxOf(r, 0);
    const k = b[2] / 960;
    const said = (r.prims ?? []).map((p) => /lands on (LEFT|RIGHT) at y (\d+)/.exec(p.text ?? '')).find(Boolean);
    if (!said) return 'no strip line';
    const want = b[1] + (Number(said[2]) - 40) * k;
    // the ghost: an 18px court square, outlined, at the receiving face
    const ghost = (r.prims ?? []).find(
        (p) => p.kind === 'rect' && p.stroke && Math.abs((p.w ?? 0) - 18 * k) < 0.01 && Math.abs((p.h ?? 0) - 18 * k) < 0.01 && inBox(b, p.x ?? -1, p.y ?? -1),
    );
    if (!ghost) return 'no ghost in the flat court';
    return Math.abs((ghost.y ?? 0) - want) <= 0.5 * k + 1e-6 ? '' : `ghost y ${ghost.y} vs strip ${want}`;
};
let disagree = '';
for (let i = 0; i < 300; i++) {
    stepChecked();
    disagree ||= agree(rep);
}
check(!disagree, `the strip's landing y is the ghost's y in the flat court, 300 frames running (${disagree || 'agree'})`);

// 4. the commentator's keys: each of 1 to 4 puts its view on the stage
for (const k of [0, 2, 3, 1]) {
    stepChecked([{ kind: 'key_down', key: String(k + 1), player: 0 }]);
    check(staged(rep) === k, `key ${k + 1} puts ${VIEWS[k]} on the stage`);
    if (svgDir) {
        for (let i = 0; i < 40; i++) stepChecked();
        shots.push([`${k + 1}-${VIEWS[k].toLowerCase().replace(' ', '-')}`, rep]);
    }
}
// 5. and a click on a tile does the same: the top tile holds the court now
const t0 = tile(0);
stepChecked([{ kind: 'mouse_down', x: t0[0] + t0[2] / 2, y: t0[1] + t0[3] / 2, button: 'left', player: 0 }]);
check(staged(rep) === 0, `a click on the top tile puts its view (the court) on the stage (view ${staged(rep) + 1})`);
// a click on the data strip changes nothing
stepChecked([{ kind: 'mouse_down', x: 500, y: 700, button: 'left', player: 0 }]);
check(staged(rep) === 0, 'a click on the data strip leaves the stage alone');

// 6. the director cuts by itself: with D on, the stage changes with the play
stepChecked([{ kind: 'key_down', key: 'd', player: 0 }]);
const cuts = new Set<number>();
for (let i = 0; i < 1200; i++) cuts.add(staged(stepChecked()));
check(cuts.size >= 3, `the director uses ${cuts.size} of the views in 20 s (${[...cuts].map((k) => VIEWS[k]).join(', ')})`);
check(!worst, `the whole run stayed clean (${worst || `${frames} frames`})`);

// 7. a person can take a paddle: W held moves the left paddle up past the bot's wish
stepChecked([{ kind: 'key_down', key: '1', player: 0 }]);
const leftPaddleY = (r: Rep) => {
    const b = boxOf(r, 0);
    const k = b[2] / 960;
    const p = (r.prims ?? []).find((q) => q.kind === 'rect' && Math.abs((q.w ?? 0) - 18 * k) < 0.01 && Math.abs((q.h ?? 0) - 110 * k) < 0.01 && (q.x ?? 0) < b[0] + b[2] / 2);
    return p ? ((p.y ?? 0) - b[1]) / k + 40 : NaN;
};
for (let i = 0; i < 120; i++) rep = step([], ['w']);
check(Math.abs(leftPaddleY(rep) - 48) < 0.01, `W held for 2 s pins the left paddle to the top wall (top edge y ${leftPaddleY(rep).toFixed(1)})`);

// 8. three devices, one match. This is the app's own lockstep with the
// network taken out: each device runs the page in a rollback session
// (`gameRbEnable`, what `gameRbRestart` in src/app/gamenet.ts calls when
// two or more people have the page open), steps it on its own keys
// (`gameRbFrame`), and hands the others the packet the hub would send
// (`gameRbConfirm`). Ranks 0 and 1 are the players. Rank 2 commentates.
const RB_DELAY = 2; // src/app/gamesess.ts
const env = JSON.stringify({ seed: 20261207 });
const devs = [0, 1, 2].map((me) => {
    const h = new PageHandle();
    h.gameStartAt(0, src, env);
    h.gameRbEnable(0, me, 3, 240, RB_DELAY);
    return h;
});
const surf = (held: string[]) => ({ held, mouseX: -1e4, mouseY: -1e4, mouseDown: false, touches: [] });
const seen: Rep[] = [];
let fed = 0;
let rbFault = '';
const lockstep = (held: string[][], evs: object[][] = [[], [], []]) => {
    for (let i = 0; i < 3; i++) {
        const mine = { ...surf(held[i]), dt: 1 / 60, events: evs[i], pads: [] };
        seen[i] = JSON.parse(devs[i].gameRbFrame(0, JSON.stringify(mine), '#1b1b1b'));
        if (seen[i].error && !rbFault) rbFault = `device ${i} frame ${fed}: ${seen[i].error}`;
        // this feed is frame `fed`; it takes effect RB_DELAY frames on, on every device
        const packet = JSON.stringify({ ...surf(held[i]), f: fed + RB_DELAY, events: evs[i] });
        for (let j = 0; j < 3; j++) if (j !== i) devs[j].gameRbConfirm(0, i, packet);
    }
    fed++;
};
/// A court rect of the flat view, back in court coordinates.
const courtRect = (r: Rep, w: number, h: number, pick: (p: Prim, x: number) => boolean) => {
    const b = boxOf(r, 0);
    const k = b[2] / 960;
    const p = (r.prims ?? []).find(
        (q) => q.kind === 'rect' && Math.abs((q.w ?? 0) - w * k) < 0.01 && Math.abs((q.h ?? 0) - h * k) < 0.01 && inBox(b, q.x ?? -1, q.y ?? -1) && pick(q, ((q.x ?? 0) - b[0]) / k + 40),
    );
    return p ? [((p.x ?? 0) - b[0]) / k + 40, ((p.y ?? 0) - b[1]) / k + 40] : [NaN, NaN];
};
const paddles = (r: Rep) => [courtRect(r, 18, 110, (_p, x) => x < 520)[1], courtRect(r, 18, 110, (_p, x) => x > 520)[1]];
const ball = (r: Rep) => courtRect(r, 18, 18, (p) => !p.stroke);
// a ball past a wall is not drawn (NaN): then it must be missing on both
const same = (a: number[], b: number[]) => a.every((v, i) => (Number.isNaN(v) && Number.isNaN(b[i])) || Math.abs(v - b[i]) < 1e-6);

// the two players hold their own keys; the commentator's keys are W and the down arrow
for (let i = 0; i < 60; i++) lockstep([['w'], ['s'], ['w', 'arrowdown']]);
check(!rbFault, `three rollback sessions run the page (${rbFault || `${fed} frames each`})`);
const [l0, r0] = paddles(seen[0]);
check(l0 < 330 && r0 > 330, `rank 0's W lifts the left paddle and rank 1's S lowers the right (tops ${l0.toFixed(0)} and ${r0.toFixed(0)}, from 330)`);
// rank 2 held W and the down arrow the whole time; alone that would move both paddles the other way
for (let i = 0; i < 90; i++) lockstep([[], [], ['w', 'arrowdown']]);
const [l1, r1] = paddles(seen[0]);
check(Math.abs(l1 - l0) < 20 && Math.abs(r1 - r0) < 20, `the commentator's keys move no paddle (tops ${l1.toFixed(0)} and ${r1.toFixed(0)})`);
// each device has its own stage: the commentator cuts to the left seat, a player to the court
lockstep([[], [], []], [[], [], [{ kind: 'key_down', key: '3' }]]);
for (let i = 0; i < 10; i++) lockstep([[], [], []]);
check(
    staged(seen[2]) === 2 && staged(seen[0]) === 1 && staged(seen[1]) === 1,
    `the commentator's key 3 changes the commentator's stage alone (stages ${seen.map((r) => VIEWS[staged(r)]).join(' | ')})`,
);
lockstep([[], [], []], [[{ kind: 'key_down', key: '1' }], [], []]);
for (let i = 0; i < 10; i++) lockstep([[], [], []]);
check(
    staged(seen[0]) === 0 && staged(seen[1]) === 1 && staged(seen[2]) === 2,
    `and a player's key 1 changes that player's alone (stages ${seen.map((r) => VIEWS[staged(r)]).join(' | ')})`,
);
// the match itself is one: every device draws the same ball and paddles, and the sessions' signatures agree
let apart = '';
let ballSeen = 0;
for (let i = 0; i < 300; i++) {
    lockstep([i % 90 < 45 ? ['w'] : ['s'], i % 70 < 35 ? ['arrowdown'] : ['arrowup'], []]);
    const b = ball(seen[0]);
    if (!Number.isNaN(b[0])) ballSeen++;
    for (const d of [1, 2])
        if (!apart && !(same(ball(seen[d]), b) && same(paddles(seen[d]), paddles(seen[0])))) apart = `frame ${fed}: device ${d} draws ${ball(seen[d])} against ${b}`;
}
check(!apart && ballSeen > 240, `300 frames of play: three devices, three stages, one ball and one pair of paddles (${apart || `same on all, ball on court in ${ballSeen} frames`})`);
const sigAt = fed - 30;
const sigs = devs.map((h) => h.gameRbSig(0, sigAt));
check(!!sigs[0] && sigs.every((s) => s === sigs[0]), `the three sessions sign frame ${sigAt} the same (${sigs.map((s) => String(s).slice(0, 10)).join(' ')})`);
if (svgDir) seen.forEach((r, i) => shots.push([`live-rank${i}`, r]));

if (svgDir) {
    mkdirSync(svgDir, { recursive: true });
    for (const [name, r] of shots) writeFileSync(join(svgDir, `pongcast-${name}.svg`), svgOf(r));
    console.log(`wrote ${shots.length} frames to ${svgDir}`);
}
console.log(fails ? `${fails} FAILED` : 'all ok');
process.exit(fails ? 1 : 0);
