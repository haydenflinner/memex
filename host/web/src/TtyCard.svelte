<script lang="ts">
    import { onDestroy, onMount } from 'svelte';
    import { TtyCardModel, type TtyCardProps } from './ui/ttycard.gen.svelte';

    let props: TtyCardProps = $props();
    const m = new TtyCardModel(() => props);
    onMount(() => m.mount());
    onDestroy(() => m.destroy());
</script>

<div bind:this={m.el} class="ttyface" tabindex="0" role="application" aria-label="tty terminal" onkeydown={(e) => m.key(e)} onpaste={(e) => m.paste(e)} onpointerdown={(e) => m.focusFromPointer(e)}>
    {#if m.frame}
        {#each m.frame.lines as line, y (y)}
            <div class="ttyline">{#each line.runs as run, i (i)}<span style:color={m.col(run.inverse ? run.bg : run.fg)} style:background={m.col(run.inverse ? run.fg : run.bg, true)} class:bold={run.bold} class:dim={run.dim} class:italic={run.italic} class:ul={run.underline} class:strike={run.strikeout}>{run.hidden ? run.text.replace(/./g, ' ') : run.text}</span>{/each}{#if m.frame.cursor.visible && m.frame.cursor.y === y}<span class="ttycursor" style:left={`${m.frame.cursor.x}ch`}></span>{/if}</div>
        {/each}
    {:else}
        <div class="ttyboot">◇ tty — {m.error}</div>
    {/if}
    {#if m.error && m.frame}<div class="ttyerr">{m.error}</div>{/if}
</div>

<style>
    .ttyface { position: relative; overflow: hidden; min-height: 410px; padding: 10px 12px; background: #171512; color: #e9e2d3; font: 13px/17px ui-monospace, SFMono-Regular, Menlo, monospace; outline: none; cursor: text; white-space: pre; tab-size: 8; pointer-events: auto; }
    .ttyline { position: relative; height: 17px; }
    .ttyline span { white-space: pre; }
    .bold { font-weight: 700; } .dim { opacity: .58; } .italic { font-style: italic; } .ul { text-decoration: underline; } .strike { text-decoration: line-through; }
    .ttycursor { position: absolute; top: 0; width: 1ch; height: 17px; background: color-mix(in srgb, #e9e2d3 70%, transparent); mix-blend-mode: difference; }
    .ttyboot, .ttyerr { padding: 12px; color: #d99a25; white-space: pre-wrap; }
    .ttyerr { position: absolute; right: 8px; bottom: 4px; font-size: 11px; }
</style>
