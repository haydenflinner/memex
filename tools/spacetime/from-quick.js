// Nina Quick's capture pipeline as an execution trace.
//
// Source: the router's sent notices, ~/.nina/quick-orca-outbox/*.sent
// (host/quick/src/orca_route.rs). Each notice carries the capture key
// (a UUIDv7), the stage clock (host/quick/src/timing.rs `Stages`) and
// the Orca message id the send was answered with. With an Orca snapshot
// (collect-orca.lina) the adapter checks that the message is in Orca's
// mail, and only then marks the delivery as evidence.
//
// The capture's words are not copied into the trace: only their length.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { TraceBuilder } from './trace.js';

// The stage clock, in pipeline order, with the worldline each stage
// happens on and the stage that caused it.
const STAGES = [
    ['typing_started_ms', 'person', 'typing started', null],
    ['enter_pressed_ms', 'person', 'enter pressed', 'typing_started_ms'],
    ['journal_written_ms', 'quick', 'intent journaled (quick-queue.json)', 'enter_pressed_ms'],
    ['nina_insert_acknowledged_ms', 'thin', 'card inserted, insert_once acknowledged', 'journal_written_ms'],
    ['outbox_written_ms', 'quick', 'notice staged in the outbox', 'nina_insert_acknowledged_ms'],
    ['router_pickup_ms', 'router', 'router picked the notice up', 'outbox_written_ms'],
    ['orca_send_acknowledged_ms', 'orca', 'Orca delivered the mail', 'router_pickup_ms'],
    ['preview_requested_ms', 'person', 'asked to see it', null],
    ['user_visible_render_ms', 'quick', 'rendered where the person sees it', 'preview_requested_ms'],
];

export function readOutbox(dir) {
    return readdirSync(dir)
        .filter((f) => f.endsWith('.sent'))
        .map((f) => JSON.parse(readFileSync(join(dir, f), 'utf8')))
        .sort((a, b) => a.created_ms - b.created_ms);
}

// r[impl spacetime.adapt.quick]
export function quickTrace(notices, { orcaMail = null, source = '~/.nina/quick-orca-outbox' } = {}) {
    const mailById = new Map((orcaMail ?? []).map((m) => [m.id, m]));
    const tb = new TraceBuilder({
        trace: 'quick-captures',
        title: 'Nina Quick: every staged capture, keystroke to Orca',
        clock: 'wall-ms',
        determinism: 'recorded',
        source: { kind: 'quick-orca-outbox', path: source, code: 'host/quick/src/orca_route.rs' },
    });
    tb.worldline('person', 'the person', 'person');
    tb.worldline('quick', 'Nina Quick (capture window)', 'process');
    tb.worldline('thin', 'thin bridge (quick-notes page)', 'service');
    tb.worldline('router', 'Quick router', 'process');
    tb.worldline('orca', 'Orca mailbox', 'service');
    let skipped = 0;
    for (const n of notices) {
        const st = n.stages;
        if (!st || st.enter_pressed_ms == null) { skipped++; continue; }
        const entity = `capture:${n.key}`;
        const short = n.key.slice(-8);
        const ids = {};
        const mail = n.message_id ? mailById.get(n.message_id) : null;
        for (const [field, w, what, cause] of STAGES) {
            const t = st[field];
            if (t == null) continue;
            const parents = [];
            if (cause && ids[cause]) parents.push(ids[cause]);
            if (field === 'preview_requested_ms' && ids.orca_send_acknowledged_ms) parents.push(ids.orca_send_acknowledged_ms);
            let mark;
            if (field === 'enter_pressed_ms') mark = 'accept';
            if (field === 'orca_send_acknowledged_ms') mark = mail ? 'evidence' : 'claim';
            if (field === 'user_visible_render_ms') mark = 'end';
            const data = { stage: field.replace(/_ms$/, '') };
            if (field === 'enter_pressed_ms') Object.assign(data, { class: 'capture → Orca', chars: [...(n.text ?? '')].length, page: n.page, card: n.card });
            if (field === 'orca_send_acknowledged_ms') {
                Object.assign(data, { message: n.message_id ?? null, target: n.target });
                if (mail) data.orca_created_at = mail.created_at;
                else if (orcaMail) data.unverified = 'message id not in the Orca snapshot';
            }
            ids[field] = tb.add({ t, w, kind: data.stage, entity, mark, label: `${short}: ${what}`, parents, data });
        }
    }
    tb.header.skipped = { notices_without_stage_clock: skipped };
    return tb.sortCausal().build();
}
