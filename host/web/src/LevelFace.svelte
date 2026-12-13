<script lang="ts">
    import { app } from "./app/state/app.svelte";
    import type { PageCard } from "./page";
    import { cardEditing } from "./app/editmode";
    import { levelSpec } from './levelkit';
    import { crd } from './app/state/crd.svelte';
    import { levelHeader, levelBankVortex, levelMap, levelPalette } from './app/level';
    import { doUndo, doRedo } from './app/undo';
    let { card }: { card: PageCard } = $props();
    const lv = $derived(levelSpec(card.text));
</script>
<div class="levelframe">
    <canvas class="levelmap" use:levelMap={card}></canvas>
    {#if cardEditing(card.id)}
        <div class="leveltools" role="group" aria-label="Level tools" onpointerdown={(e) => e.stopPropagation()}>
            <input
                class="levelname"
                value={lv.name}
                placeholder="level-name"
                spellcheck="false"
                title="the level's name — level(&quot;name&quot;) reads this map"
                onfocus={() => app.doc?.page.breakGesture()}
                oninput={(e) => levelHeader(card.id, { name: e.currentTarget.value })}
            />
            <input
                class="levelsheet"
                value={lv.sheet ?? ''}
                placeholder="sheet"
                spellcheck="false"
                title="the `grid` sprite card the tiles come from"
                onfocus={() => app.doc?.page.breakGesture()}
                onchange={(e) => levelHeader(card.id, { sheet: e.currentTarget.value || null })}
            />
            <input
                class="leveltile"
                type="number"
                min="4"
                max="128"
                value={lv.tile}
                title="tile px"
                onfocus={() => app.doc?.page.breakGesture()}
                onchange={(e) => {
                    const n = parseInt(e.currentTarget.value);
                    if (n >= 4 && n <= 128) levelHeader(card.id, { tile: n });
                }}
            />
            <input
                class="levelsolid"
                value={lv.solid.join(',')}
                placeholder="solid"
                spellcheck="false"
                title="frame ids that block — `solid` on the level() frame"
                onfocus={() => app.doc?.page.breakGesture()}
                onchange={(e) =>
                    levelHeader(card.id, {
                        solid: e.currentTarget.value
                            .split(/[,\s]+/)
                            .map((s) => parseInt(s))
                            .filter((n) => Number.isFinite(n) && n >= 0),
                    })}
            />
            {#each [['stamp', '◧'], ['erase', '◻'], ['line', '╱'], ['rect', '▭'], ['fill', '▒'], ['pick', '⌖']] as [t, g] (t)}
                <button
                    class="lvlbtn"
                    class:on={crd.levelTool === t}
                    title={`${t} brush`}
                    onclick={() => (crd.levelTool = t as typeof crd.levelTool)}
                >{g}</button>
            {/each}
            <canvas class="levelpal" use:levelPalette={card}></canvas>
            <button
                class="lvlbtn"
                disabled={!app.undoDepth}
                title="undo the last edit — `z` · two-finger tap"
                onclick={() => void doUndo()}
            >↶</button>
            <button
                class="lvlbtn"
                disabled={!app.redoDepth}
                title="redo — `y` · three-finger tap"
                onclick={() => void doRedo()}
            >↷</button>
            <button
                class="lvlbtn"
                title="bank the map as a vortex blob — the tape codec compresses the grid into a `vortex` line under the readable rows"
                onclick={() => void levelBankVortex(card.id)}
            >⬡</button>
        </div>
    {:else}
        <span class="spritecap levelcap">▦ {lv.name || 'level'}{lv.grid.length ? ` ${Math.max(0, ...lv.grid.map((r) => r.length))}×${lv.grid.length}` : ''} — level("{lv.name}") reads it · dblclick to paint</span>
    {/if}
</div>
<style>
    @import "./app/styles/sprite-caption.css";
    @import "./app/styles/cards-level.css";
</style>
