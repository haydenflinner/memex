import test from 'node:test';
import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';

const stub = 'data:text/javascript,' + encodeURIComponent(`
    export const app = {};
    export const vp = { paperW: 800 };
    export const net = {};
    export const CELL_W = 240;
    export const estCardHeight = () => 0;
    export const syncCards = () => {};
    export const debounceLive = () => {};
`);
const hooks = registerHooks({
    resolve(specifier, context, next) {
        // phonedesk.ts re-exports phonedesk.gen.ts, which holds the imports to stub.
        if (context.parentURL?.endsWith('/app/phonedesk.gen.ts')) {
            if (specifier === '../agentStt') return next('../agentStt.ts', context);
            return { url: stub, shortCircuit: true };
        }
        return next(specifier, context);
    },
});
const { callLogListen } = await import('../src/app/phonedesk.gen.ts').finally(() => hooks.deregister());
const { app } = await import(stub);

test('hangup flushes the existing recognizer without restarting or writing to a different page', (t) => {
    const heard: string[] = [];
    const card = { kind: 'markdown', text: '☎ call log — this device' };
    const doc = { spliceCard: (_id: string, _at: number, _del: number, text: string) => heard.push(text), dirty() {} };
    app.doc = doc;
    app.cards = [card];
    let starts = 0;
    let stops = 0;
    let deliver!: (text: string) => void;
    let end!: () => void;
    Object.defineProperty(globalThis, 'window', { configurable: true, value: {
        SpeechRecognition: class {
            onresult?: (event: unknown) => void;
            onend?: () => void;
            start() { starts++; }
            stop() {
                stops++;
                deliver = (text) => this.onresult?.({ resultIndex: 0, results: [{ isFinal: true, 0: { transcript: text } }] });
                end = () => this.onend?.();
            }
        },
    } });
    t.after(() => Reflect.deleteProperty(globalThis, 'window'));

    callLogListen(true);
    callLogListen(false);
    deliver('before hangup');
    app.doc = { ...doc };
    deliver('after navigation');
    end();
    app.doc = doc;
    deliver('after end');
    assert.equal(starts, 1);
    assert.equal(stops, 1);
    assert.deepEqual(heard.map((line) => line.slice(12).trim()), [
        'ears on — the lines below are this device’s transcription',
        'heard "before hangup"',
    ]);
});
