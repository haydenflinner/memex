<script lang="ts">
    // SendSheet — thin Svelte 5 view over `host/web/memex/ui/sendsheet.svelte.lina`.
    // The one Share sheet, in Read mode and in Edit mode.
    // r[impl send.sheet] r[impl send.sheet.phone]
    import UiIcon from './UiIcon.svelte';
    import { CAN, linkAccessLine, type Role } from './audience.ts';
    import { SendSheetModel, RING_ICON, PLACE_ICON, PART_ICON, initialOf, type SendSheetProps } from './ui/sendsheet.gen.svelte';

    let props: SendSheetProps = $props();
    const m = new SendSheetModel(() => props);
    $effect(() => m.effectFocus());
</script>

<svelte:window onkeydowncapture={(e) => m.onKey(e)} />
<div class="sendscrim" onclick={() => props.onClose()} role="presentation"></div>
<div class="sendsheet" role="dialog" aria-modal="true" aria-label="Share" tabindex="-1" data-testid="send-sheet" bind:this={m.sheetEl}>
    <div class="grab" aria-hidden="true"></div>
    <header>
        <div class="head">
            <b class="pname">Share “{props.page?.name ?? 'this page'}”</b>
            <p class="aud ring-{props.audience?.ring ?? 'me'}" data-ring={props.audience?.ring ?? 'me'}>
                <UiIcon name={RING_ICON[props.audience?.ring ?? 'me']} />
                <span>{props.audience ? props.audience.line : props.preparing ? 'Getting this page ready to share…' : props.joined ? 'Only you can open this page.' : 'This page is on this device.'}</span>
            </p>
        </div>
        <button class="x" aria-label="close" onclick={() => props.onClose()}>✕</button>
    </header>

    {#snippet linkButtons()}
        <div class="row linkacts">
            <button class="copylink" data-testid="share-copy" disabled={m.linkBusy} onclick={() => void m.copyLink()}><UiIcon name="link" /> Copy link</button>
            {#if m.canShare}<button class="sharelink" disabled={m.linkBusy} onclick={() => void m.shareLink()}><UiIcon name="share" /> Share…</button>{/if}
        </div>
        {#if m.linkUrl && props.general.access !== 'restricted'}
            <input class="linkurl" readonly aria-label="the link" value={m.linkUrl} onfocus={(e) => (e.currentTarget as HTMLInputElement).select()} />
        {/if}
        {#if m.linkNote}<p class="ok" role="status" data-testid="share-note">{m.linkNote}</p>{/if}
    {/snippet}

    {#if !props.joined}
        <!-- r[impl app.share.join-returns] Join from here comes back here. -->
        <section class="linkonly">
            {#if props.address}
                <h4>Link</h4>
                {@render linkButtons()}
                <p class="muted" data-testid="share-can">People who open this link can view the page and draw their own notes on it.</p>
            {/if}
            <button class="act" data-testid="share-copy-for-me" onclick={() => props.onCopyPage()}><UiIcon name="copy" /> Make a copy that is yours</button>
            <p class="muted">Join to add people, make a link or invite your agent.</p>
            <button class="go wide" data-testid="share-join" onclick={() => props.onJoin()}>Join</button>
        </section>
    {:else if !props.page || !props.audience}
        <section class="preparing" data-testid="share-preparing">
            {#if props.preparing}
                <p class="muted"><span class="dot" aria-hidden="true"></span> Getting this page ready to share. This takes a moment.</p>
            {:else if props.address}
                <h4>Link</h4>
                {@render linkButtons()}
            {:else}
                <p class="muted">{props.connected ? 'This page is not ready to share yet. Try again in a moment.' : 'Waiting for the host…'}</p>
            {/if}
            <button class="act" data-testid="share-copy-for-me" onclick={() => props.onCopyPage()}><UiIcon name="copy" /> Make a copy that is yours</button>
        </section>
    {:else if m.editing}
        <!-- One circle: who is in it. -->
        <section class="circle-edit">
            <div class="row between">
                <b><UiIcon name={PLACE_ICON[m.editing.kind]} /> {m.editing.label}</b>
                <button class="ghost" onclick={() => (m.editKey = null)}>done</button>
            </div>
            {#if m.editing.kind === 'friends'}
                <p class="muted">Friends follows your friends list. Add or remove a friend there.</p>
            {:else}
                <p class="muted">People in a circle can see who else is in it. Taking someone out stops new pages and new edits from reaching them.</p>
            {/if}
            {#each props.circleMembers(m.editing) as cm (cm.person)}
                <div class="who">
                    <span class="avatar">{initialOf(cm.label)}</span>
                    <span class="grow">{cm.label}</span>
                    {#if m.editing.kind !== 'friends'}
                        <button class="ghost" onclick={() => m.editing && void props.onCircleRemove(m.editing, cm.person)}>take out</button>
                    {/if}
                </div>
            {:else}
                <p class="muted">No one is in {m.editing.label} yet.</p>
            {/each}
            {#if m.editing.kind !== 'friends'}
                <div class="row">
                    <input bind:value={m.circleWho} placeholder="@handle" aria-label="add to circle" autocapitalize="off" autocomplete="off" spellcheck="false" onkeydown={(e) => e.key === 'Enter' && void m.circleAdd()} />
                    <button disabled={!m.circleWho.trim()} onclick={() => void m.circleAdd()}>add</button>
                </div>
                {#if m.circleErr}<p class="err">{m.circleErr}</p>{/if}
            {/if}
        </section>
    {:else}
        {@const admin = props.audience.mine === 'admin'}
        <!-- 1. People -->
        <section class="pick people">
            <h4>People</h4>
            {#if admin}
                {#if props.faces.length || m.picked.some((t) => t.kind === 'handle')}
                    <div class="faces" role="group" aria-label="people">
                        {#each props.faces as f (f.person)}
                            {@const k = `p:${f.person}`}
                            <button class="face" class:on={m.isPicked(k)} class:has={m.has(k)} aria-pressed={m.isPicked(k)} disabled={m.has(k)} title={m.has(k) ? `${f.label} has this page` : f.label} onclick={() => m.toggle({ kind: 'person', person: f.person, label: f.label })}>
                                <span class="avatar" class:online={f.online}>{initialOf(f.label)}</span>
                                <span class="cap">{f.label}</span>
                            </button>
                        {/each}
                        {#each m.picked.filter((t) => t.kind === 'handle') as t (m.keyOf(t))}
                            <button class="face on" aria-pressed="true" onclick={() => m.toggle(t)}>
                                <span class="avatar">{initialOf(t.kind === 'handle' ? t.handle : '')}</span>
                                <span class="cap">@{t.kind === 'handle' ? t.handle : ''}</span>
                            </button>
                        {/each}
                    </div>
                {/if}
                {#if props.places.length}
                    <div class="places" role="group" aria-label="circles">
                        {#each props.places as p (p.kind + p.group)}
                            {@const k = `g:${p.group || `new:${p.kind}`}`}
                            <div class="placewrap">
                                <button class="place" class:on={m.isPicked(k)} class:has={m.has(`g:${p.group}`)} aria-pressed={m.isPicked(k)} disabled={!!p.group && m.has(`g:${p.group}`)} onclick={() => m.tapPlace(p)}>
                                    <UiIcon name={PLACE_ICON[p.kind]} size={16} />
                                    <span class="cap">{p.label}</span>
                                    <span class="n">{p.n === 0 && p.kind !== 'community' ? 'add people' : p.n === 1 ? '1 person' : `${p.n} people`}</span>
                                </button>
                                {#if p.kind !== 'community'}
                                    <button class="place-edit" aria-label="who is in {p.label}" title="who is in {p.label}" onclick={() => (m.editKey = { kind: p.kind, group: p.group })}><UiIcon name="edit" size={13} /></button>
                                {/if}
                            </div>
                        {/each}
                    </div>
                {/if}
                <div class="row addrow">
                    <input class="handle" bind:value={m.handle} placeholder="Add @handle" aria-label="add a person by handle" autocapitalize="off" autocomplete="off" spellcheck="false" maxlength="48" onkeydown={(e) => e.key === 'Enter' && m.addHandle()} />
                    <div class="roles" role="radiogroup" aria-label="what they can do">
                        <button class="seg" class:on={m.role === 'read'} role="radio" aria-checked={m.role === 'read'} onclick={() => (m.role = 'read')}>Can view</button>
                        <button class="seg" class:on={m.role === 'write'} role="radio" aria-checked={m.role === 'write'} onclick={() => (m.role = 'write')}>Can edit</button>
                    </div>
                </div>
                <button class="go wide send" disabled={(!m.picked.length && !m.handle.trim()) || m.busy} onclick={() => void m.send()}>{m.busy ? 'Sending…' : m.summary ? `Send — ${m.summary}` : 'Send'}</button>
                {#if m.err}<p class="err" role="alert">{m.err}</p>{/if}
                {#if m.done}<p class="ok" role="status">{m.done}</p>{/if}
            {:else}
                <p class="muted">{props.audience.mine ? `You ${CAN[props.audience.mine]} this page.` : 'You are reading this page.'} Only its owner adds people. A copy you make is yours to share.</p>
                <!-- r[impl app.share.copy-first] -->
                <button class="act" data-testid="share-copy-for-me" onclick={() => props.onCopyPage()}><UiIcon name="copy" /> Make a copy that is yours</button>
            {/if}

            <div class="has" role="list" aria-label="who has access">
                <h5>Who has access</h5>
                <div class="who" role="listitem">
                    <span class="avatar me">{props.audience.mine ? 'Y' : '·'}</span>
                    <span class="grow">You</span>
                    <span class="muted">{admin ? 'owner' : props.audience.mine ? CAN[props.audience.mine] : 'reading'}</span>
                </div>
                {#if props.atpSpaceBy}
                    <p class="warn">{props.atpSpaceBy === 'you' ? 'You share' : `${props.atpSpaceBy} shares`} a copy of this page's text on atproto. Members who connected an account, and the hosts of those accounts, can read it.</p>
                {/if}
                {#each props.audience.parts.filter((p) => p.kind !== 'outside') as part (part.id)}
                    <div class="who" role="listitem" data-part={part.kind}>
                        <span class="avatar"><UiIcon name={PART_ICON[part.kind]} size={14} /></span>
                        <span class="grow">{part.label}</span>
                        {#if admin && part.kind === 'person'}
                            <select aria-label="what {part.label} can do" value={part.role} onchange={(e) => props.onRole(part.id, (e.currentTarget as HTMLSelectElement).value as Role)}>
                                <option value="read">Can view</option>
                                <option value="write">Can edit</option>
                                <option value="admin">Can manage</option>
                            </select>
                        {:else}
                            <span class="muted">{CAN[part.role]}</span>
                        {/if}
                        {#if admin}
                            <button class="ghost takeback" title="new edits stop reaching them" onclick={() => void props.onTakeBack(part)}>{part.kind === 'link' ? 'Turn off' : part.kind === 'public' ? 'Make private' : 'Remove'}</button>
                        {/if}
                    </div>
                {/each}
            </div>
        </section>

        <!-- 2. Link access -->
        <!-- r[impl send.link-access] r[impl app.share.says-what] -->
        <section class="linkaccess">
            <h4>Link access</h4>
            {#if admin}
                <div class="row roles access" role="radiogroup" aria-label="who can open the page by its link">
                    <button class="seg" class:on={props.general.access === 'restricted'} role="radio" aria-checked={props.general.access === 'restricted'} disabled={m.linkBusy} onclick={() => void m.setAccess('restricted')}><UiIcon name="lock" size={14} /> Restricted</button>
                    <button class="seg" class:on={props.general.access !== 'restricted'} role="radio" aria-checked={props.general.access !== 'restricted'} disabled={m.linkBusy} onclick={() => void m.setAccess(props.general.access === 'edit' ? 'edit' : 'view')}><UiIcon name="link" size={14} /> Anyone with the link</button>
                </div>
                {#if props.general.access !== 'restricted'}
                    <div class="row roles linkroles" role="radiogroup" aria-label="what the link allows">
                        <button class="seg" class:on={props.general.access === 'view'} role="radio" aria-checked={props.general.access === 'view'} disabled={m.linkBusy} onclick={() => void m.setAccess('view')}>Can view</button>
                        <button class="seg" class:on={props.general.access === 'edit'} role="radio" aria-checked={props.general.access === 'edit'} disabled={m.linkBusy} onclick={() => void m.setAccess('edit')}>Can edit</button>
                    </div>
                {/if}
                <p class="muted line" data-testid="share-can">{linkAccessLine(props.general.access)}</p>
            {/if}
            {@render linkButtons()}
        </section>

        {#if admin}
            <!-- 3. An AI agent -->
            <section class="agentinvite">
                <h4>Share with an AI agent</h4>
                <div class="row">
                    <div class="roles" role="radiogroup" aria-label="what the agent can do">
                        <button class="seg" class:on={m.agentRole === 'read'} role="radio" aria-checked={m.agentRole === 'read'} onclick={() => m.agentRoleSet('read')}>Can view</button>
                        <button class="seg" class:on={m.agentRole === 'write'} role="radio" aria-checked={m.agentRole === 'write'} onclick={() => m.agentRoleSet('write')}>Can edit</button>
                    </div>
                    <button class="act agentinvite-go" disabled={m.agentBusy} onclick={() => void m.inviteAgent()}><UiIcon name="robot" /> {m.agentBusy ? 'Making the invite…' : m.agentText ? 'New invite' : 'Invite your agent'}</button>
                </div>
                {#if m.agentText}
                    <textarea class="agenttext" readonly rows="5" value={m.agentText} onclick={(e) => (e.currentTarget as HTMLTextAreaElement).select()}></textarea>
                    <div class="row">
                        <button class="agentinvite-copy" onclick={() => void m.agentCopy()}><UiIcon name="copy" /> Copy</button>
                        {#if m.canShare}<button class="agentinvite-share" onclick={() => void m.agentShare()}><UiIcon name="share" /> Share…</button>{/if}
                        {#if m.agentLink}<button class="ghost agentinvite-revoke" title="turn the invite off and remove the agent that used it" onclick={() => void m.revokeAgent()}>Revoke</button>{/if}
                    </div>
                    <p class="muted">Works once, for 24 hours, on this page only. The agent can {m.agentRole === 'read' ? 'view' : 'edit'} it.</p>
                {/if}
                {#if m.agentNote}<p class="ok" role="status">{m.agentNote}</p>{/if}
                <button class="linkish agentkey-go" data-testid="sendsheet-connect-agent" onclick={() => props.onKeycards()}><UiIcon name="robot" /> Agent keycards</button>
            </section>
        {/if}

        <!-- 4. Advanced: closed until opened. -->
        <details class="advanced">
            <summary>Advanced</summary>
            <div class="acts">
                {#if admin}<button class="act" data-testid="share-make-copy" onclick={() => props.onCopyPage()}><UiIcon name="copy" /> Make a copy</button>{/if}
                <button class="act" onclick={() => void m.versionLink()}><UiIcon name="link" /> Copy link to this version</button>
                <button class="act" onclick={() => void m.toProfile()}><UiIcon name="smile" /> Add to my profile</button>
                <button class="act" data-testid="share-venti-snap" onclick={() => void m.snapshot()}><UiIcon name="clock" /> Save a snapshot and copy its link</button>
                <button class="act" onclick={() => void m.showQr()}><UiIcon name="grid" /> Show a QR code</button>
                {#if m.qrUrl}<img class="qr" src={m.qrUrl} alt="QR code for this page" />{/if}
                {#if m.qrErr}<p class="err" data-testid="share-qr-error">{m.qrErr}</p>{/if}
                <button class="act" onclick={() => m.beam()}><UiIcon name="phone" /> Beam, pair or start a call</button>
                <button class="act" onclick={() => props.onAudit()}><UiIcon name="shield" /> Access details</button>
                {#if m.moreNote}<p class="ok" role="status">{m.moreNote}</p>{/if}
                {#if admin}
                    <div class="newcirclewrap">
                        {#if m.naming}
                            <div class="newcircle row">
                                <!-- svelte-ignore a11y_autofocus -->
                                <input bind:value={m.newCircle} placeholder="circle name" aria-label="new circle name" maxlength="60" autofocus onkeydown={(e) => e.key === 'Enter' && void m.circleCreate()} />
                                <button disabled={!m.newCircle.trim()} onclick={() => void m.circleCreate()}>Make</button>
                            </div>
                        {:else}
                            <button class="act place new" onclick={() => (m.naming = true)}><UiIcon name="plus" /> New circle</button>
                        {/if}
                    </div>
                    {#if m.handing}
                        <div class="release">
                            <p><b>Transfer ownership.</b> The person you pick becomes the owner. You keep edit.</p>
                            {#each props.audience.parts.filter((p) => p.kind === 'person' && p.role !== 'admin') as part (part.id)}
                                <button class="act" onclick={() => void m.handOver(part.id)}>Transfer to {part.label}</button>
                            {:else}
                                <p class="muted">Add the person first, then transfer.</p>
                            {/each}
                            <button onclick={() => (m.handing = false)}>Not now</button>
                        </div>
                    {:else}
                        <button class="act" onclick={() => (m.handing = true)}><UiIcon name="crown" /> Transfer ownership…</button>
                    {/if}
                    <label class="check" title="anyone who reaches the page's address can open it">
                        <input type="checkbox" checked={m.hasPublic} onchange={(e) => void m.publicToggle(e)} />
                        <span>Anyone can open it from its address (public)</span>
                    </label>
                    {#if m.publicAsk}
                        <div class="release" role="alert">
                            <p><b>Make this page public?</b> Anyone who reaches it can open it. You can make it private again here.</p>
                            <div class="row">
                                <button class="go" onclick={() => void m.publicYes()}>Make it public</button>
                                <button onclick={() => (m.publicAsk = false)}>Not now</button>
                            </div>
                        </div>
                    {/if}
                    <!-- r[impl share.publish.state] The published copy, and whether the page moved past it. -->
                    <div class="publish" data-state={props.published.state}>
                        {#if props.published.state === 'no'}
                            <button class="act publish-go" disabled={m.publishing} onclick={() => void m.publishGo()}><UiIcon name="globe" /> {m.publishing ? 'Publishing…' : 'Publish a copy under my name'}</button>
                            <p class="muted">Anyone can read the copy. Your later edits stay private until you publish again.</p>
                        {:else}
                            <p class="publish-line" class:behind={props.published.state === 'changed'}>{props.published.line}</p>
                            <div class="row">
                                {#if props.published.state === 'changed'}
                                    <button class="act publish-again" disabled={m.publishing} onclick={() => void m.publishGo()}><UiIcon name="globe" /> {m.publishing ? 'Publishing…' : 'Publish again'}</button>
                                {:else if props.published.state === 'live'}
                                    <button class="act publish-go" disabled={m.publishing} title="readers stop seeing each edit; they see the copy until you publish again" onclick={() => void m.publishGo()}><UiIcon name="globe" /> {m.publishing ? 'Publishing…' : 'Publish a frozen copy instead'}</button>
                                {/if}
                                {#if props.published.state !== 'live'}<button class="ghost publish-off" disabled={m.publishing} title="take the copy down; it stays on your shelf, private" onclick={() => void m.unpublishGo()}>unpublish</button>{/if}
                            </div>
                        {/if}
                        {#if m.publishErr}<p class="err" role="alert">{m.publishErr}</p>{/if}
                    </div>
                    {#if props.published.state === 'no' || props.published.state === 'live'}
                        <!-- r[impl share.listed-toggle] Listing is its own switch. -->
                        <label class="check" title="list this page under your name — never changes who can open it">
                            <input type="checkbox" checked={props.page.listed} onchange={(e) => void m.listedToggle(e)} />
                            <span>List under my name <span class="muted">(never changes who can open it)</span></span>
                        </label>
                    {/if}
                    {#if props.atpHere && props.onAtpSpace}
                        <label class="check" title="an atproto space holds this page's text for the members who linked an account; it is not end-to-end encrypted there">
                            <input type="checkbox" checked={props.page.atpSpace} onchange={(e) => void m.atpSpaceToggle(e)} />
                            <span>Share a copy with members on atproto</span>
                        </label>
                    {/if}
                    <div class="row">
                        <span class="muted" title="presenting live: readers see other people's edits late, so you can take a bad one back before anyone sees it">Readers see edits:</span>
                        <select aria-label="readers see edits" value={String(props.page.stage)} onchange={(e) => props.onStage(Number((e.currentTarget as HTMLSelectElement).value))}>
                            <option value="0">live</option>
                            <option value="5">5s late</option>
                            <option value="15">15s late</option>
                            <option value="30">30s late</option>
                        </select>
                        {#if props.page.stage}<button title="undo the last 10 seconds of edits before readers see them" onclick={() => props.onRewind()}>take back 10s</button>{/if}
                    </div>
                {/if}
            </div>
        </details>
    {/if}
</div>

<style>
    .sendscrim {
        position: fixed;
        inset: 0;
        z-index: 69;
        background: color-mix(in srgb, #000 22%, transparent);
    }
    .sendsheet:focus {
        outline: none;
    }
    .sendsheet {
        --send-accent: #b0167a;
        position: fixed;
        left: 50%;
        top: 18px;
        transform: translateX(-50%);
        z-index: 70;
        box-sizing: border-box;
        width: min(460px, calc(100vw - 28px));
        max-height: min(84vh, 760px);
        overflow: auto;
        overscroll-behavior: contain;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 14px;
        box-shadow: 0 14px 40px -14px rgba(0, 0, 0, 0.4);
        padding: 12px 16px 14px;
        font: 14px/1.45 system-ui, sans-serif;
    }
    .grab {
        display: none;
    }
    header {
        display: flex;
        align-items: flex-start;
        gap: 10px;
    }
    .head {
        flex: 1;
        min-width: 0;
    }
    .pname {
        display: block;
        font-size: 16px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .aud {
        display: flex;
        gap: 7px;
        align-items: flex-start;
        margin: 4px 0 0;
        font-weight: 600;
    }
    .aud :global(svg) {
        margin-top: 2px;
    }
    .aud.ring-me {
        color: var(--text, #1c1b18);
    }
    /* Mixed with the theme's text colour so each ring reads on a light
       sheet and on a dark one. */
    .aud.ring-people,
    .aud.ring-circle {
        color: color-mix(in srgb, #2e9c5a 70%, var(--text, #1c1b18));
    }
    .aud.ring-link {
        color: color-mix(in srgb, #c98a12 70%, var(--text, #1c1b18));
    }
    .aud.ring-public {
        color: color-mix(in srgb, #d0483c 70%, var(--text, #1c1b18));
    }
    section {
        margin-top: 12px;
        padding-top: 10px;
        border-top: 1px solid color-mix(in srgb, currentColor 12%, transparent);
    }
    h4 {
        margin: 0 0 8px;
        font-size: 12px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        opacity: 0.7;
    }
    p {
        margin: 6px 0;
    }
    .muted {
        opacity: 0.65;
    }
    .err {
        color: #a0342c;
    }
    .warn {
        color: #8a5a00;
    }
    .ok {
        color: color-mix(in srgb, #2e9c5a 70%, var(--text, #1c1b18));
        font-weight: 600;
    }
    .row {
        display: flex;
        gap: 6px;
        flex-wrap: wrap;
        margin-top: 8px;
        align-items: center;
    }
    .row.between {
        justify-content: space-between;
    }
    .faces {
        display: flex;
        gap: 4px;
        overflow-x: auto;
        padding-bottom: 2px;
        scrollbar-width: thin;
    }
    .face {
        flex: none;
        display: grid;
        justify-items: center;
        gap: 3px;
        width: 68px;
        padding: 6px 2px;
        border: 1px solid transparent;
        background: transparent;
        border-radius: 12px;
    }
    .face.on,
    .place.on {
        border-color: var(--send-accent);
        background: color-mix(in srgb, var(--send-accent) 10%, transparent);
    }
    .face.has,
    .place.has {
        opacity: 0.45;
    }
    .avatar {
        display: grid;
        place-items: center;
        width: 36px;
        height: 36px;
        border-radius: 50%;
        background: color-mix(in srgb, currentColor 12%, transparent);
        font-weight: 700;
        flex: none;
    }
    .who .avatar {
        width: 28px;
        height: 28px;
        font-size: 12px;
    }
    .avatar.online {
        box-shadow: 0 0 0 2px #2e9c5a;
    }
    .avatar.me {
        background: color-mix(in srgb, var(--send-accent) 22%, transparent);
    }
    .cap {
        max-width: 100%;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-size: 12px;
    }
    .places {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(96px, 1fr));
        gap: 6px;
        margin-top: 8px;
    }
    .placewrap {
        position: relative;
    }
    .place {
        display: grid;
        justify-items: center;
        gap: 2px;
        width: 100%;
        padding: 9px 4px 7px;
        border-radius: 12px;
    }
    .place .n {
        font-size: 11px;
        opacity: 0.6;
    }
    .place.new {
        border-style: dashed;
        opacity: 0.8;
    }
    .place-edit {
        position: absolute;
        top: 3px;
        right: 3px;
        min-height: 0;
        width: 24px;
        height: 24px;
        padding: 0;
        display: grid;
        place-items: center;
        border-radius: 50%;
        opacity: 0.7;
    }
    .newcircle {
        display: grid;
        gap: 4px;
    }
    .roles {
        display: flex;
        align-items: stretch;
        gap: 0;
    }
    .seg {
        flex: 1;
        border-radius: 0;
    }
    .seg:first-child {
        border-radius: 8px 0 0 8px;
    }
    .seg:last-child {
        border-radius: 0 8px 8px 0;
        border-left: 0;
    }
    .seg.on {
        background: color-mix(in srgb, var(--send-accent) 14%, transparent);
        border-color: var(--send-accent);
        font-weight: 700;
    }
    .seg.on:last-child {
        border-left: 1px solid var(--send-accent);
        margin-left: -1px;
    }
    .who {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 4px 0;
    }
    .grow {
        flex: 1;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .publish {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }
    .publish p {
        margin: 0;
    }
    .publish-line.behind {
        font-weight: 600;
    }
    .publish .row {
        margin-top: 0;
    }
    .publish .row .act {
        flex: 1;
        width: auto;
    }
    .release {
        margin-top: 8px;
        padding: 8px 10px;
        border-radius: 10px;
        background: color-mix(in srgb, #8a5a00 9%, transparent);
        border: 1px solid color-mix(in srgb, #8a5a00 30%, transparent);
    }
    .acts {
        display: grid;
        gap: 6px;
    }
    .act {
        display: flex;
        align-items: center;
        gap: 8px;
        width: 100%;
        text-align: left;
    }
    .agentinvite .row {
        margin-top: 0;
    }
    .agentinvite .act {
        flex: 1;
        width: auto;
    }
    .agenttext {
        box-sizing: border-box;
        width: 100%;
        margin-top: 5px;
        font: 10px/1.35 ui-monospace, monospace;
        color: var(--text, #1c1b18);
        background: color-mix(in srgb, currentColor 4%, transparent);
        border: 1px solid color-mix(in srgb, currentColor 18%, transparent);
        border-radius: 7px;
        padding: 6px;
    }
    .advanced summary {
        cursor: pointer;
        padding: 6px 0;
        opacity: 0.75;
    }
    .advanced {
        margin-top: 12px;
        padding-top: 6px;
        border-top: 1px solid color-mix(in srgb, currentColor 12%, transparent);
    }
    h5 {
        margin: 12px 0 4px;
        font-size: 12px;
        font-weight: 600;
        opacity: 0.7;
    }
    .addrow .handle {
        flex: 1 1 140px;
    }
    .linkurl {
        width: 100%;
        margin-top: 6px;
        font-size: 12px;
    }
    .line {
        margin: 6px 0 0;
    }
    .qr {
        display: block;
        width: 180px;
        height: 180px;
        margin: 4px auto;
        image-rendering: pixelated;
    }
    button.linkish {
        border: 0;
        background: transparent;
        padding: 4px 0;
        margin-top: 6px;
        text-decoration: underline;
        display: inline-flex;
        gap: 6px;
        align-items: center;
    }
    .dot {
        display: inline-block;
        width: 8px;
        height: 8px;
        margin-right: 6px;
        border-radius: 50%;
        background: var(--send-accent);
        animation: sendpulse 1.2s ease-in-out infinite;
    }
    @keyframes sendpulse {
        50% {
            opacity: 0.3;
        }
    }
    @media (prefers-reduced-motion: reduce) {
        .dot {
            animation: none;
        }
    }
    .check {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 4px 0;
    }
    button {
        font: inherit;
        color: inherit;
        background: var(--panel, #fff);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 8px;
        padding: 6px 11px;
        cursor: pointer;
        min-height: 34px;
    }
    button.go {
        background: var(--send-accent);
        border-color: var(--send-accent);
        color: #fff;
        font-weight: 700;
    }
    button.wide {
        width: 100%;
        margin-top: 10px;
        min-height: 44px;
        white-space: normal;
    }
    button.ghost {
        opacity: 0.75;
        min-height: 30px;
        padding: 3px 9px;
    }
    button.x {
        border: 0;
        background: transparent;
        min-width: 34px;
        font-size: 16px;
    }
    button:disabled {
        opacity: 0.45;
        cursor: default;
    }
    button:focus-visible,
    input:focus-visible,
    select:focus-visible,
    summary:focus-visible {
        outline: 2px solid var(--focus, #2b4f9e);
        outline-offset: 2px;
    }
    input,
    select {
        font: inherit;
        min-width: 0;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 8px;
        padding: 6px 8px;
        background: transparent;
        color: inherit;
        min-height: 34px;
        box-sizing: border-box;
    }
    input:not([type='checkbox']) {
        flex: 1;
    }
    input[type='checkbox'] {
        min-height: 0;
        width: 18px;
        height: 18px;
    }
    /* The phone: a bottom sheet a thumb reaches, with 44px targets. */
    @media (max-width: 640px), (pointer: coarse) and (max-width: 1024px) {
        .sendscrim {
            background: color-mix(in srgb, #000 40%, transparent);
        }
        .sendsheet {
            left: 0;
            right: 0;
            top: auto;
            bottom: 0;
            transform: none;
            width: auto;
            max-height: 88dvh;
            border-radius: 18px 18px 0 0;
            border-bottom: 0;
            padding: 6px 16px calc(14px + env(safe-area-inset-bottom));
            font-size: 16px;
        }
        .grab {
            display: block;
            width: 40px;
            height: 4px;
            margin: 2px auto 8px;
            border-radius: 2px;
            background: color-mix(in srgb, currentColor 25%, transparent);
        }
        button,
        input:not([type='checkbox']),
        select {
            min-height: 44px;
        }
        button.ghost {
            min-height: 44px;
            padding: 6px 12px;
        }
        button.x {
            min-width: 44px;
        }
        .place-edit {
            top: -6px;
            right: -6px;
            width: 44px;
            height: 44px;
            border: 0;
            background: transparent;
        }
        input[type='checkbox'] {
            width: 22px;
            height: 22px;
        }
        .check {
            min-height: 44px;
        }
        .advanced summary {
            display: flex;
            align-items: center;
            min-height: 44px;
        }
        .face {
            width: 72px;
        }
        .avatar {
            width: 44px;
            height: 44px;
        }
        .who .avatar {
            width: 32px;
            height: 32px;
        }
        /* 16px keeps iOS from zooming the page when a field takes focus. */
        input,
        select {
            font-size: 16px;
        }
    }
</style>
