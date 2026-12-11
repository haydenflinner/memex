// How long an edit waits for its own save before it may go live
// (`Doc.saveDurably`, `SAVE_BEFORE_SEND_MS`). Two live browsers edit one
// page at once; each edit times its save and counts how the bounded
// wait ended. The evidence for `live.save-first` (spec 03-sync).
//
//     node e2e/savewait_try.js            # ROUNDS=80 by default
//
// r[verify live.save-first]

import { startNet, livePair } from './livenet.js';

const ROUNDS = Number(process.env.ROUNDS ?? 80);
const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);

/// One browser's run: `n` edits, each with a timed save.
const run = (d, tag, n) =>
    d.eval(
        `(async () => {
            const out = { ms: [], how: {} };
            for (let i = 0; i < ${n}; i++) {
                __lit.doc.addCard(40 + (i % 8) * 60, 40 + Math.floor(i / 8) * 40, 300, 'md', '${tag} edit ' + i + ' ' + 'x'.repeat(i * 37));
                __lit.syncCards();
                const t = performance.now();
                const how = await __lit.doc.saveDurably();
                out.ms.push(performance.now() - t);
                out.how[how] = (out.how[how] ?? 0) + 1;
                await new Promise((r) => setTimeout(r, 30));
            }
            return out;
        })()`,
        true,
    );

const pct = (xs, p) => {
    const s = [...xs].sort((a, b) => a - b);
    return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))];
};

try {
    await livePair(net, A, B, 'save-room');
    const [ra, rb] = await Promise.all([run(A, 'A', ROUNDS), run(B, 'B', ROUNDS)]);
    for (const [tag, r] of [['A', ra], ['B', rb]]) {
        const line = `${tag}: ${r.ms.length} saves, p50 ${pct(r.ms, 50).toFixed(1)} ms, p95 ${pct(r.ms, 95).toFixed(1)} ms, max ${Math.max(...r.ms).toFixed(1)} ms, ${JSON.stringify(r.how)}`;
        console.log(line);
        ok(`${tag}: every save settled inside the bound`, (r.how.timeout ?? 0) === 0 && (r.how.failed ?? 0) === 0, line);
    }
} catch (e) {
    ok('run', false, String(e?.stack ?? e));
} finally {
    await net.stop();
}
for (const r of results) console.log(r);
process.exit(results.some((r) => r.startsWith('FAIL')) ? 1 : 0);
