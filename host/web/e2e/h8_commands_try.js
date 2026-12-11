/** H8, the command registry: run a command by id (palette table, agent
 *  op), rebind a page-layer key to another command id, and run a page's
 *  own `#[command]` fn by id. */
// r[verify app.cmd.run]
// r[verify app.cmd.keys]
// r[verify app.cmd.op]
// r[verify app.cmd.registry]
import { Driver } from './drive.js';
import { serve } from './serve.js';

const { base: BASE, close: closeVite } = process.env.LITERATE_BASE
    ? { base: process.env.LITERATE_BASE, close: () => {} }
    : await serve();

let pass = 0, fail = 0;
const ok = (cond, label) => {
    if (cond) { pass++; console.log(`  ok  ${label}`); }
    else { fail++; console.log(`FAIL  ${label}`); }
};

const driver = await Driver.launch();
try {
    await driver.boot(BASE);
    await driver.waitFor(`(window.__lit.pages ?? []).length > 0`, { timeout: 120000, label: 'shelf' });
    const name = `h8-probe-${Date.now() % 100000}`;
    await driver.eval(`__lit.agentOp('goto', { page: ${JSON.stringify(name)}, create: true })`, true);
    await driver.waitFor(`__lit.doc && __lit.doc.name() === ${JSON.stringify(name)}`, { timeout: 20000, label: 'fresh page' });

    // Every command has a dotted id; the two wrong chord hints are gone.
    const list = JSON.parse(await driver.eval(`JSON.stringify(__lit.cmd.list())`));
    ok(list.length > 100 && list.every((c) => /^[a-z]+\.[a-z0-9-]+$/.test(c.id)), `${list.length} commands, all with area.verb ids`);
    ok(new Set(list.map((c) => c.id)).size === list.length, 'ids are unique');
    const back = list.find((c) => c.id === 'page.back');
    const sw = list.find((c) => c.id === 'page.switcher');
    ok(back && back.chord === '' && sw && sw.chord === '', 'page.back and page.switcher show no wrong key');

    // Run by id.
    await driver.eval(`__lit.cmd.run('tool.move')`);
    ok((await driver.eval(`__lit.tool`)) === 'move', 'cmd.run("tool.move") picks the move tool');
    await driver.eval(`__lit.cmd.run('tool.cursor')`);
    ok((await driver.eval(`__lit.tool`)) === 'cursor', 'cmd.run("tool.cursor") back to cursor');

    // The agent op runs the same table.
    const r = await driver.eval(`__lit.agentOp('command', { id: 'tool.sprite' }).then((x) => JSON.stringify(x))`, true);
    ok(JSON.parse(r).ok && (await driver.eval(`__lit.tool`)) === 'sprite', `agent op command runs tool.sprite (${r})`);
    await driver.eval(`__lit.cmd.run('tool.cursor')`);
    const bad = await driver.eval(`__lit.agentOp('command', { id: 'page.delete' }).then((x) => JSON.stringify(x), (e) => 'ERR ' + e.message)`, true);
    ok(bad.startsWith('ERR') && bad.includes('real keypress'), `a sensitive command refuses an agent (${bad})`);

    // Rebind: `q` (unbound) runs tool.move; `w` unbound does nothing.
    await driver.eval(`document.activeElement?.blur?.()`);
    await driver.eval(`__lit.cmd.bind('q', 'tool.move')`);
    await driver.key('q');
    ok(await driver.holds(`__lit.tool === 'move'`, { timeout: 3000 }), 'a key bound by the user runs its command');
    await driver.eval(`__lit.cmd.run('tool.cursor')`);
    await driver.eval(`__lit.cmd.bind('w', '')`);
    await driver.key('w');
    await new Promise((r) => setTimeout(r, 300));
    ok((await driver.eval(`__lit.tool`)) === 'cursor', 'an unbound default key does nothing');
    ok((await driver.eval(`localStorage.getItem('literate:keys')`)).includes('"q":"tool.move"'), 'bindings are stored');
    await driver.eval(`__lit.cmd.bind('w', null); __lit.cmd.bind('q', null)`);
    await driver.key('w');
    ok(await driver.holds(`__lit.tool === 'move'`, { timeout: 3000 }), 'restoring the default brings w back');
    await driver.eval(`__lit.cmd.run('tool.cursor')`);

    // A page's own command, by id.
    await driver.eval(`(() => {
        const d = __lit.doc;
        for (const c of d.cards()) d.deleteCard(c.id);
        d.addCard(48, 48, 520, 'code', '/// tidy the page\\n#[command]\\nfn tidy() { page::write(page::card("note")!.id, "note\\\\ntidied"); }');
        d.addCard(48, 360, 240, 'markdown', 'note\\nmessy');
        d.dirty(); __lit.syncCards(); __lit.kick();
    })()`);
    await driver.eval(`__lit.cmd.refresh()`, true);
    const mine = JSON.parse(await driver.eval(`JSON.stringify(__lit.cmd.list().filter((c) => c.id.startsWith('my.')))`));
    ok(mine.some((c) => c.id === 'my.tidy' && c.label.includes('tidy the page')), `the page's #[command] fn is in the table (${JSON.stringify(mine)})`);
    await driver.eval(`__lit.cmd.run('my.tidy')`);
    const t = await driver.settle(`(__lit.cards.find((c) => c.text.startsWith('note')) ?? {}).text`, (x) => x === 'note\ntidied', { timeout: 20000 });
    ok(t === 'note\ntidied', `running my.tidy rewrites the note (${JSON.stringify(t)})`);

    // A page's `#[on] fn command(id)` hears host commands first: it takes
    // `tool.sprite` (writes the note, no tool change) and passes the rest.
    // r[verify app.cmd.message]
    await driver.eval(`(() => {
        const d = __lit.doc;
        const code = d.cards().find((c) => c.kind === 'code');
        d.spliceCard(code.id, code.text.length, 0, '\\n#[on]\\nfn command(id: str) {\\n    if id == "tool.sprite" { page::write(page::card("note")!.id, "note\\\\nsprite refused"); } else { pass(); }\\n}\\n');
        d.dirty(); __lit.syncCards(); __lit.kick();
    })()`);
    await driver.eval(`__lit.cmd.refresh()`, true);
    await driver.eval(`__lit.cmd.run('tool.cursor')`);
    await driver.eval(`__lit.cmd.run('tool.sprite')`);
    const refused = await driver.settle(`(__lit.cards.find((c) => c.text.startsWith('note')) ?? {}).text`, (x) => x === 'note\nsprite refused', { timeout: 20000 });
    ok(refused === 'note\nsprite refused' && (await driver.eval(`__lit.tool`)) === 'cursor', `the page took tool.sprite (${JSON.stringify(refused)}, tool ${await driver.eval('__lit.tool')})`);
    await driver.eval(`__lit.cmd.run('tool.move')`);
    ok(await driver.holds(`__lit.tool === 'move'`, { timeout: 15000 }), 'a command the page passes still runs');

    // Safety (docs/devlog/safety-2026-11-28.md, S2 and S3): a page whose
    // handler takes every command cannot trap its reader. The ways off
    // the page skip the handler. A script cannot run a command that
    // turns on the camera or flips the remote-media setting.
    // r[verify app.cmd.message-exempt]
    // r[verify app.cmd.script-refused]
    await driver.eval(`(() => {
        const d = __lit.doc;
        const code = d.cards().find((c) => c.kind === 'code');
        d.spliceCard(code.id, 0, code.text.length, '#[on]\\nfn command(id: str) {\\n    page::write(page::card("note")!.id, f"note\\\\ntook {id}");\\n}\\n');
        d.dirty(); __lit.syncCards(); __lit.kick();
    })()`);
    await driver.eval(`__lit.cmd.refresh()`, true);
    await driver.eval(`__lit.cmd.run('tool.cursor')`);
    const took = await driver.settle(`(__lit.cards.find((c) => c.text.startsWith('note')) ?? {}).text`, (x) => x === 'note\ntook tool.cursor', { timeout: 20000 });
    ok(took === 'note\ntook tool.cursor', `the greedy handler takes a plain command (${JSON.stringify(took)})`);
    await driver.eval(`__lit.cmd.run('page.switcher')`);
    ok(await driver.holds(`!!document.querySelector('.pagemenu')`, { timeout: 5000 }), 'page.switcher still opens the pages under a greedy handler');
    await driver.eval(`document.querySelector('.scrim')?.click()`);
    const media = await driver.eval(`__lit.cmd.run('media.block-remote', false)`);
    ok(media === 'refused', `a script cannot flip the remote-media setting (${media})`);
    const cam = await driver.eval(`__lit.cmd.run('media.video-card', false)`);
    ok(cam === 'refused', `a script cannot start the camera (${cam})`);
    await new Promise((r) => setTimeout(r, 1500));
    const note = await driver.eval(`(__lit.cards.find((c) => c.text.startsWith('note')) ?? {}).text`);
    ok(!/page\.switcher|media\./.test(note), `the handler heard neither (${JSON.stringify(note)})`);
} catch (e) {
    fail++;
    console.log(`FAIL  ${e?.stack ?? e}`);
} finally {
    await driver.close();
    closeVite();
}
console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
