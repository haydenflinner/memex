<script lang="ts">
    // r[impl device.paperbot.object]
    import UiIcon from './UiIcon.svelte';
    import { paperbotUi } from './app/state/paperbot.svelte';
    import { PaperbotDeviceCardModel, type PaperbotDeviceCardProps } from './ui/paperbotdevicecard.gen.svelte';

    let props: PaperbotDeviceCardProps = $props();
    const m = new PaperbotDeviceCardModel(() => props);
</script>

<div class="pbdev" data-paperbot-url={m.url}>
    <div class="pbtop">
        <div class="pbicon"><UiIcon name="settings" size={20} /></div>
        <div class="pbname">
            <div class="pbtitle">paperbot companion</div>
            <div class="pbid">{m.url}</div>
        </div>
        {#if m.connected}
            <button class="pbbtn" onclick={() => m.disconnect()}>disconnect</button>
        {:else}
            <button class="pbbtn primary" onclick={(e) => void m.connect(e)}>connect</button>
        {/if}
    </div>
    <div class="pbrows">
        <span class:good={m.granted}>{m.granted ? 'granted for you on this device' : 'not granted'}</span>
        <span>{paperbotUi.access}</span>
        <span class:bad={/error|closed|invalid/.test(m.health)}>{m.health}</span>
    </div>
    {#if paperbotUi.endpoint}
        <div class="pbrows faint">
            <span>{paperbotUi.endpoint}</span>
            <span>owner {paperbotUi.owner || 'none'}</span>
            <span>lease {paperbotUi.lease}</span>
            <span>x {paperbotUi.x.toFixed(3)} v {paperbotUi.v.toFixed(2)}</span>
            <span>{paperbotUi.estop ? 'ESTOP' : 'run-enabled'}</span>
        </div>
    {/if}
</div>

<style>
    .pbdev {
        pointer-events: auto;
        margin: 8px;
        padding: 12px;
        border: 1px solid color-mix(in srgb, currentColor 22%, transparent);
        border-radius: 12px;
        background: color-mix(in srgb, currentColor 4%, transparent);
        font-family: inherit;
    }
    .pbtop { display: flex; align-items: center; gap: 10px; }
    .pbicon {
        width: 34px; height: 34px; border-radius: 50%;
        display: grid; place-items: center;
        background: #0f766e; color: white; font-size: 20px;
    }
    .pbname { flex: 1; min-width: 0; }
    .pbtitle { font-weight: 650; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .pbid { font-size: 12px; opacity: 0.68; font-family: ui-monospace, monospace; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .pbbtn {
        border: 1px solid color-mix(in srgb, currentColor 30%, transparent);
        background: transparent; color: inherit; border-radius: 999px;
        padding: 6px 11px; cursor: pointer;
    }
    .pbbtn.primary { background: #0f766e; border-color: #0f766e; color: white; }
    .pbrows { display: flex; flex-wrap: wrap; gap: 8px 14px; margin-top: 9px; font-size: 12px; }
    .pbrows span { opacity: 0.82; }
    .pbrows .good { color: #237a42; opacity: 1; }
    .pbrows .bad { color: #a33c32; opacity: 1; }
    .pbrows.faint { opacity: 0.75; font-family: ui-monospace, monospace; font-size: 11px; }
</style>
