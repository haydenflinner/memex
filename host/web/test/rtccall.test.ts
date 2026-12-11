// node test/rtccall.test.ts. The pure edges of native WebRTC calling:
// the browser's STUN server follows the same relay URL shape as the
// keeper's WebRTC transport, and foreign media-control frames cannot
// enter the JSEP path.
import test from 'node:test';
import assert from 'node:assert/strict';
import { RtcMesh, iceServersForRelay, isRtcCtl } from '../src/rtccall.ts';

// r[verify model.live]
test('STUN follows the relay host and its configured port', () => {
    assert.deepEqual(iceServersForRelay('https://app.vannevar.tech/?token=example&stun_port=3479'), [{ urls: 'stun:app.vannevar.tech:3479' }]);
    assert.deepEqual(iceServersForRelay('http://[::1]:3340/?stun_port=0'), [{ urls: 'stun:[::1]:3478' }]);
    assert.deepEqual(iceServersForRelay('http://localhost:3340'), [{ urls: 'stun:localhost:3478' }]);
    assert.deepEqual(iceServersForRelay(''), []);
    assert.deepEqual(iceServersForRelay('not a url'), []);
});

test('only native-call media control enters JSEP handling', () => {
    assert.equal(isRtcCtl({ op: 'rtc', kind: 'description' }), true);
    assert.equal(isRtcCtl({ op: 'rtc' }), true);
    assert.equal(isRtcCtl({ op: 'legacy' }), false);
    assert.equal(isRtcCtl({}), false);
    assert.equal(isRtcCtl(null), false);
});


test('capture resolving after hangup does not resurrect the camera', async (t) => {
    const original = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
    let grant: ((stream: unknown) => void) | null = null;
    const tracks = ['audio', 'video'].map((kind) => ({ kind, enabled: true, stopped: false, stop() { this.stopped = true; } }));
    const stream = {
        getTracks: () => tracks,
        getAudioTracks: () => tracks.filter((x) => x.kind === 'audio'),
        getVideoTracks: () => tracks.filter((x) => x.kind === 'video'),
    };
    Object.defineProperty(globalThis, 'navigator', {
        configurable: true,
        value: { mediaDevices: { getUserMedia: () => new Promise((resolve) => (grant = resolve)) } },
    });
    t.after(() => {
        if (original) Object.defineProperty(globalThis, 'navigator', original);
        else Reflect.deleteProperty(globalThis, 'navigator');
    });

    const mesh = new RtcMesh({ device: 'mine', person: 'me' }, 'roster', 'call', {
        sendTo: () => true,
        livePeers: () => [],
        onChange: () => {},
    });
    const starting = mesh.start();
    await mesh.stop();
    grant!(stream);
    await starting;

    assert.equal(mesh.localStream, null);
    assert.equal(mesh.phase, 'ended');
    assert.deepEqual(tracks.map((x) => x.stopped), [true, true]);
});

test('a candidate that beats its offer is applied after the answer path opens', async (t) => {
    const originalPc = Object.getOwnPropertyDescriptor(globalThis, 'RTCPeerConnection');
    const originalStream = Object.getOwnPropertyDescriptor(globalThis, 'MediaStream');
    class FakeMediaStream {
        tracks: any[];
        constructor(tracks: any[] = []) { this.tracks = tracks; }
        getTracks() { return this.tracks; }
        getAudioTracks() { return this.tracks.filter((x) => x.kind === 'audio'); }
        getVideoTracks() { return this.tracks.filter((x) => x.kind === 'video'); }
        addTrack(track: any) { if (!this.tracks.includes(track)) this.tracks.push(track); }
        removeTrack(track: any) { this.tracks = this.tracks.filter((x) => x !== track); }
    }
    class FakePeerConnection {
        static made: FakePeerConnection[] = [];
        localDescription: any = null;
        remoteDescription: any = null;
        signalingState = 'stable';
        connectionState = 'new';
        iceConnectionState = 'new';
        candidates: unknown[] = [];
        closed = false;
        constructor() { FakePeerConnection.made.push(this); }
        addTrack() {}
        async setLocalDescription(description?: any) {
            if (description?.type === 'rollback') {
                this.localDescription = null;
                this.signalingState = 'stable';
                return;
            }
            const type = this.remoteDescription?.type === 'offer' ? 'answer' : 'offer';
            this.localDescription = { type, sdp: type, toJSON: () => ({ type, sdp: type }) };
            this.signalingState = type === 'answer' ? 'stable' : 'have-local-offer';
        }
        async setRemoteDescription(description: any) {
            this.remoteDescription = description;
            this.signalingState = description.type === 'offer' ? 'have-remote-offer' : 'stable';
        }
        async addIceCandidate(candidate: unknown) { this.candidates.push(candidate); }
        async getStats() { return { forEach: () => {} }; }
        close() { this.closed = true; }
    }
    Object.defineProperty(globalThis, 'MediaStream', { configurable: true, value: FakeMediaStream });
    Object.defineProperty(globalThis, 'RTCPeerConnection', { configurable: true, value: FakePeerConnection });
    t.after(() => {
        for (const [key, original] of [['RTCPeerConnection', originalPc], ['MediaStream', originalStream]] as const) {
            if (original) Object.defineProperty(globalThis, key, original);
            else Reflect.deleteProperty(globalThis, key);
        }
    });

    const sent: Record<string, unknown>[] = [];
    const mesh = new RtcMesh({ device: 'mine', person: 'me' }, 'roster', 'call', {
        sendTo: (_device, body) => (sent.push(body), true),
        livePeers: () => [{ device: 'theirs', person: 'bob' }],
        onChange: () => {},
    });
    mesh.localStream = new FakeMediaStream([{ kind: 'audio' }, { kind: 'video' }]) as unknown as MediaStream;
    mesh.liveChanged([{ device: 'theirs', person: 'bob' }]);
    const peer = mesh.peers.get('theirs') as any;
    const pc = FakePeerConnection.made[0];
    assert.ok(peer && pc);

    mesh.ctl('theirs', { op: 'rtc', call: 'call', to: 'mine', kind: 'candidate', candidate: { candidate: 'c1' } });
    await peer.chain;
    assert.equal(pc.candidates.length, 0);
    assert.equal(peer.pendingCandidates.length, 1);

    mesh.ctl('theirs', { op: 'rtc', call: 'call', to: 'mine', kind: 'description', description: { type: 'offer', sdp: 'remote' } });
    await peer.chain;
    assert.equal(pc.remoteDescription.type, 'offer');
    assert.equal(pc.localDescription.type, 'answer');
    assert.deepEqual(pc.candidates, [{ candidate: 'c1' }]);
    assert.equal(sent.filter((x) => x.kind === 'description').length, 1);
});
