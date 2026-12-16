<script lang="ts">
    import LinkedCard from './LinkedCard.svelte';
    import { inlineParts, linkPage } from './directives';
    import { pageUrl } from './app/links';
    import { measureInline, type SourcePath } from './ui/linked.gen.svelte';
    let { text, trail, cardId = '' }: { text: string, trail: SourcePath[], cardId?: string } = $props();
</script>

{#snippet body()}
    {#each inlineParts(text) as part}
        {#if part.embed}
            <LinkedCard target={part.link} {trail} />
        {:else if part.link}
            <a data-wiki={part.link} href={pageUrl(linkPage(part.link))}>{part.text}</a>
        {:else if part.heading}
            <strong>{part.text}</strong>
        {:else}
            {part.text}
        {/if}
    {/each}
{/snippet}

{#if cardId}
    <div class="linked-prose" use:measureInline={cardId}>{@render body()}</div>
{:else}
    <div class="linked-prose">{@render body()}</div>
{/if}

<style>
    .linked-prose { white-space: pre-wrap; overflow-wrap: anywhere; color: var(--text); font: 17px/1.55 Georgia, serif; }
    a { pointer-events: auto; color: var(--accent); text-underline-offset: 3px; }
    strong { font: 650 1.18em/1.3 system-ui, sans-serif; letter-spacing: -.02em; }
</style>
