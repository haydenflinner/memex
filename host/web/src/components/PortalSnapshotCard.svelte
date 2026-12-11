<script lang="ts">
    import { snapshotProvenanceLabel } from '../portalsnapshot';
    import { downloadSnapshot } from './snapshotdownload';
    import { PortalSnapshotCardModel, type PortalSnapshotCardProps } from '../ui/portalsnapshotcard.gen.svelte';

    let props: PortalSnapshotCardProps = $props();
    const m = new PortalSnapshotCardModel(() => props);
    const p = $derived(m.p);
</script>

<article class="snapshot">
    <!-- r[impl comp.audience.chip] -->
    <!-- r[impl comp.audience.chip-record] -->
    <header class="provenance">
        <strong>{snapshotProvenanceLabel(props.snapshot, (props.previewOnly ?? false) || !!props.onOpenSource)}</strong>
        <p>{p.transform === 'full' ? 'Full-page snapshot' : p.transform === 'crop+summarize' ? 'Snapshot with summaries'
            : p.transform === 'crop+redact' ? 'Snapshot with details removed' : 'Snapshot of the selected area'}</p>
        {#if !props.previewOnly}
            <p>Shared {new Date(p.releasedAt).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })}{p.releasedBy ? ' by ' + p.releasedBy : ''}</p>
            <p><strong>Shared with:</strong> {m.audience}</p>
        {/if}
    </header>
    {#if props.snapshot.preview}
        <div class="thumbnail"><img src={props.snapshot.preview.dataUrl} alt="Preview of the captured area" width={props.snapshot.preview.width} height={props.snapshot.preview.height} /></div>
    {/if}
    <p class="muted">{m.count(m.content.cards.length, 'card')} · {m.content.canvasText.length} canvas text · {m.count(m.content.ink.length, 'ink stroke')}</p>
    {#if props.snapshot.caption}<p class="caption">{props.snapshot.caption}</p>{/if}
    {#if m.omitted.offFrameCards || m.omitted.hiddenInkStrokes || m.omitted.nestedPortals}
        <p class="muted">Not included: {[
            m.omitted.offFrameCards && `${m.count(m.omitted.offFrameCards, 'card')} outside the selection`,
            m.omitted.hiddenInkStrokes && m.count(m.omitted.hiddenInkStrokes, 'hidden ink stroke'),
            m.omitted.nestedPortals && 'content inside other portals',
        ].filter(Boolean).join(' · ')}</p>
    {/if}
    <details open={props.previewOnly ?? false}>
        <summary>Inspect semantic content</summary>
        <details class="snapshot-details">
            <summary>Snapshot details</summary>
            <dl>
                <dt>Source page ID</dt><dd><code>{p.sourcePageId ?? 'Not recorded'}</code></dd>
                <dt>Revision pin</dt><dd><code>{p.pin ?? 'Not recorded'}</code></dd>
                <dt>Who could see the original</dt><dd>{p.sourceAudience === 'unknown' ? 'Not recorded' : p.sourceAudience}</dd>
            </dl>
        </details>
        <div class="semantic-content">
            {#each m.content.cards as card}
                <section>
                    <strong>{card.kind}{card.title ? ' · ' + card.title : ''}</strong>
                    {#if card.clipped}<span class="muted"> · At the edge of the selection</span>{/if}
                    {#if card.redacted}<span class="muted"> · Partly hidden</span>{/if}
                    {#if card.summarized}<span class="muted"> · Summarized</span>{/if}
                    {#if card.nestedPortalRef}<p>Portal reference only</p>{/if}
                    {#if card.summary !== undefined}<div>Summary</div><pre>{card.summary}</pre>{/if}
                    {#if card.source !== undefined}<pre class:prose={card.kind === 'prose'}>{card.source}</pre>{/if}
                    {#if card.output !== undefined}<div>Output</div><pre>{card.output}</pre>{/if}
                </section>
            {/each}
            {#if m.content.canvasText.length}
                <section>
                    <strong>Canvas text</strong>
                    {#each m.content.canvasText as item}
                        {#if item.clipped}<p class="muted">At the edge of the selection</p>{/if}
                        <pre class="prose">{item.text || (item.clipped ? 'No whole text visible in the selection.' : '')}</pre>
                    {/each}
                </section>
            {/if}
            {#if m.content.ink.length}
                <section>
                    <strong>Ink</strong>
                    <p>{m.count(m.content.ink.length, 'stroke')}. The original lines are included in the download.</p>
                </section>
            {/if}
        </div>
    </details>
    {#if !props.previewOnly}
        <div class="actions">
            <button onclick={() => void m.copy(false)}>Copy JSON</button>
            <button onclick={() => void m.copy(true)}>Copy Markdown</button>
            <button onclick={() => downloadSnapshot(props.snapshot, !!props.onOpenSource)}>Download</button>
            {#if props.onOpenSource}<button onclick={() => props.onOpenSource?.(props.snapshot)}>Open source</button>{/if}
        </div>
        {#if m.status}<p role="status">{m.status}</p>{/if}
    {/if}
</article>

<style>
    @import './snapshotcontrols.css';
    .snapshot { display: grid; gap: .55rem; min-width: 0; padding: .75rem; margin-block: .4rem; border: 1px solid var(--border); border-radius: 10px; background: var(--panel2); color: var(--text); overflow-wrap: anywhere; }
    .provenance { display: grid; gap: .2rem; padding: .55rem .7rem; border-inline-start: 3px solid var(--accent); border-radius: 6px; background: var(--accent-soft); }
    .provenance > strong { font-size: 1.1em; }
    summary { color: var(--accent); font-weight: 600; cursor: pointer; }
    .snapshot-details { margin-block: .4rem; }
    dl { margin: .35rem 0; }
    dt { font-weight: 600; }
    dd { margin: 0 0 .3rem; }
    p { margin: 0; }
    .thumbnail { display: grid; place-items: center; min-width: 0; padding: .4rem; border: 1px solid var(--border2); border-radius: 6px; background: var(--panel); }
    img { display: block; max-width: 100%; height: auto; max-height: 18rem; object-fit: contain; }
    .semantic-content { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(14rem, 100%), 1fr)); gap: .45rem .75rem; margin-top: .4rem; }
    section { min-width: 0; border-top: 1px solid var(--border2); padding-top: .35rem; }
    pre { margin: .25rem 0; white-space: pre-wrap; overflow-wrap: anywhere; padding: .4rem .55rem; background: var(--input); border-radius: 6px; font-size: inherit; }
    pre.prose { background: transparent; padding: 0; font: inherit; }
    .caption { white-space: pre-wrap; }
    .muted { color: var(--dim); }
    .actions { display: flex; flex-wrap: wrap; gap: .35rem; }
</style>
