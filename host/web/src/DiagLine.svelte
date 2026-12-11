<!-- One error, miette-style (src/diag.ts): what happened, what to do,
     and ▸ details with the code, the raw cause and a copy button. -->
<script lang="ts">
    import UiIcon from './UiIcon.svelte';
    import { DiagLineModel, type DiagLineProps } from './ui/diagline.gen.svelte';

    let props: DiagLineProps = $props();
    const m = new DiagLineModel(() => props);
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="diag" class:warn={m.d.severity === 'warning'} onpointerdown={(e) => e.stopPropagation()}>
    <div class="dmsg"><span class="dmark">{#if m.d.severity === 'warning'}<UiIcon name="warning" />{:else}×{/if}</span> {m.d.message}</div>
    {#if m.d.help && !props.compact}<div class="dhelp"><b>help:</b> {m.d.help}</div>{/if}
    <button class="dmore" onclick={(e) => m.toggle(e)}>{m.open ? '▾' : '▸'} details</button>
    {#if m.open}
        <div class="ddetail">
            <div class="dcode">{m.d.code}<span class="ddoc"> · docs/errors.memex</span></div>
            {#if props.compact && m.d.help}<div class="dhelp"><b>help:</b> {m.d.help}</div>{/if}
            <pre class="dcause">{m.d.cause}</pre>
            <button class="dcopy" onclick={(e) => m.copy(e)}>{m.copied ? 'copied' : 'copy'}</button>
        </div>
    {/if}
</div>

<style>
    .diag {
        font: 13px/1.4 system-ui, -apple-system, sans-serif;
        color: #7a1f1f;
        background: #fff5f4;
        border: 1px solid #f0c9c4;
        border-left: 3px solid #d0453a;
        border-radius: 6px;
        padding: 6px 9px;
        margin: 2px 0 6px;
        text-align: left;
        pointer-events: auto;
        user-select: text;
    }
    .diag.warn {
        color: #6b4b00;
        background: #fffaeb;
        border-color: #f1dfab;
        border-left-color: #d29a00;
    }
    .dmsg {
        font-weight: 600;
    }
    .dmark {
        font-weight: 700;
        margin-right: 2px;
    }
    .dhelp {
        margin-top: 3px;
        color: #3b3b3b;
    }
    .dmore,
    .dcopy {
        all: unset;
        cursor: pointer;
        font-size: 12px;
        color: #6a6a6a;
        margin-top: 4px;
        min-height: 24px;
        display: inline-flex;
        align-items: center;
    }
    .dcopy {
        margin-left: 2px;
        padding: 0 8px;
        border: 1px solid #ddd;
        border-radius: 5px;
        background: #fff;
    }
    .ddetail {
        margin-top: 4px;
    }
    .dcode {
        font: 12px/1.3 ui-monospace, SFMono-Regular, Menlo, monospace;
        color: #444;
    }
    .ddoc {
        color: #888;
    }
    .dcause {
        margin: 4px 0;
        padding: 6px 8px;
        max-height: 12em;
        overflow: auto;
        white-space: pre-wrap;
        word-break: break-word;
        font: 12px/1.35 ui-monospace, SFMono-Regular, Menlo, monospace;
        color: #333;
        background: #f6f6f6;
        border-radius: 4px;
    }
</style>
