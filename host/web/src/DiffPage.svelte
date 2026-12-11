<script lang="ts">
    // DiffPage — thin Svelte 5 view over `host/web/memex/ui/diffpage.svelte.lina`.
    import {
        DiffPageModel,
        firstDiffSummary,
        traceLineText,
        type DiffPageProps,
    } from './ui/diffpage.gen.svelte';

    let props: DiffPageProps = $props();
    const m = new DiffPageModel(() => props);
</script>

<!-- pointer-events:auto: overlays rendered near .cards inherit its
     pointer-transparency without this. -->
<div class="diffpanel" role="dialog" aria-label="wasm differential executor">
    <div class="dphead">
        <svg class="dpico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2 V6.5 C8 9 4.5 9.4 4.5 12 V14 M8 6.5 C8 9 11.5 9.4 11.5 12 V14 M3 14 H6 M10 14 H13"/></svg>
        <span class="dptitle">diff — differential executor</span>
        <span class="dpsub">llvm vs pliron · wasm or native · first divergence wins</span>
        <button class="dpx" title="close — esc or click outside" onclick={() => props.onclose()} aria-label="close">
            <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M4 4 L12 12 M12 4 L4 12"/></svg>
        </button>
    </div>

    <div class="dpsrc">
        <div class="dpsrclabel">
            rust kernel
            <span class="dpdim">— one source, two builds · `k_*` exports are the kernels · saves as you type</span>
        </div>
        <textarea
            class="dpsrcedit"
            rows="9"
            spellcheck="false"
            bind:value={m.source}
            oninput={() => m.saveSource()}
        ></textarea>
        <div class="dpsrcbar">
            <button
                class="dprun"
                disabled={m.building || m.running || !m.source.trim()}
                title="compile through llvm and pliron, then diff — wasm sweeps k_* exports in-page; native runs both exes bridge-side and diffs stdout — POST /lit-diffbuild (vite dev)"
                onclick={() => void m.buildAndRun()}
            >
                <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 8 L6 11.5 L13.5 4.5"/></svg>
                {m.building ? 'building…' : 'build both + run'}
            </button>
            <select
                class="dpmode"
                bind:value={m.modeSel}
                title="build mode — auto: fn main → native, #![no_std] → light wasm, else wasm std"
            >
                <option value="auto">auto{m.effMode === 'native' ? ' → native' : ' → wasm'}</option>
                <option value="wasm">wasm</option>
                <option value="native">native</option>
            </select>
            {#if m.buildMsg}<span class="dpdim dpbuild">{m.buildMsg}</span>{/if}
        </div>
    </div>

    {#if m.nativeRun}
        <div class="dpnative" class:dpnok={!m.nativeRun.same}>
            <div class="dpnlabel">
                {#if m.nativeRun.same}
                    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M2.5 8.5 L6.5 12 L13.5 4"/></svg>
                    native — same output · {m.nativeRun.lines} lines · exit {m.nativeRun.exit[0]}
                {:else}
                    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M8 3 L14 13 H2 Z M8 7 V10 M8 11.6 V12"/></svg>
                    native — diverged
                    {#if m.nativeRun.firstDiff}
                        at stdout line {m.nativeRun.firstDiff.line}
                    {/if}
                    · exits {m.nativeRun.exit.join(' / ')}{m.nativeRun.signal.some(Boolean) ? ` · signals ${m.nativeRun.signal.join(' / ')}` : ''}
                {/if}
            </div>
            {#if m.nativeRun.firstDiff}
                <div class="dpnrow">
                    <span class="dpsidelabel">llvm</span>
                    <code>{m.nativeRun.firstDiff.llvm}</code>
                </div>
                <div class="dpnrow">
                    <span class="dpsidelabel">pliron</span>
                    <code>{m.nativeRun.firstDiff.pliron}</code>
                </div>
                <button
                    class="dpcopy"
                    title="copy the divergence as a paste-able literal"
                    onclick={(e) => m.copyNativeDiff(e.currentTarget)}
                >copy</button>
            {/if}
            {#each m.nativeRun.stderrTail as tail, i (i)}
                {#if tail}<div class="dperr">stderr[{i === 0 ? 'llvm' : 'pliron'}]: {tail}</div>{/if}
            {/each}
        </div>
    {/if}

    <div class="dpsides">
        {#each m.sides as side (side.id)}
            <section class="dpside" class:over={side.over} class:loaded={!!side.bytes}>
                <label
                    class="dpdrop"
                    ondragover={(e) => {
                        e.preventDefault();
                        side.over = true;
                    }}
                    ondragleave={() => (side.over = false)}
                    ondrop={(e) => {
                        e.preventDefault();
                        side.over = false;
                        void m.takeFile(side, e.dataTransfer?.files?.[0]);
                    }}
                >
                    <input
                        type="file"
                        accept=".wasm,application/wasm"
                        hidden
                        onchange={(e) => {
                            void m.takeFile(side, e.currentTarget.files?.[0]);
                            e.currentTarget.value = '';
                        }}
                    />
                    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 10.5 V2.5 M5 5.5 L8 2.5 L11 5.5 M2.5 10.5 V13.5 H13.5 V10.5"/></svg>
                    {#if side.bytes}
                        <span class="dpname">{side.file}</span>
                        <span class="dpdim">{side.bytes.byteLength.toLocaleString()} B</span>
                    {:else}
                        <span class="dpname dim">{side.id} .wasm</span>
                        <span class="dpdim">drop or click</span>
                    {/if}
                </label>
                <div class="dpsidelabel">{side.title}</div>
                <div class="dpref">
                    <input
                        type="text"
                        placeholder="blob:hash — a vfs ref"
                        bind:value={side.ref}
                        onkeydown={(e) => e.key === 'Enter' && void m.takeRef(side)}
                    />
                    <button title="load this blob hash" onclick={() => void m.takeRef(side)}>load</button>
                </div>
                {#if side.err}<div class="dperr">{side.err}</div>{/if}
            </section>
        {/each}
    </div>

    <div class="dpctl">
        <label class="dpiters">
            iters/call
            <input type="number" min="1" max="100000" bind:value={m.maxIters} />
        </label>
        {#if m.running}
            <button class="dprun" onclick={() => (m.stopFlag = true)} title="stop after the current kernel">
                <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><rect x="4" y="4" width="8" height="8" rx="1"/></svg>
                stop
            </button>
        {:else}
            <button class="dprun" disabled={!m.sides.every((s) => s.bytes)} onclick={() => void m.run()} title="sweep every shared k_* export">
                <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4.5 3 L12 8 L4.5 13 Z"/></svg>
                run
            </button>
        {/if}
        {#if m.firstDiff}
            <span class="dpflag">first divergence: {firstDiffSummary(m.firstDiff)}</span>
        {:else if m.results.length && !m.running}
            <span class="dpok">all {m.results.length} kernels identical over {Math.max(1, Math.floor(m.maxIters) || 1)} iters</span>
        {/if}
    </div>
    {#if m.runErr}<div class="dperr">{m.runErr}</div>{/if}

    {#if m.results.length}
        <table class="dptable">
            <thead>
                <tr><th>kernel</th><th>result</th><th>detail</th></tr>
            </thead>
            <tbody>
                {#each m.results as r (r.kernel)}
                    <tr class:diffrow={r.status === 'diff'}>
                        <td class="dpk">
                            {r.kernel}
                            <button
                                class="dpcopy"
                                title="re-sweep this kernel alone — fresh instances, same iters cap"
                                disabled={m.running}
                                onclick={() => void m.resweep(r.kernel)}
                            ><svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13.5 8 A5.5 5.5 0 1 1 8 2.5 C10.2 2.5 12.1 3.6 13.2 5.2 M13.2 2.4 V5.4 H10.2"/></svg></button>
                        </td>
                        <td class="dpst dpst-{r.status}">{r.status === 'run' ? '…' : r.status === 'same' ? 'same' : r.status}</td>
                        <td class="dpdetail">
                            {r.detail}
                            {#if r.ev}
                                <button
                                    class="dpcopy"
                                    title="copy the divergence as a literal — pastes into a card as data"
                                    onclick={() => r.ev && m.copyLit(r.ev)}
                                ><svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="5.5" y="5.5" width="8" height="8" rx="1.2"/><path d="M10.5 5.5 V3.5 A1.5 1.5 0 0 0 9 2 H4 A1.5 1.5 0 0 0 2.5 3.5 V10 A1.5 1.5 0 0 0 4 11.5 H5.5"/></svg></button>
                            {/if}
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table>
    {/if}

    <details class="dptrace">
        <summary>trace <span class="dpdim">{m.traceLog.length} events</span></summary>
        <ul>
            {#each m.recentTrace as t (t.n)}
                <li class:differ={t.ev.kind !== 'call'}>
                    {traceLineText(t.ev)}
                </li>
            {/each}
        </ul>
    </details>
</div>

<style>
    .diffpanel {
        position: fixed;
        top: 50%;
        left: 50%;
        transform: translate(-50%, -50%);
        z-index: 30;
        pointer-events: auto;
        width: min(720px, 94vw);
        max-height: min(640px, 88vh);
        display: flex;
        flex-direction: column;
        gap: 8px;
        background: var(--panel2);
        border: 1px solid var(--border);
        border-radius: 10px;
        padding: 10px 12px;
        box-shadow: 0 8px 24px var(--shadow);
        color: var(--text);
        font-size: 12px;
        outline: none;
    }
    .dphead {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-shrink: 0;
    }
    .dpico {
        width: 16px;
        height: 16px;
        color: var(--accent);
    }
    .dptitle {
        font-size: 12px;
        font-weight: 600;
    }
    .dpsub {
        flex: 1;
        color: var(--dim);
        font-size: 11px;
    }
    .dpx {
        border: 0;
        background: none;
        color: var(--dim);
        cursor: pointer;
        padding: 2px;
    }
    .dpx:hover {
        color: var(--text);
    }
    .dpx svg {
        width: 14px;
        height: 14px;
        display: block;
    }
    .dpsrc {
        display: flex;
        flex-direction: column;
        gap: 4px;
        border: 1px solid var(--border3);
        border-radius: 8px;
        background: var(--panel);
        padding: 6px;
        flex-shrink: 0;
    }
    .dpsrclabel {
        font-size: 10px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--dim);
    }
    .dpsrclabel .dpdim {
        text-transform: none;
        letter-spacing: 0;
    }
    .dpsrcedit {
        width: 100%;
        resize: vertical;
        min-height: 96px;
        max-height: 30vh;
        background: var(--input);
        color: var(--text);
        border: 1px solid var(--border);
        border-radius: 6px;
        padding: 6px 8px;
        font: 11px/1.5 ui-monospace, monospace;
        tab-size: 4;
        box-sizing: border-box;
    }
    .dpsrcedit:focus {
        outline: none;
        border-color: var(--accent);
    }
    .dpsrcbar {
        display: flex;
        align-items: center;
        gap: 10px;
    }
    .dpmode {
        background: var(--input);
        color: var(--text);
        border: 1px solid var(--border);
        border-radius: 6px;
        font: 11px/1.4 ui-monospace, monospace;
        padding: 3px 6px;
    }
    .dpnative {
        border: 1px solid var(--border);
        border-radius: 8px;
        padding: 8px 10px;
        display: flex;
        flex-direction: column;
        gap: 6px;
        background: var(--panel2);
    }
    .dpnative.dpnok {
        border-color: #a35454;
    }
    .dpnlabel {
        display: flex;
        align-items: center;
        gap: 7px;
        font-size: 11px;
    }
    .dpnlabel svg {
        width: 14px;
        height: 14px;
        flex: none;
    }
    .dpnative:not(.dpnok) .dpnlabel svg {
        color: #7fd18a;
    }
    .dpnok .dpnlabel svg {
        color: #e08a8a;
    }
    .dpnrow {
        display: flex;
        align-items: baseline;
        gap: 8px;
        font: 11px/1.5 ui-monospace, monospace;
    }
    .dpnrow .dpsidelabel {
        width: 38px;
        flex: none;
    }
    .dpnrow code {
        word-break: break-all;
        white-space: pre-wrap;
    }
    .dpbuild {
        font-family: ui-monospace, monospace;
        word-break: break-all;
    }
    .dpcopy {
        border: 0;
        background: none;
        color: var(--dim);
        cursor: pointer;
        padding: 0 2px;
        vertical-align: -2px;
    }
    .dpcopy:hover {
        color: var(--accent);
    }
    .dpcopy svg {
        width: 12px;
        height: 12px;
    }
    .dpsides {
        display: flex;
        gap: 8px;
    }
    .dpside {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 4px;
        border: 1px solid var(--border3);
        border-radius: 8px;
        background: var(--panel);
        padding: 6px;
    }
    .dpside.over .dpdrop {
        border-color: var(--accent);
        color: var(--accent);
    }
    .dpside.loaded .dpdrop {
        border-color: color-mix(in srgb, var(--accent) 55%, transparent);
        border-style: solid;
    }
    .dpdrop {
        display: flex;
        align-items: center;
        gap: 8px;
        border: 1px dashed var(--border3);
        border-radius: 6px;
        padding: 10px;
        cursor: pointer;
        color: var(--dim);
        min-width: 0;
    }
    .dpdrop:hover {
        color: var(--text);
        border-color: var(--border);
    }
    .dpdrop svg {
        width: 16px;
        height: 16px;
        flex: none;
    }
    .dpname {
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        min-width: 0;
    }
    .dpdim {
        color: var(--dim);
        font-size: 10px;
        flex: none;
    }
    .dpsidelabel {
        font-size: 10px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--dim);
    }
    .dpref {
        display: flex;
        gap: 4px;
    }
    .dpref input {
        flex: 1;
        min-width: 0;
        background: var(--input);
        color: var(--text);
        border: 1px solid var(--border);
        border-radius: 6px;
        padding: 3px 6px;
        font: 10px ui-monospace, monospace;
    }
    .dpref button {
        border: 1px solid var(--border);
        background: var(--input);
        color: var(--dim);
        border-radius: 6px;
        padding: 3px 8px;
        font-size: 10px;
        cursor: pointer;
    }
    .dpref button:hover {
        color: var(--accent);
        border-color: var(--accent);
    }
    .dpctl {
        display: flex;
        align-items: center;
        gap: 10px;
    }
    .dpiters {
        display: flex;
        align-items: center;
        gap: 6px;
        color: var(--dim);
        font-size: 11px;
    }
    .dpiters input {
        width: 64px;
        background: var(--input);
        color: var(--text);
        border: 1px solid var(--border);
        border-radius: 6px;
        padding: 3px 6px;
        font: inherit;
    }
    .dprun {
        display: flex;
        align-items: center;
        gap: 6px;
        border: 1px solid var(--accent);
        background: color-mix(in srgb, var(--accent) 18%, transparent);
        color: var(--text);
        border-radius: 6px;
        padding: 4px 12px;
        font-size: 11px;
        cursor: pointer;
    }
    .dprun:disabled {
        opacity: 0.4;
        cursor: default;
    }
    .dprun svg {
        width: 12px;
        height: 12px;
    }
    .dpflag {
        color: #e08a8a;
        font-size: 11px;
    }
    .dpok {
        color: #7fd18a;
        font-size: 11px;
    }
    .dperr {
        color: #e08a8a;
        font-size: 11px;
    }
    .dptable {
        border-collapse: collapse;
        width: 100%;
        font: 11px ui-monospace, monospace;
        overflow-y: auto;
        display: block;
        max-height: 40vh;
    }
    .dptable th,
    .dptable td {
        border-bottom: 1px solid var(--border3);
        padding: 3px 8px;
        text-align: left;
    }
    .dptable th {
        color: var(--dim);
        font-weight: 600;
        font-size: 10px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        position: sticky;
        top: 0;
        background: var(--panel2);
    }
    .dpst-same {
        color: #7fd18a;
    }
    .dpst-diff,
    .dpst-trap {
        color: #e08a8a;
    }
    .dpst-run,
    .dpst-stop {
        color: var(--dim);
    }
    .diffrow .dpk {
        color: #e08a8a;
    }
    .dpdetail {
        word-break: break-all;
    }
    .dptrace {
        border: 1px solid var(--border3);
        border-radius: 6px;
        padding: 4px 8px;
        color: var(--dim);
        font: 10px ui-monospace, monospace;
        flex-shrink: 0;
    }
    .dptrace summary {
        cursor: pointer;
        user-select: none;
    }
    .dptrace ul {
        margin: 4px 0 0;
        padding: 0 0 0 14px;
        max-height: 120px;
        overflow-y: auto;
        scrollbar-width: thin;
    }
    .dptrace li.differ {
        color: #e08a8a;
    }
</style>
