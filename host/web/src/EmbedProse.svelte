<script lang="ts">
    import { EmbedProseModel, type EmbedProseProps } from './ui/embedprose.gen.svelte';

    let props: EmbedProseProps = $props();
    const m = new EmbedProseModel(() => props);
    $effect(() => m.bakeEffect());
</script>

{#if m.image}
    <img src={m.image} alt={props.text} />
{:else}
    <p role="status">{m.error ? `Prose source (${m.error})` : 'Typesetting prose…'}</p>
    <pre>{props.text}</pre>
{/if}

<style>
    img { display: block; max-width: 100%; height: auto; }
    pre { white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
