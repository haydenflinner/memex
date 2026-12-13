<script lang="ts">
    import type { PageCard } from "./page";
    import UiIcon from './UiIcon.svelte';
    import { parseSweepConf } from './sweephost';
    import { lanesSvg } from './simlanes';
    import { dalBadges, mcdcTable, pct } from './covmodel';
    import { watchCv, fzGlyph, simTileSvg, simTileRank, simShotSvgs } from './app/simcard';
    import { sim } from './app/state/sim.svelte';
    import { simSelRun, simToggle, sweepView, playSweepRun, playWitness, playFuzzFind, pinSweepRun, pinWitness, copySweepTape, shrinkSweepRun, simScrubTo } from './app/sim';
    let { card }: { card: PageCard } = $props();
</script>
{#if card}
    {@const sv = sweepView(card)}
    {@const sel = simSelRun(card)}
    <div class="simframe">
        <div class="simhead">
            <span class="simtag">sim</span>
            {#if !sim.simRun.has(card.id)}
                <!-- Hunts are opt-in — a campaign
                     holds worker lanes busy for as
                     long as it runs. -->
                <button
                    class="simbut"
                    title="run the hunt on dedicated workers"
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={() => simToggle(card)}
                    ><UiIcon name="play" /> hunt</button
                >
                <span class="simstat simdim">hunts a `use game` page with seeded input</span>
            {:else if sv?.error}
                <span class="simfail">{sv.error}</span>
            {:else if sv}
                <span class="simstat">{sv.done}/{parseSweepConf(card.text).seeds}</span>
                {#if sv.fails}<span class="simstat simfail">{sv.fails} fault</span>{/if}
                {#if sv.done0}<span class="simstat">{sv.done0} ended</span>{/if}
                {#if sv.dups}<span class="simstat simdim">{sv.dups} dup</span>{/if}
                <span class="simstat simdim">{sv.exhausted ? 'settled' : 'hunting…'}</span>
            {:else}
                <span class="simstat simdim">starting…</span>
            {/if}
            {#if sim.simRun.has(card.id)}
                <button
                    class="simbut"
                    title="stop the hunt — frees the worker lanes"
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={() => simToggle(card)}
                    >■</button
                >
            {/if}
        </div>
        {#if sv}
            <!-- The coverage strip — one square
                 per seed, green clean / red
                 fault / amber early-exit / grey
                 still pending. Clicking a kept
                 seed selects its tile. -->
            <div class="simstrip">
                {#each { length: sv.marks.length } as _, s (s)}
                    {@const mark = sv.marks[s]}
                    <button
                        class="simmark"
                        class:mok={mark === 1}
                        class:mfail={mark === 2}
                        class:mexit={mark === 3}
                        tabindex="-1"
                        title={mark === 2
                            ? `seed ${s} — faulted`
                            : mark === 3
                              ? `seed ${s} — ended early`
                              : mark === 1
                                ? `seed ${s} — clean`
                                : `seed ${s} — pending`}
                        onpointerdown={(e) => e.stopPropagation()}
                        onclick={() => {
                            if (mark)
                                sim.simSel =
                                    sim.simSel === `${sv.key}·${s}`
                                        ? null
                                        : `${sv.key}·${s}`;
                        }}
                    ></button>
                {/each}
            </div>
        {/if}
        {#if sim.simRun.has(card.id) && parseSweepConf(card.text).explore}
            <!-- The directed search: coverage-
                 instrumented A*/beam over input
                 tapes. DAL badges summarize the
                 report (C branch, B + statement
                 and coupling, A + MC/DC); the
                 bars are the measures; ▶ replays
                 a found fault or target. -->
            {@const ex = sv?.cov}
            <div class="covrow">
                <span class="simtag">explore</span>
                {#if sv?.covError}
                    <span class="simfail">{sv.covError}</span>
                {:else if ex}
                    {#each dalBadges(ex.report.summary) as b (b.level)}
                        <span class="dal" class:ok={b.ok} title={b.tip}>DAL {b.level}</span>
                    {/each}
                    {#each [['stmt', ex.report.summary.stmt], ['branch', ex.report.summary.branch], ['MC/DC', ex.report.summary.mcdc], ['coupling', { hit: ex.report.summary.control.hit + ex.report.summary.data.hit, total: ex.report.summary.control.total + ex.report.summary.data.total }]] as const as [name, r] (name)}
                        <span class="covbar" title={`${name} ${r.hit}/${r.total}`}>
                            <span class="covfill" style:width={`${pct(r)}%`}></span>
                            <span class="covlabel">{name} {pct(r)}%</span>
                        </span>
                    {/each}
                    <span class="simstat simdim" title={ex.report.decisions.filter((d: { conds: unknown[] }) => d.conds.length > 1).map(mcdcTable).join('\n\n')}>
                        {ex.states} states · {ex.expanded} segs
                    </span>
                    {#each ex.found && !ex.found.error ? [ex.found] : [] as w (w.item)}
                        <button class="simbut" title={`reached ${w.item} — ${w.tape.length} actions`} onclick={() => void playWitness(w)}><UiIcon name="play" /> target</button>
                    {/each}
                    {#each ex.faults.slice(0, 3) as w, i (i)}
                        <button class="simbut simfail" title={w.error ?? w.item} onclick={() => void playWitness(w)}><UiIcon name="play" /> {w.item}</button>
                    {/each}
                {/if}
                {#if sv?.covBusy}<span class="simstat simdim">searching…</span>{/if}
            </div>
        {/if}
        {#if sim.simRun.has(card.id) && parseSweepConf(card.text).fuzz}
            <!-- The AFL++ campaign — chunked on
                 the sweep worker, resumable across
                 heap recycles. The bars/badge set
                 mirror explore's but the numbers
                 climb continuously; ▶ replays a
                 find's tape (kind-badged). -->
            {@const fz = sv?.fz}
            <div class="covrow">
                <span class="simtag">fuzz</span>
                {#if fz?.error}
                    <span class="simfail">{fz.error}</span>
                {:else if fz}
                    {#if fz.report}
                        {#each dalBadges(fz.report.summary) as b (b.level)}
                            <span class="dal" class:ok={b.ok} title={b.tip}>DAL {b.level}</span>
                        {/each}
                        {#each [['stmt', fz.report.summary.stmt], ['branch', fz.report.summary.branch], ['MC/DC', fz.report.summary.mcdc], ['coupling', { hit: fz.report.summary.control.hit + fz.report.summary.data.hit, total: fz.report.summary.control.total + fz.report.summary.data.total }]] as const as [name, r] (name)}
                            <span class="covbar" title={`${name} ${r.hit}/${r.total}`}>
                                <span class="covfill" style:width={`${pct(r)}%`}></span>
                                <span class="covlabel">{name} {pct(r)}%</span>
                            </span>
                        {/each}
                    {/if}
                    <span class="simstat simdim" title="candidate evals · coverage items · state signatures · maxmap slots">
                        {fz.evals} evals · {fz.items} items · {fz.states} states{#if fz.slots} · {fz.slots} slots{/if}
                    </span>
                    {#each fz.faults.slice(0, 3) as w, i (i)}
                        <button class="simbut simfail" title={w.error ?? w.item} onclick={() => void playFuzzFind(card, w)}><UiIcon name="play" /> {w.item}</button>
                    {/each}
                    {#each fz.finds.filter((f: { kind: string }) => f.kind !== 'fault').slice(-4) as w, i (i)}
                        <button class="simbut" title={`${w.kind}: ${w.item} — ${w.simtape?.length ?? w.tape.length} ${w.simtape ? 'lines' : 'actions'}`} onclick={() => void playFuzzFind(card, w)}><UiIcon name="play" /> {w.item}</button>
                    {/each}
                    {#if fz.done}<span class="simstat simdim">budget spent</span>{/if}
                {/if}
                {#if fz?.busy && !fz?.done}<span class="simstat simdim">fuzzing…</span>{/if}
            </div>
        {/if}
        {#if sv?.watch.length}
            <!-- Every path the search walks,
                 live — commit trails, archive
                 dots, find rings. The map is
                 the solver's own card space:
                 `card <x> <y>` lines pick the
                 axes. Shared by `explore` and
                 the `fuzz` campaign. -->
            <canvas class="simwatch" use:watchCv={sv.watch}></canvas>
        {/if}
        <div class="simgrid">
            {#if sv}
                {#each [...sv.runs].sort(simTileRank) as r (r.seed)}
                    <button
                        class="simtile"
                        class:fail={!!r.error}
                        class:early={!r.error && r.finished}
                        class:sel={sim.simSel === `${sv.key}·${r.seed}`}
                        title={r.error
                            ? `seed ${r.seed} — fault: ${r.error.split('\n')[0]}`
                            : r.finished
                              ? `seed ${r.seed} — ended after ${r.ticks}f`
                              : `seed ${r.seed} — novel state after ${r.ticks}f`}
                        onpointerdown={(e) => e.stopPropagation()}
                        onclick={() =>
                            (sim.simSel =
                                sim.simSel === `${sv.key}·${r.seed}`
                                    ? null
                                    : `${sv.key}·${r.seed}`)}
                        ondblclick={(e) => {
                            e.stopPropagation();
                            sim.simSel = `${sv.key}·${r.seed}`;
                            void playSweepRun(card, r);
                        }}
                    >
                        {#if r.detail}{@html simTileSvg(r)}{/if}
                        <span class="simseed">
                            {#if r.error}✕{:else if r.finished}◼{/if}
                            {r.seed}
                        </span>
                    </button>
                {/each}
            {/if}
            {#if sv?.fz}
                <!-- The campaign's finds as
                     tiles — kind glyph + tape
                     length; ▶ replays like any
                     witness. The title carries
                     a ready `seed` line:
                     paste it to re-fuzz from
                     this tape. -->
                {#each [...sv.fz.faults, ...sv.fz.finds.filter((f: { kind: string }) => f.kind !== 'fault')].slice(-16) as w, i (`fz${i}`)}
                    <button
                        class="simtile fz"
                        class:fail={w.kind === 'fault'}
                        title={w.simtape?.length
                            ? `${w.kind}: ${w.item} — ${w.simtape.length} schedule lines\n▶ pins it as a // simtape card`
                            : `${w.kind}: ${w.item} — ${w.tape.length} actions\nseed it again: seed ${w.tape.join(',')}`}
                        onpointerdown={(e) => e.stopPropagation()}
                        onclick={() => void playFuzzFind(card, w)}
                    >
                        <span class="fzkind">{fzGlyph(w.kind)}</span>
                        <span class="simseed">{w.kind} · {w.simtape?.length ?? w.tape.length}{w.simtape ? 'l' : 'a'}</span>
                    </button>
                {/each}
            {/if}
            {#if !sv?.runs.length}
                <span class="simempty">
                    {sv?.error ? 'the source needs to compile first' : 'warming up…'}
                </span>
            {/if}
        </div>
        {#if sel?.detail}
            {@const selKey = `${sv!.key}·${sel.seed}`}
            {@const shot = sim.simShot?.sel === selKey ? sim.simShot.shot : null}
            <div class="simdetail">
                <span class="simstat">
                    seed {sel.seed} · {sel.ticks}f{#if sel.error}
                        · <span class="simfail">{sel.error.split('\n')[0]}</span>
                    {:else if sel.finished}· ended early{/if}
                </span>
                {#if !sel.detail.tape?.length}
                    <!-- Slim tile — the archive
                         is rebuilding on the
                         worker right now. -->
                    <span class="simstat simdim">rebuilding…</span>
                {/if}
                <span class="sp"></span>
                <button
                    class="simbut"
                    title="replay this run's recorded input on the time panel — against the current source"
                    onclick={() => void playSweepRun(card, sel)}
                ><UiIcon name="play" /> replay</button>
                {#if sel.error || sel.finished}
                    <button
                        class="simbut"
                        title="greedy line-deletion shrink → a minimal sim::replay witness, copied to the clipboard"
                        onclick={() => void shrinkSweepRun(card, sel)}
                    >shrink</button>
                {/if}
                <button
                    class="simbut"
                    title="pin this run as a `// tape` card on the page"
                    onclick={() => void pinSweepRun(card, sel)}
                >pin tape</button>
                <button
                    class="simbut"
                    title="copy the run's schedule as a sim::replay snippet"
                    onclick={() => void copySweepTape(card, sel)}
                >copy tape</button>
            </div>
            <!-- The schedule as lanes — one row
                 per node, deliveries crossing as
                 arrows, partitions/crashes/holds
                 shaded, the raise pinned red.
                 The white line is the playhead. -->
            {#if sel.detail.tape?.length}
                {@const at =
                    sim.simShot?.sel === selKey ? sim.simShot.pos : sel.ticks}
                <div class="simlanes">{@html lanesSvg(sel.detail.tape, card.w - 20, { at, failAt: sel.error ? sel.ticks : undefined })}</div>
            {/if}
            <!-- The tape scrubber: drag back
                 through the run's schedule and
                 the worker replays to that
                 tick — every node's frame at
                 that point, off-thread. -->
            <div class="simscrub">
                <input
                    type="range"
                    min={0}
                    max={sel.ticks}
                    value={sim.simShot?.sel === selKey ? sim.simShot.pos : sel.ticks}
                    onpointerdown={(e) => e.stopPropagation()}
                    oninput={(e) =>
                        simScrubTo(card, sel, Number(e.currentTarget.value))}
                />
                <span class="simstat simdim">
                    {shot ? `${shot.tick}` : sim.simShot?.sel === selKey ? sim.simShot.pos : sel.ticks}t
                </span>
                {#if shot}
                    {#each simShotSvgs(shot) as svg, i (i)}
                        <div class="simnode" title={shot.labels[i] ?? `node ${i}`}>
                            {@html svg}
                        </div>
                    {/each}
                    {#if shot.error}
                        <span class="simfail">{shot.error.split('\n')[0]}</span>
                    {/if}
                {/if}
            </div>
        {/if}
    </div>
{/if}
<style>
    @import "./app/styles/cards-sim.css";
</style>
