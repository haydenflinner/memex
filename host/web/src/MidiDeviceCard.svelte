<script lang="ts">
    // r[impl device.midi.object]
    import { midi } from './app/state/midi.svelte';
    import { MidiDeviceCardModel, type MidiDeviceCardProps } from './ui/mididevicecard.gen.svelte';

    let props: MidiDeviceCardProps = $props();
    const m = new MidiDeviceCardModel(() => props);
</script>

<div class="mididev" data-midi-port={m.want}>
    <div class="miditop">
        <div class="midiicon">𝄞</div>
        <div class="midiname">
            <div class="midititle">{m.label}</div>
            <div class="midiid">{m.direction} · {m.shownKey || 'no port named'}</div>
        </div>
        {#if m.granted}
            <button class="midibtn" onclick={() => m.disconnect()}>disconnect</button>
        {:else}
            <button class="midibtn primary" onclick={(e) => void m.connect(e)} disabled={!m.want}>connect</button>
        {/if}
    </div>
    <div class="midirows">
        <span class:good={m.granted}>{m.granted ? 'granted for you on this device' : 'not granted'}</span>
        <span>{midi.access}{midi.error ? `: ${midi.error}` : ''}</span>
        <span class:bad={/denied|missing|error|not-granted/.test(m.health)}>{m.health}</span>
    </div>
    {#if m.port}
        <div class="midirows faint">
            <span>id {m.port.id}</span><span>{m.port.state}</span><span>{m.port.connected ? 'connected' : 'unplugged'}</span>
        </div>
    {/if}
</div>

<style>
    .mididev {
        pointer-events: auto;
        margin: 8px;
        padding: 12px;
        border: 1px solid color-mix(in srgb, currentColor 22%, transparent);
        border-radius: 12px;
        background: color-mix(in srgb, currentColor 4%, transparent);
        font-family: inherit;
    }
    .miditop { display: flex; align-items: center; gap: 10px; }
    .midiicon {
        width: 34px; height: 34px; border-radius: 50%;
        display: grid; place-items: center;
        background: #6b4f9f; color: white; font-size: 20px;
    }
    .midiname { flex: 1; min-width: 0; }
    .midititle { font-weight: 650; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .midiid { font-size: 12px; opacity: 0.68; font-family: ui-monospace, monospace; }
    .midibtn {
        border: 1px solid color-mix(in srgb, currentColor 30%, transparent);
        background: transparent; color: inherit; border-radius: 999px;
        padding: 6px 11px; cursor: pointer;
    }
    .midibtn.primary { background: #365db3; border-color: #365db3; color: white; }
    .midirows { display: flex; flex-wrap: wrap; gap: 8px 14px; margin-top: 9px; font-size: 12px; }
    .midirows span { opacity: 0.82; }
    .midirows .good { color: #237a42; opacity: 1; }
    .midirows .bad { color: #a33c32; opacity: 1; }
    .midirows.faint { opacity: 0.75; font-family: ui-monospace, monospace; font-size: 11px; }
</style>
