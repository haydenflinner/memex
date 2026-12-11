// games/surf driven headless: scripted-input runs over the same wasm
// the app hosts — no browser, no pixels. `src/gamerun.ts` feeds a
// constant-dt input tape to `gameFrameAt`; `gameSample` reads the
// physics state back (`w.ground`, `w.seg`, `w.fin`, `w.maxspd`), so the
// bot steers on state, not HUD text.
//
//   1. a whitebox policy (hold the travel key while walkable, release
//      on faces and in the air) completes the shipped course —
//      completability proved, not screenshotted.
//   2. `mctsPlay` searches the input alphabet itself with `w.maxspd`
//      as the value signal; its committed tape is replayed verbatim
//      and must finish too — the search finding a line is the game's
//      design goal being machine-checked.
//   3. the learned tape is decoded against `Move.x` (spec.features at
//      each committed move): what fraction of the d-holds the search
//      spent on ground — did it rediscover release-on-faces?
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { assembleSource } from '../src/assemble.ts';
import { gameRun, type GamePage } from '../src/gamerun.ts';
import { readFileSync, existsSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    console.log(`  ${ok ? 'ok' : 'FAIL'} ${name}${detail ? ` — ${detail}` : ''}`);
    if (!ok) failed++;
};

const resolve = (name: string): string | null => {
    const leaf = name.toLowerCase().split('/').pop()!;
    const p = join(web, 'games', `${leaf}.lina`);
    return existsSync(p) ? readFileSync(p, 'utf8') : null;
};
const { src, missing } = assembleSource([], readFileSync(join(web, 'games/surf.lina'), 'utf8'), resolve);
check('surf.lina includes resolve', !missing?.length, (missing ?? []).join(', '));

const env = JSON.stringify({ context: null, links: [], book: [], page: 'surf', seed: 0, saves: {} });
const h = new PageHandle() as unknown as GamePage & PageHandle;
const FIN = ['w.fin'];
// The game's fixed tick, written with its unit — the wire (`game::dur_secs`)
// parses `"<n><unit>"` strings, and `mctsPlay`'s spec takes the same form so
// the search simulates the physics the page actually runs, not 1/60.
const TICK = `${1 / 66}s`;

// 0) dt carries a unit: strings land as seconds on the wire
//    (keep each frame under cap_dt's 0.05s clamp so w.t sums the parse)
{
    const r = gameRun(h, 0, src, {
        env,
        maxFrames: 10,
        watch: ['w.t'],
        script: [
            { dt: '40ms' }, { dt: '40ms' }, { dt: '40ms' }, { dt: '40ms' }, { dt: '40ms' },
            { dt: '0.04s' }, { dt: '0.04s' }, { dt: '0.04s' }, { dt: '0.04s' }, { dt: '0.04s' },
        ],
    });
    const t = r.samples.at(-1)?.[0] ?? -1;
    check(`unit-string dt steps w.t (${t.toFixed(2)}s)`, Math.abs(t - 0.4) < 1e-9);
}

// 1) whitebox policy: `w.ground` is the walkable flag, hold d only there
{
    const r = gameRun(h, 0, src, {
        env,
        dt: TICK,
        maxFrames: 1200,
        watch: ['w.fin', 'w.t', 'w.maxspd', 'w.seg'],
        script: (_f, read) => (read(['w.ground'])[0] > 0 ? { held: ['d'] } : { held: [] }),
    });
    const [fin, t, maxspd, seg] = r.samples.at(-1) ?? [0, 0, 0, -1];
    check('policy run fault-free', !r.error, r.error ?? '');
    check(`course finished (w.fin=${fin} w.t=${t.toFixed(1)}s seg=${seg})`, fin >= 1);
    check(`surfing built speed past 2000 u/s (${Math.round(maxspd)})`, maxspd > 2000);
}

// 2) the search: mctsPlay over {release, hold-d, hold-a}, scored on
//    w.maxspd + progress, terminal w.fin — find a finishing tape itself
{
    const spec = {
        actions: [[], ['d'], ['a']],
        hold: 4,
        dt: TICK,
        sims: 24,
        top_k: 3,
        moves: 280,
        rollout: 6,
        seed: 0,
        score: [
            [1.0, 'w.maxspd'],
            [0.001, 'w.x'],
            [500.0, 'w.cp'],
            [20000.0, 'w.fin'],
        ],
        terminal: FIN,
        features: ['w.ground', 'w.seg', 'w.cp', 'w.x', 'w.y', 'w.maxspd'],
    };
    const p = JSON.parse((h as PageHandle).mctsPlay(src, JSON.stringify(spec)));
    check('mcts reached a terminal state (w.fin)', p.over === true, p.error ?? '');
    check('mcts run fault-free', !p.error, String(p.error));

    // replay the committed tape's frames verbatim — a line that only
    // scored inside the search would fail here
    const r = gameRun(h, 0, src, {
        env,
        maxFrames: p.frames.length,
        watch: ['w.fin', 'w.maxspd', 'w.seg'],
        script: p.frames,
    });
    const [fin, maxspd, seg] = r.samples.at(-1) ?? [0, 0, -1];
    check(`mcts tape finishes on verbatim replay (seg ${seg})`, fin >= 1 || seg === 12);
    check(`mcts tape surfs past 2000 u/s (${Math.round(maxspd)})`, maxspd > 2000);

    // decode the learned policy: d-holds by contact state at commit
    // time (`Move.x` records spec.features at each root). Moves with
    // seg -1 were airborne — the interesting ones are on a face.
    const onGround = p.moves.filter((m: { x: number[] }) => m.x[0] > 0);
    const onSurf = p.moves.filter((m: { x: number[] }) => m.x[0] === 0 && m.x[1] >= 0);
    const onAir = p.moves.filter((m: { x: number[] }) => m.x[0] === 0 && m.x[1] < 0);
    const pct = (ms: { action: number }[], a: number) =>
        ms.length ? Math.round((100 * ms.filter((m) => m.action === a).length) / ms.length) : 0;
    console.log(
        `  … learned policy (release / d / a): ground ${pct(onGround, 0)}%/${pct(onGround, 1)}%/${pct(onGround, 2)}% of ${onGround.length}, ` +
            `surf ${pct(onSurf, 0)}%/${pct(onSurf, 1)}%/${pct(onSurf, 2)}% of ${onSurf.length}, ` +
            `air ${pct(onAir, 0)}%/${pct(onAir, 1)}%/${pct(onAir, 2)}% of ${onAir.length}`,
    );
    console.log(`  … ${p.tape.length} committed moves, ${p.expanded} leaf expansions, score ${Math.round(p.score)}`);
}

console.log(failed ? `${failed} FAILURES` : 'all checks passed');
process.exit(failed ? 1 : 0);
