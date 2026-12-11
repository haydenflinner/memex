<script lang="ts">
    import { NotaryCardModel, type NotaryCardProps } from './ui/notarycard.gen.svelte';

    let props: NotaryCardProps = $props();
    const m = new NotaryCardModel(() => props);
</script>

<div class="notarycard" data-testid="notary-card">
    <div class="nhead">
        <div>
            <b>Ohio online notary session</b>
            <span class="dim">demonstration tool shape — not a certified RON system</span>
        </div>
        <span class:bad={m.s.outcome === 'refused'} class:good={m.s.outcome === 'completed'}>{m.s.state}{#if m.s.restart_count} · restarts {m.s.restart_count}{/if}</span>
    </div>
    {#if m.status}<div class="status">{m.status}</div>{/if}
    {#if m.blockers.length && !m.closed}
        <div class="refusebox"><b>refusal is currently required:</b> {m.blockers.join(', ')}</div>
    {/if}

    <div class="cols">
        <section>
            <h4>act + parties</h4>
            <label>session <input data-testid="session-id" value={m.s.session_id} disabled={m.closed} oninput={(e) => m.set('session_id', e.currentTarget.value)} /></label>
            <label>notary name <input data-testid="notary-name" value={m.s.notary_name} disabled={m.closed} oninput={(e) => m.set('notary_name', e.currentTarget.value)} /></label>
            <label>county <input value={m.s.notary_county} disabled={m.closed} oninput={(e) => m.set('notary_county', e.currentTarget.value)} /></label>
            <label>commission expires <input value={m.s.notary_commission_expires} disabled={m.closed} oninput={(e) => m.set('notary_commission_expires', e.currentTarget.value)} /></label>
            <label>Ohio business address <input value={m.s.notary_business_address} disabled={m.closed} oninput={(e) => m.set('notary_business_address', e.currentTarget.value)} /></label>
            <label><input type="checkbox" checked={m.s.notary_in_ohio} disabled={m.closed} onchange={(e) => m.set('notary_in_ohio', e.currentTarget.checked)} /> notary physically in Ohio</label>
            <label>signer name <input data-testid="signer-name" value={m.s.principal_name} disabled={m.closed} oninput={(e) => m.set('principal_name', e.currentTarget.value)} /></label>
            <label>signer address <input value={m.s.principal_address} disabled={m.closed} oninput={(e) => m.set('principal_address', e.currentTarget.value)} /></label>
            <label>signer jurisdiction <input value={m.s.principal_jurisdiction} disabled={m.closed} oninput={(e) => m.set('principal_jurisdiction', e.currentTarget.value)} /></label>
            <label>record title <input value={m.s.record_title} disabled={m.closed} oninput={(e) => m.set('record_title', e.currentTarget.value)} /></label>
            <div class="row"><label>act fee $<input class="money" value={m.s.fee_dollars} disabled={m.closed} oninput={(e) => m.set('fee_dollars', e.currentTarget.value)} /></label><label>tech fee $<input class="money" value={m.s.technology_fee_dollars} disabled={m.closed} oninput={(e) => m.set('technology_fee_dollars', e.currentTarget.value)} /></label></div>
        </section>

        <section>
            <h4>live audio/video</h4>
            <label>call/link reference <input value={m.s.av_call_link} disabled={m.closed} oninput={(e) => m.set('av_call_link', e.currentTarget.value)} placeholder="this shared Nina page / call ticket" /></label>
            <label>recording reference <input value={m.s.av_recording_reference} disabled={m.closed} oninput={(e) => m.set('av_recording_reference', e.currentTarget.value)} /></label>
            <label><input type="checkbox" checked={m.s.av_live} disabled={m.closed || m.s.state !== 'av-check'} onchange={(e) => m.set('av_live', e.currentTarget.checked)} /> simultaneous two-way live audio/video</label>
            <label><input type="checkbox" checked={m.s.av_secure} disabled={m.closed || m.s.state !== 'av-check'} onchange={(e) => m.set('av_secure', e.currentTarget.checked)} /> transmission security verified</label>
            <label><input type="checkbox" checked={m.s.av_quality} disabled={m.closed || m.s.state !== 'av-check'} onchange={(e) => m.set('av_quality', e.currentTarget.checked)} /> clarity sufficient; no degradation</label>
            <button disabled={m.closed || m.s.state !== 'av-check'} onclick={() => m.confirmTransmissionAct()}>confirm AV + continue</button>
            <button class="danger" disabled={m.closed || m.s.state === 'intake'} onclick={() => m.breakSessionAct()}>session broke/degraded — restart</button>
        </section>
    </div>

    <section class="band">
        <h4>identity — external vendor boundary</h4>
        <div class="row">
            <label>method <select value={m.s.identity_method} disabled={m.closed || m.s.state !== 'identity'} onchange={(e) => m.set('identity_method', e.currentTarget.value)}>
                <option value="vendor">remote credential + vendor proofing</option><option value="personal-knowledge">personal knowledge</option><option value="credible-witness">credible witness oath</option>
            </select></label>
            <button disabled={m.closed || m.s.state !== 'identity'} onclick={() => m.demoPayload()}>load clearly-marked demonstration payload</button>
        </div>
        {#if m.s.identity_method === 'vendor'}
            <textarea data-testid="vendor-payload" bind:value={m.vendorDraft} placeholder="attach the reputable third-party vendor result JSON here — never KBA questions or answers"></textarea>
            {#if m.vendorCheck}<div class:bad={!m.vendorCheck.ok} class="small">{m.vendorCheck.ok ? m.vendorCheck.summary : m.vendorCheck.issues.join('; ')}</div>{/if}
            <div class="checks">
                <label><input type="checkbox" checked={m.s.vendor_reputable_attested} disabled={m.closed} onchange={(e) => m.set('vendor_reputable_attested', e.currentTarget.checked)} /> notary attests the vendor is reputable</label>
                <label><input type="checkbox" checked={m.s.credential_presented} disabled={m.closed} onchange={(e) => m.set('credential_presented', e.currentTarget.checked)} /> unexpired government photo/signature ID presented</label>
                <label><input type="checkbox" checked={m.s.credential_front_back} disabled={m.closed} onchange={(e) => m.set('credential_front_back', e.currentTarget.checked)} /> front and back captured at sufficient resolution</label>
                <label><input type="checkbox" checked={m.s.credential_visual_match} disabled={m.closed} onchange={(e) => m.set('credential_visual_match', e.currentTarget.checked)} /> credential photo visually matches the live person</label>
            </div>
            <button disabled={m.closed || m.s.state !== 'identity' || !m.vendorDraft.trim()} onclick={() => m.attachVendorAct()}>attach vendor result</button>
        {:else if m.s.identity_method === 'personal-knowledge'}
            <label><input type="checkbox" checked={m.s.personal_knowledge} disabled={m.closed} onchange={(e) => m.set('personal_knowledge', e.currentTarget.checked)} /> principal is personally known to the notary</label>
        {:else}
            <label>credible witness names <input value={m.s.credible_witness_names} disabled={m.closed} oninput={(e) => m.set('credible_witness_names', e.currentTarget.value)} /></label>
            <label><input type="checkbox" checked={m.s.credible_witness_identified} disabled={m.closed} onchange={(e) => m.set('credible_witness_identified', e.currentTarget.checked)} /> credible witness identity verified</label>
            <label><input type="checkbox" checked={m.s.credible_witness_oath} disabled={m.closed} onchange={(e) => m.set('credible_witness_oath', e.currentTarget.checked)} /> oath/affirmation of credible witness administered</label>
        {/if}
        <div class="row">
            <button data-testid="begin-session" disabled={m.closed || m.s.state !== 'intake'} onclick={() => m.beginSessionAct()}>begin identity proofing</button>
            <button data-testid="confirm-identity" disabled={m.closed || m.s.state !== 'identity'} onclick={() => m.confirmIdentityAct()}>confirm identity</button>
        </div>
        {#if m.s.vendor_summary}<div class="small good">{m.s.vendor_summary}</div>{/if}
    </section>

    <section class="band">
        <h4>document intake + identity</h4>
        <div class="small">Camera intake design: the signer turns the back camera toward the paper and pages through it. Automatic capture is preferred; guided front/back still capture is the fallback. Page-number visibility, relative order, direction, and capture hash produce confidence; low confidence goes to human review instead of silently passing.</div>
        <div class="row">
            <button disabled={m.closed} onclick={() => m.intakeDemo('ordered')}>score synthetic 1→2→3 intake</button>
            <button disabled={m.closed} onclick={() => m.intakeDemo('lone')}>score synthetic lone-page intake</button>
            <label><input type="checkbox" checked={m.s.document_intake_reviewed} disabled={m.closed} onchange={(e) => m.set('document_intake_reviewed', e.currentTarget.checked)} /> human reviewed low-confidence pages</label>
        </div>
        <div class="small">source {m.s.document_source}; intake confidence {m.s.document_intake_confidence}; presented hash {m.s.document_hash_presented ? `${m.s.document_hash_presented.slice(0, 20)}…` : 'not pinned'}</div>
        <button data-testid="hash-document" disabled={m.closed || m.s.state !== 'document-check'} onclick={() => m.confirmDocumentAct()}>hash document presented</button>
    </section>

    <section class="band">
        <h4>signatures, seal, completion</h4>
        <label>signer electronic signature mark <input data-testid="signer-signature" value={m.s.signer_signature} disabled={m.closed || (m.s.state !== 'signing' && m.s.state !== 'ready')} placeholder="/s/ signer name or ink reference" oninput={(e) => m.set('signer_signature', e.currentTarget.value)} /></label>
        <label>notary electronic signature mark <input data-testid="notary-signature" value={m.s.notary_signature} disabled={m.closed || (m.s.state !== 'signing' && m.s.state !== 'ready')} placeholder="/s/ notary name or ink reference" oninput={(e) => m.set('notary_signature', e.currentTarget.value)} /></label>
        <div class="row">
            <button disabled={m.closed || m.s.state !== 'signing' || !m.s.signer_signature} onclick={() => m.setSignatureAct('signer', m.s.signer_signature)}>attach signer signature</button>
            <button disabled={m.closed || m.s.state !== 'signing' || !m.s.notary_signature} onclick={() => m.setSignatureAct('notary', m.s.notary_signature)}>attach notary signature + seal data</button>
        </div>
        <div class="row">
            <button data-testid="complete-act" class="primary" disabled={m.closed || m.s.state !== 'ready' || m.blockers.length > 0} onclick={() => m.complete()}>complete only when every check passes</button>
            <button data-testid="refuse-act" class="danger" disabled={m.closed} onclick={() => m.refuseSessionAct()}>refuse notarization</button>
        </div>
    </section>

    <details><summary>session event evidence ({m.s.events.length})</summary>{#each m.s.events as e}<div class="small">{e.at} — {e.kind}: {e.detail}</div>{/each}</details>
</div>

<style>
.notarycard{font:13px/1.35 system-ui;color:#241f18;background:#fffaf0;padding:12px;overflow:auto;height:100%;box-sizing:border-box}.nhead{display:flex;justify-content:space-between;gap:12px;align-items:start;border-bottom:2px solid #7c6340;padding-bottom:7px}.dim{color:#766d5d;margin-left:8px;font-size:12px}.cols{display:grid;grid-template-columns:1fr 1fr;gap:10px}section{border:1px solid #d4c6aa;border-radius:7px;padding:8px;margin-top:8px;background:#fffdf7}h4{margin:0 0 6px}label{display:block;margin:4px 0}input,select,textarea{box-sizing:border-box;max-width:100%;border:1px solid #b9a77f;border-radius:4px;background:white;padding:3px 5px;font:inherit}input:not([type=checkbox]){width:100%}textarea{width:100%;min-height:86px;font:11px ui-monospace,monospace}.money{width:54px}.row{display:flex;gap:8px;align-items:center;flex-wrap:wrap}.checks{display:grid;grid-template-columns:1fr 1fr;gap:2px}button{border:1px solid #75613e;background:#f4ead5;border-radius:5px;padding:4px 8px;margin:3px 3px 3px 0}button:disabled{opacity:.45}.primary{background:#d9ecd3}.danger{background:#f2d2c8}.bad{color:#8d2118}.good{color:#286326}.status{margin-top:6px;padding:5px;background:#f1e4bd;border-radius:5px}.refusebox{margin-top:6px;padding:6px;background:#f4d7d0;border:1px solid #a94735;border-radius:5px}.small{font-size:12px;color:#594f3d}details{margin-top:8px;border-top:1px solid #d4c6aa;padding-top:5px}
</style>
