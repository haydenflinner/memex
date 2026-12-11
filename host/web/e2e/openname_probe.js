// Probe: after visiting another page, does openPage('front desk')
// reopen the shared page B joined by ticket, or mint a namesake?
// Prints B's doc id before and after — same id = same page.
//
//     node e2e/openname_probe.js
//
import { startNet, livePair } from './livenet.js';

const net = await startNet();
const [A, B] = await net.browsers(2);
try {
    await livePair(net, A, B, 'front desk');
    const before = await B.eval(`JSON.stringify({ id: __lit.doc.id, name: __lit.doc.name() })`, true);
    console.log('B on desk:', before);
    // Leave to another page, then ask for 'front desk' by name.
    await B.eval(`__lit.openPage('agent-page')`, true);
    await B.waitFor(`__lit.doc.name() === 'agent-page'`, { timeout: 20000, label: 'on agent-page' });
    const list = await B.eval(`JSON.stringify(__lit.pages)`, true);
    console.log('B page list:', list);
    await B.eval(`__lit.openPage('front desk')`, true);
    await B.waitFor(`__lit.doc.name() === 'front desk'`, { timeout: 20000, label: 'back by name' });
    const after = await B.eval(`JSON.stringify({ id: __lit.doc.id, name: __lit.doc.name(), cards: __lit.cards.length })`, true);
    console.log('B by name:', after);
    const same = JSON.parse(before).id === JSON.parse(after).id;
    console.log(same ? 'SAME DOC — name open found the shared page' : 'DIFFERENT DOC — a namesake was minted');
} finally {
    await net.stop();
    process.exit(0);
}
