<script lang="ts">
    import { statusLine, hueOf, ago, type Shown, type Friend, type Activity } from './social';
    import { followMessageEnd } from './message-end.svelte';
    import type { Trophy } from './trophies';
    import UiIcon from './UiIcon.svelte';
    import LetterComposer from './LetterComposer.svelte';
    import NoteComposer from './NoteComposer.svelte';
    import NotePicture from './NotePicture.gen.svelte';
    import MessageView from './MessageView.svelte';
    import StorageList from './StorageList.svelte';
    import AccountData from './AccountData.svelte';
    import PortalSnapshotCard from './components/PortalSnapshotCard.svelte';
    import { SOCIAL_SHOWN, SocialPanelModel, type SocialPanelProps } from './ui/socialpanel.gen.svelte';

    let props: SocialPanelProps = $props();
    const m = new SocialPanelModel(() => props);

    $effect(() => m.syncTabEffect());
    $effect(() => m.syncThreadEffect());
    $effect(() => m.syncPersonEffect());
    $effect(() => m.viewEffect());
    $effect(() => m.markReadEffect());
    $effect(() => m.markOpenNotesRead());
    $effect(() => m.personProfileEffect());
    $effect(() => m.trophiesRefreshEffect());
</script>

{#snippet face(p: string, label: string, presence: { online: boolean; st: { s: string } | null } | null = null)}
    {@const a = m.avatar(p, label)}
    <span class="face" style:--h={a.hue}>
        {a.ch}
        {#if presence}<i class="dot {m.dot({ presence })}"></i>{/if}
    </span>
{/snippet}

{#snippet news(a: Activity)}
    <div class="person static">
        <button class="facebtn" onclick={() => m.goPerson(a.person)}>{@render face(a.person, props.social.label(a.person))}</button>
        <span class="who"><b>{props.social.label(a.person)}</b><small>{a.text} · {ago(a.at)}</small></span>
        {#if a.page && props.social.canJoin(a.page.id)}
            <button onclick={() => m.run('join', async () => {
                await props.social.joinPage(a.page!.id, a.page!.name);
                props.onClose();
            })}>join</button>
        {:else if a.party && props.social.canJoinParty(a.party) && a.party !== m.v.party}
            <button onclick={() => m.run('jp', () => props.social.joinParty(a.party!))}>join</button>
        {/if}
    </div>
{/snippet}

{#snippet trophyRow(t: Trophy, mine: boolean)}
    <div class="person static">
        <span class="face trophy"><UiIcon name={t.k === 'a' ? 'trophy' : 'flag'} /></span>
        <span class="who">
            <b>{t.k === 's' ? `${t.name} · ${t.value}` : t.name}</b>
            <small class:bad={t.verdict.s === 'bad'} title={m.verdictWhy(t.verdict)}
                >{[t.game.name, ago(t.at), !mine || t.verdict.s !== 'unchecked' ? m.verdictText(t.verdict) : ''].filter(Boolean).join(' · ')}</small
            >
        </span>
    </div>
{/snippet}

{#snippet friendRow(f: Friend)}
    <button class="person" onclick={() => m.goPerson(f.person)}>
        {@render face(f.person, f.label, f.presence)}
        <span class="who">
            <b>{#if f.bot || f.presence.st?.bot}<span title={f.bot ? 'cryptographically stamped bot identity' : 'an agent acting as itself'}><UiIcon name="robot" /> </span>{/if}{f.label}{#if f.fav} <span class="star" title="favorite"><UiIcon name="star" size={14} filled /></span>{/if}</b>
            <small>{statusLine(f.presence)}</small>
        </span>
    </button>
{/snippet}

<div class="scrim" onclick={() => props.onClose()} role="presentation"></div>
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<svelte:document onvisibilitychange={() => m.markOpenNotesRead()} />

<div class="guide" role="dialog" aria-label="friends" tabindex="-1" onkeydown={(e) => m.onKey(e)}>
    <header>
        {#if m.thread || m.person}
            <button class="ghost" onclick={() => m.back()} title="back">←</button>
        {/if}
        <div class="me">
            {#if props.isPerson}
                <select
                    value={m.v.shown.s}
                    title="what friends see"
                    onchange={(e) => props.social.setShown((e.currentTarget as HTMLSelectElement).value as Shown)}
                >
                    {#each SOCIAL_SHOWN as s (s.s)}<option value={s.s}>{s.label}</option>{/each}
                </select>
                <input
                    class="msg"
                    placeholder={m.v.shown.msg || 'set a status…'}
                    bind:value={m.statusMsg}
                    maxlength="80"
                    onkeydown={(e) => {
                        if (e.key === 'Enter') m.submitStatus();
                    }}
                />
            {/if}
        </div>
        <button class="ghost" title="you and your devices" onclick={() => props.onPeople()}>you ▸</button>
        <button class="ghost" title="close (Esc)" onclick={() => props.onClose()}>✕</button>
    </header>

    {#if !props.isPerson}
        <p class="muted pad">
            Friends, parties and chats need you to be someone on the host — a keycard and a handle, no email.
        </p>
        <div class="row pad"><button class="go" disabled={!props.connected} onclick={() => props.onJoin()}>join</button></div>
    {:else if m.who && m.letterFor === m.who.person && m.who.state === 'friend' && !m.who.blocked}
        {@const recipient = m.who.person}
        <section class="card">
            <LetterComposer recipient={m.who.label} onSend={(text, tag) => props.social.sendNote(recipient, text, tag)} onClose={(sent) => m.closeLetter(sent)} />
        </section>
    {:else if m.person && m.who}
        {@const who = m.who}
        <!-- Profile card -->
        <section class="card">
            <div class="cardtop">
                <span class="face big" style:--h={hueOf(who.person)}
                    >{who.label.replace(/^@/, '').slice(0, 1).toUpperCase()}<i class="dot {m.dot({ presence: who.presence })}"></i></span
                >
                <div>
                    <h3>{who.label}</h3>
                    <small class="muted">
                        {[m.profile?.name && m.profile.name !== who.label ? m.profile.name : '', statusLine(who.presence)].filter(Boolean).join(' · ')}
                    </small>
                    {#if m.profile && m.profile.handles.length > 1}
                        <div class="muted small">{m.profile.handles.map((h) => `@${h}`).join(' · ')}</div>
                    {/if}
                </div>
            </div>
            {#if who.blocked}
                <p class="warn">Blocked — you won't hear from them.</p>
                <div class="row"><button onclick={() => m.run('unblock', () => props.social.unblock(who.person))}>unblock</button></div>
            {:else}
                {#if who.state === 'friend'}
                    <div class="row profile-contact" role="group" aria-label="Contact">
                        <button class="go" aria-label="message" title="message"
                            onclick={() => m.run('dm', async () => m.goThread(await props.social.dm(who.person)))}><UiIcon name="message" size={20} /></button>
                        <button aria-label="call" title="call"
                            onclick={() => m.run('call', () => props.social.call(who.person))}><UiIcon name="phone" size={20} /></button>
                        <button aria-label="WebRTC video call" title="WebRTC video call"
                            onclick={() => m.run('rtc', () => props.social.nativeCall(who.person))}><UiIcon name="video" size={20} /></button>
                        <button bind:this={m.letterButton} aria-label="write a letter" title="write a letter" onclick={() => m.openLetter(who.person)}
                            ><UiIcon name="mail" size={20} /></button
                        >
                        <button class="favorite" aria-pressed={who.fav} aria-label="favorite" title="favorite"
                            onclick={() => props.social.favorite(who.person, !who.fav)}><UiIcon name="star" size={20} filled={who.fav} /></button>
                    </div>
                    {#if m.letterSent}<p class="muted" role="status">Letter sent</p>{/if}
                {/if}
                <div class="row">
                    {#if who.state === 'friend'}
                        <button onclick={() => m.run('party', () => props.social.inviteToParty(who.person))}
                            title={m.v.party ? 'invite them to your voice party' : 'start a voice party and invite them'}
                            ><UiIcon name="headphones" /> {m.v.party ? 'invite to party' : 'start voice party'}</button
                        >
                        <button onclick={() => m.run('invite', () => props.social.invite(who.person))} title="invite them to the page you're on"
                            ><UiIcon name="link" /> invite to this page</button
                        >
                        {@const st = who.presence.st}
                        {#if who.presence.online && st?.page}
                            {#if props.social.canJoin(st.page.id)}
                                <button
                                    onclick={() => m.run('join', async () => {
                                        await props.social.joinPage(st.page!.id, st.page!.name);
                                        props.onClose();
                                    })}>→ join on {st.page.name}</button
                                >
                            {:else}
                                <button onclick={() => m.run('ask', () => props.social.askJoin(who.person, st.page!.id, st.page!.name))}
                                    ><UiIcon name="ask" /> ask to join {st.page.name}</button
                                >
                            {/if}
                        {/if}
                        {#if who.presence.online && st?.party && st.party.id !== m.v.party}
                            {#if props.social.canJoinParty(st.party.id)}
                                <button onclick={() => m.run('jp', () => props.social.joinParty(st.party!.id))}><UiIcon name="headphones" /> join their party</button>
                            {:else}
                                <button onclick={() => m.run('ap', () => props.social.askJoin(who.person, st.party!.id, st.party!.name, true))}
                                    ><UiIcon name="ask" /> ask to join their party</button
                                >
                            {/if}
                        {/if}
                    {:else if who.state === 'in'}
                        <button class="go" onclick={() => m.run('accept', () => props.social.accept(who.person))}>accept friend request</button>
                        <button onclick={() => m.run('decline', () => props.social.decline(who.person))}>not now</button>
                    {:else if who.state === 'out'}
                        <span class="muted">request sent</span>
                        <button onclick={() => m.run('cancel', () => props.social.unfriend(who.person))}>cancel</button>
                    {:else}
                        <button class="go" onclick={() => m.run('add', () => props.social.addFriend(who.person))}>add friend</button>
                    {/if}
                </div>
                <div class="row profile-safety" role="group" aria-label="Friendship and safety">
                    {#if who.state === 'friend'}
                        <button class="unfriend" onclick={() => confirm(`Unfriend ${who.label}?`) && m.run('rm', () => props.social.unfriend(who.person))}
                            >unfriend</button
                        >
                    {/if}
                    <button class="danger" onclick={() => confirm(`Block ${who.label}? They'll be unfriended, and you won't hear from them anywhere.`) && m.run('block', () => props.social.block(who.person))}
                        ><UiIcon name="block" /> block</button
                    >
                    <button class="danger" aria-expanded={m.reporting} onclick={() => (m.reporting = !m.reporting)}><UiIcon name="report" /> report</button>
                </div>
                {#if m.reporting}
                    <div class="row">
                        <input bind:value={m.reportWhy} placeholder="what happened? (goes to whoever runs this host)" maxlength="500" />
                        <button
                            disabled={!m.reportWhy.trim()}
                            onclick={() => m.submitReport(who.person)}>send</button
                        >
                    </div>
                {/if}
            {/if}
            {#if m.chain.length || who.state === 'friend'}
                <h4>Notes</h4>
                {#key m.noteDraftKey}
                    <div class="notechain" {@attach followMessageEnd(() => m.noteScrollRequest)}>
                        <div class="noteitems">
                            {#each m.chain as n (n.at + (n.mine ? 'm' : 't'))}
                                <div class="note" class:mine={n.mine}>
                                    <span class="when">{new Date(n.at).toLocaleString()}</span>{n.text}
                                    {#if n.picture}<NotePicture picture={n.picture} social={props.social} />{/if}
                                </div>
                                {#each n.attachments ?? [] as attachment}
                                    <PortalSnapshotCard snapshot={attachment.snapshot} />
                                {/each}
                            {:else}
                                <p class="muted">no notes yet</p>
                            {/each}
                        </div>
                    </div>
                {/key}
                {#key who.person}
                    <NoteComposer social={props.social} person={who.person} rows={2} placeholder="note to {who.label}" busy={!!m.busy} onSent={() => m.noteScrollRequest++} />
                {/key}
            {/if}
            {#if m.profile?.pages.length}
                <h4>Their pages</h4>
                <!-- one wrapping row: as flex items of the card's column the
                     links shrank to nothing and drew over each other -->
                <div class="pagelinks">
                    {#each m.profile.pages as pg (pg.page)}
                        <button class="link" onclick={() => m.run('open', async () => {
                            await props.social.joinPage(pg.page, pg.name);
                            props.onClose();
                        })}>{pg.name}</button>
                    {/each}
                </div>
            {/if}
            {#if m.tv.theirs.length}
                <h4>Trophies</h4>
                {#each m.tv.theirs as t (t.key)}{@render trophyRow(t, false)}{/each}
            {/if}
            {#if m.profile?.mutual.length}
                <h4>Pages you share</h4>
                <p class="muted small">{m.profile.mutual.map((mt) => mt.name).join(' · ')}</p>
            {/if}
        </section>
    {:else if m.thread && m.openThread}
        {@const openThread = m.openThread}
        <!-- A chat -->
        <section class="thread">
            <div class="threadtop">
                <b>{openThread.title}</b>
                <span class="muted small">{openThread.rec.kind === 'party' ? 'party chat' : openThread.rec.kind === 'group' ? `${props.social.members(openThread.roster).length} people` : ''}</span>
                {#if openThread.rec.kind === 'party' && m.v.party !== openThread.roster}
                    <button onclick={() => m.run('jp', () => props.social.joinParty(openThread.roster))}><UiIcon name="headphones" /> join</button>
                {/if}
                <button class="ghost" title="leave this chat" onclick={() => confirm('Leave this chat?') && m.run('leave', async () => {
                    await props.social.leave(openThread.roster);
                    m.back();
                })}>leave</button>
            </div>
            <MessageView
                messages={m.msgs}
                label={(p) => props.social.label(p)}
                me={props.social.me}
                typers={props.social.chat.typers(openThread.roster)}
                readMark={props.social.readMark(openThread.roster)}
                onSend={(t, re) => props.social.send(openThread.roster, t, re)}
                onEdit={(k, t) => props.social.edit(openThread.roster, k, t)}
                onDelete={(k) => props.social.unsend(openThread.roster, k)}
                onReact={(k, e, on) => props.social.react(openThread.roster, k, e, on)}
                onTyping={() => props.onTyping?.(openThread.roster)}
                onPerson={(p) => m.goPerson(p)}
            />
        </section>
    {:else}
        <nav class="tabs">
            <button class:on={m.tab === 'friends'} onclick={() => (m.tab = 'friends')}>Friends{#if m.v.online.length} <small>{m.v.online.length}</small>{/if}</button>
            <button class:on={m.tab === 'party'} onclick={() => (m.tab = 'party')}>Party{#if m.v.party}<i class="live"></i>{/if}</button>
            <button class:on={m.tab === 'chats'} onclick={() => (m.tab = 'chats')}>Messages{#if m.unreadN}<em class="unread">{m.unreadN}</em>{/if}</button>
            <button class:on={m.tab === 'requests'} onclick={() => (m.tab = 'requests')}>Requests{#if m.requestsN} <em>{m.requestsN}</em>{/if}</button>
            <button class:on={m.tab === 'recent'} onclick={() => (m.tab = 'recent')}>Activity</button>
            {#if props.trophies}<button class:on={m.tab === 'trophies'} onclick={() => (m.tab = 'trophies')} title="achievements and leaderboards"><UiIcon name="trophy" size={14} /></button>{/if}
            <button class:on={m.tab === 'settings'} onclick={() => (m.tab = 'settings')} title="privacy, your files, blocks"><UiIcon name="settings" size={14} /></button>
        </nav>

        {#if m.tab === 'friends'}
            <div class="row pad">
                <input bind:value={m.addWho} placeholder="add a friend: @handle" onkeydown={(e) => e.key === 'Enter' && m.add()} />
                <button disabled={!m.addWho.trim() || !props.connected || !!m.busy} onclick={() => m.add()}>add</button>
            </div>
            {#if m.v.shown.lfg}
                <div class="row pad lfgme">
                    <span><UiIcon name="search" /> you're looking for a group: <b>{m.v.shown.lfg}</b></span>
                    <button class="ghost" onclick={() => props.social.setLfg('')}>stop</button>
                </div>
            {:else}
                <div class="row pad">
                    <input
                        bind:value={m.lfgWhat}
                        placeholder="looking for a group? (e.g. 2 more for pong)"
                        maxlength="80"
                        onkeydown={(e) => {
                            if (e.key === 'Enter' && m.lfgWhat.trim()) m.submitLfg();
                        }}
                    />
                    <button disabled={!m.lfgWhat.trim()} onclick={() => m.submitLfg()}>post</button>
                </div>
            {/if}
            {#if m.v.lfg.length}
                <h4>Looking for a group — {m.v.lfg.length}</h4>
                {#each m.v.lfg as f (f.person)}{@render friendRow(f)}{/each}
            {/if}
            {#if m.v.others}<p class="muted small pad">your {m.v.others === 1 ? 'other device is' : `${m.v.others} other devices are`} online</p>{/if}
            <h4>Online — {m.v.online.length}</h4>
            {#each m.v.online as f (f.person)}{@render friendRow(f)}{:else}<p class="muted pad small">Nobody's on right now.</p>{/each}
            {#if m.v.offline.length}
                <h4>Offline — {m.v.offline.length}</h4>
                {#each m.v.offline as f (f.person)}{@render friendRow(f)}{/each}
            {/if}
            {#if !m.v.friends.length}
                <p class="muted pad">Add someone by their handle. Friends see when you're on and what you're doing, and can message, call and party with you.</p>
            {/if}
        {:else if m.tab === 'party'}
            {#if m.v.party}
                {@const party = m.v.party}
                <h4>{props.social.threadTitle(party)}</h4>
                {#each m.v.members as mem (mem.person)}
                    {@const talk = mem.devices.some((d) => props.talking(d))}
                    <div class="person static" class:dim={!mem.here}>
                        <span class="face" class:talking={talk} style:--h={hueOf(mem.person)}>{mem.label.replace(/^@/, '').slice(0, 1).toUpperCase()}</span>
                        <span class="who">
                            <b>{mem.label}</b>
                            <small>{mem.person === props.social.me ? 'you' : mem.here ? (talk ? 'talking' : 'in the party') : 'invited'}</small>
                        </span>
                        {#if mem.here && mem.person !== props.social.me && mem.devices[0]}
                            {@const vol = props.volumeOf(mem.devices[0])}
                            <input
                                class="vol"
                                type="range"
                                min="0"
                                max="2"
                                step="0.05"
                                value={vol}
                                aria-label="{mem.label}'s volume"
                                aria-valuetext="{Math.round(vol * 100)}%"
                                title="their volume for you — {Math.round(vol * 100)}%"
                                oninput={(e) => {
                                    for (const d of mem.devices) props.onVolume(d, +e.currentTarget.value);
                                }}
                            />
                        {/if}
                        {#if mem.person !== props.social.me && !mem.here}
                            <button class="ghost" title="ring them" onclick={() => m.run('ring', () => props.social.inviteToParty(mem.person, true))}><UiIcon name="phone" /></button>
                        {/if}
                        {#if mem.person !== props.social.me}
                            <button class="ghost" title="remove from the party" onclick={() => m.run('kick', () => props.social.kick(mem.person))}>✕</button>
                        {/if}
                    </div>
                {/each}
                <div class="row pad">
                    <select
                        onchange={(e) => {
                            const p = (e.currentTarget as HTMLSelectElement).value;
                            (e.currentTarget as HTMLSelectElement).value = '';
                            if (p) void m.run('inv', () => props.social.inviteToParty(p));
                        }}
                    >
                        <option value="">+ invite a friend…</option>
                        {#each m.v.friends.filter((f) => f.state === 'friend' && !m.v.members.some((mem) => mem.person === f.person)) as f (f.person)}
                            <option value={f.person}>{f.label}{f.presence.online ? '' : ' (offline)'}</option>
                        {/each}
                    </select>
                    <button onclick={() => m.goThread(party)}><UiIcon name="message" /> party chat</button>
                    <button class="warnbtn" onclick={() => m.run('leave', () => props.social.leaveParty())}>leave party</button>
                </div>
                <p class="muted small pad">The party's voice keeps going while you move between pages.</p>
            {:else}
                <p class="muted pad">A party is voice chat with friends that follows you from page to page.</p>
                <div class="row pad"><button class="go" disabled={!props.connected || !!m.busy} onclick={() => m.run('start', () => props.social.startParty())}><UiIcon name="headphones" /> start a party</button></div>
                {@const parties = m.v.threads.filter((t) => t.rec.kind === 'party')}
                {#if parties.length}
                    <h4>Your parties</h4>
                    {#each parties as t (t.roster)}
                        <div class="person static">
                            <span class="who"><b>{t.title}</b><small>{props.social.members(t.roster).length} people</small></span>
                            <button onclick={() => m.run('jp', () => props.social.joinParty(t.roster))}>join</button>
                        </div>
                    {/each}
                {/if}
            {/if}
        {:else if m.tab === 'chats'}
            <div class="messages">
                {#if m.v.noteConversations.length}
                    <h4>Notes</h4>
                    {#each m.v.noteConversations as note (note.person)}
                        {@const label = props.social.label(note.person)}
                        <button class="person" onclick={() => m.goPerson(note.person)}>
                            {@render face(note.person, label)}
                            <span class="who">
                                <b>{label}{#if note.unread}<em class="unread" aria-label={`${note.unread} unread notes`}>{note.unread}</em>{/if}</b>
                                <small>{note.last.mine ? 'you: ' : ''}{note.last.text.slice(0, 60)}</small>
                            </span>
                            <small class="muted">{ago(note.last.at)}</small>
                        </button>
                    {/each}
                    <h4>Chats</h4>
                {/if}
                <div class="row pad">
                    <button onclick={() => m.toggleGrouping()}>{m.grouping ? 'cancel' : '+ group chat'}</button>
                </div>
                {#if m.grouping}
                    <div class="pick pad">
                        {#each m.v.friends.filter((f) => f.state === 'friend') as f (f.person)}
                            <label><input
                                    type="checkbox"
                                    checked={m.groupPick.has(f.person)}
                                    onchange={(e) => m.toggleGroupPick(f.person, (e.currentTarget as HTMLInputElement).checked)}
                                /> {f.label}</label
                            >
                        {:else}<p class="muted small">Add friends first.</p>{/each}
                        <button class="go" disabled={m.groupPick.size < 1} onclick={() => m.startGroupChat()}>start chat</button>
                    </div>
                {/if}
                {#each m.v.threads as t (t.roster)}
                    <button class="person" onclick={() => m.goThread(t.roster)}>
                        <span class="face" style:--h={hueOf(t.roster)}>{#if t.rec.kind === 'party' || t.rec.kind === 'group'}<UiIcon name={t.rec.kind === 'party' ? 'headphones' : 'friends'} />{:else}{t.title.replace(/^@/, '').slice(0, 1).toUpperCase()}{/if}</span>
                        <span class="who">
                            <b>{t.title}{#if t.unread} <em>{t.unread}</em>{/if}</b>
                            <small>{t.last ? `${t.last.mine ? 'you: ' : ''}${t.last.text.slice(0, 60)}` : 'no messages yet'}</small>
                        </span>
                        {#if t.last}<small class="muted">{ago(t.last.at)}</small>{/if}
                    </button>
                {:else}
                    <p class="muted pad">Message a friend from their profile. Chats keep, sync to all your devices, and reach people who are offline.</p>
                {/each}
            </div>
        {:else if m.tab === 'requests'}
            {#if m.v.incoming.length}
                <h4>Asking to be friends</h4>
                {#each m.v.incoming as f (f.person)}
                    <div class="person static">
                        {@render face(f.person, f.label)}
                        <span class="who"><b>{f.label}</b></span>
                        <button class="go" onclick={() => m.run('acc', () => props.social.accept(f.person))}>accept</button>
                        <button class="ghost" onclick={() => props.social.decline(f.person)}>not now</button>
                    </div>
                {/each}
            {/if}
            {#if m.v.outgoing.length}
                <h4>You asked</h4>
                {#each m.v.outgoing as f (f.person)}
                    <div class="person static">
                        {@render face(f.person, f.label)}
                        <span class="who"><b>{f.label}</b><small>waiting for them</small></span>
                        <button class="ghost" onclick={() => m.run('cancel', () => props.social.unfriend(f.person))}>cancel</button>
                    </div>
                {/each}
            {/if}
            {#if m.v.accessReqs.length}
                <h4>Asking to see a page</h4>
                {#each m.v.accessReqs as r (r.page + r.person)}
                    <div class="person static">
                        {@render face(r.person, props.social.label(r.person))}
                        <span class="who"><b>{props.social.label(r.person)}</b><small>asks to see "{r.name}"</small></span>
                        <button class="go" onclick={() => m.run('gv', () => props.social.grantAccess(r.page, r.person, 'read', r.name))}>can view</button>
                        <button onclick={() => m.run('ge', () => props.social.grantAccess(r.page, r.person, 'write', r.name))}>can edit</button>
                        <button class="ghost" onclick={() => props.social.dismissAccess(r.page, r.person)}>not now</button>
                    </div>
                {/each}
            {/if}
            {#if !m.v.incoming.length && !m.v.outgoing.length && !m.v.accessReqs.length}<p class="muted pad">No requests.</p>{/if}
        {:else if m.tab === 'recent'}
            {#if m.v.activity.length}
                <h4>Friends</h4>
                {#each m.v.activity.slice(0, 30) as a, i (i)}
                    {@render news(a)}
                {/each}
            {/if}
            <h4>Recent players</h4>
            {#each m.v.recent as r (r.person)}
                {@const st = props.social.state(r.person)}
                <div class="person static">
                    <button class="facebtn" onclick={() => m.goPerson(r.person)}>{@render face(r.person, props.social.label(r.person))}</button>
                    <span class="who"><b>{props.social.label(r.person)}</b><small>{r.page ? `on ${r.page} · ` : ''}{ago(r.at)}</small></span>
                    {#if st === 'none' && !props.social.isBlocked(r.person)}
                        <button onclick={() => m.run('add', () => props.social.addFriend(r.person))}>add friend</button>
                    {:else}
                        <small class="muted">{st === 'friend' ? 'friend' : st === 'out' ? 'asked' : st === 'in' ? 'asked you' : ''}</small>
                    {/if}
                </div>
            {:else}
                <p class="muted pad">People you're live with on a page show up here.</p>
            {/each}
        {:else if m.tab === 'trophies' && props.trophies}
            {#each m.tv.boards as b (b.game.name + '|' + b.board)}
                <h4>{b.game.name} · {b.board}</h4>
                {#each b.entries as t, i (t.person)}
                    <div class="person static">
                        <span class="rank">{i + 1}</span>
                        <button class="facebtn" onclick={() => m.goPerson(t.person)}>{@render face(t.person, props.social.label(t.person))}</button>
                        <span class="who"><b>{props.social.label(t.person)}</b><small class:bad={t.verdict.s === 'bad'} title={m.verdictWhy(t.verdict)}>{m.verdictText(t.verdict)}</small></span>
                        <b class="val">{t.value}</b>
                    </div>
                {/each}
            {:else}
                <p class="muted pad">No leaderboards yet. Games post to them with <code>game::score(board, value)</code> — try pong's longest rally.</p>
            {/each}
            <h4>Your achievements</h4>
            {#each m.tv.mine as t (t.key)}{@render trophyRow(t, true)}{:else}
                <p class="muted pad small">None yet. Games unlock them with <code>game::achieve(name)</code>; each is proven by replaying your inputs against the game's code.</p>
            {/each}
        {:else if m.tab === 'settings'}
            <h4>Privacy</h4>
            <div class="line">
                <span>Friend requests from</span>
                <select value={m.v.settings.requests} onchange={(e) => props.social.setSettings({ requests: (e.currentTarget as HTMLSelectElement).value as 'anyone' | 'nobody' })}>
                    <option value="anyone">anyone</option>
                    <option value="nobody">nobody</option>
                </select>
            </div>
            <div class="line">
                <span>Friends see which page you're on</span>
                <select value={m.v.settings.showPage} onchange={(e) => props.social.setSettings({ showPage: (e.currentTarget as HTMLSelectElement).value as 'public' | 'all' | 'none' })}>
                    <option value="public">public pages only</option>
                    <option value="all">any page</option>
                    <option value="none">never</option>
                </select>
            </div>
            <div class="line">
                <span>Tell me when friends come online</span>
                <select value={m.v.settings.online} onchange={(e) => props.social.setSettings({ online: (e.currentTarget as HTMLSelectElement).value as 'favorites' | 'all' | 'none' })}>
                    <option value="favorites">favorites</option>
                    <option value="all">everyone</option>
                    <option value="none">nobody</option>
                </select>
            </div>
            <p class="muted small">Only friends see your status, and it's sealed — the host relays it without reading it. Busy turns off pop-ups; appear offline stops your beacon.</p>
            <StorageList />
            <AccountData />
            <h4>Blocked</h4>
            {#each m.v.blocked as b (b)}
                <div class="line"><span>{props.social.label(b)}</span><button class="ghost" onclick={() => props.social.unblock(b)}>unblock</button></div>
            {:else}
                <p class="muted small">Nobody.</p>
            {/each}
            {#if m.v.reports.length}
                <h4>Reports to this host</h4>
                {#each m.v.reports as r, i (i)}
                    <div class="report">
                        <small class="muted">{ago(r.at)} · {props.social.label(r.by)} about <button class="link" onclick={() => m.goPerson(r.who)}>{props.social.label(r.who)}</button></small>
                        <div>{r.why}</div>
                    </div>
                {/each}
            {/if}
        {/if}
    {/if}
    {#if m.err}<p class="err pad">{m.err}</p>{/if}
</div>

<style>
    .scrim {
        position: fixed;
        inset: 0;
        z-index: 69;
    }
    .guide {
        position: fixed;
        right: 12px;
        top: 12px;
        bottom: 12px;
        z-index: 70;
        width: min(380px, calc(100vw - 24px));
        display: flex;
        flex-direction: column;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 12px;
        box-shadow: 0 10px 30px -12px rgba(0, 0, 0, 0.35);
        font: 13px/1.45 system-ui, sans-serif;
        overflow: hidden;
        outline: none;
    }
    header {
        display: flex;
        gap: 6px;
        align-items: center;
        padding: 10px 12px 8px;
        border-bottom: 1px solid var(--border, #d8d2c4);
    }
    .me {
        flex: 1;
        display: flex;
        gap: 6px;
        min-width: 0;
    }
    .me select {
        max-width: 112px;
    }
    .me .msg {
        flex: 1;
    }
    .tabs {
        display: flex;
        gap: 1px;
        padding: 6px 8px 0;
        flex-wrap: wrap;
    }
    .tabs button {
        border: none;
        border-bottom: 2px solid transparent;
        border-radius: 0;
        background: none;
        padding: 4px;
        font-size: 12.5px;
        min-height: 28px;
    }
    .tabs button.on {
        border-bottom-color: #2b4f9e;
        font-weight: 600;
    }
    .tabs small {
        opacity: 0.6;
    }
    em {
        font-style: normal;
        font-size: 10.5px;
        background: #c0392b;
        color: #fff;
        border-radius: 9px;
        padding: 0 5px;
    }
    .unread {
        margin-inline-start: 4px;
    }
    .live {
        display: inline-block;
        width: 7px;
        height: 7px;
        margin-left: 4px;
        border-radius: 50%;
        background: #2e9d4e;
        vertical-align: middle;
    }
    .guide > :not(header):not(.tabs) {
        overflow: auto;
    }
    .messages {
        flex: 1;
        min-height: 0;
    }
    .card,
    .thread {
        flex: 1;
        display: flex;
        flex-direction: column;
        padding: 12px;
        min-height: 0;
    }
    .thread {
        padding: 0;
    }
    .cardtop {
        display: flex;
        gap: 12px;
        align-items: center;
        margin-bottom: 8px;
    }
    h3 {
        margin: 0;
        font-size: 17px;
    }
    h4 {
        margin: 12px 12px 4px;
        font-size: 11.5px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        opacity: 0.65;
    }
    .card h4 {
        margin-left: 0;
    }
    /* The card scrolls (its parent has overflow: auto); its rows keep their
       height instead of shrinking to fit a long profile. */
    .card > * {
        flex-shrink: 0;
    }
    .pagelinks {
        display: flex;
        flex-wrap: wrap;
        gap: 2px 10px;
    }
    .pagelinks button.link {
        padding: 2px 0;
    }
    .pad {
        padding: 0 12px;
    }
    .muted {
        opacity: 0.6;
    }
    .small {
        font-size: 12px;
    }
    .warn {
        color: #8a5a00;
    }
    .err {
        color: #a0342c;
    }
    .line {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 8px;
        padding: 3px 12px;
    }
    .row {
        display: flex;
        gap: 6px;
        flex-wrap: wrap;
        margin-top: 6px;
        align-items: center;
    }
    .profile-contact {
        gap: 8px;
        margin-block: 12px 8px;
    }
    .profile-contact button {
        display: grid;
        place-items: center;
        inline-size: 44px;
        block-size: 44px;
        padding: 0;
    }
    .profile-contact .favorite {
        margin-inline-start: auto;
        color: var(--cm-warn, #8a6a1c);
        border-color: color-mix(in srgb, currentColor 45%, var(--border));
        background: color-mix(in srgb, currentColor 8%, var(--panel));
    }
    .profile-contact .favorite[aria-pressed='true'] {
        background: color-mix(in srgb, currentColor 17%, var(--panel));
    }
    .profile-safety {
        margin-block-start: 14px;
        padding-block-start: 12px;
        border-block-start: 1px solid var(--border);
    }
    .profile-safety .unfriend {
        color: var(--dim, #545a64);
        background: transparent;
    }
    .profile-safety .danger {
        color: var(--fail-text, #9b2019);
        border-color: color-mix(in srgb, var(--fail, #c73831) 60%, var(--border));
        background: transparent;
    }
    .person {
        box-sizing: border-box;
        display: flex;
        align-items: center;
        gap: 10px;
        width: 100%;
        padding: 6px 12px;
        border: none;
        border-radius: 0;
        background: none;
        text-align: left;
        min-height: 44px;
    }
    button.person:hover {
        background: rgba(43, 79, 158, 0.07);
    }
    .person.dim {
        opacity: 0.55;
    }
    .who {
        flex: 1;
        display: flex;
        flex-direction: column;
        min-width: 0;
    }
    .who small {
        opacity: 0.65;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .star {
        color: #c99a00;
    }
    .face {
        position: relative;
        flex: none;
        width: 32px;
        height: 32px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        font-weight: 600;
        color: #fff;
        background: hsl(var(--h) 55% 45%);
    }
    .face.big {
        width: 56px;
        height: 56px;
        font-size: 24px;
    }
    .face.talking {
        box-shadow:
            0 0 0 2px var(--panel, #fffdf8),
            0 0 0 4px #2e9d4e;
    }
    .dot {
        position: absolute;
        right: -1px;
        bottom: -1px;
        width: 11px;
        height: 11px;
        border-radius: 50%;
        border: 2px solid var(--panel, #fffdf8);
        background: #9a978f;
    }
    .dot.online {
        background: #2e9d4e;
    }
    .dot.away {
        background: #d9a400;
    }
    .dot.busy {
        background: #c0392b;
    }
    .facebtn {
        border: none;
        background: none;
        padding: 0;
        min-height: 0;
    }
    .threadtop {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 10px 12px;
        border-bottom: 1px solid var(--border, #d8d2c4);
    }
    .threadtop b {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .pick {
        display: flex;
        flex-direction: column;
        gap: 4px;
        margin: 6px 0;
    }
    .lfgme {
        justify-content: space-between;
        background: rgba(201, 154, 0, 0.1);
        border-radius: 8px;
        padding: 6px 10px;
        margin: 6px 12px 0;
    }
    .rank {
        width: 18px;
        text-align: right;
        opacity: 0.6;
        font-variant-numeric: tabular-nums;
    }
    .val {
        flex: none;
        padding-left: 6px;
        font-variant-numeric: tabular-nums;
    }
    .face.trophy {
        background: #f3e3a6;
    }
    small.bad {
        color: #a0342c;
        opacity: 1;
    }
    .vol {
        width: 72px;
        flex: none;
    }
    .report {
        padding: 4px 12px;
    }
    button.link {
        border: none;
        background: none;
        padding: 0 4px 0 0;
        min-height: 0;
        color: #2b4f9e;
        text-decoration: underline;
    }
    button {
        font: inherit;
        color: inherit;
        background: var(--panel, #fff);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        padding: 4px 9px;
        cursor: pointer;
        min-height: 30px;
    }
    button.go {
        background: #2b4f9e;
        border-color: #2b4f9e;
        color: #fff;
    }
    button.warnbtn {
        color: #a0342c;
    }
    button.ghost {
        opacity: 0.75;
    }
    button:disabled {
        opacity: 0.45;
        cursor: default;
    }
    input,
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
    /* a person's note conversation: theirs left, yours right */
    .notechain {
        max-height: 260px;
        overflow-y: auto;
        margin-bottom: 6px;
    }
    .noteitems {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }
    .note {
        margin: 0;
        padding: 6px 8px;
        border-radius: 8px;
        background: var(--chip-bg, rgba(127, 127, 127, 0.12));
        white-space: pre-wrap;
        max-width: 90%;
        align-self: flex-start;
    }
    .note.mine {
        align-self: flex-end;
        background: var(--accent-bg, rgba(60, 120, 220, 0.16));
    }
    .note .when {
        display: block;
        font-size: 11px;
        opacity: 0.6;
    }
</style>
