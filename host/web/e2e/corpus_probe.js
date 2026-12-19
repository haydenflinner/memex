// What a reader sees as an error on an open page, and how long to wait
// for the page to settle before reading it. Shared by the corpus
// sweeps: `corpus_open_try.lina` (errors only) and
// `corpus_invariants_try.lina` (errors plus layout, phone and load-time
// invariants), so both count the same things.

/// Pages whose failing checks are their subject: an exercise stub whose
/// checks start red until the reader writes the answer, or a homework
/// submission a grader is meant to catch. Only failing checks are
/// allowed there. A compile error, a prose failure or anything else
/// on such a page still counts.
export const INTENT = [
    // LPHW 26 hands the reader a broken file to repair: its compile
    // error is the exercise, so it alone may show one
    [/^lphw\/lphw-26$/, 'Learn Nina the Hard Way 26: the reader fixes a broken file, so it starts with a compile error', ['compile', 'dom-errval', 'check-fail', 'dom-ckfail']],
    [/^htc\/htc-/, 'How to Code exercise: the checks start red until the reader writes the answer'],
    [/^lphw\/lphw-/, 'Learn Nina the Hard Way exercise: the checks start red until the reader writes the answer'],
    [/^dcic\/dcic-/, 'DCIC exercise: the checks start red until the reader writes the answer'],
    [/^art\/art-/, 'Drawing with Nina "Try it" exercise: the checks start red until the reader draws the answer'],
    [/^onramp\/from-/, 'onramp exercise or quiz: a check is red until the reader answers it'],
    [/^applied\/shelf-statics$/, 'workbook questions: a check is red until the reader answers it'],
    [/-hw$/, 'homework starter: the reader makes these checks pass'],
    [/^(bob|dan|eli|fay|gus|hank)\/hw[0-9]$/, 'a student submission with the bug the grader is built to catch'],
];
const EXERCISE_KINDS = new Set(['check-fail', 'dom-ckfail']);
/// The reason a record's errors are the page's subject, or null.
export function intent(r) {
    if (!r.kinds.length) return null;
    const hit = INTENT.find(([re]) => re.test(r.name));
    if (!hit) return null;
    const ok = hit[2] ? new Set(hit[2]) : EXERCISE_KINDS;
    return r.kinds.every((k) => ok.has(k)) ? hit[1] : null;
}

/// Everything a reader could see as an error, read from app state and
/// the DOM. `sig` is the part that moves while the page settles.
export const SNAP = `(() => {
    const L = window.__lit;
    const cards = L.cards ?? [];
    const txt = (e) => (e.textContent ?? '').replace(/\\s+/g, ' ').trim().slice(0, 400);
    const cardOf = (e) => e.closest('[data-card-id]')?.getAttribute('data-card-id') ?? null;
    const prose = cards.filter((c) => c.kind === 'prose' && !c.hidden && (c.text ?? '').trim());
    const bmp = L.proseBmp ?? {};
    const proseFail = [];
    const proseRaw = [];
    for (const f of document.querySelectorAll('.prosefail')) {
        const id = cardOf(f);
        const c = cards.find((x) => x.id === id);
        if (!c || !(c.text ?? '').trim()) continue;
        const dg = f.querySelector('.diag');
        if (dg) proseFail.push({ card: id, msg: txt(dg).replace(/ ?▸ details$/, ''), head: (c.text ?? '').slice(0, 80) });
        else proseRaw.push({ card: id, head: (c.text ?? '').slice(0, 80) });
    }
    const resolved = prose.every((c) => bmp[c.id] || proseFail.some((p) => p.card === c.id));
    const all = (sel) => [...document.querySelectorAll(sel)];
    const inCard = (sel) => all(sel).map((e) => ({ card: cardOf(e), msg: txt(e) }));
    const dom = {
        errval: inCard('.card .cm-errval'),
        // a top-level statement that faulted, or one that did not run
        // because a name it needs failed: shown as a ghost on its line
        warnval: inCard('.card .cm-warnval'),
        ckfail: all('.card .cm-ck-fail').length,
        charterr: inCard('.charterr'),
        simfail: inCard('.card .simfail'),
        rperr: inCard('.rperr'),
        tperr: inCard('.tperr'),
        replerr: inCard('.card .replerr'),
        jsbad: inCard('.card .jsbad, .card .jserr'),
        diag: all('.diag:not(.warn)').filter((e) => !e.closest('.prosefail')).map((e) => ({ card: cardOf(e), msg: txt(e) })),
        booterr: inCard('.booterr'),
    };
    const st = document.querySelector('.status');
    const status = st ? { text: txt(st), title: (st.getAttribute('title') ?? '').slice(0, 400) } : null;
    const rep = L.report;
    const report = rep && rep !== window.__swRep
        ? {
              compileError: rep.compileError ? String(rep.compileError).slice(0, 1500) : null,
              // a todo check is an exercise's unanswered task, not
              // an error: it counts in todos, never in fails
              fails: (rep.results ?? []).filter((r) => !r.ok && !r.todo).map((r) => ({ name: r.name, line: r.line, page: r.page ?? null, msg: String(r.message ?? '').slice(0, 300), left: String(r.left ?? '').slice(0, 120), right: String(r.right ?? '').slice(0, 120) })),
              todos: (rep.results ?? []).filter((r) => r.todo).length,
              total: (rep.results ?? []).length,
          }
        : null;
    const ce = L.compileError ? String(L.compileError).slice(0, 1500) : null;
    let tourErr = null;
    try { tourErr = L.tour?.err?.() ?? null; } catch {}
    const sig = JSON.stringify([Object.keys(bmp).length, proseFail.length, proseRaw.length, !!report, report?.fails.length, ce?.length, status?.text, Object.values(dom).map((v) => (Array.isArray(v) ? v.length : v))]);
    return { page: L.doc?.name?.() ?? null, cards: cards.length, prose: prose.length, resolved, reportIn: !!report, proseFail, proseRaw, dom, status, report, compileError: ce, tourErr, sig };
})()`;

/// Console lines about this machine, not about the page: the dev
/// bundle's stamp check (`pkg-lite is stale` whenever any agent has
/// uncommitted Rust in the tree) and the boot's probes for same-machine
/// companions (ink OCR on :7347, the diffuser behind /__diff), which
/// only a dev box runs and which fail when the companion is not up.
/// A worktree whose racer wasm was never built (setup-worktree.sh step 6
/// failed) says so on every racer page; that is the checkout, not the page.
/// Kept in the record as `consoleEnv`, never counted.
export const CONSOLE_ENV = [
    /^\[wasm\] pkg(-lite)? is stale: /,
    /^Failed to load resource: .*127\.0\.0\.1:7347\/health/,
    /^Failed to load resource: .*\/__diff\/health/,
    /racer is not built here \(npm run wasm:racer/,
];

/// A status line that reports trouble. Plain notices ("opened x",
/// "saved") do not count. Neither does `live: lint warnings in [[kit]]`:
/// an included page's lint (an unused binding, a dead branch) is advice
/// for that page's author, the page still compiled and ran, and the
/// warnings come and go with the order the kits load in. The corpus
/// gate's `DSA_LINT_REPORT=1` is where lint is measured.
export const LINT_ONLY = /^live: lint warnings in /;
export const statusBad = (s) =>
    !!s && !LINT_ONLY.test(s.text) && (/^live:/.test(s.text) || /\b(error|failed|failure|panic|trap|cannot|can't|undefined|not found)\b/i.test(s.text));


const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// Wait for the open page to settle and return its last snapshot. Settled
/// means the check run for this page has landed, every prose card has a
/// bake or a diagnostic, and nothing moved for 800 ms. A page that never
/// resolves stops at `settleCap` (or `proseCap` while prose still waits
/// for the worker) with what it shows then. `settled` says which.
export async function settlePage(d, { settleCap = 10000, proseCap = 35000 } = {}) {
    let snap = null;
    let lastSig = null;
    let stableSince = Date.now();
    const tSettle = Date.now();
    for (;;) {
        try {
            snap = await d.eval(SNAP, false, 10000);
        } catch (e) {
            snap = snap ?? { error: String(e?.message ?? e).slice(0, 300) };
        }
        const now = Date.now();
        if (snap?.sig !== lastSig) {
            lastSig = snap?.sig;
            stableSince = now;
        }
        const quiet = now - stableSince;
        if (snap?.reportIn && snap?.resolved && quiet >= 800) break;
        // Prose typesets on the same worker as the checks, so a page
        // with slow checks shows raw prose for a while. Give it the
        // check limit (30 s) before calling that raw prose an error.
        const waiting = snap && !snap.error && !snap.resolved;
        if (!waiting && quiet >= 3000 && now - tSettle >= 3000) break;
        if (now - tSettle >= (waiting ? proseCap : settleCap)) break;
        await sleep(200);
    }
    return { snap, settled: !!(snap?.reportIn && snap?.resolved), quietAt: stableSince - tSettle };
}

/// The error kinds a snapshot shows, in the sweep's vocabulary
/// (`prose-fail`, `compile`, `check-fail`, `dom-errval`, `status`, ...).
/// Console lines are the caller's: it knows which ones belong to this page.
export function snapKinds(snap) {
    const kinds = [];
    if (snap?.error) kinds.push('snapshot');
    if (snap?.proseFail?.length) kinds.push('prose-fail');
    if (snap?.proseRaw?.length) kinds.push('prose-raw');
    if (snap?.compileError) kinds.push('compile');
    if (snap?.report?.compileError && !snap?.compileError) kinds.push('check-compile');
    if (snap?.report?.fails?.length) kinds.push('check-fail');
    for (const [k, v] of Object.entries(snap?.dom ?? {})) if (Array.isArray(v) ? v.length : v) kinds.push(`dom-${k}`);
    if (statusBad(snap?.status)) kinds.push('status');
    // not an error (see LINT_ONLY); callers count it apart
    else if (snap?.status && LINT_ONLY.test(snap.status.text)) kinds.push('lint');
    if (snap?.tourErr) kinds.push('tour');
    return kinds;
}
