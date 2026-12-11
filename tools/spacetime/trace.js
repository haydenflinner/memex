// The execution trace: one run's events, where each happened, when, and
// what caused it. Spec chapter "Spacetime" (spec/chapters/16-spacetime.typ).
//
// A trace is JSONL. The first line is the header, every other line one
// event, in an order where each event comes after all of its causes:
//
//   {"spacetime":1, "trace":"…", "title":"…", "clock":"wall-ms"|"logical",
//    "determinism":"recorded"|"replayable"|"planned", "source":{…},
//    "worldlines":[{"id":"…", "label":"…", "kind":"person|process|service|lane|branch"}]}
//   {"id":"e1", "t":1796435590794, "w":"keyboard", "kind":"typing_started",
//    "parents":[], "entity":"capture:01a243e7", "mark":"accept", "label":"…", "data":{…}}
//
// An event's worldline is the actor it happened on (a process, a person,
// an agent lane, a search branch). Events on one worldline are ordered by
// their place in the file (program order); `parents` names the causes on
// other worldlines, or on its own when a branch forks. Happens-before is
// the transitive closure of program order and parents.
//
// Marks give the measures their ends: `accept` (the problem is taken on),
// `claim` (the worker says it is done), `evidence` (a check outside the
// worker confirms it), and `branch`, `crash`, `replay`, `fail`, `end`.
import { createHash } from 'node:crypto';

export const MARKS = ['accept', 'claim', 'evidence', 'branch', 'crash', 'replay', 'fail', 'end', 'start'];

export function parseTrace(text) {
    const lines = text.split('\n').filter((l) => l.trim() !== '');
    if (lines.length === 0) throw new Error('empty trace');
    const header = JSON.parse(lines[0]);
    if (header.spacetime !== 1) throw new Error('not a spacetime trace (header.spacetime != 1)');
    const events = lines.slice(1).map((l, i) => {
        try {
            return JSON.parse(l);
        } catch (e) {
            throw new Error(`line ${i + 2}: ${e.message}`);
        }
    });
    return { header, events };
}

export function serialize({ header, events }) {
    return [header, ...events].map((r) => JSON.stringify(r)).join('\n') + '\n';
}

// r[impl spacetime.trace.order]
// r[impl spacetime.trace.parents]
// r[impl spacetime.replay.boundary]
// Every check returns a list of problems; an empty list is a valid trace.
export function validate({ header, events }) {
    const errs = [];
    const lanes = new Set((header.worldlines ?? []).map((w) => w.id));
    if (!['wall-ms', 'logical'].includes(header.clock)) errs.push(`header: clock must be wall-ms or logical, not ${header.clock}`);
    if (!['recorded', 'replayable', 'planned'].includes(header.determinism)) errs.push(`header: determinism must be recorded, replayable or planned`);
    if (!header.trace) errs.push('header: no trace id');
    const seen = new Map();
    const lastT = new Map();
    events.forEach((e, i) => {
        const at = `event ${i + 1} (${e.id})`;
        if (typeof e.id !== 'string' || e.id === '') errs.push(`${at}: no id`);
        if (seen.has(e.id)) errs.push(`${at}: id used twice`);
        if (typeof e.t !== 'number' || !Number.isFinite(e.t)) errs.push(`${at}: t is not a number`);
        if (!lanes.has(e.w)) errs.push(`${at}: worldline ${e.w} is not in the header`);
        if (!e.kind) errs.push(`${at}: no kind`);
        if (e.mark && !MARKS.includes(e.mark)) errs.push(`${at}: unknown mark ${e.mark}`);
        for (const p of e.parents ?? []) {
            if (!seen.has(p)) errs.push(`${at}: parent ${p} is not an earlier event`);
        }
        // Program order: one worldline's clock does not run backwards.
        // (Across worldlines, clocks may skew; that is shown, not refused.)
        if (lastT.has(e.w) && e.t < lastT.get(e.w)) errs.push(`${at}: t runs backwards on ${e.w}`);
        lastT.set(e.w, e.t);
        seen.set(e.id, i);
    });
    return errs;
}

// The causal graph: for each event, its direct causes (program-order
// predecessor plus parents) and direct effects.
export function graph({ events }) {
    const index = new Map(events.map((e, i) => [e.id, i]));
    const causes = events.map(() => []);
    const effects = events.map(() => []);
    const lastOn = new Map();
    events.forEach((e, i) => {
        const prev = lastOn.get(e.w);
        const cs = new Set(prev === undefined ? [] : [prev]);
        for (const p of e.parents ?? []) if (index.has(p)) cs.add(index.get(p));
        for (const c of cs) {
            causes[i].push(c);
            effects[c].push(i);
        }
        lastOn.set(e.w, i);
    });
    return { index, causes, effects };
}

// r[impl spacetime.cone]
// The past cone of an event (everything that happened before it) and its
// future cone (everything it could have influenced), as sets of indices.
export function cone(g, i, dir) {
    const next = dir === 'past' ? g.causes : g.effects;
    const out = new Set();
    const stack = [i];
    while (stack.length) {
        const j = stack.pop();
        for (const k of next[j]) if (!out.has(k)) { out.add(k); stack.push(k); }
    }
    return out;
}

// r[impl spacetime.replay.digest]
// A digest of the trace's shape: the fields named, in file order. Two runs
// of a deterministic system give the same digest over the fields that do
// not hold the clock; a recorded run is compared only with itself.
export function digest({ events }, fields = ['id', 'w', 'kind', 'parents', 'entity', 'mark', 'data']) {
    const h = createHash('sha256');
    for (const e of events) {
        const o = {};
        for (const f of fields) if (e[f] !== undefined) o[f] = e[f];
        h.update(canonical(o));
        h.update('\n');
    }
    return h.digest('hex');
}

export function canonical(v) {
    if (Array.isArray(v)) return '[' + v.map(canonical).join(',') + ']';
    if (v && typeof v === 'object') {
        return '{' + Object.keys(v).sort().map((k) => JSON.stringify(k) + ':' + canonical(v[k])).join(',') + '}';
    }
    return JSON.stringify(v);
}

// r[impl spacetime.measure.tte]
// Time to evidence, per entity: from its first `accept` event to its first
// `evidence` event that the accept happens before. `claim` gives the
// time to claim beside it. A run with a claim and no evidence has no time
// to evidence: a claim is not a check.
export function measures(trace) {
    const g = graph(trace);
    const ev = trace.events;
    const byEntity = new Map();
    ev.forEach((e, i) => {
        if (!e.entity || !['accept', 'claim', 'evidence'].includes(e.mark)) return;
        if (!byEntity.has(e.entity)) byEntity.set(e.entity, { entity: e.entity });
        const m = byEntity.get(e.entity);
        if (m[e.mark] === undefined) m[e.mark] = i;
    });
    const out = [];
    for (const m of byEntity.values()) {
        if (m.accept === undefined) continue;
        const past = (i) => i !== undefined && cone(g, i, 'past').has(m.accept);
        const a = ev[m.accept];
        const row = { entity: m.entity, label: a.label ?? m.entity, accept: a.t };
        if (past(m.claim)) row.toClaim = ev[m.claim].t - a.t;
        if (past(m.evidence)) row.toEvidence = ev[m.evidence].t - a.t;
        if (a.data?.class) row.class = a.data.class;
        out.push(row);
    }
    return out;
}

// The world record of each class: the least time to evidence.
export function records(rows) {
    const best = new Map();
    for (const r of rows) {
        if (r.toEvidence === undefined) continue;
        const c = r.class ?? 'all';
        if (!best.has(c) || r.toEvidence < best.get(c).toEvidence) best.set(c, r);
    }
    return [...best.entries()].map(([c, r]) => ({ class: c, ...r }));
}

// A small builder the adapters share: it keeps ids unique and the file in
// causal order, because an event can name only parents already added.
export class TraceBuilder {
    constructor(header) {
        this.header = { spacetime: 1, worldlines: [], ...header };
        this.events = [];
        this.lanes = new Map(this.header.worldlines.map((w) => [w.id, w]));
        this.n = 0;
    }
    worldline(id, label, kind = 'process', extra = {}) {
        if (!this.lanes.has(id)) {
            const w = { id, label, kind, ...extra };
            this.lanes.set(id, w);
            this.header.worldlines.push(w);
        }
        return id;
    }
    add(e) {
        const ev = { id: e.id ?? `e${++this.n}`, t: e.t, w: e.w, kind: e.kind, parents: (e.parents ?? []).filter(Boolean) };
        for (const k of ['entity', 'mark', 'label', 'data']) if (e[k] !== undefined && e[k] !== null) ev[k] = e[k];
        this.events.push(ev);
        return ev.id;
    }
    // Events gathered out of order (wall-clock sources): put them in an
    // order where every parent comes first, earliest time first among the
    // ready ones (ties in insertion order). Clocks of two sources can skew,
    // so a cause may carry a later time than its effect; the order still
    // puts the cause first, and the viewer shows the skew.
    sortCausal() {
        const ev = this.events;
        const idx = new Map(ev.map((e, i) => [e.id, i]));
        const waiting = ev.map((e) => (e.parents ?? []).filter((p) => idx.has(p)).length);
        const kids = ev.map(() => []);
        ev.forEach((e, i) => { for (const p of e.parents ?? []) if (idx.has(p)) kids[idx.get(p)].push(i); });
        const ready = [];
        ev.forEach((_, i) => { if (waiting[i] === 0) ready.push(i); });
        const out = [];
        const better = (a, b) => ev[a].t - ev[b].t || a - b;
        while (ready.length) {
            let bi = 0;
            for (let k = 1; k < ready.length; k++) if (better(ready[k], ready[bi]) < 0) bi = k;
            const i = ready.splice(bi, 1)[0];
            out.push(ev[i]);
            for (const k of kids[i]) if (--waiting[k] === 0) ready.push(k);
        }
        if (out.length !== ev.length) throw new Error(`trace ${this.header.trace}: a cycle in parents`);
        this.events = out;
        return this;
    }
    build() {
        const tr = { header: this.header, events: this.events };
        const errs = validate(tr);
        if (errs.length) throw new Error(`invalid trace ${this.header.trace}:\n  ${errs.slice(0, 10).join('\n  ')}`);
        return tr;
    }
}
