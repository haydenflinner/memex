<script lang="ts">
    // r[impl app.chrome.breadcrumbs]
    import { pageTrail, pageBackTo } from './app/navigate.svelte';
    import { BreadcrumbsModel, type BreadcrumbsProps } from './ui/breadcrumbs.gen.svelte';

    let props: BreadcrumbsProps = $props();
    const m = new BreadcrumbsModel(() => props);
</script>

<nav class="crumbs" aria-label="Breadcrumb">
    <ol bind:this={m.listEl}>
        {#each m.view.shown as i, n (i)}
            {#if m.view.hidden.length && n === m.view.gapAt}
                <li class="gap">
                    <button
                        class="crumb more"
                        aria-label="show {m.view.hidden.length} more page{m.view.hidden.length === 1 ? '' : 's'} in the trail"
                        title={m.view.hidden.map((idx) => m.label(idx)).join(' › ')}
                        onclick={() => void m.expand()}>…</button
                    ><span class="sep" aria-hidden="true">›</span>
                </li>
            {/if}
            <li>
                <button
                    class="crumb"
                    data-crumb={i}
                    title="back to {m.label(i)}{pageTrail.length - i > 1 ? ` (${pageTrail.length - i} pages back)` : ''}"
                    onclick={() => void pageBackTo(i)}>{m.label(i)}</button
                ><span class="sep" aria-hidden="true">›</span>
            </li>
        {/each}
        <li class="here">
            <h1 class="rbtitle db-title-static" aria-current="page" title={props.current}>{props.current}</h1>
        </li>
    </ol>
</nav>

<style>
    .crumbs {
        min-width: 0;
        flex: 1 1 auto;
        overflow: hidden;
    }
    ol {
        display: flex;
        align-items: center;
        min-width: 0;
        margin: 0;
        padding: 0;
        list-style: none;
        white-space: nowrap;
    }
    li {
        display: flex;
        align-items: center;
        min-width: 0;
        flex: 0 1 auto;
    }
    /* The open page keeps the most room; old crumbs shrink first. */
    li.here {
        flex: 1 1 auto;
        min-width: 4em;
    }
    li.gap {
        flex: none;
    }
    .crumb {
        min-width: 0;
        max-width: 14em;
        min-height: 32px;
        padding: 0 6px;
        border: 1px solid transparent;
        border-radius: 6px;
        background: none;
        color: var(--dim);
        font: 14px/1.3 system-ui, sans-serif;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        cursor: pointer;
    }
    .crumb:hover {
        color: var(--text);
        background: var(--panel2, rgba(0, 0, 0, 0.05));
        text-decoration: underline;
    }
    .crumb:focus-visible {
        outline: 2px solid var(--accent);
        outline-offset: 1px;
        color: var(--text);
    }
    .crumb.more {
        flex: none;
        padding: 0 8px;
        font-weight: 600;
    }
    .sep {
        flex: none;
        padding: 0 1px;
        color: var(--dim);
    }
    .rbtitle {
        margin: 0 0 0 4px;
        min-width: 0;
        font: 600 15px/1.3 system-ui, sans-serif;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    li:first-child .rbtitle {
        margin-left: 0;
    }
    /* A phone's finger needs the full target. */
    @media (pointer: coarse) {
        .crumb {
            min-width: 32px;
            min-height: 44px;
        }
        /* Room for the narrowest crumb and its separator, so they do not overlap. */
        li:not(.here, .gap) {
            min-width: 44px;
        }
    }
</style>
