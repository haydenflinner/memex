// node scripts/ftsync-probe.ts — a minimal self-contained game that
// exercises the media-clock path end to end in the built wasm:
// host::media() compiles, input.host.media parses, the struct fields
// convert, and the sync arithmetic lands. The full flattrack compile
// is the e2e's job (its `use "game-kit"` resolves in the app).
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { web } from './pagesrc.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

const src = `use game;

struct W {
    t: float,
    tape_t: float,
    synced: bool,
    playing: bool,
}

fn tick(w: W, inp: Input, evs: [Ev]) -> W {
    w.synced = false;
    for m in host::media() {
        if m.card != "racetape" { continue; }
        if m.playing {
            w.t = (m.t.to(1s) - 28.0).clamp(0.0, 78.0);
            w.synced = true;
            w.playing = false;
        } else if w.tape_t >= 0.0 && (m.t.to(1s) - w.tape_t).abs() > 0.05 {
            w.t = (m.t.to(1s) - 28.0).clamp(0.0, 78.0);
            w.synced = true;
        }
        w.tape_t = m.t.to(1s);
    }
    w
}

fn draw(w: W) {}

let w = W { t = 0.0, tape_t = -1.0, synced = false, playing = true };
while !game::quitting() {
    w = tick(w, game::input(), game::events());
    game::yield_frame();
}
`;

const page = new PageHandle();
try {
    page.gameStartAt(0, src);
    console.log('start: ok — host::media compiles');
} catch (e) {
    console.log('START ERROR:', String(e).slice(0, 600));
    process.exit(1);
}

const frame = (input: object) => {
    try {
        return JSON.parse(page.gameFrameAt(0, JSON.stringify({ dt: `${1 / 60}s`, held: [], ...input })));
    } catch (e) {
        console.log('FRAME ERROR:', String(e).slice(0, 400));
        process.exit(1);
    }
};
const sample = (paths: string[]) => Array.from(page.gameSample(0, JSON.stringify(paths)));

frame({});
// first sight of the paused tape: baseline, no snap
frame({ host: { media: [{ card: 'racetape', t: 45.0, dur: 108.0, playing: false }] } });
// scrub the paused tape to 50: snap to 22
frame({ host: { media: [{ card: 'racetape', t: 50.0, dur: 108.0, playing: false }] } });
const snap = sample(['w.t']);
console.log(`scrub tape→50: w.t ${snap[0].toFixed(2)} (expect 22.00)`);
// tape plays at 60: follow to 32
frame({ host: { media: [{ card: 'racetape', t: 60.0, dur: 108.0, playing: true }] } });
const fol = sample(['w.t']);
console.log(`play tape→60: w.t ${fol[0].toFixed(2)} (expect 32.00)`);
// an unrelated card's clock is ignored
frame({ host: { media: [{ card: 'other', t: 99.0, dur: 108.0, playing: true }] } });
const ign = sample(['w.t']);
console.log(`other card ignored: w.t ${ign[0].toFixed(2)} (expect 32.00)`);
const pass = Math.abs(snap[0] - 22) < 0.01 && Math.abs(fol[0] - 32) < 0.01 && Math.abs(ign[0] - 32) < 0.01;
console.log(pass ? 'PROBE PASS' : 'PROBE FAIL');
process.exit(pass ? 0 : 1);
