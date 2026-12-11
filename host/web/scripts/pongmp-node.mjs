// Two PageHandles running pong-mp in node, synced the same way net.ts
// does it: vv announce → exportSince → importUpdate. Reproduces the
// live wire path without browsers or iroh. Including a departure:
// B's game host goes silent, its heartbeat ages out (lamport, not wall
// time), its seat frees, and a fresh session for the same user id
// reclaims it. The chan wire compaction also runs: past the threshold
// the list folds into one checkpoint frame.
//
//     node scripts/pongmp-node.mjs
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';

const here = dirname(fileURLToPath(import.meta.url));
await init({ module_or_path: readFileSync(join(here, '../../wasm/pkg/literate_wasm_bg.wasm')) });

// `use "x"` splices against the games dir. The same resolution
// crate::splice_includes does for sim tests.
const gamesDir = join(here, '../games');
const seen = new Set();
const splice = (name) => {
    if (seen.has(name)) return '';
    seen.add(name);
    const s = readFileSync(join(gamesDir, `${name}.lina`), 'utf8');
    return s.replace(/^\s*use\s+"([^"]+)"\s*;.*$/gm, (_, inc) => splice(inc));
};
const src = splice('pong-mp');

// Per side: the synced document's handle and the game's own host,
// the same split as the app (gamehost.ts). `bridge` is the JS-side
// pumpChanWire equivalent: content-deduped shuttle between the two
// pages' chan lists.
const aDoc = new PageHandle();
const aGame = new PageHandle();
const bDoc = new PageHandle();
const bGame = new PageHandle();
// `who`. The stable user identity a host would attribute (room
// endpoint id, or the persisted local credential). The game sees a
// user, not just a connection.
aGame.gameStart(src, JSON.stringify({ who: { id: 'user-alice', name: 'Alice' } }));
bGame.gameStart(src, JSON.stringify({ who: { id: 'user-bob', name: 'Bob' } }));

const b64 = (u8) => Buffer.from(u8).toString('base64');
const wireSeen = { A: new Set(), B: new Set() };
const compactAt = { A: 0, B: 0 };
function bridge(doc, game, seen) {
    for (const name of game.chanNames())
        for (const f of game.chanFrames(name)) {
            const k = b64(f);
            if (!seen.has(k)) { seen.add(k); doc.chanPush(name, f); }
        }
    for (const name of doc.chanNames()) {
        const frames = doc.chanFrames(name);
        for (const f of frames) {
            const k = b64(f);
            if (!seen.has(k)) { seen.add(k); game.chanPush(name, f); }
        }
        // The app's pumpChanWire fold: feed-then-snapshot covers every
        // frame it drops; concurrent pushes merge around the delete.
        if (frames.length >= 50 && !compactAt[name]) {
            const snap = game.chanCompactFrame(name, frames);
            if (snap) {
                doc.chanCompact(name, snap);
                game.chanCompact(name, snap);
                seen.add(b64(snap));
                compactAt[name] = frames.length;
            }
        }
    }
}

const inp = (held = []) =>
    JSON.stringify({ held, mouseX: -1e4, mouseY: -1e4, mouseDown: false, dt: 0.016, events: [], pads: [], touches: [] });

const probe = (rep) => {
    let p1 = null, p2 = null, ball = null, waiting = false, peers = -1, hud = '';
    for (const p of rep.prims ?? []) {
        if (p.kind === 'text' && (p.text ?? '').includes('waiting')) waiting = true;
        if (p.kind === 'text' && /you: /.test(p.text ?? '')) {
            hud = p.text;
            peers = Number(/peers: (\d+)/.exec(p.text)?.[1] ?? -1);
        }
        if (p.kind !== 'rect') continue;
        if (p.h === 110) { if (p.x < 500) p1 = p.y; else p2 = p.y; }
        if (p.w === 18 && p.h === 18) ball = { x: p.x, y: p.y };
    }
    return { p1, p2, ball, waiting, peers, hud };
};

// version-vector announce state, one direction each
let vva = aDoc.vvBytes();
let vvb = bDoc.vvBytes();
const sync = () => {
    const fromA = aDoc.exportSince(vvb);
    const fromB = bDoc.exportSince(vva);
    if (fromB.length) aDoc.importUpdate(fromB);
    if (fromA.length) bDoc.importUpdate(fromA);
    vva = aDoc.vvBytes();
    vvb = bDoc.vvBytes();
};

let fails = 0;
const check = (ok, what) => {
    console.log(`${ok ? 'ok' : 'FAIL'} ${what}`);
    if (!ok) fails++;
};

// ── Phase 1: both live. Seats claimed, ball moves, wire converges ──
const SYNC_AT = Number(process.env.SYNC_AT ?? 1);
let ra, rb;
for (let i = 0; i < 120; i++) {
    ra = JSON.parse(aGame.gameFrame(inp(), '#1b1b1b'));
    rb = JSON.parse(bGame.gameFrame(inp(), '#1b1b1b'));
    if (ra.error || rb.error) { console.log('FAULT', ra.error ?? rb.error); break; }
    bridge(aDoc, aGame, wireSeen.A);
    bridge(bDoc, bGame, wireSeen.B);
    if (i >= SYNC_AT) sync();
    if (i % 30 === 0) {
        const [pa, pb] = [probe(ra), probe(rb)];
        console.log(
            `t=${i} A:{p1=${pa.p1} p2=${pa.p2} wait=${pa.waiting} peers=${pa.peers} ball=${JSON.stringify(pa.ball)}}`,
            `B:{p1=${pb.p1} p2=${pb.p2} wait=${pb.waiting} peers=${pb.peers}}`,
            `frames A=${aDoc.chanFrames('pong').length} B=${bDoc.chanFrames('pong').length}`,
        );
    }
}
// Seat detection. Nudge 's' then 'arrowdown' on each side, see which
// paddle answers locally.
async function seatOf(game, side) {
    const run = async (held, n = 30) => {
        let r;
        for (let i = 0; i < n; i++) {
            r = JSON.parse(game.gameFrame(inp(held), '#1b1b1b'));
            bridge(side === 'A' ? aDoc : bDoc, game, wireSeen[side]);
            sync();
        }
        return probe(r);
    };
    const before = await run([]);
    const s1 = await run(['s']);
    if (s1.p1 !== null && before.p1 !== null && Math.abs(s1.p1 - before.p1) > 5) return 1;
    const s2 = await run(['arrowdown']);
    if (s2.p2 !== null && before.p2 !== null && Math.abs(s2.p2 - before.p2) > 5) return 2;
    return 0;
}
const sa = await seatOf(aGame, 'A');
const sb = await seatOf(bGame, 'B');
check(sa > 0 && sb > 0 && sa !== sb, `seats: A=${sa} B=${sb}`);
check(probe(ra).peers === 2 && probe(rb).peers === 2, `live roster 2/2 (A=${probe(ra).peers} B=${probe(rb).peers})`);
check(compactAt['pong'] > 0, `wire compaction folded the list (at ${compactAt['pong']} frames)`);

// ── Phase 2: B departs, no beats, its seat goes stale ─────────────
// HB_TTL=90 lamport ticks: each A tick raises clk by ≥1, so ~110 ticks
// past B's last folded beat reads B stale on every merged node.
for (let i = 0; i < 110; i++) {
    ra = JSON.parse(aGame.gameFrame(inp(), '#1b1b1b'));
    bridge(aDoc, aGame, wireSeen.A);
    sync(); // bDoc still syncs, its replica stays current, it just stops beating
}
const gone = probe(ra);
check(gone.peers === 1, `B departed — A sees 1 live peer (got ${gone.peers})`);

// ── Phase 3: B rejoins as the same user. Fresh conn, same uid ──────
bGame.gameStart(src, JSON.stringify({ who: { id: 'user-bob', name: 'Bob' } }));
for (let i = 0; i < 60; i++) {
    ra = JSON.parse(aGame.gameFrame(inp(), '#1b1b1b'));
    rb = JSON.parse(bGame.gameFrame(inp(), '#1b1b1b'));
    bridge(aDoc, aGame, wireSeen.A);
    bridge(bDoc, bGame, wireSeen.B);
    sync();
}
const [back_a, back_b] = [probe(ra), probe(rb)];
check(back_a.peers === 2 && back_b.peers === 2, `B rejoined — roster 2/2 (A=${back_a.peers} B=${back_b.peers})`);
const rb2 = await seatOf(bGame, 'B');
check(rb2 > 0, `B holds a seat again (${rb2})`);
// The folded wire still converges. Checkpoint carries the whole state.
const hashes = (h) => h.chanFrames('pong').map((u8) => {
    let x = 0;
    for (const b of u8) x = (x * 31 + b) >>> 0;
    return x;
});
const [ha, hb2] = [hashes(aDoc), hashes(bDoc)];
check(ha.every((x) => hb2.includes(x)) && hb2.every((x) => ha.includes(x)),
    `frame sets converge after compaction+rejoin (A=${ha.length} B=${hb2.length})`);

console.log(`hud A: ${back_a.hud}`);
console.log(`hud B: ${back_b.hud}`);
console.log(fails ? `${fails} FAILURES` : 'ALL OK');
process.exit(fails ? 1 : 0);
