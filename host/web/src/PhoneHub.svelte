<script lang="ts">
    // PhoneHub — thin Svelte 5 view over `host/web/memex/ui/phonehub.svelte.lina`.
    import { inbox as inboxFeed } from './app/inboxfeed.svelte';
    import NoteComposer from './NoteComposer.svelte';
    import NotePicture from './NotePicture.gen.svelte';
    import {
        phoneClock,
        PhoneHubModel,
        previewStream,
        type PhoneHubProps,
    } from './ui/phonehub.gen.svelte';

    let props: PhoneHubProps = $props();
    const m = new PhoneHubModel(() => props);
    $effect(() => m.voicemailEffect());
    $effect(() => m.messagesEffect());
</script>

{#if props.surface}
    <section class="phonehub" data-testid={`phone-hub-${props.surface}`} aria-label={props.surface === 'messages' ? 'Messages' : 'Voicemail'}>
        {#if props.surface === 'messages'}
            {#if !m.social}
                <div class="phcenter">
                    <h1>Messages</h1>
                    <p>Nina's social layer is not connected yet. Notes and chats appear here when this device is signed in and linked to its host.</p>
                </div>
            {:else if !m.selected}
                <div class="phlist">
                    <h1>Messages</h1>
                    {#if inboxFeed.items.length}
                        <h2>Inbox materials</h2>
                        {#each inboxFeed.items.slice(0, 6) as item (item.id)}
                            <article class="phinbox" class:unread={!item.readAt}>
                                <strong>{item.title}</strong>
                                <span>{item.from} · {item.whatFor}</span>
                                {#if item.body}<p>{item.body}</p>{/if}
                            </article>
                        {/each}
                        <h2>Conversations</h2>
                    {/if}
                    {#if m.conversations.length === 0}
                        <div class="phwelcome">
                            <p class="phempty">No messages yet. Send a page to a friend or add <code>@hayden</code> as your first contact to see replies here.</p>
                            <button class="phopen" type="button" onclick={() => m.openFriendSetup()}>Open guided friend setup</button>
                        </div>
                    {/if}
                    {#each m.conversations as c (`${c.kind}:${c.id}`)}
                        <button class="phconv" onclick={() => m.choose(c)}>
                            <span class="phconvmain">
                                <strong>{c.title}</strong>
                                <span>{c.preview}</span>
                            </span>
                            <span class="phside">
                                {#if c.unread}<b>{c.unread}</b>{/if}
                                <small>{phoneClock(c.at)}</small>
                            </span>
                        </button>
                    {/each}
                </div>
            {:else}
                <div class="phthread">
                    <header>
                        <button class="phback" onclick={() => (m.selected = null)}>‹ Messages</button>
                        <strong>{m.selected.title}</strong>
                    </header>
                    <div class="phmsgs">
                        {#each m.selectedMessages as msg (msg.key)}
                            <div class:mine={msg.mine} class="phmsg">
                                <p>{msg.text}</p>
                                {#if m.social && 'picture' in msg && msg.picture}<NotePicture picture={msg.picture} social={m.social} />{/if}
                                <small>{phoneClock(msg.at)}</small>
                            </div>
                        {/each}
                    </div>
                    {#if m.selected.kind === 'note' && m.social}
                        {#key m.selected.id}
                            <NoteComposer social={m.social} person={m.selected.id} placeholder="Write a message" />
                        {/key}
                    {:else}
                        <form class="phcompose" onsubmit={(e) => { e.preventDefault(); void m.send(); }}>
                            <input bind:value={m.draft} aria-label="Message text" placeholder="Write a message" />
                            <button type="submit" disabled={m.sending || !m.draft.trim()}>Send</button>
                        </form>
                    {/if}
                </div>
            {/if}
        {:else}
            <div class="phlist">
                <h1>Voicemail</h1>
                <p class="phnote">Nina-native voice artifacts: page greetings and visitor replies stored as video cards. They are real synced Nina media, but they are guestbook voicemails today — not yet direct person-to-person answering-machine messages.</p>
                <div class="phrecord">
                    <button data-testid="vm-record" onclick={() => void m.recordVm()} disabled={m.vmRecBusy}>{m.vmRecording ? 'Stop and save this voice message' : 'Record a voice message'}</button>
                    {#if m.vmRecording}<video autoplay muted playsinline use:previewStream={m.vmRecording.stream}></video>{/if}
                    {#if m.vmRecStatus}<span>{m.vmRecStatus}</span>{/if}
                </div>
                {#if m.vmError}<p class="pherror">{m.vmError}</p>{/if}
                {#if !m.vmScan}
                    <p class="phempty">Scanning this shelf's pages…</p>
                {:else}
                    {#if m.vmScan.entries.length === 0}
                        <p class="phempty">No voicemail artifacts found in {m.vmScan.scanned} scanned pages.</p>
                    {:else}
                        {#each m.vmScan.entries as v (v.key)}
                            {@const url = m.vmUrl(v, m.vmTick)}
                            <article class="phvm" class:unseen={!m.seen(v, m.vmTick)}>
                                <header>
                                    <strong>{v.role === 'message' ? 'Voice reply' : 'Greeting'}</strong>
                                    <span>{v.pageName}</span>
                                </header>
                                {#if v.caption}<p>{v.caption}</p>{/if}
                                {#if url}
                                    <!-- svelte-ignore a11y_media_has_caption (voicemail clips have no caption track; their caption is the card text above) -->
                                    <video controls preload="metadata" src={url} onplay={() => m.markSeen(v.key)}></video>
                                {:else}
                                    <p class="phempty">Fetching the recording…</p>
                                {/if}
                                <button class="phopen" onclick={() => void m.openPage(v)}>Open its page</button>
                            </article>
                        {/each}
                    {/if}
                    <p class="phnote">Scanned {m.vmScan.scanned} of {m.vmScan.total} pages; ordering is page order because these cards do not carry sender or timestamp metadata yet.</p>
                {/if}
            </div>
        {/if}
    </section>
{/if}

<style>
    .phonehub {
        position: fixed;
        inset: 0;
        z-index: 9500;
        overflow: auto;
        background: var(--bg, #111);
        color: var(--fg, #eee);
        font-family: inherit;
        padding: 18px 16px 28px;
        box-sizing: border-box;
    }
    h1 {
        margin: 4px 0 12px;
        font-size: 28px;
        font-weight: 650;
    }
    .phcenter, .phlist, .phthread {
        max-width: 720px;
        margin: 0 auto;
    }
    .phnote, .phempty {
        color: color-mix(in srgb, currentColor 68%, transparent);
        line-height: 1.4;
    }
    .phwelcome {
        display: grid;
        gap: 10px;
        padding: 14px;
        border-radius: 12px;
        border: 1px solid color-mix(in srgb, currentColor 16%, transparent);
        background: color-mix(in srgb, currentColor 4%, transparent);
    }
    .phwelcome p { margin: 0; }
    .pherror { color: #ff8a8a; }
    .phinbox {
        display: grid;
        gap: 5px;
        border-left: 3px solid color-mix(in srgb, currentColor 28%, transparent);
        padding: 9px 0 9px 12px;
        margin: 8px 0;
    }
    .phinbox.unread { border-left-color: #315efb; }
    .phinbox span, .phinbox p { margin: 0; opacity: .72; line-height: 1.35; }
    .phlist h2 { margin: 18px 0 6px; font-size: 17px; }
    .phconv {
        display: flex;
        width: 100%;
        gap: 12px;
        align-items: center;
        text-align: left;
        color: inherit;
        background: color-mix(in srgb, currentColor 5%, transparent);
        border: 1px solid color-mix(in srgb, currentColor 18%, transparent);
        border-radius: 14px;
        padding: 14px;
        margin: 8px 0;
        min-height: 56px;
    }
    .phconvmain { flex: 1; display: grid; gap: 4px; min-width: 0; }
    .phconvmain span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; opacity: .72; }
    .phside { display: grid; justify-items: end; gap: 4px; }
    .phside b { background: #c83f49; color: white; border-radius: 999px; padding: 2px 7px; }
    .phthread { height: calc(100% - 4px); display: grid; grid-template-rows: auto 1fr auto; }
    .phthread header { display: flex; align-items: center; gap: 14px; padding-bottom: 10px; }
    .phback { color: inherit; background: none; border: 0; font-size: 18px; padding: 8px; }
    .phmsgs { overflow: auto; display: flex; flex-direction: column; gap: 8px; padding: 4px 0 12px; }
    .phmsg {
        max-width: 82%;
        align-self: flex-start;
        background: color-mix(in srgb, currentColor 8%, transparent);
        border-radius: 14px;
        padding: 9px 12px;
    }
    .phmsg.mine { align-self: flex-end; background: color-mix(in srgb, #5792ff 30%, transparent); }
    .phmsg p { margin: 0 0 4px; white-space: pre-wrap; }
    .phmsg small { opacity: .62; }
    .phcompose { display: flex; gap: 8px; padding-bottom: 4px; }
    .phcompose input {
        flex: 1;
        min-height: 48px;
        border-radius: 12px;
        border: 1px solid color-mix(in srgb, currentColor 24%, transparent);
        background: transparent;
        color: inherit;
        padding: 0 12px;
        font-size: 16px;
    }
    .phcompose button, .phopen {
        min-height: 48px;
        border-radius: 12px;
        border: 1px solid color-mix(in srgb, currentColor 26%, transparent);
        background: color-mix(in srgb, currentColor 8%, transparent);
        color: inherit;
        padding: 0 16px;
    }
    .phrecord {
        display: grid;
        gap: 9px;
        margin: 14px 0;
        padding: 12px;
        border: 1px solid color-mix(in srgb, currentColor 18%, transparent);
        border-radius: 16px;
        background: color-mix(in srgb, currentColor 4%, transparent);
    }
    .phrecord button {
        min-height: 52px;
        border-radius: 999px;
        border: 0;
        background: #c83f49;
        color: white;
        font-weight: 700;
        font-size: 16px;
    }
    .phrecord video { width: 100%; max-height: 220px; border-radius: 12px; background: black; }
    .phrecord span { opacity: .72; }
    .phvm {
        border: 1px solid color-mix(in srgb, currentColor 18%, transparent);
        border-radius: 16px;
        padding: 13px;
        margin: 12px 0;
        background: color-mix(in srgb, currentColor 5%, transparent);
    }
    .phvm.unseen { border-color: #c83f49; }
    .phvm header { display: flex; justify-content: space-between; gap: 12px; }
    .phvm header span { opacity: .68; overflow: hidden; text-overflow: ellipsis; }
    .phvm video { width: 100%; max-height: 300px; margin: 8px 0; border-radius: 10px; background: black; }
</style>
