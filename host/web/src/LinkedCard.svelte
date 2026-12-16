<script lang="ts">
    import { untrack } from 'svelte';
    import LinkedProse from './LinkedProse.svelte';
    import { linkPage, hasInline } from './directives';
    import { pageUrl } from './app/links';
    import { ui } from './app/state/ui.svelte';
    import MountView from './MountView.svelte';
    import { embedMount } from './mount.gen';
    import { mountIsolation } from './ui/embednode.gen.svelte';
    import { LinkedModel, keepLinkedFocus, type SourcePath } from './ui/linked.gen.svelte';
    let { target, trail }: { target: string, trail: SourcePath[] } = $props();
    const m = new LinkedModel();
    const ancestry = $derived(JSON.stringify(trail));
    $effect(() => {
        const name = target;
        const notes = ui.annotate;
        void ancestry;
        return untrack(() => m.mount(name, trail, notes));
    });
</script>

<MountView owner={'linked:' + target} projection={embedMount(target)}>
{#snippet embedded(scope)}
<section class="linked-card" data-target={target} aria-label={target} use:mountIsolation={scope}>
    {#if m.notice}
        <div role="status" title={m.notice}>{m.notice}</div>
    {:else if m.doc}
        <header>
            <a href={pageUrl(linkPage(target))} data-wiki={target}>[[{linkPage(target)}]]</a>
            <span>Vannevar Hash {m.hash}</span>
            {#if ui.annotate}<strong>Private note</strong>{/if}
        </header>
        {#each m.cards as card (card.id)}
            <div data-source-card={card.id}>
                {#if m.writable()}
                    <textarea use:keepLinkedFocus aria-label={target + ' · ' + card.kind} rows="2" value={card.text}
                        oninput={(e) => m.write(card, e.currentTarget.value)}></textarea>
                {/if}
                {#if card.kind === 'prose' && (!m.writable() || hasInline(card.text))}
                    <LinkedProse text={card.text} trail={m.path} />
                {:else if !m.writable()}
                    <pre>{card.text}</pre>
                {/if}
            </div>
        {/each}
    {:else}
        <span>Opening {target}…</span>
    {/if}
</section>
{/snippet}
</MountView>

<style>
    .linked-card { pointer-events: auto; user-select: text; max-inline-size: 100%; box-sizing: border-box; padding: 10px 14px;
        margin-block: 6px; border-inline-start: 3px solid var(--accent); background: var(--panel); color: var(--text);
        font: 15px/1.5 system-ui, sans-serif; white-space: normal; overflow-wrap: anywhere; }
    header { display: flex; flex-wrap: wrap; align-items: baseline; gap: 3px 12px; margin-bottom: 6px; font-size: 13px; }
    span { font: 12px ui-monospace, monospace; color: var(--dim); }
    a, strong { color: var(--accent); font-weight: 600; }
    textarea, pre { width: 100%; margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; font: 16px/1.5 system-ui; }
    textarea { display: block; box-sizing: border-box; field-sizing: content; min-height: 44px; max-height: 38dvh;
        background: var(--panel2); color: inherit; border: 1px solid var(--ghost); padding: 8px; border-radius: 5px; resize: vertical; }
    textarea:focus-visible { outline: 2px solid var(--accent); }
    [data-source-card] + [data-source-card] { margin-top: 8px; }
    [role=status] { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: var(--dim); }
</style>
