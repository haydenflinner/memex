<script lang="ts">
    // r[impl inbox.surface]
    import { actionLabel, inboxGroups, readItems } from './inbox';
    import { InboxViewModel, type InboxViewProps } from './ui/inboxview.gen.svelte';

    let props: InboxViewProps = $props();
    const m = new InboxViewModel(() => props);
</script>

<div class="inboxview" role="region" aria-label="inbox">
    <header>
        <div>
            <h1>Inbox</h1>
            <p>{m.hasUnread ? 'materials readied since you last looked' : 'nothing unread — the record is below'}</p>
        </div>
        <div class="topactions">
            {#if m.hasUnread}<button onclick={() => props.onreadall()}>mark all read</button>{/if}
            <button onclick={() => props.onclose()} title="show the inbox document as cards">edit cards</button>
        </div>
    </header>

    {#if m.hasUnread}
        <section class="new">
            {#each inboxGroups(props.items) as lane (lane.lane)}
                <section class="lane">
                    <h2>{lane.lane}</h2>
                    {#each lane.days as day (day.day)}
                        <div class="day">{day.day}</div>
                        {#each day.items as item (item.id)}
                            <article class="item unread">
                                <div class="meta"><span class="kind">{item.kind}</span><span>{item.from}</span><span>{m.fmtWhen(item.at)}</span></div>
                                <h3>{item.title}</h3>
                                <p>{item.whatFor}</p>
                                <div class="actions">
                                    <button class="primary" onclick={() => props.onopen(item)}>{actionLabel(item)}</button>
                                    {#if item.target}<code>{m.esc(item.target)}</code>{/if}
                                </div>
                            </article>
                        {/each}
                    {/each}
                </section>
            {/each}
        </section>
    {:else}
        <section class="empty">
            <p>Agents write readied materials here as cards on this same document. Nothing is waiting right now.</p>
        </section>
    {/if}

    {#if readItems(props.items).length}
        <section class="old">
            <h2>read</h2>
            {#each readItems(props.items).slice().reverse().slice(0, 30) as item (item.id)}
                <article class="item">
                    <div class="meta"><span class="kind">{item.kind}</span><span>{item.from}</span><span>{m.fmtWhen(item.at)}</span></div>
                    <h3>{item.title}</h3>
                    <p>{item.whatFor}</p>
                    <div class="actions"><button onclick={() => props.onopen(item)}>{actionLabel(item)}</button></div>
                </article>
            {/each}
        </section>
    {/if}
</div>

<style>
    .inboxview {
        position: fixed;
        inset: 0;
        z-index: 8800;
        overflow: auto;
        box-sizing: border-box;
        padding: 42px max(32px, calc((100vw - 920px) / 2));
        background: color-mix(in srgb, var(--paper, #f7f2e8) 96%, white);
        color: #221f1a;
        font-family: Inter, system-ui, sans-serif;
    }
    header {
        display: flex;
        align-items: end;
        justify-content: space-between;
        gap: 24px;
        border-bottom: 1px solid #0002;
        padding-bottom: 20px;
        margin-bottom: 24px;
    }
    h1 { margin: 0; font-size: 42px; letter-spacing: -0.04em; }
    h2 { margin: 28px 0 8px; font-size: 14px; letter-spacing: 0.12em; text-transform: uppercase; color: #686052; }
    h3 { margin: 4px 0 6px; font-size: 20px; letter-spacing: -0.02em; }
    p { margin: 0; line-height: 1.45; color: #494236; }
    .day { margin-top: 14px; font-size: 12px; color: #7c7464; }
    .item {
        max-width: 780px;
        padding: 16px 18px;
        margin: 10px 0;
        border: 1px solid #0001;
        border-radius: 12px;
        background: #fffdf7;
        box-shadow: 0 1px 3px #0001;
    }
    .item.unread { border-left: 4px solid #315efb; }
    .old .item { opacity: 0.68; }
    .meta { display: flex; gap: 10px; font-size: 12px; color: #786f5f; }
    .kind { font-weight: 650; color: #315efb; }
    .actions { display: flex; align-items: center; gap: 12px; margin-top: 12px; }
    button {
        border: 1px solid #0002;
        border-radius: 999px;
        background: #fff;
        padding: 7px 13px;
        font: inherit;
        cursor: pointer;
    }
    button.primary { color: white; background: #315efb; border-color: #315efb; }
    code { font-size: 12px; color: #6a6254; }
    .empty { max-width: 680px; padding: 30px 0; font-size: 17px; }
    .topactions { display: flex; gap: 8px; }
</style>
