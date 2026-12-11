// Proof resources across the real wire: a hidden proof card written on
// one client reaches a second client through relay + keeper as ordinary
// CRDT content, and only the second client's browser verifies it. The
// keeper relays bytes; it is never asked whether the proof is valid.
//
//     LITERATE_E2E_SHELL=1 node e2e/proofsync_try.js
import { startNet, livePair } from './livenet.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') =>
    results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const js = JSON.stringify;

try {
    await livePair(net, A, B, 'proof-sync-room', {
        prep: (d) =>
            d.eval(`(async () => {
                const m = await __lit.mod('proofdemo');
                const id = __lit.doc.addCard(40, 240, 760, 'proof', m.PROOF_DEMO_MM);
                __lit.doc.setCardHidden(id, true);
                const bytes = new TextEncoder().encode(m.PROOF_DEMO_MM);
                const digest = await crypto.subtle.digest('SHA-256', bytes);
                const sha256 = [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
                __lit.doc.setCardProp(id, 'proof.format', 'nina-proof/1');
                __lit.doc.setCardProp(id, 'proof.artifact-format', 'metamath-mm');
                __lit.doc.setCardProp(id, 'proof.claim', m.PROOF_DEMO_CLAIM);
                __lit.doc.setCardProp(id, 'proof.theorem', m.PROOF_DEMO_THEOREM);
                __lit.doc.setCardProp(id, 'proof.sha256', sha256);
                __lit.doc.dirty();
                __lit.syncCards();
                return { id, sha256 };
            })()`, true),
    });

    await B.waitFor(`__lit.cards.some((c) => c.kind === 'proof' && c.hidden)`, {
        timeout: 60000,
        label: 'hidden proof card reached B',
    });
    const resource = await B.eval(`(() => {
        const c = __lit.cards.find((c) => c.kind === 'proof');
        return c ? {
            hidden: !!c.hidden,
            internal: !!c.internal,
            bytes: c.text.length,
            props: JSON.parse(JSON.stringify(c.props ?? {})),
            dom: !!document.querySelector('.card[data-card-id="' + c.id + '"]'),
        } : null;
    })()`);
    ok('hidden proof card syncs as page data', !!resource?.hidden && !resource?.internal, js(resource));
    ok(
        'manifest properties survive the wire',
        resource?.props?.['proof.format'] === 'nina-proof/1' &&
            resource?.props?.['proof.artifact-format'] === 'metamath-mm' &&
            resource?.props?.['proof.claim'] === 'demo.identity' &&
            resource?.props?.['proof.theorem'] === 'id1' &&
            /^[0-9a-f]{64}$/.test(resource?.props?.['proof.sha256'] ?? ''),
        js(resource?.props),
    );
    ok('the synced artifact stays off the sheet', resource?.dom === false, js(resource));

    const status = await B.settle(`window.__lit.proofs.status`, 'verified', { timeout: 15000 });
    ok('the reader client verifies the synced proof', status === 'verified', `status ${status}`);
    const claim = await B.eval(`JSON.parse(JSON.stringify(window.__lit.proofs.claims[0] ?? null))`);
    ok('the verdict names the synced claim and theorem', claim?.claim === 'demo.identity' && claim?.theorem === 'id1' && claim?.ok === true, js(claim));
} catch (e) {
    ok('run', false, String(e?.stack ?? e).slice(0, 500));
}

for (const r of results) console.log(r);
const fails = results.filter((r) => r.startsWith('FAIL')).length;
console.log(`proofsync: ${results.length - fails} passed, ${fails} failed`);
await net.stop();
process.exit(fails ? 1 : 0);
