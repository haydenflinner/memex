<script lang="ts">
    import LinkedCard from './LinkedCard.svelte';
    import { HoverEditorModel } from './ui/hovereditor.gen.svelte';
    import { rootPath } from './ui/linked.gen.svelte';
    const m = new HoverEditorModel();
    $effect(() => m.listen());
</script>

{#if m.target}
    <aside class="hover-editor" aria-label="Hover Editor" style:left="{m.x}px" style:top="{m.y}px">
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <header onpointerdown={(e) => m.start(e)} onpointermove={(e) => m.move(e)} onlostpointercapture={() => m.drag = null}>
            <span aria-hidden="true">⠿</span>
            <button aria-pressed={m.pinned} onclick={() => m.pinned = !m.pinned}>{m.pinned ? 'Unpin' : 'Pin'}</button>
            <button onclick={() => m.full()}>Open full page</button>
            <button class="dismiss" aria-label="Close Hover Editor" onclick={() => m.close()}>×</button>
        </header>
        <div class="scroll"><LinkedCard target={m.target} trail={rootPath()} /></div>
    </aside>
{/if}

<style>
    .hover-editor { position: fixed; z-index: 10001; display: flex; flex-direction: column; width: min(440px, 100vw - 16px);
        max-height: min(500px,72dvh); box-sizing: border-box; overflow: hidden; border-radius: 14px;
        background: var(--panel2); color: var(--text); border: 1px solid var(--ghost); box-shadow: 0 12px 44px var(--shadow); }
    header { display: flex; align-items: center; gap: 6px; padding: 6px 10px; cursor: grab; touch-action: none; }
    span { font: 22px system-ui; color: var(--dim); }
    button { border: 0; background: var(--panel); color: inherit; border-radius: 8px; height: 36px; padding: 0 12px; cursor: pointer; font: 600 14px system-ui; }
    button:hover, button[aria-pressed=true] { background: var(--accent); color: var(--on-accent); }
    .dismiss { margin-left: auto; width: 36px; padding: 0; font-size: 24px; }
    .scroll { overflow: auto; overscroll-behavior: contain; padding: 0 10px 6px; }
    @media (max-width: 540px) {
        .hover-editor { inset: auto 0 0 !important; width: 100%; border-radius: 16px 16px 0 0; padding-bottom: env(safe-area-inset-bottom); }
        header { cursor: default; }
    }
</style>
