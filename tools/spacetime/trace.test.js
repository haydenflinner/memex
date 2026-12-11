// Tests for the execution trace format, its adapters and the replay
// checks. Run: node --test tools/spacetime/
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { TraceBuilder, cone, digest, graph, measures, parseTrace, records, serialize, validate } from './trace.js';
import { quickTrace } from './from-quick.js';
import { orcaTrace } from './from-orca.js';
import { loadSolver, searchTrace } from './from-chrono.js';
import { compileExpr, parsePlace, placeTrace } from './from-place.js';

const HERE = dirname(fileURLToPath(import.meta.url));

function tiny() {
    const tb = new TraceBuilder({ trace: 'tiny', title: 't', clock: 'wall-ms', determinism: 'recorded' });
    tb.worldline('a', 'A'); tb.worldline('b', 'B');
    const a1 = tb.add({ t: 0, w: 'a', kind: 'ask', entity: 'x', mark: 'accept' });
    const b1 = tb.add({ t: 5, w: 'b', kind: 'work', parents: [a1] });
    tb.add({ t: 6, w: 'b', kind: 'say', entity: 'x', mark: 'claim' });
    const b3 = tb.add({ t: 9, w: 'b', kind: 'check', entity: 'x', mark: 'evidence' });
    tb.add({ t: 10, w: 'a', kind: 'read', parents: [b3] });
    tb.add({ t: 3, w: 'a', kind: 'idle' }); // out of order: sortCausal fixes it
    void b1;
    return tb.sortCausal().build();
}

// r[verify spacetime.trace.order]
test('a parent must come before its child, and a worldline clock never runs back', () => {
    const tr = tiny();
    assert.deepEqual(validate(tr), []);
    const bad = { header: tr.header, events: [...tr.events].reverse() };
    const errs = validate(bad);
    assert.ok(errs.some((e) => e.includes('is not an earlier event')), errs.join('\n'));
    assert.ok(errs.some((e) => e.includes('runs backwards')), errs.join('\n'));
});

// r[verify spacetime.trace.parents]
test('parents name earlier events; an unknown worldline is refused', () => {
    const tr = tiny();
    const e = { ...tr.events[1], id: 'zz', w: 'nowhere' };
    const errs = validate({ header: tr.header, events: [...tr.events, e] });
    assert.ok(errs.some((x) => x.includes('worldline nowhere')));
});

// r[verify spacetime.cone]
test('the past cone follows program order and parents; the future cone the reverse', () => {
    const tr = tiny();
    const g = graph(tr);
    const id = (k) => tr.events.findIndex((e) => e.kind === k);
    const past = cone(g, id('read'), 'past');
    for (const k of ['ask', 'work', 'say', 'check', 'idle']) assert.ok(past.has(id(k)), k);
    const fut = cone(g, id('ask'), 'future');
    assert.ok(fut.has(id('check')) && fut.has(id('read')));
    assert.ok(!cone(g, id('work'), 'past').has(id('idle')), 'idle is concurrent with work');
});

// r[verify spacetime.measure.tte]
test('time to evidence runs from accept to the first evidence in its future; a claim is not evidence', () => {
    const tr = tiny();
    const [m] = measures(tr);
    assert.equal(m.toClaim, 6);
    assert.equal(m.toEvidence, 9);
    assert.equal(records([m, { ...m, entity: 'y', toEvidence: 4 }])[0].toEvidence, 4);
    const noEv = { header: tr.header, events: tr.events.map((e) => (e.mark === 'evidence' ? { ...e, mark: undefined } : e)) };
    assert.equal(measures(noEv)[0].toEvidence, undefined);
});

// r[verify spacetime.replay.digest]
test('the digest ignores the clock, so equal runs of a deterministic system compare equal', () => {
    const tr = tiny();
    const shifted = { header: tr.header, events: tr.events.map((e) => ({ ...e, t: e.t + 1000 })) };
    assert.equal(digest(tr), digest(shifted));
    const changed = { header: tr.header, events: tr.events.map((e, i) => (i === 2 ? { ...e, kind: 'other' } : e)) };
    assert.notEqual(digest(tr), digest(changed));
    assert.equal(serialize(parseTrace(serialize(tr))), serialize(tr));
});

// r[verify spacetime.adapt.quick]
test('a capture notice becomes a chain of stages; delivery is evidence only when Orca holds the message', () => {
    const notice = {
        key: '01a243e7-c8d9-7334-8c04-ffefb15dac80', target: 'run:x', page: 'quick-notes', card: 'c', text: 'did you hear me?', created_ms: 1,
        message_id: 'msg_1', stages: { typing_started_ms: 100, enter_pressed_ms: 200, journal_written_ms: 200, nina_insert_acknowledged_ms: 900, outbox_written_ms: 910, router_pickup_ms: 1500, orca_send_acknowledged_ms: 2000, preview_requested_ms: null, user_visible_render_ms: null },
    };
    const withMail = quickTrace([notice], { orcaMail: [{ id: 'msg_1', created_at: '2026-12-05T00:00:00Z' }] });
    assert.deepEqual(validate(withMail), []);
    assert.equal(measures(withMail)[0].toEvidence, 1800);
    assert.ok(!JSON.stringify(withMail).includes('did you hear me'), 'the words stay out of the trace');
    const without = quickTrace([notice], { orcaMail: [] });
    assert.equal(measures(without)[0].toEvidence, undefined);
    assert.equal(measures(without)[0].toClaim, 1800);
});

// r[verify spacetime.adapt.orca]
test('an Orca report is evidence only through a commit in master made after the dispatch', () => {
    const run = {
        id: 'run_t', objective: 'o',
        tasks: [{ id: 'task_1', task_title: 'Do it', created_by_terminal_handle: 'structworker_c', created_at: '2026-12-01 00:00:00', completed_at: '2026-12-01T00:30:00.000Z', status: 'completed', result: '{"outcome":"succeeded","messageId":"msg_d"}' }],
        dispatches: [{ id: 'ctx_1', task_id: 'task_1', assignee_handle: 'structworker_w', creator_handle: 'structworker_c', depth: 1, dispatched_at: '2026-12-01 00:01:00', status: 'completed' }],
        mail: [
            { id: 'msg_d', sequence: 1, type: 'worker_done', from_handle: 'structworker_w', to_handle: 'run:run_t', subject: 'done', body: 'landed abc1234 and old0000', payload: '{"taskId":"task_1","dispatchId":"ctx_1","outcome":"succeeded"}', created_at: '2026-12-01T00:20:00Z', delivered_at: '2026-12-01T00:20:00Z' },
        ],
    };
    const t0 = Date.parse('2026-12-01T00:00:00Z');
    const git = (sha) => (sha === 'abc1234' ? { sha: 'abc1234', t: t0 + 15 * 60e3, subject: 's', inMaster: true } : null);
    const tr = orcaTrace(run, { git });
    assert.deepEqual(validate(tr), []);
    const [m] = measures(tr);
    assert.equal(m.toEvidence, 14 * 60e3, 'dispatch at 00:01, commit at 00:15');
    assert.equal(m.toClaim, 19 * 60e3);
    const notInMaster = orcaTrace(run, { git: (s) => (s === 'abc1234' ? { sha: s, t: t0 + 15 * 60e3, subject: 's', inMaster: false } : null) });
    assert.equal(measures(notInMaster)[0].toEvidence, undefined);
});

// r[verify spacetime.enumerate]
test('the instrumented search walks the same tree as the shipped Chronoportals solver', () => {
    const S = loadSolver(join(HERE, '../../vannevar/public/chronoportals/chrono.js'));
    for (const i of [0, 2]) {
        const tr = searchTrace(S, i);
        assert.deepEqual(validate(tr), []);
        assert.equal(tr.header.enumeration.same_as_solver, true, tr.header.title);
        // a second walk is the same trace: the search is deterministic
        assert.equal(digest(searchTrace(S, i)), digest(tr));
    }
    assert.equal(searchTrace(S, 2).header.enumeration.histories, 24, 'A ring of jinn stops at 24');
});

// r[verify spacetime.replay.boundary]
test('a trace must say whether it can be run again', () => {
    const tr = tiny();
    const errs = validate({ header: { ...tr.header, determinism: 'maybe' }, events: tr.events });
    assert.ok(errs.some((e) => e.includes('determinism')));
    const dir = join(HERE, 'corpus');
    for (const f of readdirSync(dir).filter((x) => x.startsWith('orca-') || x.startsWith('quick-'))) {
        assert.equal(parseTrace(readFileSync(join(dir, f), 'utf8')).header.determinism, 'recorded', f);
    }
});

// r[verify spacetime.crash.enumerate]
test('the corpus foreman run replayed with an equal digest and every crash history delivered once', () => {
    const h = parseTrace(readFileSync(join(HERE, 'corpus/foreman-crash-histories.trace.jsonl'), 'utf8')).header;
    assert.equal(h.determinism, 'replayable');
    assert.equal(h.replay.equal, true);
    assert.ok(h.enumeration.histories >= 12);
    assert.equal(h.enumeration.exactly_once, h.enumeration.histories);
    // the in-doubt branch leaves the same records as the delivered-not branch
    const by = new Map(h.enumeration.cases.map((c) => [c.case, c]));
    const doubt = h.enumeration.cases.find((c) => c.case.includes('Orca had delivered'));
    assert.equal(doubt.digest, by.get(doubt.case.replace(' · Orca had delivered', '')).digest);
});

function startPlace() {
    const ew = readFileSync(join(HERE, '../../host/web/evalworld/eval-world.lina'), 'utf8');
    const at = ew.indexOf('const START = "');
    return ew.slice(at + 15, ew.indexOf('";', at));
}

// r[verify spacetime.adapt.place]
test('the starting Place draws as a plan: 2 and 3 into + give 5, which the hand drops in the sink', () => {
    const tr = placeTrace(startPlace(), { trace: 'p', laps: 2 });
    assert.deepEqual(validate(tr), []);
    assert.equal(tr.header.determinism, 'planned');
    const sinks = tr.events.filter((e) => e.kind === 'sinks');
    assert.deepEqual(sinks.map((e) => e.data.value), [5, 5]);
    const rows = measures(tr);
    assert.deepEqual(rows.map((r) => r.toEvidence), [200.5, 200.5], 'every lap of the take takes the same frames');
});

// r[verify spacetime.level.compile]
test('compiling the Nina expression 2 + 3 gives back the shipped starting Place', () => {
    const a = parsePlace(compileExpr('2 + 3')), b = parsePlace(startPlace());
    assert.deepEqual(a.takes[0].carries, b.takes[0].carries);
    assert.deepEqual(a.things.machine, b.things.machine);
    assert.deepEqual(a.things.source, b.things.source);
    for (const [expr, want] of [['(1 + 2) * (3 + 4)', 21], ['2 * (3 + 4) - 10 / 5', 12], ['7', null]]) {
        const tr = placeTrace(compileExpr(expr), { trace: 'c', laps: 1 });
        assert.deepEqual(validate(tr), [], expr);
        const sink = tr.events.find((e) => e.kind === 'sinks');
        assert.equal(sink ? sink.data.value : null, want, expr);
    }
    assert.throws(() => compileExpr('2 +'), /unexpected end/);
    // The eval-world page's own checks become levels whose sink is the check.
    for (const [line, want] of [['check double(21.0) == 42.0', 42], ['check hyp(3.0, 4.0) == 5.0', 5]]) {
        const place = compileExpr(line);
        assert.match(place, new RegExp(`note the check wants ${want} in the sink`));
        const sink = placeTrace(place, { trace: 'k', laps: 1 }).events.find((e) => e.kind === 'sinks');
        assert.equal(sink.data.value, want, line);
    }
});

test('every trace in the corpus is valid', () => {
    const dir = join(HERE, 'corpus');
    for (const f of readdirSync(dir).filter((x) => x.endsWith('.trace.jsonl'))) {
        const tr = parseTrace(readFileSync(join(dir, f), 'utf8'));
        assert.deepEqual(validate(tr), [], f);
    }
});
