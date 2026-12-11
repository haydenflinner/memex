import test, { type TestContext } from 'node:test';
import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import type { MediaCall as Call, MediaIO } from '../src/call';

const hooks = registerHooks({
    resolve(specifier, context, next) {
        if (specifier === './voice') {
            return { url: 'data:text/javascript,export class Voice {}', shortCircuit: true };
        }
        return next(specifier, context);
    },
});
const { MediaCall }: { MediaCall: typeof Call } = await import('../src/call.ts').finally(() => hooks.deregister());

function deferred<T>() {
    let resolve!: (value: T) => void;
    const promise = new Promise<T>((settle) => (resolve = settle));
    return { promise, resolve };
}

function localAudio() {
    const track = { enabled: true, readyState: 'live', stop() { this.readyState = 'ended'; } };
    const stream = {
        getTracks: () => [track],
        getAudioTracks: () => [track],
        getVideoTracks: () => [],
    } as unknown as MediaStream;
    return { track, stream };
}

function call(t: TestContext, getUserMedia: () => Promise<MediaStream>, onLocalStream?: MediaIO['onLocalStream']) {
    const nav = Object.getOwnPropertyDescriptor(globalThis, 'navigator')!;
    Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { mediaDevices: { getUserMedia } } });
    t.after(() => Object.defineProperty(globalThis, 'navigator', nav));
    return new MediaCall({ id: 'a', name: 'A', hue: 0 }, { send() {}, sendCtl() {}, onLocalStream });
}

test('hangup while granting permission releases the late tracks and does not publish capture', async (t) => {
    const permission = deferred<MediaStream>();
    const capture = localAudio();
    const published: (MediaStream | null)[] = [];
    const m = call(t, () => permission.promise, (stream) => published.push(stream));
    t.mock.method(m as unknown as { voiceEngine(): Promise<null> }, 'voiceEngine', async () => null);
    const starting = m.start('mic');
    await m.stop();
    permission.resolve(capture.stream);
    assert.equal(await starting, null);
    assert.equal(capture.track.readyState, 'ended');
    assert.deepEqual(published, [null]);
});

test('hangup during voice startup cannot complete an older call', async (t) => {
    const voice = deferred<{ startTx(): void }>();
    const capture = localAudio();
    const m = call(t, async () => capture.stream);
    t.mock.method(m as unknown as { voiceEngine(): typeof voice.promise }, 'voiceEngine', () => voice.promise);
    const starting = m.start('mic');
    await Promise.resolve();
    assert.equal(m.localStream, capture.stream);
    await m.stop();
    const startTx = t.mock.fn();
    voice.resolve({ startTx });
    assert.equal(await starting, null);
    assert.equal(startTx.mock.callCount(), 0);
});

test('a new track starts muted after hanging up muted, and one toggle restores it', async (t) => {
    const first = localAudio();
    const second = localAudio();
    const captures = [first.stream, second.stream];
    const enabledAtTx: boolean[] = [];
    const published: boolean[] = [];
    const m = call(t, async () => captures.shift()!, (stream) => {
        if (stream) published.push(stream.getAudioTracks()[0].enabled);
    });
    const voice = { startTx(track: MediaStreamTrack) { enabledAtTx.push(track.enabled); } };
    t.mock.method(m as unknown as { voiceEngine(): Promise<typeof voice> }, 'voiceEngine', async () => voice);
    await m.start('mic');
    m.setMic(false);
    await m.stop();
    await m.start('mic');
    assert.deepEqual(enabledAtTx, [true, false]);
    assert.deepEqual(published, [true, false]);
    m.setMic(!m.micEnabled);
    assert.equal(second.track.enabled, true);
    await m.stop();
});
