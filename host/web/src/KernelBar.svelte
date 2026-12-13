<script lang="ts">
    import type { PageCard } from "./page";
    import { rt } from "./app/state/rt.svelte";
    let { card }: { card: PageCard } = $props();
    const gi = $derived(rt.gooseInfo.get(card.id));
</script>
<!-- What the card compiled to: its kernels as the
     page's Nina sees them (`Gpu::name(…)`), or
     how many diagnostics the marks above carry. -->
<div class="goosebar" class:gooseerr={!!gi?.errors}>
    {#if !card.text.trim()}
        goose · write a <code>gpu fn</code>
    {:else if !gi}
        goose · compiling…
    {:else if gi.errors}
        ⚠ {gi.errors} error{gi.errors === 1 ? '' : 's'} — hover the underlines
    {:else}
        {#each gi.kernels as k}
            <span class="goosek" title={k.params.map((p) => (p.kind === 'uniform' ? `${p.name}: ${p.type}` : p.kind === 'texture' ? `${p.name}: texture2d @${p.binding}` : `${p.name}: ${p.kind === 'read' ? 'const ' : ''}${p.elem}[:] @${p.binding}`)).join(', ')}
                >Gpu::{k.name}({[...(k.dispatch === 'pixels' ? ['width', 'height'] : k.dispatch === 'groups' ? ['groups'] : []), ...k.params.map((p) => p.name)].join(', ')})</span
            >
        {:else}
            goose · no <code>gpu fn</code> yet
        {/each}
        {#if gi.warnings}<span class="goosew">{gi.warnings} warning{gi.warnings === 1 ? '' : 's'}</span>{/if}
    {/if}
</div>
<style>
.goosebar {
    font: 11px/1.5 ui-monospace, monospace;
    color: var(--dim, #7d8590);
    padding: 2px 10px 6px;
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
}
.goosebar.gooseerr {
    color: var(--fail, #d4534a);
}
.goosek {
    color: var(--cm-echo, #6e9bd8);
}
.goosew {
    color: var(--cm-warn, #c49a3a);
}
</style>
