// Interactive e2e REPL: keeps Chrome + vite alive and evaluates one
// expression per stdin line through the app window, no per-probe
// restart. Lines:
//   <js expr>        Runtime.evaluate (awaitPromise on)
//   !key K           key dispatch (j, Escape, Enter, PageDown, …)
//   !type TEXT       Input.insertText
//   !click X Y       click at CSS px (and !dclick for a double)
//   !down X Y / !up X Y / !move X Y   raw mouse, for drags
//   !shot PATH       png screenshot
//   !wait EXPR       poll until truthy (15s)
//   !sleep MS
//   !quit            close chrome + vite
// console.error lines drain after every command.
import { Driver } from './drive.js';
import { serve } from './serve.js';
import { writeFileSync } from 'fs';
import { createInterface } from 'readline';

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { base: BASE, close: closeVite } = await serve();
// Same seam as live.js, e.g. LIT_CHROME_ARGS='--enable-unsafe-webgpu
// --enable-features=Vulkan --use-vulkan=swiftshader' for GPU-less boxes.
const chromeArgs = (process.env.LIT_CHROME_ARGS ?? '').split(' ').filter(Boolean);
// --show opens a headed window (like live.js). A rescue when the
// headless compositor is wedged (no BeginFrames → dead rAF/shot).
const headless = !process.argv.includes('--show');
const d = await Driver.launch({ headless, args: chromeArgs });
await d.navigate(BASE);
try {
    await d.waitFor('window.__lit && __lit.cards !== undefined', { timeout: 240000 });
} catch (e) {
    while (d.consoleErrors.length) console.log('console.error:', d.consoleErrors.shift());
    await d.close().catch(() => {});
    await closeVite();
    throw e;
}
console.log('ready — js exprs on stdin; !key !type !click !dclick !down !move !up !shot !wait !sleep !quit');
const drain = () => {
    while (d.consoleErrors.length) console.log('console.error:', d.consoleErrors.shift());
};

let done = false;
const quit = async () => {
    if (done) return;
    done = true;
    await busy; // queued commands finish first
    await d.close().catch(() => {});
    await closeVite();
    process.exit(0);
};

const rl = createInterface({ input: process.stdin });
let busy = Promise.resolve();
rl.on('line', (raw) => {
    busy = busy.then(() => run(raw.trim())).catch((e) => console.log('ERR', e.message.split('\n')[0]));
});
rl.on('close', quit);
process.on('SIGINT', quit);

async function run(line) {
    if (!line) return;
    try {
        const [cmd, ...rest] = line.split(/\s+/);
        const arg = rest.join(' ');
        const xy = () => arg.split(/\s+/).map(Number);
        if (line === '!quit') { rl.close(); return; }
        else if (cmd === '!key') await d.key(arg);
        else if (cmd === '!type') await d.type(arg);
        else if (cmd === '!click') {
            const [x, y, m] = xy();
            await d.click(x, y, { modifiers: m || 0 });
        }
        else if (cmd === '!dclick') { await d.click(...xy()); await d.click(...xy(), { clickCount: 2 }); }
        else if (cmd === '!down') await d.mouse('mousePressed', ...xy());
        else if (cmd === '!move') await d.mouse('mouseMoved', ...xy());
        else if (cmd === '!up') await d.mouse('mouseReleased', ...xy());
        else if (cmd === '!sleep') await sleep(Number(arg));
        else if (cmd === '!cdp') {
            const m = arg.match(/^(\S+)\s*(.*)$/);
            const v = await d.send(m[1], m[2] ? JSON.parse(m[2]) : {});
            console.log(JSON.stringify(v));
        }
        else if (cmd === '!wait') { await d.waitFor(arg, { timeout: 15000 }); console.log('ok'); }
        else if (cmd === '!shot') {
            const s = await d.send('Page.captureScreenshot', { format: 'png' });
            writeFileSync(arg, Buffer.from(s.data, 'base64'));
            console.log(`shot → ${arg}`);
        } else {
            const v = await d.eval(line, true);
            console.log(JSON.stringify(v));
        }
    } catch (e) {
        console.log('ERR', e.message.split('\n')[0]);
    }
    drain();
}
