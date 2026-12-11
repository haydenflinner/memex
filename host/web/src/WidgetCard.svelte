<script lang="ts">
    import { escArea, unescArea, type WidgetField } from './widgetkit.ts';
    import { WidgetCardModel, type WidgetCardProps } from './ui/widgetcard.gen.svelte';

    let props: WidgetCardProps = $props();
    const uid = $props.id();
    const m = new WidgetCardModel(() => props);
</script>

{#snippet control(f: WidgetField)}
    {#if f.kind === 'dropdown'}
        <select
            class="wgtin"
            value={f.value}
            onpointerdown={(e) => e.stopPropagation()}
            onchange={(e) => m.write(f, e.currentTarget.value)}
        >
            {#if !f.options.includes(f.value)}<option value={f.value}>{f.value}</option>{/if}
            {#each f.options as o (o)}<option value={o}>{o}</option>{/each}
        </select>
    {:else if f.kind === 'date'}
        <input
            class="wgtin"
            type="date"
            value={f.value}
            onpointerdown={(e) => e.stopPropagation()}
            onchange={(e) => m.write(f, e.currentTarget.value)}
        />
    {:else if f.kind === 'radio'}
        <span class="wgtchoices">
            {#each f.options as o (o)}
                <label class="wgtchoice"
                    ><input
                        type="radio"
                        name={`wgt-${uid}-${f.line}`}
                        checked={f.value === o}
                        onpointerdown={(e) => e.stopPropagation()}
                        onchange={() => m.write(f, o)}
                    />{o}</label
                >
            {/each}
        </span>
    {:else if f.kind === 'multi'}
        {@const chosen = m.multiChosen(f)}
        <span class="wgtchoices">
            {#each f.options as o (o)}
                <label class="wgtchoice"
                    ><input
                        type="checkbox"
                        checked={chosen.includes(o)}
                        onpointerdown={(e) => e.stopPropagation()}
                        onchange={(e) => m.multiSet(f, o, e.currentTarget.checked)}
                    />{o}</label
                >
            {/each}
        </span>
    {:else if f.kind === 'check'}
        <input
            class="wgtin wgtcheck"
            type="checkbox"
            checked={f.value === 'true'}
            onpointerdown={(e) => e.stopPropagation()}
            onchange={(e) => m.write(f, String(e.currentTarget.checked))}
        />
    {:else if f.kind === 'number' && f.min !== undefined}
        <input
            class="wgtin wgtrange"
            type="range"
            min={f.min}
            max={f.max}
            step={f.step ?? 1}
            value={f.value}
            onpointerdown={(e) => e.stopPropagation()}
            oninput={(e) => m.write(f, e.currentTarget.value)}
        />
        <span class="wgtval">{f.value}</span>
    {:else if f.kind === 'number'}
        <input
            class="wgtin"
            type="number"
            value={f.value}
            onpointerdown={(e) => e.stopPropagation()}
            oninput={(e) => m.write(f, e.currentTarget.value)}
        />
    {:else if f.kind === 'area'}
        <textarea
            class="wgtin wgtarea"
            rows="3"
            value={unescArea(f.value)}
            spellcheck="false"
            onpointerdown={(e) => e.stopPropagation()}
            oninput={(e) => m.write(f, escArea(e.currentTarget.value))}
        ></textarea>
    {:else}
        <input
            class="wgtin wgttext"
            type="text"
            value={f.value}
            spellcheck="false"
            onpointerdown={(e) => e.stopPropagation()}
            oninput={(e) => m.write(f, e.currentTarget.value)}
        />
    {/if}
{/snippet}

{#if m.spec}
    {@const s = m.spec}
    <div class="wgt" bind:this={m.wgtEl} title={`widget card — \`let ${s.name}\` is live`}>
        {#if s.kind === 'form'}
            <div class="wgtname">{s.name || 'form'}</div>
            {#each s.fields as f (f.line)}
                <label class="wgtrow" class:wgtmiss={m.missed.has(f.line) && !f.value.trim()}>
                    <span class="wgtlbl">{f.name}{f.required ? ' *' : ''}</span>
                    {@render control(f)}
                </label>
            {/each}
            {#if s.target}
                <button
                    class="wgtsub"
                    title={`append this form as a row on \`${s.target}\``}
                    onpointerdown={(e) => e.stopPropagation()}
                    onclick={() => void m.submit()}>→ {s.target}</button
                >
            {/if}
        {:else if s.field}
            <label class="wgtrow">
                <span class="wgtlbl">{s.name || 'widget'}</span>
                {@render control(s.field)}
            </label>
        {/if}
    </div>
{:else}
    <div class="wgt wgthint">
        name on line 1, then e.g. <code>dropdown [a, b] = a</code>, <code>radio [x, y] = x</code>,
        <code>multi [a, b] = a</code>, <code>date = 2026-01-01</code>, <code>number 0..10 = 3</code>,
        <code>area = notes…</code>, <code>check = true</code>, <code>form → table</code>
    </div>
{/if}

<style>
    /* The controls stay live in draw mode, the way a chart's view does:
       a card there takes no pointer events, so a real click on the
       search box or a radio fell through to the canvas. Synthetic
       `change` events (the widget e2e) never noticed. The rest of the
       card still falls through, so the card can still be moved. */
    .wgtin,
    .wgtchoice,
    .wgtsub {
        pointer-events: auto;
    }
    .wgt {
        display: flex;
        flex-direction: column;
        gap: 6px;
        padding: 8px;
        font-size: 12px;
        color: var(--text);
    }
    .wgthint {
        color: var(--dim);
        line-height: 1.6;
    }
    .wgthint code {
        color: var(--text);
    }
    .wgtname {
        font-weight: 600;
    }
    .wgtrow {
        display: flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
    }
    .wgtlbl {
        flex: 0 0 auto;
        min-width: 44px;
        color: var(--dim);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .wgtin {
        flex: 1 1 auto;
        min-width: 0;
        font: inherit;
        color: var(--text);
        background: var(--panel);
        border: 1px solid var(--border);
        border-radius: 4px;
        padding: 3px 6px;
    }
    .wgtcheck {
        flex: 0 0 auto;
    }
    .wgtrange {
        padding: 0;
    }
    .wgtval {
        flex: 0 0 auto;
        color: var(--dim);
        min-width: 28px;
        text-align: right;
    }
    .wgtchoices {
        display: flex;
        flex-wrap: wrap;
        gap: 2px 10px;
        min-width: 0;
    }
    .wgtchoice {
        display: flex;
        align-items: center;
        gap: 4px;
        white-space: nowrap;
    }
    .wgtarea {
        resize: vertical;
        min-height: 3em;
    }
    .wgtmiss .wgtin,
    .wgtmiss .wgtchoices {
        border-color: var(--fail);
    }
    .wgtmiss .wgtchoices {
        border: 1px solid var(--fail);
        border-radius: 4px;
        padding: 3px 6px;
    }
    .wgtsub {
        align-self: flex-end;
        font: inherit;
        color: var(--text);
        background: var(--panel);
        border: 1px solid var(--border);
        border-radius: 4px;
        padding: 3px 10px;
        cursor: pointer;
    }
    .wgtsub:hover {
        border-color: var(--dim);
    }
</style>
