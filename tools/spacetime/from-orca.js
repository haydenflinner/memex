// An Orca orchestration run as an execution trace: the coordinator and
// every worker lane as worldlines, each task's dispatch, every message as
// a send on one worldline and a receipt on another, and the commits that
// worker reports name as evidence.
//
// Evidence is checked, not taken on trust: a commit counts only when the
// worker's report names it, it is an ancestor of origin/master, and it was
// made after the dispatch. A report with no such commit is a claim.
import { execFileSync } from 'node:child_process';
import { TraceBuilder } from './trace.js';

export const parseTime = (s) => Date.parse(/[zZ]$|[+-]\d\d:\d\d$/.test(s) ? s.replace(' ', 'T') : s.replace(' ', 'T') + 'Z');

// The git side: which short shas exist, are in master, and when made.
export function gitOracle(repo, ref = 'origin/master') {
    const cache = new Map();
    return (sha) => {
        if (cache.has(sha)) return cache.get(sha);
        let r = null;
        try {
            const full = execFileSync('git', ['-C', repo, 'rev-parse', '--verify', '--quiet', `${sha}^{commit}`], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
            let inMaster = true;
            try {
                execFileSync('git', ['-C', repo, 'merge-base', '--is-ancestor', full, ref], { stdio: 'ignore' });
            } catch {
                inMaster = false;
            }
            const [ct, subject] = execFileSync('git', ['-C', repo, 'show', '-s', '--format=%ct%x00%s', full], { encoding: 'utf8' }).trim().split('\0');
            r = { sha: full.slice(0, 12), t: Number(ct) * 1000, subject, inMaster };
        } catch {
            r = null;
        }
        cache.set(sha, r);
        return r;
    };
}

const SHA = /\b[0-9a-f]{7,40}\b/g;
const short = (h) => h.replace(/^structworker_/, 'w:').replace(/^orca_session_id:/, 's:').slice(0, 12);

// r[impl spacetime.adapt.orca]
export function orcaTrace(run, { git = () => null, title } = {}) {
    const tb = new TraceBuilder({
        trace: `orca-${run.id}`,
        title: title ?? `Orca run ${run.id}`,
        clock: 'wall-ms',
        determinism: 'recorded',
        source: { kind: 'orca-orchestration', run: run.id, objective: (run.objective ?? '').slice(0, 120) },
    });
    const byDispatch = new Map(run.dispatches.map((d) => [d.id, d]));
    const byTask = new Map(run.tasks.map((t) => [t.id, t]));
    const dispatchOfTask = new Map();
    for (const d of run.dispatches) {
        // the latest dispatch of a task is the one that settled it
        const prev = dispatchOfTask.get(d.task_id);
        if (!prev || parseTime(d.dispatched_at) > parseTime(prev.dispatched_at)) dispatchOfTask.set(d.task_id, d);
    }
    // The root coordinator: whoever created the depth-1 dispatches.
    const coord = new Set([`run:${run.id}`]);
    for (const d of run.dispatches) if (d.depth === 1 && d.creator_handle) coord.add(d.creator_handle);
    const lane = (h) => {
        if (!h) return null;
        if (coord.has(h)) return tb.worldline('coordinator', 'coordinator', 'lane');
        if (h.startsWith('dispatch:')) {
            const d = byDispatch.get(h.slice(9));
            return d ? lane(d.assignee_handle) : tb.worldline(h, short(h), 'lane');
        }
        const kind = h.startsWith('structworker_') ? 'lane' : 'process';
        return tb.worldline(h, short(h), kind);
    };
    lane(`run:${run.id}`);
    // Orca stamps some records to the second and others to the
    // millisecond, so an effect can read a little earlier than its cause.
    // It is placed at its cause's time; the record keeps its own stamp.
    const tOf = new Map();
    const atLeast = (t, parents) => Math.max(t, ...parents.filter(Boolean).map((p) => tOf.get(p) ?? -Infinity));
    const add0 = tb.add.bind(tb);
    tb.add = (e) => { const id = add0(e); tOf.set(id, e.t); return id; };

    const created = new Map();
    for (const t of run.tasks) {
        const w = lane(t.created_by_terminal_handle) ?? 'coordinator';
        created.set(t.id, tb.add({
            t: parseTime(t.created_at), w, kind: 'task', entity: t.id,
            label: `task: ${t.task_title}`, data: { title: t.task_title, status: t.status },
        }));
    }
    const dispatched = new Map();
    const firstDispatch = new Set();
    // A worker that already held a dispatch in this run starts warm: its
    // worktree, build and context are there. Records compare like with like.
    const warm = new Set();
    const ds = [...run.dispatches].sort((a, b) => parseTime(a.dispatched_at) - parseTime(b.dispatched_at));
    for (const d of ds) {
        const task = byTask.get(d.task_id);
        const w = lane(d.assignee_handle);
        if (!w || !d.dispatched_at) continue;
        const parents = [created.get(d.task_id)];
        const prior = d.follow_up_of_dispatch_id || d.retry_of_dispatch_id;
        if (prior && dispatched.has(prior)) parents.push(dispatched.get(prior));
        const accept = !firstDispatch.has(d.task_id);
        firstDispatch.add(d.task_id);
        dispatched.set(d.id, tb.add({
            t: atLeast(parseTime(d.dispatched_at), parents), w, kind: d.follow_up_of_dispatch_id ? 'follow-up' : d.retry_of_dispatch_id ? 'retry' : 'dispatch',
            entity: d.task_id, mark: accept ? 'accept' : undefined, parents,
            label: `${accept ? 'takes' : 'resumes'}: ${task?.task_title ?? d.task_id}`,
            data: { dispatch: d.id, class: warm.has(d.assignee_handle) ? 'Orca task, warm lane' : 'Orca task, fresh lane', depth: d.depth, status: d.status },
        }));
        warm.add(d.assignee_handle);
    }
    const sends = new Map();
    const mail = [...run.mail].sort((a, b) => (a.sequence ?? 0) - (b.sequence ?? 0));
    let evidence = 0, claims = 0;
    for (const m of mail) {
        const from = lane(m.from_handle) ?? 'coordinator';
        const to = lane(m.to_handle);
        const t = parseTime(m.created_at);
        let payload = {};
        try { payload = m.payload ? JSON.parse(m.payload) : {}; } catch { payload = {}; }
        const entity = payload.taskId ?? undefined;
        const parents = [];
        if (m.thread_id && sends.has(m.thread_id)) parents.push(sends.get(m.thread_id).recv ?? sends.get(m.thread_id).send);
        let mark;
        if (m.type === 'worker_done') {
            const outcome = payload.outcome ?? 'unknown';
            const d = payload.dispatchId ? byDispatch.get(payload.dispatchId) : dispatchOfTask.get(entity);
            const since = d ? parseTime(d.dispatched_at) : 0;
            // Evidence: the newest commit the report names that is in master
            // and was made after the dispatch.
            const named = [...new Set((m.body ?? '').match(SHA) ?? [])].map(git).filter(Boolean);
            const landed = named.filter((c) => c.inMaster && c.t >= since && c.t <= t + 60_000).sort((a, b) => a.t - b.t);
            if (outcome === 'succeeded' && landed.length && entity) {
                const c = landed[landed.length - 1];
                tb.add({
                    t: Math.min(c.t, t), w: from, kind: 'commit', entity, mark: 'evidence',
                    label: `commit ${c.sha.slice(0, 9)}: ${c.subject}`,
                    data: { sha: c.sha, subject: c.subject, check: 'named in the report, ancestor of origin/master, made after the dispatch', commits: landed.length },
                });
                evidence++;
            }
            mark = outcome === 'succeeded' ? 'claim' : 'fail';
            claims++;
        }
        const send = tb.add({
            t, w: from, kind: m.type, entity, mark, parents,
            label: `${m.type}: ${m.subject ?? ''}`.slice(0, 160),
            data: { message: m.id, to: short(m.to_handle ?? ''), priority: m.priority === 'high' ? 'high' : undefined, outcome: payload.outcome },
        });
        let recv;
        if (to && to !== from) {
            recv = tb.add({
                t: Math.max(parseTime(m.delivered_at ?? m.created_at), t), w: to, kind: 'receive', entity, parents: [send],
                label: `receives ${m.type}: ${m.subject ?? ''}`.slice(0, 160), data: { message: m.id },
            });
        }
        sends.set(m.id, { send, recv });
    }
    for (const t of run.tasks) {
        if (!t.completed_at) continue;
        let r = {};
        try { r = t.result ? JSON.parse(t.result) : {}; } catch { r = {}; }
        const parents = [created.get(t.id)];
        if (r.messageId && sends.has(r.messageId)) parents.push(sends.get(r.messageId).recv ?? sends.get(r.messageId).send);
        tb.add({
            t: atLeast(parseTime(t.completed_at), parents), w: 'coordinator', kind: 'task-settled', entity: t.id, parents,
            label: `settled (${r.outcome ?? t.status}): ${t.task_title}`, data: { outcome: r.outcome ?? t.status },
        });
    }
    tb.header.counts = { tasks: run.tasks.length, dispatches: run.dispatches.length, messages: run.mail.length, reports: claims, evidenced: evidence };
    return tb.sortCausal().build();
}
