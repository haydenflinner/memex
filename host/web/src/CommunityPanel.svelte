<script lang="ts">
    import { hueOf } from './social';
    import UiIcon from './UiIcon.svelte';
    import QrScan from './QrScan.svelte';
    import type { Notify, Role } from './communities';
    import { CommunityPanelModel, type CommunityPanelProps } from './ui/communitypanel.gen.svelte';

    let props: CommunityPanelProps = $props();
    const m = new CommunityPanelModel(() => props);
    $effect(() => m.selEffect());
    $effect(() => m.infoEffect());
</script>

<div class="scrim" onclick={() => props.onClose()} role="presentation"></div>
<div class="cp" role="dialog" aria-label="communities">
    <nav class="rail">
        {#each m.v.list as c (c.rec.group)}
            {@const u = props.communities.unreadOf(c.rec.group)}
            <button
                class="ico"
                class:on={m.v.c?.rec.group === c.rec.group}
                style:--h={hueOf(c.rec.group)}
                title={c.name}
                onclick={() => m.selectCommunity(c.rec.group)}
                >{c.name.slice(0, 2)}{#if u.mention}<em class="at">@</em>{:else if u.n}<i class="dot"></i>{/if}</button
            >
        {/each}
        <button class="ico add" title="create or join a community" onclick={() => (m.mode = 'new')}><UiIcon name="plus" size={20} /></button>
    </nav>
    <section class="main">
        {#if !props.isPerson}
            <p class="muted pad">Communities need you to be someone on the host. Join first — a card and a handle, no email.</p>
        {:else if m.mode === 'new' || !m.v.c}
            <h3>Start a community</h3>
            <div class="row">
                <input bind:value={m.newName} placeholder="its name" maxlength="60" onkeydown={(e) => e.key === 'Enter' && m.createCommunity()} />
                <button class="go" disabled={!m.newName.trim() || !props.connected || !!m.busy} onclick={() => m.createCommunity()}>create</button>
            </div>
            <p class="muted small">You get a #general channel and are its admin. Everything in it is sealed; the host sees who's a member, not what's said.</p>
            <h3>Join with an invite</h3>
            <div class="row">
                <input bind:value={m.joinText} placeholder="paste an invite link" />
                <button disabled={!m.joinText.trim() || !!m.busy} onclick={() => m.joinCommunity()}>join</button>
            </div>
            <div class="row"><QrScan kinds={['invite']} onLink={(url) => m.joinLink(url)} /></div>
        {:else}
            {@const c = m.v.c}
            <header>
                <b>{c.name}</b>
                <select
                    title="notifications for this community"
                    value={m.v.notify}
                    onchange={(e) => props.communities.setNotify(c.rec.group, (e.currentTarget as HTMLSelectElement).value as Notify)}
                >
                    <option value="all">all</option>
                    <option value="mentions">@ mentions</option>
                    <option value="none">none</option>
                </select>
                <button class="ghost" title="settings" onclick={() => (m.mode = m.mode === 'settings' ? 'channels' : 'settings')}><UiIcon name="settings" /></button>
                <button class="ghost" title="close" onclick={() => props.onClose()}>✕</button>
            </header>
            {#if m.mode === 'settings'}
                <div class="scroll">
                    {#if c.rules}<h4>Rules</h4><p class="pre">{c.rules}</p>{/if}
                    {#if c.role === 'admin'}
                        <h4>Invite</h4>
                        <div class="row">
                            <select bind:value={m.invHours} title="expires after">
                                <option value="1">1 hour</option><option value="24">1 day</option><option value="168">7 days</option><option value="0">never</option>
                            </select>
                            <select bind:value={m.invUses} title="how many people">
                                <option value="1">1 use</option><option value="10">10 uses</option><option value="0">no limit</option>
                            </select>
                            <button class="go" onclick={() => m.makeInvite(c.rec.group)}>make a link</button>
                        </div>
                        {#if m.invLink}<code class="secret">{m.invLink}</code><small class="muted">copied</small>{/if}
                        {#if m.v.invites.length}
                            <p class="small">{m.v.invites.length} open invite{m.v.invites.length === 1 ? '' : 's'}
                                <button class="warn" onclick={() => m.run('pause', () => props.communities.revoke(c.rec.group))} title="revoke every invite — a raid stops here">pause invites</button></p>
                        {/if}
                        <h4>Channels</h4>
                        <div class="row">
                            <input bind:value={m.chName} placeholder="new-channel" maxlength="40" />
                            <label title="members read, moderators post"><input type="checkbox" bind:checked={m.chRo} /> <UiIcon name="megaphone" /></label>
                            <label title="only people you add"><input type="checkbox" bind:checked={m.chPriv} /> <UiIcon name="lock" /></label>
                            <label title="a voice room"><input type="checkbox" bind:checked={m.chVoice} /> <UiIcon name="speaker" /></label>
                            <button disabled={!m.chName.trim()} onclick={() => m.addChannel(c.rec.group)}>add</button>
                        </div>
                        {#each c.channels as ch (ch.roster)}
                            <div class="line"><span>{#if ch.voice}<UiIcon name="speaker" /> {:else}#{/if}{ch.name}{#if ch.ro} <UiIcon name="megaphone" />{/if}{#if ch.priv} <UiIcon name="lock" />{/if}</span>
                                <button class="ghost" onclick={() => confirm(`Remove #${ch.name}?`) && m.run('rm', () => props.communities.removeChannel(c.rec.group, ch.roster))}>remove</button></div>
                        {/each}
                        <h4>About and rules</h4>
                        <textarea bind:value={m.about} placeholder="what this community is" rows="2"></textarea>
                        <textarea bind:value={m.rules} placeholder="rules everyone sees" rows="3"></textarea>
                        <div class="row"><button onclick={() => m.run('info', () => props.communities.setInfo(c.rec.group, { about: m.about, rules: m.rules }))}>save</button></div>
                        {#if m.v.bans.length}
                            <h4>Banned</h4>
                            {#each m.v.bans as b (b)}
                                <div class="line"><span>{props.social.label(b)}</span><button class="ghost" onclick={() => m.run('unban', () => props.communities.unban(c.rec.group, b))}>unban</button></div>
                            {/each}
                        {/if}
                    {/if}
                    <h4>Members — {m.v.members.length}</h4>
                    {#each m.v.members as mem (mem.person)}
                        <div class="line">
                            <button class="link" onclick={() => props.onPerson(mem.person)}>{mem.label}{#if mem.owner} <span title="owner"><UiIcon name="crown" /></span>{/if}</button>
                            {#if c.role === 'admin' && mem.person !== props.social.me}
                                <span>
                                    <select value={mem.role} onchange={(e) => m.setRole(c.rec.group, mem.person, (e.currentTarget as HTMLSelectElement).value as Role)}>
                                        <option value="member">member</option><option value="mod">moderator</option><option value="admin">admin</option>
                                    </select>
                                    <button class="ghost" title="remove (they can come back with an invite)" onclick={() => confirm(`Remove ${mem.label}?`) && m.run('kick', () => props.communities.kick(c.rec.group, mem.person))}>kick</button>
                                    <button class="warn" title="remove and keep them out" onclick={() => confirm(`Ban ${mem.label}?`) && m.run('ban', () => props.communities.kick(c.rec.group, mem.person, true))}>ban</button>
                                </span>
                            {:else}
                                <small class="muted">{#if mem.role === 'admin'}<UiIcon name="star" size={14} filled /> admin{:else if mem.role === 'mod'}<UiIcon name="shield" size={14} /> mod{/if}</small>
                            {/if}
                        </div>
                    {/each}
                    <h4>You</h4>
                    <p class="small muted">Leaving takes you off its channels and its member list. An invite brings you back, unless you're banned.</p>
                    <div class="row"><button class="warn" onclick={() => m.leaveCommunity(c.rec.group, c.name)}>leave</button></div>
                </div>
            {:else}
                <div class="scroll">
                    {#if c.about}<p class="small muted pad">{c.about}</p>{/if}
                    {#each m.cats as [cat, chans] (cat)}
                        <h4>{cat}</h4>
                        {#each chans as ch (ch.roster)}
                            {#if ch.voice}
                                {@const occ = props.communities.occupants(ch.roster)}
                                <button
                                    class="chan"
                                    class:on={m.v.room?.roster === ch.roster}
                                    title={m.v.room?.roster === ch.roster ? "you're in this room" : 'join the voice room'}
                                    onclick={() => m.run('voice', () => props.communities.joinVoice(ch.roster))}
                                >
                                    <span><UiIcon name="speaker" /> {ch.name}</span>
                                    {#if occ.length}<small class="muted">{occ.length}</small>{/if}
                                </button>
                                {#each occ as o (o.person)}
                                    <button class="mem occ" class:talking={(props.talking ?? (() => false))(o.person)} onclick={() => props.onPerson(o.person)}>
                                        <span class="face" style:--h={hueOf(o.person)}>{o.label.replace(/^@/, '').slice(0, 1).toUpperCase()}</span>
                                        {o.label}
                                        {#if o.deaf}<small title="deafened"><UiIcon name="headphonesOff" size={14} /></small>{:else if o.muted}<small title="muted"><UiIcon name="speakerOff" size={14} /></small>{/if}
                                    </button>
                                {/each}
                            {:else}
                            {@const u = props.communities.unread(ch.roster)}
                            <button class="chan" class:on={(props.current ?? null) === ch.roster} class:unread={u.n > 0} onclick={() => props.onOpenChannel(ch.roster, ch.name)}>
                                <span>#{ch.name}{#if ch.ro} <UiIcon name="megaphone" />{/if}{#if ch.priv} <UiIcon name="lock" />{/if}</span>
                                {#if u.mention}<em class="at">@</em>{:else if u.n}<em>{u.n}</em>{/if}
                            </button>
                            {/if}
                        {/each}
                    {/each}
                    <h4>Online — {m.v.members.filter((mem) => mem.online).length}</h4>
                    {#each m.v.members.filter((mem) => mem.online) as mem (mem.person)}
                        <button class="mem" onclick={() => props.onPerson(mem.person)}>
                            <span class="face" style:--h={hueOf(mem.person)}>{mem.label.replace(/^@/, '').slice(0, 1).toUpperCase()}</span>
                            {mem.label}{#if mem.owner} <span title="owner"><UiIcon name="crown" /></span>{/if} <small class="muted">{#if mem.role === 'admin'}<UiIcon name="star" size={14} filled /> admin{:else if mem.role === 'mod'}<UiIcon name="shield" size={14} /> mod{/if}</small>
                        </button>
                    {/each}
                    {#if m.v.members.some((mem) => !mem.online)}
                        <h4>Offline — {m.v.members.filter((mem) => !mem.online).length}</h4>
                        {#each m.v.members.filter((mem) => !mem.online) as mem (mem.person)}
                            <button class="mem dim" onclick={() => props.onPerson(mem.person)}>
                                <span class="face" style:--h={hueOf(mem.person)}>{mem.label.replace(/^@/, '').slice(0, 1).toUpperCase()}</span>
                                {mem.label} <small class="muted">{#if mem.role === 'admin'}<UiIcon name="star" size={14} filled /> admin{:else if mem.role === 'mod'}<UiIcon name="shield" size={14} /> mod{/if}</small>
                            </button>
                        {/each}
                    {/if}
                </div>
            {/if}
        {/if}
        {#if m.err}<p class="err">{m.err}</p>{/if}
        {#if m.v.room && m.v.roomAt}
            <div class="voicebar" aria-label="voice room">
                <span class="where"
                    ><b><UiIcon name="speaker" /> {m.v.roomAt.channel?.name}</b><small class="muted">{m.v.roomAt.community.name}</small></span
                >
                <button class="ghost" class:off={!(props.micOn ?? true)} title={(props.micOn ?? true) ? 'mute' : 'unmute'} disabled={props.deafOn ?? false} onclick={() => props.onMute?.()}
                    ><UiIcon name={(props.micOn ?? true) ? 'mic' : 'speakerOff'} /></button
                >
                <button class="ghost" class:off={props.deafOn ?? false} title={(props.deafOn ?? false) ? 'undeafen' : 'deafen — hear no one'} onclick={() => props.onDeafen?.()}
                    ><UiIcon name={(props.deafOn ?? false) ? 'headphonesOff' : 'headphones'} /></button
                >
                <button class="warn" title="leave the voice room" onclick={() => m.run('voice', () => props.communities.leaveVoice())}>leave</button>
            </div>
        {/if}
    </section>
</div>

<style>
    .scrim {
        position: fixed;
        inset: 0;
        z-index: 69;
    }
    .cp {
        position: fixed;
        left: 12px;
        top: 12px;
        bottom: 12px;
        z-index: 70;
        width: min(380px, calc(100vw - 24px));
        display: flex;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 12px;
        box-shadow: 0 10px 30px -12px rgba(0, 0, 0, 0.35);
        font: 13px/1.45 system-ui, sans-serif;
        overflow: hidden;
    }
    .rail {
        display: flex;
        flex-direction: column;
        gap: 8px;
        padding: 10px 8px;
        background: rgba(0, 0, 0, 0.04);
        overflow-y: auto;
    }
    .ico {
        position: relative;
        width: 40px;
        height: 40px;
        border-radius: 14px;
        border: none;
        color: #fff;
        font: 600 14px system-ui;
        background: hsl(var(--h) 50% 45%);
        cursor: pointer;
        text-transform: uppercase;
    }
    .ico.on {
        border-radius: 10px;
        box-shadow: 0 0 0 2px var(--panel, #fffdf8), 0 0 0 4px #2b4f9e;
    }
    .ico.add {
        background: rgba(0, 0, 0, 0.12);
        color: inherit;
    }
    .ico .dot {
        position: absolute;
        left: -6px;
        top: 16px;
        width: 6px;
        height: 8px;
        border-radius: 0 4px 4px 0;
        background: var(--text, #1c1b18);
    }
    em {
        font-style: normal;
        font-size: 10.5px;
        background: #c0392b;
        color: #fff;
        border-radius: 9px;
        padding: 0 5px;
    }
    .ico em {
        position: absolute;
        right: -4px;
        bottom: -4px;
    }
    .main {
        flex: 1;
        display: flex;
        flex-direction: column;
        min-width: 0;
        padding-bottom: 8px;
    }
    header {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 10px 12px;
        border-bottom: 1px solid var(--border, #d8d2c4);
    }
    header b {
        flex: 1;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .scroll {
        flex: 1;
        overflow: auto;
        padding: 0 4px;
    }
    h3 {
        margin: 12px 12px 6px;
        font-size: 14px;
    }
    h4 {
        margin: 12px 8px 4px;
        font-size: 11px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        opacity: 0.6;
    }
    .chan,
    .mem {
        display: flex;
        align-items: center;
        gap: 8px;
        width: 100%;
        border: none;
        background: none;
        text-align: left;
        padding: 4px 8px;
        border-radius: 6px;
        cursor: pointer;
        font: inherit;
        color: inherit;
        opacity: 0.75;
    }
    .chan span {
        flex: 1;
    }
    .chan.unread {
        opacity: 1;
        font-weight: 600;
    }
    .chan.on {
        background: rgba(43, 79, 158, 0.12);
        opacity: 1;
    }
    .chan:hover,
    .mem:hover {
        background: rgba(0, 0, 0, 0.05);
    }
    .mem {
        opacity: 1;
    }
    .mem.dim {
        opacity: 0.5;
    }
    .face {
        width: 22px;
        height: 22px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: #fff;
        font: 600 11px system-ui;
        background: hsl(var(--h) 55% 45%);
    }
    /* Someone in a voice room: indented under it; a ring while they talk
       (the call tiles' talking ring). */
    .mem.occ {
        padding-left: 26px;
        font-size: 12px;
    }
    .mem.occ .face {
        width: 18px;
        height: 18px;
        font-size: 10px;
        transition: box-shadow 0.08s;
    }
    .mem.occ.talking .face {
        box-shadow: 0 0 0 2px #3fae5a;
    }
    .voicebar {
        display: flex;
        align-items: center;
        gap: 6px;
        margin: 6px 8px 0;
        padding: 6px 8px;
        border-radius: 8px;
        background: rgba(63, 174, 90, 0.12);
    }
    .voicebar .where {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        line-height: 1.2;
    }
    .voicebar .where b,
    .voicebar .where small {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .voicebar .off {
        background: rgba(160, 52, 44, 0.15);
    }
    .line {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 6px;
        padding: 2px 8px;
    }
    .row {
        display: flex;
        gap: 6px;
        flex-wrap: wrap;
        align-items: center;
        padding: 4px 8px;
    }
    .pad {
        padding: 0 12px;
    }
    .muted {
        opacity: 0.6;
    }
    .small {
        font-size: 12px;
        padding: 0 8px;
    }
    .pre {
        white-space: pre-wrap;
        padding: 0 8px;
    }
    .err {
        color: #a0342c;
        padding: 0 12px;
    }
    .secret {
        display: block;
        font-size: 10.5px;
        word-break: break-all;
        padding: 0 8px;
        opacity: 0.8;
    }
    textarea {
        width: calc(100% - 16px);
        margin: 2px 8px;
        font: inherit;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        background: transparent;
        color: inherit;
    }
    input:not([type]),
    select {
        font: inherit;
        min-width: 0;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        padding: 3px 6px;
        background: transparent;
        color: inherit;
    }
    input:not([type]) {
        flex: 1;
    }
    button {
        font: inherit;
        color: inherit;
    }
    .row button,
    .line button,
    header button {
        background: var(--panel, #fff);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        padding: 3px 8px;
        cursor: pointer;
    }
    button.go {
        background: #2b4f9e;
        border-color: #2b4f9e;
        color: #fff;
    }
    button.warn {
        color: #a0342c;
    }
    button.ghost {
        opacity: 0.75;
    }
    button.link {
        border: none;
        background: none;
        padding: 0;
        cursor: pointer;
    }
    button:disabled {
        opacity: 0.45;
    }
</style>
