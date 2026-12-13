<script lang="ts">
    import type { Snippet } from 'svelte';
    import { onDestroy, untrack } from "svelte";
    import { createScope, disposeScope, type MountScope } from "./app/pagescope";
    import type { Mount } from './mount.gen';

    let { projection, owner, remote, stage, region, embedded }: {
        projection: Mount;
        owner: string;
        remote?: Snippet;
        stage?: Snippet;
        region?: Snippet;
        embedded?: Snippet<[MountScope]>;
    } = $props();
    const scope = createScope(untrack(() => owner));
    onDestroy(() => disposeScope(scope));
</script>

{#if projection.scope === 'isolated'}
    {@render remote?.()}
{:else if projection.lens === 'slide'}
    {@render stage?.()}
{:else if projection.lens === 'cards'}
    {#if projection.target.card}
        {@render region?.()}
    {:else}
        {@render embedded?.(scope)}
    {/if}
{/if}
