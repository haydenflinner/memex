<script lang="ts">
    // Nina's own operational readout. Cross-thread polling and aggregation live
    // in Mimas (`host/web/memex/ui/metricscard.svelte.lina`); only Vite's glob
    // and JSON fixture drop-in stay in this thin host shell.
    import { onMount } from 'svelte';
    import type { PageCard } from '../page';
    import fixture from './emitcov.fixture.json' with { type: 'json' };
    import { MetricsCardModel, type MetricsCov } from '../ui/metricscard.gen.svelte';

    let { card: _card }: { card: PageCard } = $props();

    const bundledBaseline = import.meta.glob('../../../../docs/emitcov-baseline.json', { eager: true, import: 'default' }) as Record<string, MetricsCov>;
    const injected = (globalThis as { __LIT_EMIT_COVERAGE__?: MetricsCov }).__LIT_EMIT_COVERAGE__;
    const real = Object.values(bundledBaseline)[0];
    const cov: MetricsCov = injected?.aggregate && Array.isArray(injected.programs)
        ? injected
        : real?.aggregate && Array.isArray(real.programs)
          ? real
          : (fixture as unknown as MetricsCov);

    const m = new MetricsCardModel(cov);
    onMount(() => m.mount());
</script>

<div class="healthcard" data-testid="jit-report-card">
    <div class="head">
        <div>
            <div class="title">jit:: report card</div>
            <div class="sub">always visible · host pull every 2s · no document writes</div>
        </div>
        <div class="stamp">{m.updatedAt ? m.age(m.updatedAt) : 'pulling…'} · pull {m.pulls}</div>
    </div>
    {#if m.error}<div class="err">{m.error}</div>{/if}

    <div class="grid">
        <section>
            <h3>x · coverage <span class={m.coverageDone ? 'state hold' : 'state open'}>{m.coverageDone ? 'complete in this data' : 'not complete'}</span></h3>
            <p><strong>{m.totals.emitted}/{m.totals.bodies_total}</strong> bodies emitted ({m.pct(m.totals.emitted, m.totals.bodies_total)}). {m.cov.fixture ? 'This is the committed fixture, not corpus truth.' : `Corpus lane: ${m.cov.lane}.`}</p>
            <table><tbody>
                {#each m.cov.programs as p (p.name)}
                    <tr><td>{p.name}</td><td>{p.emitted ?? '—'}/{p.bodies_total ?? '—'}</td><td>{p.status === 'compile-error' ? 'compile error' : m.pct(p.emitted ?? 0, p.bodies_total ?? 0)}</td></tr>
                {/each}
            </tbody></table>
            {#if m.totals.reasons.length}
                <div class="smallhead">skip reasons</div>
                {#each m.totals.reasons as r (r.reason)}
                    <div class="reason">{r.count} × {r.reason}{#if r.design} <em>design limit</em>{/if}</div>
                {/each}
            {:else}<div class="reason">no skips in this data</div>{/if}
            <p class="note">The primitive-kind is_instance limit is structural: untyped words carry no kind. It is a design limit, never a failure count.</p>
        </section>

        <section>
            <h3>y · honesty <span class="state hold">held by evidence</span></h3>
            <p>Bit-exactness is a requirement, not a coverage budget. Coverage must not be bought by changing numerics.</p>
            <p class="note">Evidence today: the bit-equality checks in <a href="#/fields/sdf-bird">sdf-bird</a> / <a href="#/fields/sdf-ray-kit">sdf-ray-kit</a> and <a href="#/fields/sdf-heat-fast-kit">sdf-heat-fast-kit</a>, plus the jit:: tests in host/eval. This card repeats the claim; it does not yet rerun the differential suite live.</p>
        </section>

        <section class="cost">
            <h3>z · cost visibility <span class={m.costLive ? 'state live' : 'state open'}>{m.costLive ? 'live' : 'waiting'}</span></h3>
            <div class="vitals">
                <span>eval own/back hit rate <strong>{m.cacheRate(m.evalLane, 'jit.cache.own')}/{m.cacheRate(m.evalLane, 'jit.cache.back')}</strong></span>
                <span>game own/back hit rate <strong>{m.cacheRate(m.gameLane, 'jit.cache.own')}/{m.cacheRate(m.gameLane, 'jit.cache.back')}</strong></span>
                <span>lane-source rows <strong>{m.jitRows.length}</strong></span>
            </div>
            {#if m.jitRows.length}
                <table class="jit"><thead><tr><th>lane</th><th>source</th><th>bytes</th><th>compiles</th><th>compile</th><th>emit</th><th>load</th><th>run</th><th>uses/calls</th></tr></thead><tbody>
                    {#each m.jitRows.slice(0, 8) as r (`${r.lane}:${r.hash}`)}
                        <tr><td>{r.lane === 'eval worker' ? 'eval' : 'game'}</td><td title={r.hash}>{r.hash.slice(0, 10)}</td><td>{r.bytes}</td><td>{r.compiles}</td><td>{m.num(r.compile_ms, 2)}ms</td><td>{m.num(r.emit_ms, 2)}ms</td><td>{m.num(r.load_ms, 2)}ms</td><td>{m.num(r.run_ms, 2)}ms</td><td>{r.uses}/{r.calls}</td></tr>
                    {/each}
                </tbody></table>
            {:else}<p class="note">No jit:: source has run in a visible lane yet.</p>{/if}
        </section>

        <section>
            <h3>tiering verdict <span class="state open">not yet measured</span></h3>
            <p>The tiering lane is still in flight. This placeholder is the honest state; no verdict is inferred from cache or compile counts.</p>
        </section>
    </div>

    <h3 class="ophead">operational vitals</h3>
    <div class="lanes">
        {#each m.lanes as lane (lane.name)}
            <div class="lane">
                <h4>{lane.name}</h4>
                {#if lane.snap}
                    <div>page.compile ×{m.int(m.timer(lane, 'page.compile')?.count)} · avg {m.avg(m.timer(lane, 'page.compile'))}ms · max {m.num(m.timer(lane, 'page.compile')?.max_ms, 1)}ms</div>
                    <div>check.runs {m.int(lane.snap.counters['check.runs'])} · live passes {m.int(lane.snap.counters['live.passes'])}</div>
                    <div>game.frames {m.int(lane.snap.counters['game.frames'])} · game.ops {m.int(lane.snap.counters['game.ops'])} · frame avg {m.avg(m.timer(lane, 'game.frame'))}ms</div>
                    <div>events kept {lane.snap.events.length}/256 · gauges {Object.keys(lane.snap.gauges).length}</div>
                {:else}
                    <div class="dim">{lane.error || 'no snapshot'}</div>
                {/if}
            </div>
        {/each}
    </div>

    <h3 class="ophead">recent events</h3>
    {#if m.events.length}
        <div class="events">
            {#each m.events as e (`${e.lane}:${e.seq}:${e.at_unix_ms}`)}
                <div><span class="etime">{m.age(e.at_unix_ms)}</span> <strong>{e.kind}</strong> <span class="dim">{e.lane}</span> {m.tags(e)}</div>
            {/each}
        </div>
    {:else}<div class="dim">No sparse events yet.</div>{/if}
</div>

<style>
    .healthcard { padding: 12px 14px; font: 13px/1.4 ui-monospace, SFMono-Regular, Menlo, monospace; color: #2c2a24; background: #fbfaf3; height: 100%; overflow: auto; box-sizing: border-box; }
    .head { display: flex; justify-content: space-between; gap: 12px; align-items: start; margin-bottom: 8px; }
    .title { font-weight: 800; font-size: 17px; letter-spacing: .01em; }
    .sub, .stamp, .dim, .note { color: #716d61; }
    .stamp { white-space: nowrap; font-size: 11px; }
    .err { color: #8c2c22; margin: 5px 0; }
    .grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 9px; }
    section { border: 1px solid #ddd5bd; border-radius: 7px; padding: 9px; background: #fffdf7; min-width: 0; }
    section.cost { grid-column: 1 / -1; }
    h3 { margin: 0 0 6px; font-size: 13px; }
    h4 { margin: 0 0 4px; font-size: 12px; }
    p { margin: 4px 0; }
    .state { float: right; font-size: 10px; font-weight: 700; padding: 1px 5px; border-radius: 8px; }
    .state.open { color: #79320d; background: #f5dfc9; }
    .state.hold { color: #295f35; background: #d9ecd4; }
    .state.live { color: #173e76; background: #d9e5fa; }
    table { width: 100%; border-collapse: collapse; margin: 5px 0; font-size: 11px; }
    td, th { border-top: 1px solid #e7dfc9; padding: 2px 4px; text-align: right; }
    td:first-child, th:first-child { text-align: left; }
    .smallhead { margin-top: 6px; font-weight: 700; font-size: 11px; }
    .reason { font-size: 11px; }
    .reason em { color: #655c9f; font-style: normal; font-weight: 700; }
    .vitals { display: flex; flex-wrap: wrap; gap: 8px 14px; margin-bottom: 4px; }
    .jit td, .jit th { padding: 1px 3px; }
    .ophead { margin-top: 10px; border-top: 1px solid #ddd5bd; padding-top: 8px; }
    .lanes { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
    .lane { border-left: 3px solid #a9b7d6; padding-left: 8px; font-size: 11px; }
    .events { font-size: 11px; max-height: 130px; overflow: auto; }
    .events div { padding: 1px 0; border-top: 1px solid #eee6cf; }
    .etime { display: inline-block; min-width: 55px; color: #716d61; }
    @media (max-width: 800px) { .grid, .lanes { grid-template-columns: 1fr; } }
</style>
