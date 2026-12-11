<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { onDestroy } from 'svelte';
    import { jsCardName } from './jskit';
    import { JsCardModel, type JsCardProps } from './ui/jscard.gen.svelte';

    let props: JsCardProps = $props();
    const m = new JsCardModel(() => props);
    onDestroy(() => m.destroy());
    $effect(() => m.drawEffect());
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="jscard" class:jserr={!!m.err} class:clicks={m.clicks} onclick={(e) => void m.onclick(e)}>
    {#if m.err}
        <div class="jsbad" title="the card's program failed to load or run"><UiIcon name="warning" /> {m.err}</div>
    {/if}
    {#if m.svg}
        <div class="jsface">{@html m.svg}</div>
    {/if}
    <div class="jstag">js · {jsCardName(props.text) || 'unnamed'}</div>
</div>

<style>
    .jscard {
        position: relative;
        min-height: 40px;
        height: 100%;
        font-family: inherit;
        pointer-events: auto;
    }
    .jscard.clicks {
        cursor: pointer;
    }
    .jsface {
        min-height: 24px;
        height: 100%;
        overflow: hidden;
    }
    .jsface :global(svg) {
        width: 100%;
        height: auto;
    }
    .jstag {
        position: absolute;
        right: 6px;
        bottom: 2px;
        font-size: 10px;
        opacity: 0.4;
        pointer-events: none;
    }
    .jsbad {
        font-size: 12px;
        color: #b33;
        padding: 4px 6px;
        white-space: pre-wrap;
    }
</style>
