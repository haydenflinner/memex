<script lang="ts">
    import PortalSnapshotCard from './PortalSnapshotCard.svelte';
    import { PortalSnapshotModalModel, type PortalSnapshotModalProps } from '../ui/portalsnapshotmodal.gen.svelte';

    let props: PortalSnapshotModalProps = $props();
    const m = new PortalSnapshotModalModel(() => props);
    $effect(() => m.dialogEffect());
</script>

<dialog bind:this={m.dialog} aria-labelledby="portal-snapshot-heading" oncancel={(e) => m.onCancel(e)}>
    <header>
        <h2 id="portal-snapshot-heading">Snapshot portal</h2>
        <button disabled={m.busy} onclick={() => props.onClose()}>Close</button>
    </header>
    {#if !props.capture}
        <p role="status">Capturing the portal…</p>
    {:else if !props.capture.ok}
        <p role="status">{props.capture.reason}</p>
    {:else}
        <div class="release-layout">
            <div class="release-controls">
                <!-- r[impl comp.release.transform] -->
                <fieldset disabled={m.busy}>
                    <legend>Include in the snapshot</legend>
                    {#each props.capture.draft.content.cards as card (card.id)}
                        <div class="card-option">
                            <label><input type="checkbox" checked={!Object.hasOwn(m.remove, card.id) || !m.remove[card.id]} onchange={(e) => m.setRemove(card.id, e.currentTarget.checked)} /> {card.title || card.kind}</label>
                            {#if !Object.hasOwn(m.remove, card.id) || !m.remove[card.id]}
                                {#if card.clipped && Object.hasOwn(props.capture.draft.edgeText, card.id)}
                                    <label><input type="checkbox" checked={Object.hasOwn(m.full, card.id) && m.full[card.id]} onchange={(e) => m.setFull(card.id, e.currentTarget.checked)} /> Include full text instead of the clipped excerpt</label>
                                {/if}
                                <details class="summary-option">
                                    <summary>Replace with a summary</summary>
                                    <textarea rows="2" aria-label={`Summary for ${card.title || card.kind} card`} value={Object.hasOwn(m.summaries, card.id) ? m.summaries[card.id] : ''} oninput={(e) => m.setSummary(card.id, e.currentTarget.value)}></textarea>
                                </details>
                            {/if}
                        </div>
                    {/each}
                    <div class="content-toggles">
                        <label><input type="checkbox" bind:checked={m.showCanvasText} /> Canvas text</label>
                        <label><input type="checkbox" bind:checked={m.showInk} /> Ink</label>
                        <label><input type="checkbox" bind:checked={m.showPreview} disabled={!props.capture.draft.preview} /> Preview thumbnail</label>
                    </div>
                    {#if m.showCanvasText}
                        {#each props.capture.draft.content.canvasText.filter((t) => t.clipped) as item, i (item.id)}
                            <label><input type="checkbox" checked={Object.hasOwn(m.fullCanvas, item.id) && m.fullCanvas[item.id]} onchange={(e) => m.setFullCanvas(item.id, e.currentTarget.checked)} />
                                Include the full canvas text {item.text ? `starting “${item.text}”` : `for label ${i + 1} at the edge`}</label>
                        {/each}
                    {/if}
                    <label><input type="checkbox" bind:checked={m.redactSource} /> Hide the original page’s name and address</label>
                    {#if props.capture.draft.preview && m.showPreview && !m.transformed?.preview}
                        <small>The original thumbnail is omitted so it cannot reveal removed or summarized content.</small>
                    {/if}
                    <label>Caption (optional)<textarea rows="1" bind:value={m.caption}></textarea></label>
                </fieldset>
                <fieldset disabled={m.busy}>
                    <legend>Destination</legend>
                    <label>Release to
                        <select bind:value={m.route}>
                            <option value="messages">Send in Messages</option>
                            <option value="clipboard">Copy JSON</option>
                            <option value="file">Download JSON</option>
                        </select>
                    </label>
                    {#if m.route === 'messages'}
                        <label>Recipient or chat
                            <select bind:value={m.target}>
                                <option value="">Choose a Note recipient or Chat thread</option>
                                {#each props.destinations as d (d.id)}<option value={d.id}>{d.label}</option>{/each}
                            </select>
                        </label>
                        {#if !props.destinations.length}<p>No Notes recipients or Chat threads are available. You can copy or download instead.</p>{/if}
                    {/if}
                </fieldset>
                <!-- r[impl comp.audience.compare] -->
                <!-- r[impl comp.audience.unknown] -->
                <section class="audience">
                    <h3>Who can see this?</h3>
                    {#if m.route === 'messages' && !m.destination}
                        <p>Choose a recipient or chat to see who will get this snapshot.</p>
                    {:else}
                        <p><strong>{m.audience}</strong></p>
                        <p>They can read this copy even if they can’t open the original page.</p>
                    {/if}
                    {#if props.capture.draft.provenance.sourceAudience === 'unknown'}
                        <p>Nina can’t check who can open the original page.</p>
                    {:else}
                        <p>Who can see the original: {props.capture.draft.provenance.sourceAudience}. Nina can’t check whether that includes everyone receiving this copy.</p>
                    {/if}
                </section>
            </div>
            <div class="release-preview">
                <h3>Release preview</h3>
                <!-- r[impl comp.release.provenance] -->
                {#if m.preview?.snapshot}<PortalSnapshotCard snapshot={m.preview.snapshot} previewOnly />{/if}
                {#if m.preview?.trimmed}<p role="status">The preview thumbnail will be omitted to fit under the 64 KiB sealed-note limit. Semantic content is unchanged.</p>{/if}
                {#if m.preview?.problem}<p role="alert">{m.preview.problem}</p>{/if}
            </div>
        </div>
        {#if m.error}<p role="alert">{m.error}</p>{/if}
        <!-- r[impl comp.release.act] -->
        <!-- r[impl comp.audience.release-verb] -->
        <footer>
            <!-- r[impl comp.release.snapshot] -->
            <p class="warning">This is a frozen copy. It survives later edits, access revocation, and erasure of the source page.</p>
            <button class="release" disabled={m.busy || !m.preview?.snapshot || !!m.preview.problem || (m.route === 'messages' && !m.destination)} onclick={() => void m.release()}>
                {m.busy ? 'Releasing…' : m.route === 'messages' ? 'Release & send snapshot' : m.route === 'clipboard' ? 'Release to clipboard' : 'Release to file'}
            </button>
        </footer>
    {/if}
</dialog>

<style>
    @import './snapshotcontrols.css';
    dialog { width: min(70rem, calc(100vw - 2rem)); max-height: calc(100dvh - 2rem); overflow: auto; box-sizing: border-box; padding: 1rem; border: 1px solid var(--border); border-radius: 12px; background: var(--panel); color: var(--text); box-shadow: 0 10px 32px var(--shadow); font: 14px/1.45 system-ui, sans-serif; }
    dialog::backdrop { background: rgb(0 0 0 / .48); }
    header, footer { display: flex; align-items: center; justify-content: space-between; gap: .6rem; }
    h2 { margin: 0; font-size: 1.25rem; }
    h3 { margin: 0; font-size: 1rem; }
    .release-layout { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.15fr); gap: 1rem; align-items: start; margin-block: .75rem; }
    .release-controls { display: grid; gap: .65rem; min-width: 0; }
    .release-preview { min-width: 0; }
    fieldset, .audience { display: grid; gap: .45rem; padding: .65rem; border: 1px solid var(--border2); border-radius: 8px; margin: 0; min-width: 0; overflow-wrap: anywhere; background: var(--panel2); }
    legend { font-weight: 600; padding-inline: .25rem; }
    .audience p { margin: 0; }
    .card-option { display: grid; gap: .3rem; border-bottom: 1px solid var(--border2); padding-bottom: .4rem; }
    label:has(input) { display: flex; align-items: center; gap: .4rem; cursor: pointer; }
    input[type='checkbox'] { appearance: none; display: grid; place-content: center; flex: none; inline-size: 1.125rem; block-size: 1.125rem; margin: 0; border: 1px solid var(--faint); border-radius: 4px; background: var(--panel2); color: var(--on-accent); cursor: pointer; }
    input[type='checkbox']:checked { background: var(--accent-fill); border-color: var(--accent-fill); }
    input[type='checkbox']:checked::before { content: ''; inline-size: .55rem; block-size: .3rem; border: solid currentColor; border-width: 0 0 2px 2px; transform: translateY(-1px) rotate(-45deg); }
    input:disabled { opacity: .55; cursor: default; }
    .content-toggles { display: flex; flex-wrap: wrap; gap: .2rem .75rem; }
    .summary-option { padding-inline-start: 1.525rem; }
    summary { color: var(--accent); cursor: pointer; }
    textarea, select { display: block; width: 100%; min-width: 0; min-height: 2.25rem; margin-top: .2rem; padding: .35rem .55rem; box-sizing: border-box; border: 1px solid var(--border); border-radius: 6px; color: var(--text); background: var(--input); font: inherit; }
    select { appearance: none; padding-inline-end: 2rem; background-image: linear-gradient(45deg, transparent 50%, var(--dim) 50%), linear-gradient(135deg, var(--dim) 50%, transparent 50%); background-position: right 1rem center, right .6875rem center; background-size: .3125rem .3125rem; background-repeat: no-repeat; }
    textarea { resize: vertical; }
    input:focus-visible, select:focus-visible, textarea:focus-visible, summary:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
    .warning { margin: 0; padding: .6rem; border-inline-start: 3px solid var(--accent); background: var(--accent-soft); }
    footer { flex-wrap: wrap; }
    footer button { margin-inline-start: auto; }
    button.release { background: var(--accent-fill); border-color: var(--accent-fill); color: var(--on-accent); }
    button.release:hover:not(:disabled) { background: var(--accent-hi); }
    @media (max-width: 800px) {
        .release-layout { grid-template-columns: minmax(0, 1fr); }
    }
    @media (max-width: 520px) {
        dialog { width: calc(100vw - 1rem); max-height: calc(100dvh - 1rem); padding: .75rem; }
        footer button { width: 100%; }
        textarea, select { font-size: 16px; }
        label:has(input) { min-height: 2.25rem; }
    }
</style>
