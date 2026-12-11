<script lang="ts">
    import { accountDeleteReady, finishAccountDelete } from './app/account';
    import { accountConfirmMatches, ACCOUNT_PHRASE } from './deleteplan';
    import { AccountDataModel } from './ui/accountdata.gen.svelte';

    const m = new AccountDataModel();
</script>

<h4>Your data</h4>
<div class="line">
    <span>Everything you hold, in one file: pages, files, shelf and settings</span>
    <button class="ghost" disabled={!!m.busy} onclick={() => void m.exportAll()}>{m.busy === 'export' ? 'exporting…' : 'export everything'}</button>
</div>
<div class="line">
    <span>Delete your account on this host and this device</span>
    <button class="ghost danger" disabled={!!m.busy} onclick={() => void m.openDelete()}>delete my account</button>
</div>
{#if m.open && !m.done}
    <div class="box">
        <p><b>Export first.</b> Deleting can't be undone. <button class="link" disabled={!!m.busy} onclick={() => void m.exportAll()}>Export everything</button></p>
        <p>Deleting your account removes, on the host and on this device:</p>
        <ul>
            <li>every page that only you manage, with its history, its names and its files,</li>
            <li>your handle, your published names, your files and your waiting notes,</li>
            <li>your account itself: no device, and not your keycard, can use it again.</li>
        </ul>
        <p>You leave the pages that other people also manage. They stay for them.</p>
        <p>What stays, and why:</p>
        <ul>
            <li>Your edits inside other people's pages. Their pages are made of everyone's signed edits, and removing yours would break their copies.</li>
            <li>Your person record (its device keys and device names), when other people's pages name you. Those pages check your edits against it. It accepts no changes after the delete.</li>
            <li>Copies already on other people's devices. A delete can't reach them.</li>
            <li>Jacks you sent or received, because other balances depend on them.</li>
            <li>Your other devices keep their own copy until you clear them.</li>
        </ul>
        {#if accountDeleteReady()}
            <p class="muted">{accountDeleteReady()}</p>
        {:else}
            <label>
                Type <code>{ACCOUNT_PHRASE}</code>{#if m.handle} or <code>@{m.handle}</code>{/if} to confirm
                <input bind:value={m.typed} autocomplete="off" spellcheck="false" aria-label="confirm account delete" />
            </label>
            <button class="ghost danger" disabled={!!m.busy || !accountConfirmMatches(m.typed, m.handle)} onclick={() => void m.del()}>
                {m.busy === 'delete' ? 'deleting…' : 'delete my account'}
            </button>
        {/if}
    </div>
{/if}
{#if m.done}
    <div class="box">
        {#each m.done.split('\n\n') as para (para)}<p>{para}</p>{/each}
        <button class="ghost danger" onclick={() => void finishAccountDelete()}>erase this device and start over</button>
    </div>
{/if}
{#if m.note}<p class="muted small">{m.note}</p>{/if}

<style>
    /* The social panel's look; its styles are scoped to it. */
    h4 {
        margin: 12px 12px 4px;
        font-size: 11.5px;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        opacity: 0.65;
    }
    p {
        margin: 6px 0;
    }
    .muted {
        opacity: 0.6;
    }
    .small {
        font-size: 12px;
        margin: 6px 12px;
    }
    .line {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 8px;
        padding: 3px 12px;
    }
    .box {
        margin: 6px 12px;
        padding: 8px 10px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        font-size: 12.5px;
    }
    ul {
        margin: 4px 0;
        padding-left: 18px;
    }
    label {
        display: block;
        margin: 8px 0 6px;
    }
    input {
        display: block;
        width: 100%;
        box-sizing: border-box;
        margin-top: 4px;
        font: inherit;
        padding: 5px 7px;
        border: 1px solid var(--border, #d8d2c4);
        border-radius: 6px;
        background: var(--panel, #fff);
        color: inherit;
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
        opacity: 0.75;
    }
    button.link {
        border: none;
        background: none;
        padding: 0;
        min-height: 0;
        text-decoration: underline;
        opacity: 1;
    }
    button.danger {
        color: #b3261e;
        border-color: #e3b6b2;
    }
    button:disabled {
        opacity: 0.45;
        cursor: default;
    }
</style>
