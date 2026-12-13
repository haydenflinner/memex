<script lang="ts">
    import EmbedNodeView from './EmbedNode.svelte';
    import MountView from "./MountView.svelte";
    import { embedMount } from "./mount.gen";
    import { mountIsolation } from "./ui/embednode.gen.svelte";
    import EmbedProse from './EmbedProse.svelte';
    import { typePrelude } from './typeprelude';
    import { openPageNamed } from './app/pages';
    import { EmbedNodeModel, type EmbedNodeProps } from './ui/embednode.gen.svelte';
    import { formatCardAddr } from './cardaddr.gen';

    let props: EmbedNodeProps = $props();
    const m = new EmbedNodeModel(() => props);
</script>

<MountView owner={"embed:" + props.node.name} projection={embedMount(props.node.name)}>
{#snippet embedded(scope)}
<section class="embedded-page" data-embed-page={props.node.name} data-embed-loaded={props.node.page && !props.node.error ? '1' : undefined}
    aria-label={`Embedded page ${props.node.name}`} use:mountIsolation={scope}>
    <header>
        <button class="fold" aria-expanded={m.open} onclick={() => m.toggle()}>{m.open ? 'Collapse' : 'Expand'}</button>
        <strong>{props.node.page?.title || props.node.name}</strong>
        <span title={props.node.page?.id}>{props.node.page?.name || props.node.name} · live head · read-only</span>
        <button disabled={!props.node.page} onclick={() => props.node.page && openPageNamed(props.node.page.name)}>Open source</button>
    </header>
    {#if m.open}
        {#if props.node.error}
            <p role="status">{props.node.error}</p>
        {:else if props.node.page}
            {#each props.node.page.cards as card (formatCardAddr({ page: props.node.page.id, card: card.id }))}
                {@const face = m.faceOf(card.id)}
                <article data-embed-card={card.id} data-embed-kind={card.kind}>
                    <small>{card.kind} · {props.node.name}</small>
                    {#if card.kind === 'prose'}
                        <EmbedProse text={card.text} prelude={typePrelude(props.node.page.cards)} />
                    {:else if face?.mode === 'svg' && face.svg}
                        <div class="embed-face" data-embed-face="svg">{@html face.svg}</div>
                    {:else if face?.mode === 'table'}
                        <div class="embed-face" data-embed-face="table">
                            {#if face.name}<p class="embed-face-name">{face.name}</p>{/if}
                            {#if face.rows?.length}
                                <table class="embed-table"><tbody>
                                    {#each face.rows as row}
                                        <tr>{#each row as cell}<td>{cell}</td>{/each}</tr>
                                    {/each}
                                </tbody></table>
                                {#if face.dropped > 0}<p class="embed-face-more">+{face.dropped} more rows</p>{/if}
                            {:else}
                                <p>Data source: {face.name || 'remote'}</p>
                            {/if}
                        </div>
                    {:else if face?.mode === 'img' && face.src}
                        <img class="embed-face embed-img" data-embed-face="img" src={face.src} alt="" />
                    {:else if face?.mode === 'md' && face.html}
                        <div class="embed-face embed-md" data-embed-face="md">{@html face.html}</div>
                    {:else}
                        {#if face?.mode === 'err'}<p role="status">This card's face could not be drawn: {face.error}</p>{/if}
                        {#if card.kind !== 'code'}<p>Read-only source. Open the source page to use this {card.kind} card.</p>{/if}
                        <pre>{card.text}</pre>
                    {/if}
                </article>
                {#each props.node.after[card.id] ?? [] as child}
                    <EmbedNodeView node={child} />
                {/each}
            {/each}
            {#if !props.node.page.cards.length}<p>This page has no cards.</p>{/if}
        {/if}
    {/if}
</section>
{/snippet}
</MountView>

<style>
    .embedded-page { margin: 12px 0; border: 2px solid #6d7e8e; border-radius: 6px; background: #fafbfc; color: #242424; overflow: hidden; font: 14px/1.5 system-ui, sans-serif; }
    header { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 10px; background: #e8eef3; }
    header span { flex-basis: 100%; overflow-wrap: anywhere; font-size: 12px; }
    button { min-height: 36px; padding: 6px 10px; cursor: pointer; }
    article { padding: 12px; border-top: 1px solid #ccd5dd; }
    small { display: block; color: #546474; margin-bottom: 8px; }
    pre { white-space: pre-wrap; overflow-wrap: anywhere; margin: 0; font: 13px/1.5 ui-monospace, monospace; }
    p { margin: 10px; }
    .embed-face { margin: 4px 0; }
    .embed-face :global(svg) { max-width: 100%; height: auto; }
    .embed-img { max-width: 100%; height: auto; }
    .embed-table { border-collapse: collapse; font: 12px/1.4 ui-monospace, monospace; }
    .embed-table td { border: 1px solid #ccd5dd; padding: 2px 6px; }
    .embed-face-name, .embed-face-more { margin: 4px 0; color: #546474; font-size: 12px; }
    .embedded-page .embedded-page { margin: 10px; }
</style>
