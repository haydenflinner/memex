<script lang="ts">
    import { CompileFailureModel, type CompileFailureProps } from './ui/compilefailure.gen.svelte';

    let props: CompileFailureProps = $props();
    const m = new CompileFailureModel(() => props);
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (Keep canvas shortcuts from overriding native keys.) -->
<section aria-label="Compilation failed" onkeydown={(e) => { if (e.key !== 'Escape') e.stopPropagation(); }} onkeyup={(e) => e.stopPropagation()}>
    <h2>Compilation failed</h2>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (Keyboard users can focus the diagnostic to scroll it.) -->
    <pre tabindex="0" aria-label="Compiler diagnostic"><strong>{m.report.headline}</strong>{m.report.detail}</pre>
    <div class="actions">
        <button type="button" onclick={() => void m.copyReport()}>Copy error</button>
        <button type="button" onclick={() => void m.sendToAgent()} disabled={m.sendingAgent || m.sentAgent}>
            {m.sendingAgent ? 'Sending…' : 'Send to my agent'}
        </button>
        <button type="button" onclick={() => props.dismiss()}>Dismiss</button>
    </div>
    <div class="receipts" role="status">
        {#if m.copyStatus}<div>{m.copyStatus}</div>{/if}
        {#if m.agentStatus}<div>{m.agentStatus}</div>{/if}
    </div>
</section>

<style>
    section {
        margin-top: 14px;
    }
    h2 {
        margin: 0 0 8px;
        color: var(--fail, #ff7a6a);
        font-size: 16px;
        font-weight: 650;
    }
    pre {
        box-sizing: border-box;
        max-height: 36dvh;
        margin: 0;
        padding: 10px 12px;
        overflow: auto;
        overscroll-behavior: contain;
        border: 1px solid var(--border3);
        border-radius: 7px;
        background: var(--bg);
        color: var(--text);
        font: 13px/1.5 ui-monospace, monospace;
        white-space: pre;
        user-select: text;
    }
    strong {
        color: var(--fail, #ff7a6a);
    }
    .actions {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
        margin-top: 10px;
    }
    button {
        min-height: 36px;
        padding: 4px 10px;
        border: 1px solid var(--border3);
        border-radius: 7px;
        background: var(--bg);
        color: var(--text);
        font: inherit;
        cursor: pointer;
    }
    button:disabled {
        color: var(--dim);
        cursor: default;
    }
    .receipts {
        color: var(--dim);
        font-size: 13px;
    }
    .receipts:not(:empty) {
        margin-top: 8px;
    }
    @media (max-width: 700px) {
        button {
            min-height: 44px;
        }
    }
</style>
