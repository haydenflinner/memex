// The foreman loop's real cycles as a recorded trace.
//
// Sources: the old loop's telemetry (~/.nina/foreman/journal.jsonl:
// start, change, mailed), the new loop's intent log (intents.jsonl,
// tools/memex-foreman/foreman-loop.lina), and Orca's mail, where each mailed
// change arrives as "foreman page: your voice". A delivery found in Orca's
// mail is evidence; the loop's own `mailed` line is only its claim.
//
// The words are not copied: only their length.
import { existsSync, readFileSync } from 'node:fs';
import { TraceBuilder } from './trace.js';
import { parseTime } from './from-orca.js';

const jsonl = (p) => (existsSync(p) ? readFileSync(p, 'utf8').split('\n').filter((l) => l.trim()).flatMap((l) => { try { return [JSON.parse(l)]; } catch { return []; } }) : []);

// r[impl spacetime.adapt.foreman]
export function foremanTrace({ journal, intents, mail = [], home = '~/.nina/foreman' }) {
    const old = jsonl(journal);
    const now = jsonl(intents);
    const tb = new TraceBuilder({
        trace: 'foreman-cycle',
        title: 'The foreman loop, live: a cycle of the old loop, the switch-over, the new loop',
        clock: 'wall-ms',
        determinism: 'recorded',
        source: { kind: 'foreman-loop', paths: [`${home}/journal.jsonl`, `${home}/intents.jsonl`], code: 'tools/memex-foreman/foreman-loop.lina' },
    });
    tb.worldline('person', 'the person (foreman page)', 'person');
    tb.worldline('v1', 'foreman loop v1 (journal.jsonl)', 'process');
    tb.worldline('orca', 'Orca mailbox', 'service');
    tb.worldline('coordinator', 'coordinator', 'lane');
    tb.worldline('v2', 'foreman loop v2 (intents.jsonl)', 'process');
    const voice = mail.filter((m) => (m.subject ?? '').startsWith('foreman page')).map((m) => ({ ...m, t: parseTime(m.created_at) }));
    let heard = null, lastV1 = null, mailedV1 = null;
    let cycle = 0;
    for (const r of old) {
        const t = r.t * 1000;
        if (r.kind === 'change') {
            cycle++;
            const entity = `foreman:${r.card}:${cycle}`;
            // The person wrote before the loop heard it; the trace knows only
            // that upper bound, and says so.
            const said = tb.add({ t, w: 'person', kind: 'speech', entity, mark: 'accept', label: `writes ${r.chars} characters on the foreman page`, data: { card: r.card, chars: r.chars, class: 'foreman voice → Orca', time_is: 'upper bound: when the loop heard it' } });
            heard = tb.add({ t, w: 'v1', kind: 'change', entity, parents: [said], label: `hears card ${r.card} (${r.chars} chars); holds it in memory through the quiet window`, data: r });
            lastV1 = heard;
        } else if (r.kind === 'mailed') {
            const entity = `foreman:${old.filter((x) => x.kind === 'change').slice(-1)[0]?.card}:${cycle}`;
            // The Orca delivery this mailed line answers: the voice message
            // nearest at or before it.
            const m = voice.filter((v) => v.t <= t + 1500).sort((a, b) => b.t - a.t)[0];
            let deliver = null;
            if (m) {
                deliver = tb.add({ t: Math.max(m.t, heard ? tb.events.find((e) => e.id === heard).t : 0), w: 'orca', kind: 'delivered', entity, mark: 'evidence', parents: [heard], label: `Orca holds message ${m.id}: "${m.subject}"`, data: { message: m.id, created_at: m.created_at, chars: (m.body ?? '').length } });
                tb.add({ t: Math.max(parseTime(m.delivered_at ?? m.created_at), m.t), w: 'coordinator', kind: 'receive', entity, parents: [deliver], label: 'the coordinator\'s mailbox has it' });
            }
            mailedV1 = tb.add({ t, w: 'v1', kind: 'mailed', entity, mark: 'claim', parents: [deliver ?? heard], label: `logs mailed (${r.parts} part)`, data: r });
            lastV1 = mailedV1;
        } else if (r.kind === 'start') {
            lastV1 = tb.add({ t, w: 'v1', kind: 'start', mark: 'start', label: `starts, cursor ${r.cursor}`, data: r });
        }
    }
    for (const r of now) {
        const t = r.t * 1000;
        const parents = r.k === 'migrated' && mailedV1 ? [mailedV1, lastV1] : r.k === 'start' && lastV1 ? [] : [];
        const label = r.k === 'start' ? `#${r.seq} starts: cursor ${r.cursor}, ${r.open_mail} open mail, ${r.pending} pending`
            : r.k === 'status' ? `#${r.seq} adopts the status card ${String(r.id).slice(0, 8)} (key ${r.key})`
                : r.k === 'migrated' ? `#${r.seq} reads v1's journal: lost ${JSON.stringify(r.lost)} (its last change was mailed)`
                    : `#${r.seq} ${r.k}`;
        tb.add({ t, w: 'v2', kind: r.k, mark: r.k === 'start' ? 'start' : undefined, parents, label, data: { seq: r.seq, k: r.k } });
    }
    return tb.sortCausal().build();
}
