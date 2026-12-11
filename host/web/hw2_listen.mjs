// Replay dumped hw2 exam traces through the real Sonifier.
//   node hw2_listen.mjs /tmp/hw2-sonif [scope]
// Prints per-frame "what you would hear": sounding channels (fn, rate,
// amp, dominant site) and pings. scope=student keeps only SList fns.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { Sonifier } from './src/sonify.ts';

const dir = process.argv[2] ?? '/tmp/hw2-sonif';
const mode = process.argv[3] ?? 'all'; // all | student | harness

const STUDENT = new Set([
    'add_back', 'add_front', 'add_at', 'remove_front', 'remove_back',
    'remove_at', 'get', 'len', 'is_empty', 'to_list', 'walk', 'new',
    'SList::new',
]);
const HARNESS = new Set([
    'exam_new', 'exam_frame', 'exam_draw', 'run_op', 'step', 'scan',
    'buzz', 'fail', 'optstr', 'lstr',
]);

for (const f of readdirSync(dir).filter((f) => f.endsWith('.json')).sort()) {
    const doc = JSON.parse(readFileSync(join(dir, f), 'utf8'));
    const son = new Sonifier(doc.map);
    const names = doc.map.chunks.map((c) => c.name);
    const studentFns = names.filter((n) => STUDENT.has(n) || STUDENT.has(n.split('::').pop()));
    const harnessFns = names.filter((n) => HARNESS.has(n) || HARNESS.has(n.split('::').pop()));
    if (mode === 'student') son.setScope(studentFns);
    if (mode === 'harness') son.setScope(harnessFns);
    son.habit = true;
    son.habitFloor = 0.1;

    console.log(`\n===== ${doc.name} — ${doc.outcome?.slice(0, 90)}`);
    console.log(`fns: ${names.join(', ')}`);
    let op = 0;
    for (const fr of doc.frames) {
        op++;
        const out = son.feed(fr.ops, 16.7);
        const chans = out.chans
            .filter((c) => c.rate > 0.5 && c.amp > 0.02)
            .sort((a, b) => b.amp * b.rate - a.amp * a.rate)
            .slice(0, 8)
            .map((c) => {
                const top = c.partials.indexOf(Math.max(...c.partials));
                return `${c.name}@${c.freq.toFixed(0)}Hz r${c.rate.toFixed(1)} a${c.amp.toFixed(2)} p${top}`;
            });
        const fires = (out.fired ?? [])
            .filter((s) => s.on && s.c > 30)
            .sort((a, b) => b.c - a.c)
            .slice(0, 6)
            .map((s) => `${s.name}:${s.ord}×${s.c}`);
        const buzz = (out.fired ?? []).some((s) => s.name === 'buzz');
        const tag = fr.fault ? 'FAULT' : fr.v ? 'VERDICT' : buzz ? 'BUZZ' : '';
        if (chans.length || out.pings.length || tag)
            console.log(
                ` op${String(op).padStart(2)} ${tag.padEnd(7)} ${chans.join(' | ') || '(quiet)'}${out.pings.length ? ` +${out.pings.length}p` : ''}`,
            );
        if (fires.length && (tag || op % 5 === 0))
            console.log(`      fired: ${fires.join(' | ')}`);
    }
}
