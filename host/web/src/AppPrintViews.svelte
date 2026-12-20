<script lang="ts">
    import { blit } from './app/canvaskit';
    import { ui } from './app/state/ui.svelte';
    import { pick } from './app/pick';
    import { mountNode } from './app/print';
</script>

{#if ui.memo}
    <!-- The memo prints instead of the sheet. A paged document keeps its
         digital page cuts (`break` blocks) so page N prints as page N. -->
    <div id="print-memo" class:paged={ui.memo.paged} class:a7={ui.memo.paged && ui.memo.fmt === 'a7'}>
        {#if !ui.memo.paged}
            <div class="memo-head"><span>{ui.memo.title}</span><span>{ui.memo.date}</span></div>
        {/if}
        {#each ui.memo.blocks as b}
            {#if b.kind === 'break'}
                <div class="memo-break"></div>
            {:else if b.kind === 'head'}
                <h2 class="memo-h">{b.text}</h2>
            {:else if b.kind === 'code'}
                <pre class="memo-code">{b.text}</pre>
            {:else if b.kind === 'mcq'}
                <!-- a multiple-choice cell: the question, each option
                     behind a circle the reader fills on paper -->
                <div class="memo-mcq">
                    <div class="memo-wbq">{b.m.question}</div>
                    {#each b.m.options as o}
                        <div class="memo-opt"><span class="memo-bub">{b.m.pick === o.key ? '●' : '○'}</span><span class="memo-okey">{o.key})</span> {o.label}</div>
                    {/each}
                    {#if b.m.lines > 0}
                        <div class="memo-lines">{#each { length: b.m.lines } as _}<div class="memo-line"></div>{/each}</div>
                    {/if}
                </div>
            {:else if b.kind === 'answer'}
                <!-- a free-response cell: the question, what the reader
                     typed if anything, then its ruled write-in space -->
                <div class="memo-ans">
                    {#if b.a.question}<div class="memo-wbq">{b.a.question}</div>{/if}
                    {#if b.a.response}<pre class="memo-resp">{b.a.response}</pre>{/if}
                    <div class="memo-lines">{#each { length: Math.max(b.a.lines, b.a.response.split('\n').length) } as _}<div class="memo-line"></div>{/each}</div>
                </div>
            {:else if b.kind === 'lines'}
                <div class="memo-lines">{#each { length: b.n } as _}<div class="memo-line"></div>{/each}</div>
            {:else if b.kind === 'img'}
                <canvas class="memo-img" use:blit={b.canvas} style:width="{(b.w * ui.memo.mm).toFixed(1)}mm"></canvas>
            {:else if b.kind === 'svg'}
                <div class="memo-svg" style:width="{(b.w * ui.memo.mm).toFixed(1)}mm">{@html b.svg}</div>
            {:else if b.kind === 'table'}
                <table class="memo-table" style:font-size="{(ui.memo.paged ? 16 * ui.memo.mm : 8 * 0.3528).toFixed(2)}mm">
                    <caption>{b.name}</caption>
                    <tbody>
                        {#if ui.memo.paged && !b.plain && b.rows.length > 7 && b.rows[0].length <= 4}
                            {#each b.rows[0] as h, ci}
                                <tr><th>{h}</th>{#each b.rows.slice(1) as row}<td>{row[ci]}</td>{/each}</tr>
                            {/each}
                        {:else}
                            {#each b.rows as row, ri}
                                <tr>{#each row as v}{#if ri === 0}<th>{v}</th>{:else}<td>{v}</td>{/if}{/each}</tr>
                            {/each}
                        {/if}
                    </tbody>
                </table>
            {/if}
        {/each}
    </div>
{/if}

{#if ui.printSpec}
    <div id="print-sheet" class:fit={ui.printFit && !ui.printSpec.page} class:truesize={!!ui.printSpec.page}>
        {#each ui.printSpec.sheets as sheet}
            <div class="cropbox" style:height={ui.printSpec.page ? `${ui.printSpec.page[1]}mm` : null}>
                <div class="psheet" style:width="{sheet.w}px" style:height="{sheet.h}px">
                    <canvas use:blit={sheet.ink}></canvas>
                    <div class="psheetdom" use:mountNode={sheet.dom}></div>
                </div>
            </div>
        {/each}
    </div>
{/if}

<style>
    @import './app/styles/print.css';
</style>
