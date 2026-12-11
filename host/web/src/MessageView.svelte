<script lang="ts">
    // MessageView — thin Svelte 5 view over `host/web/memex/ui/messageview.svelte.lina`.
    import UiIcon from './UiIcon.svelte';
    import MessageComposer from './MessageComposer.svelte';
    import { followMessageEnd } from './message-end.svelte';
    import PortalSnapshotCard from './components/PortalSnapshotCard.svelte';
    import {
        followMentionLink,
        MessageViewModel,
        msgAvatarHue,
        msgHhmm,
        msgRuns,
        QUICK_REACTS,
        type MessageViewProps,
    } from './ui/messageview.gen.svelte';

    let props: MessageViewProps = $props();
    const mv = new MessageViewModel(() => props);
</script>

<div class="mv">
    {#if mv.pinned.length}
        <div class="pins" title="pinned">
            <UiIcon name="pin" /> {#each mv.pinned as p (p.key)}<span class="pin">{props.label(p.person)}: {p.text.slice(0, 60)}</span>{/each}
        </div>
    {/if}
    <div class="log" {@attach followMessageEnd(() => mv.chatScrollRequest, true)}>
        <div>
            {#each props.messages as m, i (m.key)}
                {#if m.key === mv.firstNew}<div class="newline"><span>new</span></div>{/if}
                <div class="msg" class:mine={m.mine} class:grouped={mv.grouped(i) && m.key !== mv.firstNew} class:mentioned={!m.mine && (m.mentions.includes(props.me) || m.everyone)}>
                    {#if !mv.grouped(i) || m.key === mv.firstNew}
                        <div class="head">
                            <button class="face" style:--h={msgAvatarHue(m.person)} onclick={() => props.onPerson?.(m.person)}
                                >{props.label(m.person).replace(/^@/, '').slice(0, 1).toUpperCase()}</button
                            >
                            <button class="who" onclick={() => props.onPerson?.(m.person)}>{m.mine ? 'you' : props.label(m.person)}</button>
                            <small>{msgHhmm(m.at)}</small>
                        </div>
                    {/if}
                    {#if m.re}
                        {@const q = mv.byKey.get(m.re)}
                        <div class="quote">↪ {q ? `${props.label(q.person)}: ${q.deleted ? 'message deleted' : q.text.slice(0, 80)}` : 'an earlier message'}</div>
                    {/if}
                    {#if mv.editing === m.key}
                        <textarea
                            class="edit"
                            bind:value={mv.editText}
                            onkeydown={(e) => {
                                if (e.key === 'Enter' && !e.shiftKey) {
                                    e.preventDefault();
                                    mv.saveEdit(m.key);
                                }
                                if (e.key === 'Escape') mv.editing = null;
                            }}
                        ></textarea>
                        <small class="muted">enter saves · esc cancels</small>
                    {:else if m.deleted}
                        <div class="body gone">message deleted{m.deleted.by !== m.person ? ' by a moderator' : ''}</div>
                    {:else}
                        <div class="body">
                            {#each msgRuns(m.text) as r, j (j)}{#if r.at}<b class="at">{r.t}</b>{:else if r.link}<a
                                        class="mlink"
                                        href={r.link.startsWith('lit-page:') ? `#${r.link.slice(9)}` : '#'}
                                        title={r.link.startsWith('lit-page:') ? r.link.slice(9) : r.link}
                                        onclick={(e) => {
                                            e.preventDefault();
                                            followMentionLink(r.link!);
                                        }}>{r.t}</a>{:else}{r.t}{/if}{/each}{#if m.edited}<small class="muted" title="edited {msgHhmm(m.edited)}">&nbsp;(edited)</small>{/if}{#if m.pinned}<small> <UiIcon name="pin" /></small>{/if}
                        </div>
                        {#each m.attachments ?? [] as attachment}
                            <PortalSnapshotCard snapshot={attachment.snapshot} />
                        {/each}
                    {/if}
                    {#if m.reactions.size}
                        <div class="reacts">
                            {#each [...m.reactions] as [emo, who] (emo)}
                                <button
                                    class="react"
                                    class:on={who.has(props.me)}
                                    title={[...who].map(props.label).join(', ')}
                                    onclick={() => void mv.run(() => props.onReact(m.key, emo, !who.has(props.me)))}>{emo} {who.size}</button
                                >
                            {/each}
                        </div>
                    {/if}
                    {#if !m.deleted && mv.editing !== m.key}
                        <div class="acts">
                            {#if props.canPost !== false}<button title="reply" onclick={() => (mv.re = m.key)}><UiIcon name="reply" /></button>{/if}
                            <button title="react" onclick={() => (mv.picking = mv.picking === m.key ? null : m.key)}><UiIcon name="smile" /></button>
                            {#if m.mine}<button title="edit (↑ in an empty box)" onclick={() => ((mv.editing = m.key), (mv.editText = m.text))}><UiIcon name="edit" /></button>{/if}
                            {#if m.mine || props.canModerate}
                                <button
                                    title={m.mine ? 'delete — gone for everyone, though a copy may survive in history' : 'delete as a moderator'}
                                    onclick={() => mv.confirmDelete(m.key)}><UiIcon name="trash" /></button
                                >
                            {/if}
                            {#if props.canModerate && props.onPin}<button title={m.pinned ? 'unpin' : 'pin'} onclick={() => mv.togglePin(m.key, !m.pinned)}><UiIcon name="pin" /></button>{/if}
                        </div>
                        {#if mv.picking === m.key}
                            <div class="picker">
                                {#each QUICK_REACTS as q (q)}
                                    <button onclick={() => mv.pickReact(m.key, q, m.reactions.get(q)?.has(props.me) ?? false)}>{q}</button>
                                {/each}
                            </div>
                        {/if}
                    {/if}
                </div>
            {:else}
                <p class="muted empty">No messages yet. Messages here keep, sync to everyone's devices, and reach people who are offline.</p>
            {/each}
        </div>
    </div>
    {#if (props.typers ?? []).length}
        <div class="typing">{(props.typers ?? []).map(props.label).join(', ')} {(props.typers ?? []).length === 1 ? 'is' : 'are'} typing…</div>
    {/if}
    {#if props.canPost !== false}
        {#if mv.re}
            {@const q = mv.byKey.get(mv.re)}
            <div class="replying">↪ replying to {q ? props.label(q.person) : '…'} <button onclick={() => (mv.re = null)}>✕</button></div>
        {/if}
        <div class="compose">
            <MessageComposer bind:value={mv.draft} placeholder="message… (@name to mention)" onSend={() => mv.send()} onkeydown={(e) => mv.key(e)} />
        </div>
    {:else}
        <p class="muted readonly">{props.postHint || 'You can read here but not post.'}</p>
    {/if}
    {#if mv.err}<p class="err">{mv.err}</p>{/if}
</div>

<style>
    .mv {
        display: flex;
        flex-direction: column;
        min-height: 0;
        flex: 1;
        font: 13px/1.45 system-ui, sans-serif;
    }
    .pins {
        padding: 4px 12px;
        font-size: 12px;
        background: rgba(201, 154, 0, 0.1);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .pin + .pin::before {
        content: ' · ';
    }
    .log {
        flex: 1;
        overflow: auto;
        padding: 8px 10px;
    }
    .msg {
        position: relative;
        padding: 3px 6px;
        border-radius: 6px;
    }
    .msg:hover {
        background: rgba(0, 0, 0, 0.04);
    }
    .msg.mentioned {
        background: rgba(201, 154, 0, 0.12);
        box-shadow: inset 2px 0 0 #c99a00;
    }
    .msg:not(.grouped) {
        margin-top: 6px;
    }
    .head {
        display: flex;
        align-items: center;
        gap: 6px;
    }
    .head small {
        opacity: 0.55;
        font-size: 11px;
    }
    .face {
        width: 22px;
        height: 22px;
        border-radius: 50%;
        border: none;
        padding: 0;
        color: #fff;
        font: 600 11px system-ui;
        background: hsl(var(--h) 55% 45%);
        cursor: pointer;
    }
    .who {
        border: none;
        background: none;
        padding: 0;
        font: 600 13px system-ui;
        color: inherit;
        cursor: pointer;
    }
    .body {
        padding-left: 28px;
        white-space: pre-wrap;
        word-break: break-word;
    }
    .body.gone {
        font-style: italic;
        opacity: 0.55;
    }
    .at {
        color: #2b4f9e;
        background: rgba(43, 79, 158, 0.1);
        border-radius: 3px;
        padding: 0 2px;
        font-weight: 600;
    }
    .mlink {
        color: #2b4f9e;
    }
    .quote {
        margin-left: 28px;
        padding-left: 6px;
        border-left: 2px solid rgba(0, 0, 0, 0.2);
        font-size: 12px;
        opacity: 0.7;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .reacts {
        display: flex;
        flex-wrap: wrap;
        gap: 4px;
        margin: 2px 0 0 28px;
    }
    .react {
        font: 12px system-ui;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 10px;
        background: none;
        padding: 0 6px;
        cursor: pointer;
        color: inherit;
    }
    .react.on {
        border-color: #2b4f9e;
        background: rgba(43, 79, 158, 0.1);
    }
    .acts {
        display: none;
        position: absolute;
        right: 4px;
        top: -10px;
        background: var(--panel, #fffdf8);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
    }
    .msg:hover .acts {
        display: flex;
    }
    .acts button,
    .picker button {
        border: none;
        background: none;
        cursor: pointer;
        padding: 2px 5px;
        font-size: 13px;
        color: inherit;
    }
    .picker {
        display: flex;
        margin-left: 28px;
    }
    .edit {
        width: calc(100% - 28px);
        margin-left: 28px;
        font: inherit;
        min-height: 40px;
    }
    .newline {
        display: flex;
        align-items: center;
        margin: 8px 0 2px;
        color: #c0392b;
        font-size: 11px;
    }
    .newline::before {
        content: '';
        flex: 1;
        border-top: 1px solid #c0392b;
        margin-right: 6px;
    }
    .typing {
        padding: 2px 12px;
        font-size: 12px;
        opacity: 0.65;
    }
    .replying {
        padding: 2px 12px;
        font-size: 12px;
        opacity: 0.75;
    }
    .replying button {
        border: none;
        background: none;
        cursor: pointer;
    }
    .compose {
        padding: 8px 10px 10px;
        border-top: 1px solid var(--border, #d8d2c4);
    }
    .muted {
        opacity: 0.6;
    }
    .empty,
    .readonly {
        padding: 8px 12px;
    }
    .err {
        color: #a0342c;
        padding: 0 12px 6px;
        margin: 0;
    }
</style>
