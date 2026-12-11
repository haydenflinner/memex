<script lang="ts">
    // r[impl ink.reference.fade] r[impl ink.reference.under]
    import { CardLookModel, type CardLookProps } from './ui/cardlook.gen.svelte';

    let props: CardLookProps = $props();
    const m = new CardLookModel(() => props);
</script>

<div class="look" data-card-look={props.card.id}>
    <div class="row">
        <span class="nm" title={props.label}>{props.label}</span>
        <span class="sp"></span>
        <button
            class="b"
            class:on={m.under}
            data-place={m.under ? 'under' : 'over'}
            aria-pressed={m.under}
            title={m.under
                ? 'under the ink: a paint layer the pen draws over. Click to lift it back to a card over the ink'
                : 'over the ink, as a card. Click to push it under the ink, where the pen draws over it'}
            onclick={() => props.onplace(!m.under)}
        >{m.under ? '⤓ under ink' : '⤒ over ink'}</button>
    </div>
    {#if m.under}
        <!-- r[impl ink.plate.link] -->
        <div class="row">
            <button
                class="b"
                class:on={props.linked}
                data-plate-link
                aria-pressed={props.linked}
                title="link the active ink layer ({props.activeLayer}) to this plate: moving the plate moves the tracing with it"
                onclick={() => props.onlink()}
            >⌁ {props.linked ? 'linked' : 'link'} {props.activeLayer}</button>
        </div>
    {/if}
    <div class="row">
        <input
            class="opacity"
            type="range"
            min="0"
            max="100"
            step="1"
            aria-label="picture opacity"
            title="opacity {m.pct}% — fade a picture to trace over it"
            value={m.pct}
            oninput={(e) => props.onopacity(Number((e.currentTarget as HTMLInputElement).value) / 100)}
        />
        <span class="pct">{m.pct}%</span>
    </div>
</div>

<style>
    .look {
        display: flex;
        flex-direction: column;
        gap: 4px;
        padding: 6px 4px 2px;
        border-top: 1px solid var(--border3, #ddd);
        font-size: 12px;
        color: var(--text);
    }
    .row {
        display: flex;
        align-items: center;
        gap: 6px;
    }
    .sp {
        flex: 1;
    }
    .nm {
        color: var(--dim);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        min-width: 0;
    }
    .opacity {
        flex: 1;
        min-width: 40px;
    }
    .pct {
        width: 3em;
        text-align: right;
        color: var(--dim);
    }
    .b {
        border: none;
        background: var(--input);
        color: var(--faint);
        border-radius: 3px;
        padding: 1px 6px;
        cursor: pointer;
        font: inherit;
        white-space: nowrap;
    }
    .b:hover,
    .b.on {
        color: var(--text);
    }
    .b.on {
        outline: 1px solid var(--accent);
    }
</style>
