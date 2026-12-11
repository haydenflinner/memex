// Suite: voxelroyale replication — two persons, one page, no game socket.
// A writes a block through the voxel card; the write is an `op|` line in
// the page's text. B receives it through the ordinary document/live-link
// path, parses it into the same override set, and remeshes the chunk.
// Presence is separate and ephemeral: each tab also sees the other's
// first-person avatar pose.
//
//     node e2e/voxel_net_try.js
import { startNet, livePair } from './livenet.js';
import { writeFileSync } from 'node:fs';

const net = await startNet();
const [A, B] = await net.browsers(2);
const results = [];
const ok = (name, cond, detail = '') => results.push(`${cond ? 'ok' : 'FAIL'} ${name}${cond ? '' : ` — ${detail}`}`);
const voxelText = `voxelroyale v1\nseed 7331\nepoch0 ${Math.floor(Date.now() / 1000)}\nroundsecs 60\n--\n`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

try {
    await livePair(net, A, B, 'voxel-net-proof', {
        prep: async (d) => {
            await d.eval(`__lit.doc.addCard(48, 140, 1100, 'voxel', ${JSON.stringify(voxelText)}); __lit.doc.dirty(); __lit.syncCards()`, true);
        },
    });
    for (const [label, d] of [['A', A], ['B', B]]) {
        await d.waitFor(`(__lit.voxelApi?.length ?? 0) > 0 && !!document.querySelector('.voxelgame canvas')`, { timeout: 60000, label: `${label} voxel live` });
        ok(`${label} mounts the same voxel card`, true);
    }
    await sleep(1200);
    const a0 = await A.eval(`__lit.voxelApi[0].state()`, true);
    const b0 = await B.eval(`__lit.voxelApi[0].state()`, true);
    ok('both browsers mesh the same island', a0.chunks >= 24 && b0.chunks >= 24 && a0.opCount === b0.opCount, JSON.stringify({ a: [a0.chunks, a0.opCount], b: [b0.chunks, b0.opCount] }));

    // Pick a chest-height location near spawn that is air in the base
    // island. A writes brick. The api is the deterministic harness entry;
    // the write path under test is the document splice/replication itself.
    const target = await A.eval(`(() => {
        const api = __lit.voxelApi[0];
        for (let y = 12; y < 24; y++) if (api.blockAt(32, y, 29) === 0) return { x: 32, y, z: 29 };
        return { x: 32, y: 12, z: 29 };
    })()`, true);
    const wrote = await A.eval(`__lit.voxelApi[0].setBlock(${target.x}, ${target.y}, ${target.z}, 7, true)`, true);
    ok('A writes a brick block', wrote === true, JSON.stringify(target));

    await B.waitFor(`(() => { const c = __lit.cards.find((c) => c.kind === 'voxel'); return !!c?.text?.includes('|set|${target.x}|${target.y}|${target.z}|7'); })()`, {
        timeout: 60000,
        label: 'B receives the op line in page data',
    });
    ok('the block write replicated as document text', true);
    await B.waitFor(`__lit.voxelApi[0].state().opCount > 0 && __lit.voxelApi[0].blockAt(${target.x}, ${target.y}, ${target.z}) === 7`, {
        timeout: 30000,
        label: 'B applies the replicated voxel op',
    });
    ok('B parses the op into the same voxel world', true);
    const b1 = await B.eval(`__lit.voxelApi[0].state()`, true);
    ok('B remeshes after replication', b1.triangles > 0 && b1.opCount > 0, JSON.stringify({ triangles: b1.triangles, ops: b1.opCount }));

    // Metabolism is page data too. A eats one deterministic fruit unit;
    // B must first see the causal EAT line as text, then derive the same
    // operation count. Hunger itself remains fast presence/local state.
    const ate = await A.eval(`__lit.voxelApi[0].eat()`, true);
    ok('A eats food as a document-backed op', ate === true);
    await B.waitFor(`(() => { const c = __lit.cards.find((c) => c.kind === 'voxel'); return !!c?.text?.includes('|eat|8|34'); })()`, {
        timeout: 60000,
        label: 'B receives the EAT op in page data',
    });
    ok('the EAT op replicated as document text', true);
    await B.waitFor(`__lit.voxelApi[0].state().lifeOps.eat >= 1`, { timeout: 30000, label: 'B parses the replicated EAT op' });
    ok('B observes the metabolism op in its derived world state', true);

    // Ephemeral split: fast pose is presence, not document noise. Wait for
    // each client to publish, then count remote avatars in the other scene.
    await A.eval(`__lit.voxelApi[0].tp(34, 10, 32); __lit.voxelApi[0].look(0.4, -0.1)`, true);
    await B.eval(`__lit.voxelApi[0].tp(28, 10, 32); __lit.voxelApi[0].look(-0.4, -0.1)`, true);
    await sleep(1200);
    const ap = await A.eval(`__lit.voxelApi[0].state().peers`, true);
    const bp = await B.eval(`__lit.voxelApi[0].state().peers`, true);
    ok('each browser sees the other as a first-person presence avatar', ap >= 1 && bp >= 1, JSON.stringify({ a: ap, b: bp }));
    const remoteB = await B.eval(`__lit.voxelApi[0].state().remotePoses[0]?.pose ?? []`, true);
    ok('presence carries live hunger/death embodiment separately from document ops', remoteB.length >= 13 && remoteB[10] > 0, JSON.stringify(remoteB));

    const sa = await A.send('Page.captureScreenshot', { format: 'png' });
    const sb = await B.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync('/tmp/voxel-net-a.png', Buffer.from(sa.data, 'base64'));
    writeFileSync('/tmp/voxel-net-b.png', Buffer.from(sb.data, 'base64'));
    results.push('ok screenshots /tmp/voxel-net-a.png /tmp/voxel-net-b.png');
} catch (e) {
    results.push(`FAIL threw — ${e?.stack ?? e}`);
} finally {
    console.log(results.join('\n'));
    await net.stop().catch(() => {});
}
process.exit(results.every((r) => r.startsWith('ok')) ? 0 : 1);
