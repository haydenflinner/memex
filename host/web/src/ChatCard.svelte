<script lang="ts">
    import { ChatCardModel, type ChatCardProps } from './ui/chatcard.gen.svelte';

    let props: ChatCardProps = $props();
    const m = new ChatCardModel(() => props);
    $effect(() => m.scrollEffect());
</script>

<div class="chatcard">
    <div class="chatlog" bind:this={m.logEl}>
        {#if !props.lines.length}
            <div class="chatempty">quiet in here — chats are ephemeral, nothing is kept</div>
        {/if}
        {#each props.lines as l}
            <div class="chatline" class:mine={l.from === props.me}>
                <span class="chatwho">{l.from === props.me ? 'you' : props.nameOf(l.from) || `anon-${l.from.slice(0, 6)}`}</span>
                <span class="chattxt">{l.text}</span>
                <span class="chatat">{m.hhmm(l.at)}</span>
            </div>
        {/each}
    </div>
    <form
        class="chatbox"
        onsubmit={(e) => {
            e.preventDefault();
            m.send();
        }}
    >
        <input
            class="chatin"
            data-glyph-ctx="chat"
            bind:value={m.draft}
            placeholder={props.onSend ? 'say something…' : (props.hint ?? 'join the library to chat')}
            disabled={!props.onSend}
            maxlength="2000"
            onpointerdown={(e) => e.stopPropagation()}
            onkeydown={(e) => e.stopPropagation()}
        />
    </form>
</div>

<style>
    .chatcard {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-height: 120px;
        font: 13px/1.4 var(--font-mono, monospace);
        background: var(--paper, #fff);
        border: 1px solid var(--line, #d8d4c8);
        border-radius: 4px;
        overflow: hidden;
    }
    .chatlog {
        flex: 1;
        overflow-y: auto;
        padding: 6px 8px;
        display: flex;
        flex-direction: column;
        gap: 3px;
    }
    .chatempty {
        color: var(--ink-dim, #98938a);
        font-style: italic;
        padding: 8px 4px;
    }
    .chatline {
        display: flex;
        gap: 6px;
        align-items: baseline;
        word-break: break-word;
    }
    .chatline.mine .chatwho {
        color: var(--accent, #4a6fd6);
    }
    .chatwho {
        flex: none;
        font-weight: 600;
        color: var(--ink-dim, #98938a);
    }
    .chattxt {
        flex: 1;
        white-space: pre-wrap;
    }
    .chatat {
        flex: none;
        font-size: 11px;
        color: var(--ink-dim, #b6b0a4);
    }
    .chatbox {
        display: flex;
        border-top: 1px solid var(--line, #e2ded4);
    }
    .chatin {
        flex: 1;
        border: none;
        outline: none;
        padding: 6px 8px;
        background: transparent;
        font: inherit;
    }
    .chatin:disabled {
        opacity: 0.55;
    }
</style>
