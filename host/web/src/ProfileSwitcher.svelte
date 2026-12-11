<script lang="ts">
    import { DEFAULT_PROFILE_ID, profileColor } from './profiles';
    import { ProfileSwitcherModel, type ProfileSwitcherProps } from './ui/profileswitcher.gen.svelte';

    let props: ProfileSwitcherProps = $props();
    const m = new ProfileSwitcherModel(() => props);
</script>

<svelte:window onkeydown={(e) => m.onKey(e)} />

<div class="scrim" onclick={() => props.onClose()} role="presentation"></div>
<section class="profpanel" role="dialog" aria-label="Switch profile" data-testid="profile-switcher">
    <header>
        <h3>Profiles</h3>
        <button class="x" title="close" onclick={() => props.onClose()}>✕</button>
    </header>
    <p class="muted intro">Switch users in this browser without incognito. Each profile keeps its own identity, keycard, pages, and host session.</p>

    <ul class="list" data-testid="profile-list">
        {#each m.profiles as p (p.id)}
            {@const isCurrent = p.id === m.currentId}
            <li class="row" class:current={isCurrent} data-testid="profile-row" data-profile={p.id}>
                {#if m.editingId === p.id}
                    <input
                        class="edit"
                        bind:value={m.editLabel}
                        maxlength="48"
                        aria-label="Profile name"
                        onkeydown={(e) => {
                            if (e.key === 'Enter') m.commitEdit();
                            else if (e.key === 'Escape') {
                                e.stopPropagation();
                                m.editingId = null;
                            }
                        }}
                    />
                    <button class="act" onclick={() => m.commitEdit()}>save</button>
                {:else}
                    <button
                        class="pick"
                        disabled={isCurrent || !!m.busy}
                        title={isCurrent ? 'active profile' : `switch to ${p.label}`}
                        onclick={() => m.pick(p.id)}
                    >
                        <span class="dot" style:background={profileColor(p.person ?? p.id)}></span>
                        <span class="meta">
                            <span class="lbl">
                                <b>{p.label}</b>
                                {#if isCurrent}<em class="badge">active</em>{/if}
                            </span>
                            <span class="sub">{m.subtitle(p)}</span>
                        </span>
                    </button>
                    <span class="actions">
                        <button class="icon" title="open in a new tab" aria-label="open {p.label} in a new tab" onclick={() => m.openTab(p.id)}>↗</button>
                        <button class="icon" title="rename profile" aria-label="rename {p.label}" onclick={() => m.startEdit(p)}>✎</button>
                        {#if p.id !== DEFAULT_PROFILE_ID}
                            <button
                                class="icon danger"
                                disabled={!!m.busy}
                                title="remove profile from this browser"
                                aria-label="remove {p.label}"
                                onclick={() => void m.remove(p)}
                            >✕</button>
                        {/if}
                    </span>
                {/if}
            </li>
        {/each}
    </ul>

    <div class="add">
        <input
            bind:value={m.newLabel}
            placeholder="New profile name (e.g. Personal 392)…"
            maxlength="48"
            aria-label="New profile name"
            data-testid="profile-new-input"
            onkeydown={(e) => e.key === 'Enter' && m.add(false)}
        />
        <button class="go" disabled={!!m.busy} onclick={() => m.add(false)} data-testid="profile-create">create & switch</button>
        <button class="act" disabled={!!m.busy} title="create and open in a new tab" onclick={() => m.add(true)} data-testid="profile-create-tab">↗ tab</button>
    </div>
</section>

<style>
    .scrim {
        position: fixed;
        inset: 0;
        background: rgba(0, 0, 0, 0.22);
        z-index: 60;
    }
    .profpanel {
        position: fixed;
        top: 48px;
        right: 16px;
        width: min(370px, calc(100vw - 24px));
        max-height: calc(100vh - 72px);
        overflow: auto;
        background: var(--panel, #fff);
        color: var(--text, #1c1917);
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 10px;
        box-shadow: 0 12px 36px rgba(0, 0, 0, 0.18);
        padding: 12px;
        z-index: 61;
        font-size: 13px;
    }
    header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: 4px;
    }
    h3 {
        margin: 0;
        font-size: 14px;
        font-weight: 650;
    }
    .x {
        border: none;
        background: none;
        color: inherit;
        opacity: 0.6;
        cursor: pointer;
        font-size: 14px;
        padding: 2px 6px;
        border-radius: 4px;
    }
    .x:hover {
        opacity: 1;
        background: rgba(128, 128, 128, 0.14);
    }
    .muted {
        opacity: 0.65;
    }
    .intro {
        margin: 0 0 10px;
        font-size: 12px;
        line-height: 1.4;
    }
    .list {
        list-style: none;
        margin: 0 0 10px;
        padding: 0;
        display: flex;
        flex-direction: column;
        gap: 6px;
    }
    .row {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 4px 6px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 8px;
    }
    .row.current {
        border-color: var(--accent, #3b6ea5);
        background: color-mix(in srgb, var(--accent, #3b6ea5) 8%, transparent);
    }
    .pick {
        flex: 1;
        min-width: 0;
        display: flex;
        align-items: center;
        gap: 8px;
        border: none;
        background: none;
        color: inherit;
        text-align: left;
        padding: 3px 2px;
        cursor: pointer;
        font: inherit;
    }
    .pick:disabled {
        cursor: default;
    }
    .pick:not(:disabled):hover b {
        text-decoration: underline;
    }
    .dot {
        width: 10px;
        height: 10px;
        border-radius: 50%;
        flex-shrink: 0;
    }
    .meta {
        display: flex;
        flex-direction: column;
        min-width: 0;
    }
    .lbl {
        display: flex;
        align-items: center;
        gap: 6px;
        min-width: 0;
    }
    .lbl b {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .badge {
        font-style: normal;
        font-size: 10.5px;
        padding: 1px 5px;
        border-radius: 999px;
        background: var(--accent, #3b6ea5);
        color: #fff;
        flex-shrink: 0;
    }
    .sub {
        font-size: 11.5px;
        opacity: 0.65;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .actions {
        display: flex;
        gap: 2px;
        flex-shrink: 0;
    }
    .icon {
        border: 1px solid transparent;
        background: none;
        color: inherit;
        opacity: 0.65;
        cursor: pointer;
        border-radius: 5px;
        padding: 3px 6px;
        font-size: 12px;
    }
    .icon:hover {
        opacity: 1;
        border-color: var(--border, #d8d2c4);
    }
    .icon.danger:hover {
        color: #b3261e;
        border-color: #e3b6b2;
    }
    .edit {
        flex: 1;
        min-width: 0;
        font: inherit;
        padding: 4px 6px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 5px;
        background: var(--panel, #fff);
        color: inherit;
    }
    .add {
        display: flex;
        gap: 6px;
        padding-top: 8px;
        border-top: 1px solid var(--border, #d8d2c4);
    }
    .add input {
        flex: 1;
        min-width: 0;
        font: inherit;
        font-size: 12.5px;
        padding: 5px 7px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        background: var(--panel, #fff);
        color: inherit;
    }
    .act,
    .go {
        font: inherit;
        font-size: 12px;
        padding: 5px 8px;
        border-radius: 6px;
        border: 1px solid var(--border, #d8d2c4);
        background: var(--panel, #fff);
        color: inherit;
        cursor: pointer;
        white-space: nowrap;
    }
    .go {
        background: var(--accent, #3b6ea5);
        border-color: var(--accent, #3b6ea5);
        color: #fff;
    }
    .go:disabled,
    .act:disabled {
        opacity: 0.5;
        cursor: default;
    }
</style>
