<script lang="ts">
    import { PromptCardModel, type PromptCardProps } from './ui/promptcard.gen.svelte';

    let props: PromptCardProps = $props();
    const m = new PromptCardModel(() => props);
    $effect(() => m.syncEffect());
</script>

<div class="promptcard" data-status={m.doc.status}>
    <div class="prompthead">
        <span class="prompttag">prompt</span>
        <span class="promptstat">{m.statusText(m.doc.status)}</span>
        <input
            class="promptthr"
            type="text"
            placeholder="thr_…"
            title="BB thread to wake on send"
            bind:value={m.thread}
            onchange={() => m.commit({ thread: m.thread })}
            onpointerdown={(e) => e.stopPropagation()}
        />
    </div>
    <textarea
        class="promptbody"
        rows="4"
        placeholder="Chat with the local model… (⌘⏎ sends · to BB asks the agent)"
        bind:value={m.draft}
        onkeydown={(e) => m.onKey(e)}
        onchange={() => m.commit({ body: m.draft })}
        onpointerdown={(e) => e.stopPropagation()}
    ></textarea>
    <div class="promptfoot">
        <button
            class="promptsend"
            disabled={m.busy || !m.draft.trim()}
            title="ask the local model — the exchange lands under ## reply"
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => void m.sendLocal()}
            >{m.busy ? 'thinking…' : 'local'}</button
        >
        <button
            class="promptsend promptbb"
            disabled={m.busy || !m.draft.trim()}
            title="escalate — wake the BB agent thread (needs a thr_ id)"
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => void m.send()}
            >to BB</button
        >
        {#if m.err}<span class="prompterr">{m.err}</span>{/if}
    </div>
    {#if m.doc.reply}
        <div class="promptreply">
            <div class="promptreplyh">reply</div>
            <pre class="promptreplyb">{m.doc.reply}</pre>
        </div>
    {/if}
</div>

<style>
    .promptcard {
        display: flex;
        flex-direction: column;
        gap: 8px;
        padding: 10px 12px;
        min-height: 160px;
        background: color-mix(in oklab, canvas 92%, #5b8def 8%);
        border: 1px solid color-mix(in oklab, canvastext 18%, transparent);
        border-radius: 6px;
        font: 13px/1.4 ui-sans-serif, system-ui, sans-serif;
        color: canvastext;
        box-sizing: border-box;
    }
    .promptcard[data-status='working'] {
        border-color: color-mix(in oklab, #5b8def 55%, canvastext);
    }
    .promptcard[data-status='done'] {
        border-color: color-mix(in oklab, #3daa6d 50%, canvastext);
    }
    .promptcard[data-status='failed'] {
        border-color: color-mix(in oklab, #d4534b 55%, canvastext);
    }
    .prompthead {
        display: flex;
        align-items: center;
        gap: 8px;
    }
    .prompttag {
        font-weight: 650;
        letter-spacing: 0.04em;
        text-transform: uppercase;
        font-size: 11px;
        opacity: 0.7;
    }
    .promptstat {
        font-size: 12px;
        opacity: 0.65;
    }
    .promptthr {
        margin-left: auto;
        width: min(220px, 40%);
        border: 1px solid color-mix(in oklab, canvastext 15%, transparent);
        background: canvas;
        color: canvastext;
        border-radius: 4px;
        padding: 3px 6px;
        font: 12px ui-monospace, monospace;
    }
    .promptbody {
        width: 100%;
        resize: vertical;
        border: 1px solid color-mix(in oklab, canvastext 15%, transparent);
        background: canvas;
        color: canvastext;
        border-radius: 4px;
        padding: 8px;
        font: 13px/1.45 ui-sans-serif, system-ui, sans-serif;
        box-sizing: border-box;
    }
    .promptfoot {
        display: flex;
        align-items: center;
        gap: 10px;
    }
    .promptsend {
        border: 1px solid color-mix(in oklab, canvastext 25%, transparent);
        background: color-mix(in oklab, #5b8def 85%, canvastext);
        color: white;
        border-radius: 4px;
        padding: 5px 12px;
        font: 600 12px ui-sans-serif, system-ui, sans-serif;
        cursor: pointer;
    }
    .promptsend:disabled {
        opacity: 0.45;
        cursor: default;
    }
    .promptbb {
        background: canvas;
        color: color-mix(in oklab, canvastext 75%, transparent);
    }
    .prompterr {
        color: #d4534b;
        font-size: 12px;
    }
    .promptreply {
        border-top: 1px dashed color-mix(in oklab, canvastext 18%, transparent);
        padding-top: 8px;
    }
    .promptreplyh {
        font-size: 11px;
        text-transform: uppercase;
        letter-spacing: 0.04em;
        opacity: 0.55;
        margin-bottom: 4px;
    }
    .promptreplyb {
        margin: 0;
        white-space: pre-wrap;
        font: 13px/1.45 ui-sans-serif, system-ui, sans-serif;
    }
</style>
