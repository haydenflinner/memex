<script lang="ts">
    import { onMount } from 'svelte';
    import { ui } from './app/state/ui.svelte';
    import { FontCatalogPickerModel } from './ui/fontcatalogpicker.gen.svelte';

    const m = new FontCatalogPickerModel();
    onMount(() => m.mount());
</script>

<select
    class="fontpick"
    aria-label="curated prose font"
    title={m.failed || 'curated prose font — fetched on first use, sha256-verified, cached offline, metric-normalized against Libertinus Serif'}
    bind:value={m.selected}
    disabled={ui.fontsBusy || !m.fonts.length}
    onchange={(e) => void m.choose(e)}
>
    {#each m.fonts as f (f.id)}
        <option value={f.id} title={`${f.license} · ${f.attribution}`}>{f.label}</option>
    {/each}
</select>

<style>
    .fontpick {
        width: 54px;
        max-width: 54px;
        height: 28px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: inherit;
        font: inherit;
        font-size: 11px;
        text-overflow: ellipsis;
        cursor: pointer;
    }
    .fontpick:disabled {
        opacity: 0.55;
        cursor: wait;
    }
    .fontpick option {
        color: #222;
        background: #fff;
    }
</style>
