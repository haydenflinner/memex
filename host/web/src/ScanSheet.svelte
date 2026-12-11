<script lang="ts">
    // ScanSheet — thin Svelte 5 view over `host/web/memex/ui/scansheet.svelte.lina`.
    import { onMount } from 'svelte';
    import { scan } from './app/state/scan.svelte';
    import { localTile } from './app/peers';
    import { SCAN_LOUPE, SCAN_LOUPE_BACKING, ScanSheetModel } from './ui/scansheet.gen.svelte';

    const m = new ScanSheetModel();
    onMount(() => m.mount());
    $effect(() => m.remeasureEffect());
</script>

<svelte:window onkeydown={(e) => m.keydown(e)} />

<div class="scanveil" role="dialog" aria-modal="true" aria-label="Scan a paper page">
    <div class="scanhead">
        <div class="scantitle">
            <strong>scan paper</strong>
            <span>{scan.mode === 'live' ? 'aim at the whole sheet' : scan.mode === 'adjust' ? 'tune the corners, then use the scan' : 'rectifying…'}</span>
        </div>
        <button class="scanx" data-scan-cancel title="close the scanner" onclick={() => m.close()}>✕</button>
    </div>

    {#if scan.mode === 'live'}
        <div class="scanlive">
            {#if scan.stream}
                <!-- svelte-ignore a11y_media_has_caption -->
                <video class="scanvideo" autoplay playsinline muted bind:this={scan.video} use:localTile={scan.stream}></video>
                <div class="scanguide" aria-hidden="true">
                    <span></span><span></span><span></span><span></span>
                </div>
            {:else}
                <div class="scanwait">
                    <div>{scan.error || 'starting the camera…'}</div>
                    {#if scan.error}
                        <button class="scanbtn" data-scan-retry onclick={() => m.retake()}>try again</button>
                    {/if}
                </div>
            {/if}
        </div>
        <div class="scanfoot">
            <div class="scantarget" aria-label="scan target">
                <button class:active={scan.target === 'quick'} data-scan-target-quick disabled={m.targetDisabled} onclick={() => (scan.target = 'quick')}>quick-notes</button>
                <button
                    class:active={scan.target === 'plate'}
                    data-scan-target-plate
                    disabled={m.targetDisabled || !m.canPlate}
                    title={m.canPlate ? 'land on the open page as a plate under its ink' : 'open an editable page first'}
                    onclick={() => (scan.target = 'plate')}
                >this page as plate</button>
            </div>
            <button class="scanbtn primary scanbig" data-scan-capture disabled={!scan.stream || scan.busy} onclick={() => m.capture()}>scan</button>
        </div>
    {:else}
        <div class="scanadjust" bind:this={m.stageEl}>
            {#if scan.frameUrl && m.fit.w}
                <div class="scanframewrap" bind:this={m.frameEl} style:width={`${m.fit.w}px`} style:height={`${m.fit.h}px`}>
                    <img class="scanphoto" src={scan.frameUrl} alt="captured page" bind:this={m.photoEl} onload={() => m.photoReady()} draggable="false" />
                    <svg class="scanlines" viewBox={`0 0 ${scan.frameWidth} ${scan.frameHeight}`} preserveAspectRatio="none" aria-hidden="true">
                        <polygon points={m.polygon} />
                    </svg>
                    {#each scan.corners as c, i}
                        <button
                            class="scancorner"
                            class:active={m.activeCorner === i}
                            data-scan-corner={i}
                            aria-label={`move corner ${i + 1}`}
                            style:left={`${c.x * m.fit.scale}px`}
                            style:top={`${c.y * m.fit.scale}px`}
                            onpointerdown={(e) => m.cornerDown(e, i)}
                            onpointermove={(e) => m.cornerMove(e)}
                            onpointerup={(e) => m.cornerUp(e)}
                            onpointercancel={(e) => m.cornerUp(e)}
                        ></button>
                    {/each}
                    {#if m.activeCorner >= 0}
                        <canvas
                            class="scanloupe"
                            data-scan-loupe
                            width={SCAN_LOUPE_BACKING}
                            height={SCAN_LOUPE_BACKING}
                            style:width={`${SCAN_LOUPE}px`}
                            style:height={`${SCAN_LOUPE}px`}
                            style:left={`${m.loupeX}px`}
                            style:top={`${m.loupeY}px`}
                            bind:this={m.loupeEl}
                        ></canvas>
                    {/if}
                </div>
            {/if}
        </div>
        <div class="scannotice" data-scan-notice>{scan.error || scan.notice}</div>
        <div class="scanfoot adjust">
            <div class="scantarget" aria-label="scan target">
                <button class:active={scan.target === 'quick'} data-scan-target-quick disabled={m.targetDisabled} onclick={() => (scan.target = 'quick')}>quick-notes</button>
                <button
                    class:active={scan.target === 'plate'}
                    data-scan-target-plate
                    disabled={m.targetDisabled || !m.canPlate}
                    title={m.canPlate ? 'land on the open page as a plate under its ink' : 'open an editable page first'}
                    onclick={() => (scan.target = 'plate')}
                >this page as plate</button>
            </div>
            <div class="scanacts">
                <button class="scanbtn" data-scan-retake disabled={scan.busy} onclick={() => m.retake()}>retake</button>
                <button class="scanbtn" data-scan-redetect disabled={scan.busy} onclick={() => m.redetect()}>auto corners</button>
                <button class="scanbtn primary" data-scan-use disabled={scan.busy} onclick={() => m.confirm()}>{scan.busy ? 'working…' : 'use scan'}</button>
            </div>
        </div>
    {/if}
</div>

<style>
/* The page scanner. It is deliberately plain dark chrome: the paper and
   its corner handles are the interface, and the loupe must read outdoors. */
.scanveil {
    position: fixed;
    inset: 0;
    z-index: 80;
    display: flex;
    flex-direction: column;
    background: #111312;
    color: #f3f0e8;
    font-family: inherit;
    touch-action: none;
}
.scanhead {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px 8px;
    border-bottom: 1px solid rgb(255 255 255 / 0.12);
}
.scantitle {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 9px;
}
.scantitle strong {
    font-size: 15px;
    letter-spacing: 0.01em;
}
.scantitle span {
    color: rgb(243 240 232 / 0.68);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.scanx {
    width: 42px;
    height: 42px;
    border: 0;
    border-radius: 999px;
    background: rgb(255 255 255 / 0.09);
    color: inherit;
    font-size: 18px;
}
.scanlive {
    flex: 1 1 auto;
    min-height: 0;
    position: relative;
    display: grid;
    place-items: center;
    overflow: hidden;
    background: #050605;
}
.scanvideo {
    width: 100%;
    height: 100%;
    object-fit: contain;
    background: #000;
}
.scanwait {
    display: grid;
    justify-items: center;
    gap: 12px;
    padding: 22px;
    color: rgb(243 240 232 / 0.78);
    text-align: center;
    font-size: 14px;
}
.scanguide {
    position: absolute;
    inset: 8%;
    pointer-events: none;
}
.scanguide span {
    position: absolute;
    width: 34px;
    height: 34px;
    border: 3px solid rgb(255 255 255 / 0.54);
}
.scanguide span:nth-child(1) { left: 0; top: 0; border-right: 0; border-bottom: 0; border-radius: 8px 0 0 0; }
.scanguide span:nth-child(2) { right: 0; top: 0; border-left: 0; border-bottom: 0; border-radius: 0 8px 0 0; }
.scanguide span:nth-child(3) { right: 0; bottom: 0; border-left: 0; border-top: 0; border-radius: 0 0 8px 0; }
.scanguide span:nth-child(4) { left: 0; bottom: 0; border-right: 0; border-top: 0; border-radius: 0 0 0 8px; }
.scanfoot {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px calc(10px + env(safe-area-inset-bottom));
    border-top: 1px solid rgb(255 255 255 / 0.12);
    background: rgb(17 19 18 / 0.96);
}
.scanfoot.adjust {
    align-items: flex-end;
}
.scantarget {
    flex: 1;
    min-width: 0;
    display: flex;
    gap: 5px;
    padding: 3px;
    border-radius: 999px;
    background: rgb(255 255 255 / 0.08);
}
.scantarget button {
    flex: 1;
    min-height: 38px;
    border: 0;
    border-radius: 999px;
    padding: 6px 8px;
    background: transparent;
    color: rgb(243 240 232 / 0.72);
    font-size: 12px;
    white-space: nowrap;
}
.scantarget button.active {
    background: #e7dfcf;
    color: #191916;
    font-weight: 650;
}
.scantarget button:disabled {
    opacity: 0.36;
}
.scanbtn {
    min-height: 42px;
    border: 1px solid rgb(255 255 255 / 0.18);
    border-radius: 999px;
    padding: 8px 14px;
    background: rgb(255 255 255 / 0.09);
    color: inherit;
    font-size: 14px;
}
.scanbtn.primary {
    border-color: #e7a83e;
    background: #e7a83e;
    color: #191408;
    font-weight: 700;
}
.scanbtn.scanbig {
    min-width: 104px;
    min-height: 54px;
    font-size: 17px;
}
.scanbtn:disabled {
    opacity: 0.45;
}
.scanadjust {
    flex: 1 1 auto;
    min-height: 0;
    display: grid;
    place-items: center;
    overflow: hidden;
    padding: 8px;
    box-sizing: border-box;
}
.scanframewrap {
    position: relative;
    overflow: visible;
    background: #000;
    box-shadow: 0 10px 40px rgb(0 0 0 / 0.54);
}
.scanphoto {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: fill;
    user-select: none;
    -webkit-user-drag: none;
}
.scanlines {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
}
.scanlines polygon {
    fill: rgb(87 160 255 / 0.13);
    stroke: #63b3ff;
    stroke-width: 2.5;
    vector-effect: non-scaling-stroke;
}
.scancorner {
    position: absolute;
    width: 44px;
    height: 44px;
    padding: 0;
    transform: translate(-50%, -50%);
    border: 2px solid rgb(255 255 255 / 0.92);
    border-radius: 999px;
    background: rgb(36 116 199 / 0.62);
    box-shadow: 0 1px 8px rgb(0 0 0 / 0.55), inset 0 0 0 8px rgb(255 255 255 / 0.13);
    cursor: grab;
    touch-action: none;
    z-index: 3;
}
.scancorner.active {
    background: rgb(231 168 62 / 0.78);
    border-color: #fff;
    cursor: grabbing;
}
.scanloupe {
    position: absolute;
    z-index: 5;
    border: 3px solid #fff;
    border-radius: 50%;
    background: #111;
    box-shadow: 0 8px 26px rgb(0 0 0 / 0.68), 0 0 0 1px rgb(0 0 0 / 0.55);
    pointer-events: none;
}
.scannotice {
    flex: 0 0 auto;
    min-height: 20px;
    padding: 3px 14px;
    color: rgb(243 240 232 / 0.72);
    font-size: 12px;
    text-align: center;
}
.scanacts {
    display: flex;
    gap: 6px;
    align-items: center;
}
.scanacts .scanbtn {
    min-height: 40px;
    padding: 7px 10px;
    font-size: 12px;
    white-space: nowrap;
}
@media (max-width: 430px) {
    .scanfoot {
        gap: 6px;
        padding-left: 8px;
        padding-right: 8px;
    }
    .scantarget button {
        font-size: 11px;
        padding-left: 4px;
        padding-right: 4px;
    }
    .scanbtn.scanbig {
        min-width: 82px;
    }
    .scanfoot.adjust {
        display: grid;
        grid-template-columns: 1fr;
    }
    .scanacts {
        justify-content: stretch;
    }
    .scanacts .scanbtn {
        flex: 1;
    }
}
</style>
