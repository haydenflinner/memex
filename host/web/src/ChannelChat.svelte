<script lang="ts">
    import MessageView from './MessageView.svelte';
    import type { Notify } from './communities';
    import { ChannelChatModel, type ChannelChatProps } from './ui/channelchat.gen.svelte';

    let props: ChannelChatProps = $props();
    const m = new ChannelChatModel(() => props);
    $effect(() => m.loadEffect());
    $effect(() => m.markReadEffect());
</script>

<aside class="cc" aria-label="chat">
    <header>
        <b>{props.title}</b>
        {#if m.v.community}<small class="muted">{m.v.community.name}</small>{/if}
        {#if m.v.community && m.v.notify}
            <select
                title="notifications for this channel"
                value={m.v.notify}
                onchange={(e) => m.setNotify((e.currentTarget as HTMLSelectElement).value as Notify)}
            >
                <option value="all">All</option>
                <option value="mentions">Mentions</option>
                <option value="none">Off</option>
            </select>
        {/if}
        <button title="close the chat" onclick={() => props.onClose()}>✕</button>
    </header>
    <MessageView
        messages={m.v.messages}
        label={(p) => props.social.label(p)}
        me={props.social.me}
        canPost={props.canPost}
        postHint={m.v.ro ? 'An announcement channel — moderators post here.' : 'You can read this page but not post.'}
        canModerate={props.canModerate}
        typers={m.v.typers}
        readMark={m.v.readMark}
        onSend={(t, re) => m.send(t, re)}
        onEdit={(k, t) => props.communities.chat.edit(props.roster, k, t)}
        onDelete={(k) => props.communities.chat.del(props.roster, k)}
        onReact={(k, e, on) => props.communities.chat.react(props.roster, k, e, on)}
        onPin={(k, on) => props.communities.chat.pin(props.roster, k, on)}
        onTyping={props.onTyping}
        onPerson={props.onPerson}
    />
    <p class="note muted">New members read the history. A deleted message may survive in the page's history until it's compacted.</p>
</aside>

<style>
    .cc {
        position: fixed;
        right: 12px;
        top: 64px;
        bottom: 12px;
        z-index: 60;
        width: min(340px, calc(100vw - 24px));
        display: flex;
        flex-direction: column;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 12px;
        box-shadow: 0 10px 30px -12px rgba(0, 0, 0, 0.35);
        font: 13px/1.45 system-ui, sans-serif;
        overflow: hidden;
    }
    header {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 8px 10px;
        border-bottom: 1px solid var(--border, #d8d2c4);
    }
    header b {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    header button,
    header select {
        font: inherit;
        color: inherit;
        background: none;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        padding: 2px 6px;
        cursor: pointer;
    }
    .muted {
        opacity: 0.6;
    }
    header select {
        width: 4.6em;
    }
    .note {
        font-size: 11px;
        padding: 0 10px 6px;
        margin: 0;
    }
</style>
