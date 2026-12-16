<script lang="ts">
    import { untrack } from 'svelte';
    import { ui } from './app/state/ui.svelte';
    import { pageUrl } from './app/links';
    import { ShelfBaseModel, members, visible, columns, groups, summary, cell, field, coordinates, type ShelfRow } from './ui/shelfbase.gen.svelte';
    let { src }: { src: string } = $props();
    const m = new ShelfBaseModel();
    const names = $derived(members(src));
    const rows = $derived(visible(m.rows, m.query, m.sort, m.reverse));
    const keys = $derived(columns(m.rows, false));
    const numbers = $derived(columns(m.rows, true));
    const metric = $derived(m.metric || numbers[0] || '');
    const choices = $derived([...new Set(['title', ...keys, 'tags', 'path', 'updated', 'hash'])]);
    let first = $state(1);
    const shown = $derived(['title', ...choices.slice(first, first + 3)]);
    $effect(() => {
        const args = [src, names, ui.annotate] as const;
        return untrack(() => m.mount(...args));
    });
</script>

{#snippet title(r: ShelfRow)}
    <a href={pageUrl(r.path)} data-wiki={r.path} title={r.path}>{r.title}</a>
{/snippet}
{#snippet editor(r: ShelfRow, key: string)}
    {@const f = field(r, key)}
    {#if f && r.link.writable()}
        {#if f.choices.length}
            <select data-field={key} aria-label={r.title + ' ' + key} value={f.value} disabled={m.busy}
                onchange={(e) => m.edit(r, f, e.currentTarget)}>
                {#each f.choices as v}<option>{v}</option>{/each}
            </select>
        {:else}
            <input data-field={key} aria-label={r.title + ' ' + key} value={f.value} disabled={m.busy}
                onchange={(e) => m.edit(r, f, e.currentTarget)} />
        {/if}
    {:else}{cell(r, key)}{/if}
{/snippet}

<section class="base" aria-label="Page shelf">
    <nav>
        {#each ['Table', 'Gallery', 'Kanban', 'Map'] as mode}
            <button data-view={mode} aria-pressed={m.mode === mode} onclick={() => { m.error = ""; m.mode = mode; }}>{mode}</button>
        {/each}
    </nav>
    <div class="tools">
        <input type="search" placeholder="Filter pages" aria-label="Filter pages" bind:value={m.query} />
        <label>Sort <select bind:value={m.sort}>{#each choices as k}<option>{k}</option>{/each}</select></label>
        <button aria-label="Reverse sort" onclick={() => m.reverse = !m.reverse}>{m.reverse ? '↓' : '↑'}</button>
        {#if m.mode === 'Table'}
            <label>From <select aria-label="First property" bind:value={first}>
                {#each choices.slice(1) as k, i}<option value={i+1}>{k}</option>{/each}
            </select></label>
        {/if}
        {#if m.mode === 'Kanban'}
            <label>Group <select bind:value={m.group}>{#each choices as k}<option>{k}</option>{/each}</select></label>
        {/if}
    </div>
    <div class="stats">
        <strong>Count {rows.length}</strong>
        {#if numbers.length}
            <select aria-label="Summarize" value={metric} onchange={e => m.metric = e.currentTarget.value}>
                {#each numbers as key}<option>{key}</option>{/each}
            </select>
            <span>{summary(rows, metric)}</span>
        {/if}
        {#if ui.annotate}<b>Private</b>{/if}
    </div>
    {#if m.error}<div role="alert">{m.error}</div>{/if}
    {#if !rows.length}
        <p>No matching pages</p>
    {:else if m.mode === 'Table'}
        <div class="sheet">
            <table>
                <thead><tr>{#each shown as key}<th>{key}</th>{/each}</tr></thead>
                <tbody>{#each rows as r (r.path)}
                    <tr data-path={r.path} data-doc={r.link.doc.id}>{#each shown as key}
                        <td>{#if key === 'title'}{@render title(r)}{:else}{@render editor(r, key)}{/if}</td>
                    {/each}</tr>
                {/each}</tbody>
            </table>
        </div>
    {:else if m.mode === 'Gallery'}
        <div class="grid">
            {#each rows as r (r.path)}
                <article>{@render title(r)}<p>{r.preview}</p>
                    {#each r.fields as f}<span class="badge">{f.key} · {f.value}</span>{/each}
                </article>
            {/each}
        </div>
    {:else if m.mode === 'Kanban'}
        <div class="grid board">
            {#each groups(rows, m.group) as label}
                <div><h4>{label || 'Unassigned'}</h4>
                    {#each rows as r (r.path)}
                        {#if cell(r, m.group) === label}
                            <article data-path={r.path}>{@render title(r)}{@render editor(r, m.group)}</article>
                        {/if}
                    {/each}
                </div>
            {/each}
        </div>
    {:else}
        <svg viewBox="-8 -8 376 196" role="img" aria-label="World map">
            <defs><pattern id="degrees" width="30" height="30" patternUnits="userSpaceOnUse">
                <path d="M30 0H0V30" fill="none" stroke="currentColor" stroke-opacity=".18"/>
            </pattern></defs>
            <path fill="currentColor" opacity=".18" d="M12 24L56 18 95 21 115 38 100 48 88 62 76 62 99 82 88 78 68 60 54 40 32 31Z M99 79L118 79 145 98 130 121 112 146 105 122 99 101 91 90Z M107 13L154 7 135 28 118 30Z M169 54L191 52 213 60 225 78 232 79 220 92 220 108 199 125 189 107 185 91 163 85 162 69Z M170 53L170 41 192 34 185 27 202 19 219 23 242 18 280 14 313 21 350 25 339 34 321 35 309 51 300 67 286 70 284 86 267 68 258 82 248 65 229 60 222 74 213 58 198 50 179 47Z M293 112L311 103 320 108 325 101 334 117 327 129 305 123 294 126Z M0 164L58 157 103 163 150 159 191 164 245 155 310 160 360 163V180H0Z"/>
            <path fill="url(#degrees)" d="M0 0H360V180H0Z"/>
            {#each rows as r}
                {@const p = coordinates(r)}
                {#if p}
                    <a href={pageUrl(r.path)} data-wiki={r.path}><title>{r.title}</title>
                        <circle cx={p.x} cy={p.y} r="4" fill="var(--accent)" stroke="currentColor"/>
                        <text x={p.x} y={p.y > 15 ? p.y - 7 : p.y + 13} text-anchor={p.x > 180 ? 'end' : 'start'}>{r.title}</text>
                    </a>
                {/if}
            {/each}
        </svg>
    {/if}
</section>

<style>
    .base { font: 14px/1.4 system-ui,sans-serif; white-space: normal; min-width: 0; max-width: 100%; color:var(--text); --line:color-mix(in srgb,currentColor 16%,transparent); }
    nav,.tools,.stats { display:flex; gap:6px; flex-wrap:wrap; align-items:center; margin-bottom:10px; }
    button,input,select { color:inherit; font:inherit; background:transparent; padding:5px 8px; border:1px solid var(--line); border-radius:7px; max-width:100%; box-sizing:border-box; }
    option { color:CanvasText; background:Canvas; }
    button,select { cursor:pointer; }
    [aria-pressed=true],article,.stats,.badge { background:color-mix(in srgb,var(--accent) 10%,transparent); }
    [aria-pressed=true] { color:var(--accent); border-color:currentColor; font-weight:650; }
    .tools input { flex:1; min-width:90px; width:110px; }
    .stats { padding:6px 10px; border-radius:8px; font-size:13px; gap:10px; }
    .sheet { container-type:inline-size; max-width:100%; }
    table { border-collapse:separate; border-spacing:0; width:100%; table-layout:fixed; }
    th,td { text-align:left; padding:5px; border-bottom:1px solid var(--line); overflow-wrap:anywhere; }
    td input,td select { width:100%; min-width:0; }
    @container (max-width: 460px) {
        tr > :nth-child(n+4) { display:none; }
        td input,td select { padding:4px 2px; }
    }
    a { color:var(--accent); font-weight:650; }
    .grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(150px,100%),1fr)); gap:10px; overflow-wrap:anywhere; }
    h4 { margin:0 0 6px; }
    article { padding:12px; border-radius:10px; margin-bottom:6px; }
    article select,article input { display:block; margin-top:8px; width:100%; }
    .badge { display:inline-block; padding:2px 6px; border-radius:6px; margin:2px; font-size:12px; max-width:93%; }
    svg { display:block; width:100%; background:color-mix(in srgb,#3289ac 9%,transparent); border-radius:10px; }
    text { font:600 13px system-ui; fill:currentColor; }
    [role=alert] { color:var(--text); border-left:3px solid #d86838; padding:5px 10px; margin-bottom:8px; overflow-wrap:anywhere; }
</style>
