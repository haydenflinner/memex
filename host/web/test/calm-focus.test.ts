// node test/calm-focus.test.ts
// End-to-end WASM verification for calm-focus-kit.lina, calm-focus.memex,
// and medito-club.memex: 28-minute Pomodoro shield, engagement EWMA + decay,
// urgent breakthrough, digest rollover, live #m.* bindings, and rendered charts.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import init, { PageHandle } from '../../wasm/pkg/literate_wasm.js';
import { parseChapter, type ChapterCell } from '../src/chapter.ts';
import { assembleSource } from '../src/assemble.ts';
import { ownSource, warmedResolver, web } from '../scripts/pagesrc.ts';

await init({ module_or_path: readFileSync(join(web, '../wasm/pkg/literate_wasm_bg.wasm')) });

let passed = 0;
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    if (ok) passed++;
    else failed++;
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${ok || !detail ? '' : ` — ${detail}`}`);
};

const lessonsDir = join(web, 'lessons');

async function assemblePath(filePath: string) {
    const raw = readFileSync(filePath, 'utf8');
    const isProg = /\.lina(as)?$/.test(filePath);
    const cells: ChapterCell[] = isProg ? [{ kind: 'code', text: raw }] : parseChapter(raw);
    const own = ownSource(cells);
    const resolve = await warmedResolver([dirname(filePath)], own);
    const assembled = assembleSource(cells, own, resolve);
    return { raw, cells, ...assembled };
}

function proseBindings(cells: ChapterCell[]): string[] {
    const found = new Set<string>();
    const re = /#m\.([A-Za-z_][A-Za-z0-9_]*)/g;
    for (const c of cells) {
        if (c.kind !== 'prose') continue;
        let m: RegExpExecArray | null;
        while ((m = re.exec(c.text)) !== null) {
            found.add(m[1]);
        }
    }
    return [...found].sort();
}

// 1. Verify calm-focus-kit.lina directly
{
    const kit = await assemblePath(join(lessonsDir, 'calm-focus-kit.lina'));
    const rep = JSON.parse(new PageHandle().runChecksSource(kit.src));
    check('calm-focus-kit compiles cleanly', rep.compileError === null, rep.compileError ?? '');
    check('calm-focus-kit zero warnings', (rep.compileWarnings ?? []).length === 0, JSON.stringify(rep.compileWarnings));
    check('calm-focus-kit zero missing includes', kit.missing.length === 0, kit.missing.join(', '));
    const allOk = (rep.results ?? []).length >= 18 && rep.results.every((r: { ok: boolean }) => r.ok);
    check(`calm-focus-kit checks pass (${rep.summary})`, allOk);
}

// 2. Verify calm-focus.memex: checks, #m.* bindings, and 4 rendered charts
{
    const page = await assemblePath(join(lessonsDir, 'calm-focus.memex'));
    const rep = JSON.parse(new PageHandle().runChecksSource(page.src));
    check('calm-focus.memex compiles cleanly', rep.compileError === null, rep.compileError ?? '');
    check('calm-focus.memex zero warnings', (rep.compileWarnings ?? []).length === 0, JSON.stringify(rep.compileWarnings));
    check('calm-focus.memex zero missing includes', page.missing.length === 0, page.missing.join(', '));
    // The page runs its own 24 checks. The kit's checks run on the kit
    // alone (use.defs), in step 1.
    const allOk = (rep.results ?? []).length >= 24 && rep.results.every((r: { ok: boolean }) => r.ok);
    check(`calm-focus.memex checks pass (${rep.summary})`, allOk);

    const live = JSON.parse(new PageHandle().liveDrawsSource(page.src, undefined, undefined, true));
    const env = live.env ?? {};
    const bindings = proseBindings(page.cells);
    check('calm-focus.memex has live #m.* bindings', bindings.length >= 10, `found ${bindings.length}`);
    for (const name of bindings) {
        const present = Object.prototype.hasOwnProperty.call(env, name) && env[name] !== undefined && env[name] !== null;
        check(`calm-focus.memex #m.${name} resolves`, present, present ? String(env[name]) : 'missing');
    }

    const byName = new Map<string, number>();
    for (const s of live.scenes ?? []) {
        byName.set(s.name, (s.prims ?? []).length);
    }
    for (const sceneName of ['live_pomodoro_shield', 'live_triage_board', 'live_week_collapse', 'live_daily_digest']) {
        const n = byName.get(sceneName) ?? 0;
        check(`calm-focus.memex renders ${sceneName} (${n} prims)`, n >= 25, `got ${n}`);
    }
}

// 3. Verify medito-club.memex: checks, #m.* bindings, and 2 rendered charts
{
    const page = await assemblePath(join(lessonsDir, 'medito-club.memex'));
    const rep = JSON.parse(new PageHandle().runChecksSource(page.src));
    check('medito-club.memex compiles cleanly', rep.compileError === null, rep.compileError ?? '');
    check('medito-club.memex zero warnings', (rep.compileWarnings ?? []).length === 0, JSON.stringify(rep.compileWarnings));
    check('medito-club.memex zero missing includes', page.missing.length === 0, page.missing.join(', '));
    // The page runs its own 15 checks; the kit's run on the kit alone.
    const allOk = (rep.results ?? []).length >= 15 && rep.results.every((r: { ok: boolean }) => r.ok);
    check(`medito-club.memex checks pass (${rep.summary})`, allOk);

    const live = JSON.parse(new PageHandle().liveDrawsSource(page.src, undefined, undefined, true));
    const env = live.env ?? {};
    const bindings = proseBindings(page.cells);
    check('medito-club.memex has live #m.* bindings', bindings.length >= 6, `found ${bindings.length}`);
    for (const name of bindings) {
        const present = Object.prototype.hasOwnProperty.call(env, name) && env[name] !== undefined && env[name] !== null;
        check(`medito-club.memex #m.${name} resolves`, present, present ? String(env[name]) : 'missing');
    }

    const byName = new Map<string, number>();
    for (const s of live.scenes ?? []) {
        byName.set(s.name, (s.prims ?? []).length);
    }
    for (const sceneName of ['live_club_board', 'live_club_reminders']) {
        const n = byName.get(sceneName) ?? 0;
        check(`medito-club.memex renders ${sceneName} (${n} prims)`, n >= 25, `got ${n}`);
    }
}

// 4. Targeted edge-case unit scenarios executed through WASM Mimas
{
    const probeSrc = `
use "calm-focus-kit";

// A. Full 28m Pomodoro -> 5m Break -> Open cycle with held queue flush
let sh = shield_new();
let fan = SourcePolicy {
    id = "fan", label = "Fanfic", kind = "fanfic", granted = true,
    ewma = 0.85, opens = 9, ignores = 0, stale_days = 0, urgent_allowed = false,
};
let fam = SourcePolicy {
    id = "fam", label = "Family", kind = "family", granted = true,
    ewma = 0.90, opens = 10, ignores = 0, stale_days = 0, urgent_allowed = true,
};
let revoked_urg = SourcePolicy {
    id = "rev", label = "Revoked", kind = "android-app", granted = false,
    ewma = 0.95, opens = 10, ignores = 0, stale_days = 0, urgent_allowed = true,
};
let ev_fan = NotifEvent { id = "1", source_id = "fan", title = "Ch 44", urgent = false, in_pomodoro = true, day = "Mon", hour = 10 };
let ev_fam = NotifEvent { id = "2", source_id = "fam", title = "Call me now", urgent = true, in_pomodoro = true, day = "Mon", hour = 10 };
let ev_rev = NotifEvent { id = "3", source_id = "rev", title = "Spam urgent", urgent = true, in_pomodoro = true, day = "Mon", hour = 10 };

let d_fan = triage_with_shield(fan, ev_fan, sh);
let sh1 = apply_decision_to_shield(sh, d_fan);
check d_fan.action == "hold_until_break" && sh1.held_count == 1

let d_fam = triage_with_shield(fam, ev_fam, sh1);
let sh2 = apply_decision_to_shield(sh1, d_fam);
check d_fam.action == "interrupt_now" && sh2.urgent_breaks == 1

// Revoked source cannot break through even with urgent=true
check triage_with_shield(revoked_urg, ev_rev, sh2).action == "silent_archive"

// Tick 10m + 18m = 28m completes block #1, enters 5m break, and releases held alerts
let sh3 = shield_tick(sh2, 10);
check shield_is_focus(sh3) && shield_remaining(sh3) == 18 && sh3.held_count == 1
let sh4 = shield_tick(sh3, 18);
check shield_is_break(sh4) && shield_remaining(sh4) == 5 && sh4.held_count == 0 && sh4.total_focus_min == 28 && shield_blocks_done(sh4) == 1
// Now outside Focus(28m), engaged fanfic delivers immediately
check triage_with_shield(fan, ev_fan, sh4).action == "interrupt_now"

let sh5 = shield_tick(sh4, 5);
check shield_phase_name(sh5) == "Open" && shield_remaining(sh5) == 0

// B. Engagement EWMA ignore decay & digest rollover -> silent_archive + revoke hint
let app = SourcePolicy {
    id = "app", label = "Noisy App", kind = "android-app", granted = true,
    ewma = 0.70, opens = 3, ignores = 0, stale_days = 0, urgent_allowed = false,
};
let ev_app = NotifEvent { id = "a", source_id = "app", title = "Ping", urgent = false, in_pomodoro = false, day = "Tue", hour = 15 };
check triage_one(app, ev_app, false).action == "interrupt_now"

// 1 ignore: 0.70 * 0.65 = 0.455 -> rolls into daily digest!
let app1 = record_ignore(app);
check effective_score(app1) > 0.45 && effective_score(app1) < 0.46
check triage_one(app1, ev_app, false).action == "roll_into_daily_digest"
check !suggest_revoke(app1)

// 4 ignores total: 0.70 * 0.65^4 = 0.125 -> silent_archive + suggest_revoke
let app4 = record_ignore(record_ignore(record_ignore(app1)));
check effective_score(app4) < THRESH_ARCHIVE
check suggest_revoke(app4)
let d_app4 = triage_one(app4, ev_app, false);
check d_app4.action == "silent_archive" && d_app4.suggest_revoke

// C. Stale-day decay + re-engagement recovery
let idle5 = age_days(fan, 5); // 0.85 * 0.90^5 = 0.5019 -> digest
check effective_score(idle5) < THRESH_ALLOW && effective_score(idle5) >= THRESH_ARCHIVE
check triage_one(idle5, ev_fan, false).action == "roll_into_daily_digest"
let reengaged = record_open(idle5); // 0.35 + 0.65 * 0.5019 = 0.676 -> interrupt_now
check reengaged.stale_days == 0 && effective_score(reengaged) > THRESH_ALLOW
check triage_one(reengaged, ev_fan, false).action == "interrupt_now"
`;
    const resolve = await warmedResolver([lessonsDir], probeSrc);
    const { src, missing } = assembleSource([], probeSrc, resolve);
    const rep = JSON.parse(new PageHandle().runChecksSource(src));
    check('scenario suite compiles cleanly', rep.compileError === null, rep.compileError ?? '');
    check('scenario suite zero missing includes', missing.length === 0, missing.join(', '));
    const results = rep.results ?? [];
    for (const r of results) {
        check(`scenario: ${r.name}`, r.ok, r.message);
    }
}

console.log(`\ncalm-focus.test.ts: ${passed} passed, ${failed} failed`);
if (failed > 0) process.exit(1);
