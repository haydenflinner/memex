<script lang="ts">
    import { onMount } from 'svelte';
    import { APP_NAME } from './brand.ts';
    import { AppDownloadToastModel } from './ui/appdownloadtoast.gen.svelte';

    const m = new AppDownloadToastModel();
    onMount(() => m.mount());
</script>

{#if m.offer}
    <aside class="apktoast" data-testid="android-download-toast" role="status" aria-live="polite">
        <div class="apktext">
            <b>{APP_NAME} for Android</b>
            <small>Voice capture, offline pages &amp; calls · <a class="apkhelp" href={m.guide}>How to install</a></small>
        </div>
        <a class="apkget" href={m.apk} download onclick={() => m.close()}>Download APK</a>
        <button class="apkx" type="button" aria-label="Dismiss Android app suggestion" onclick={() => m.close()}>✕</button>
    </aside>
{/if}

<style>
    .apktoast {
        position: fixed;
        left: 50%;
        bottom: calc(env(safe-area-inset-bottom, 0px) + 14px);
        transform: translateX(-50%);
        z-index: 100001;
        display: flex;
        align-items: center;
        gap: 10px;
        width: min(430px, calc(100vw - 24px));
        box-sizing: border-box;
        padding: 10px 10px 10px 14px;
        border: 1px solid var(--border2, #d8d2c4);
        border-top: 3px solid var(--accent, #b0167a);
        border-radius: 12px;
        background: var(--panel, #fffdf8);
        color: var(--text, #1c1b18);
        box-shadow: 0 12px 32px -16px rgba(0, 0, 0, 0.45);
        font: 13px/1.35 ui-sans-serif, system-ui, sans-serif;
    }
    .apktext {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
        margin-right: auto;
    }
    .apktext small {
        color: var(--dim, #6d6a62);
    }
    .apkhelp {
        color: var(--accent, #b0167a);
        text-decoration: underline;
        text-underline-offset: 2px;
        white-space: nowrap;
    }
    .apkget {
        flex: none;
        min-height: 44px;
        display: inline-flex;
        align-items: center;
        border-radius: 8px;
        padding: 0 12px;
        background: var(--accent-fill, #b0167a);
        color: #fff;
        font-weight: 700;
        text-decoration: none;
    }
    .apkx {
        flex: none;
        width: 40px;
        height: 40px;
        border: 0;
        border-radius: 8px;
        background: transparent;
        color: inherit;
        opacity: 0.58;
        cursor: pointer;
    }
    .apkx:hover {
        opacity: 1;
        background: color-mix(in srgb, currentColor 8%, transparent);
    }
    .apkget:focus-visible,
    .apkx:focus-visible {
        outline: 3px solid var(--accent, #b0167a);
        outline-offset: 2px;
    }
</style>
