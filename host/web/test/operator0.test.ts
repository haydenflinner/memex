// node --test test/operator0.test.ts
// Deterministic unit tests for Operator `0` presence, 4-mode routing
// (`live_direct`, `live_group`, `muted`, `offline`), deep-link URL parsing
// (`#/dial/0`, `#/dial-0`, `#dial=0`, `vannevar://dial/0`, web fallback),
// voicemail capture & encrypted inbox formatting, and owner toggle persistence.

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
    OPERATOR_NUMBER,
    OPERATOR_PERSON,
    OPERATOR_HANDLE,
    DEFAULT_OPERATOR_GREETING,
    defaultOperatorState,
    describeOperatorPresence,
    routeOperatorDial,
    setOperatorMode,
    toggleOperatorMute,
    selectOperatorGroupRoom,
    updateOperatorRoomMeta,
    updateOperatorGreeting,
    updateOperatorBridge,
    recordMissedCall,
    enqueueVoicemail,
    markVoicemailListened,
    deleteVoicemail,
    unreadVoicemailCount,
    shouldSuppressIncomingRing,
    serializeOperatorState,
    deserializeOperatorState,
    mergeOperatorState,
    parseDialRoute,
    buildDialDeepLink,
    formatDuration,
    formatVoicemailInboxNote,
    normalizeWaveform,
    isSafeAudioDataUrl,
    canonicalizeExtension,
    isReservedExtension,
    describeDirectoryPresence,
    normalizeDirectoryEntry,
    normalizeLiveVoicemail,
    classifyDirectoryBacklog,
    isReservedLookup,
    directoryEntryFromRecord,
    directoryRecordValue,
    voicemailNoteOf,
    voicemailFromNote,
    suggestAvailableExtensions,
    extOfDialObjId,
    dialExtObjId,
    dialExtChannel,
    DIAL_DIR_CHANNEL,
} from '../src/operator0.gen.ts';
import { parsePlan, routeFor, canonicalizeDialNumber, isReservedDialNumber } from '../src/dialroute.gen.ts';

test('public/dial.json routes 0 directly to Operator 0 while keeping 392 and 666 intact', () => {
    const raw = JSON.parse(readFileSync(new URL('../public/dial.json', import.meta.url), 'utf8'));
    const plan = parsePlan(raw);
    const r0 = routeFor(plan, '0');
    assert.ok(r0, 'route 0 should exist in public/dial.json');
    assert.equal(r0.name, 'Operator 0');
    assert.equal(r0.handle, OPERATOR_HANDLE);
    assert.equal(r0.person, OPERATOR_PERSON);
    assert.equal(routeFor(plan, '392')?.person, OPERATOR_PERSON);
    assert.equal(routeFor(plan, '666')?.person, OPERATOR_PERSON);
});

test('routing mode 1: live_direct rings the Operator phone & app with optional PSTN bridge', () => {
    const base = defaultOperatorState();
    assert.equal(base.config.mode, 'live_direct');
    assert.equal(shouldSuppressIncomingRing(base.config), false);

    const summary = describeOperatorPresence(base);
    assert.equal(summary.pillLabel, '● Live · Direct');
    assert.equal(summary.tone, 'live');
    assert.equal(summary.canConnectLive, true);
    assert.equal(summary.offersVoicemail, false);

    const decision = routeOperatorDial(base, { name: 'Ada' }, 1000);
    assert.equal(decision.action, 'ring_direct');
    assert.equal(decision.suppressRing, false);
    assert.equal(decision.ringPhone, true);
    assert.equal(decision.usePstnBridge, false);
    assert.equal(decision.targetNumber, OPERATOR_NUMBER);
    assert.equal(decision.targetPerson, OPERATOR_PERSON);

    const bridged = updateOperatorBridge(base, true, true, 1200);
    const d2 = routeOperatorDial(bridged, { name: 'Ada' }, 1300);
    assert.equal(d2.usePstnBridge, true);
});

test('routing mode 2: live_group drops caller directly into active open group voice room', () => {
    let state = defaultOperatorState();
    state = selectOperatorGroupRoom(state, 'room:lina-jam', true, 2000);
    assert.equal(state.config.mode, 'live_group');
    assert.equal(shouldSuppressIncomingRing(state.config), false);

    state = updateOperatorRoomMeta(state, 'Lina & Live Canvas Jam', 'Building Operator 0 live', 6, 2100);
    const summary = describeOperatorPresence(state);
    assert.equal(summary.pillLabel, '● Live · Group Call (6 online)');
    assert.equal(summary.tone, 'group');
    assert.equal(summary.canConnectLive, true);
    assert.ok(summary.subLabel.includes('Building Operator 0 live'));

    const decision = routeOperatorDial(state, { name: 'Grace', id: 'caller-1' }, 2200);
    assert.equal(decision.action, 'join_group');
    assert.equal(decision.suppressRing, false);
    assert.equal(decision.ringPhone, false);
    assert.ok(decision.room);
    assert.equal(decision.room.roster, 'room:lina-jam');
    assert.equal(decision.room.participants, 6);
    assert.equal(decision.room.topic, 'Building Operator 0 live');
});

test('routing mode 3: muted silently suppresses rings, logs missed caller, and offers voicemail', () => {
    let state = setOperatorMode(defaultOperatorState(), 'live_group', 1000);
    state = toggleOperatorMute(state, 2000);
    assert.equal(state.config.mode, 'muted');
    assert.equal(shouldSuppressIncomingRing(state.config), true);

    const summary = describeOperatorPresence(state);
    assert.equal(summary.pillLabel, '◐ Quiet · Rings Muted');
    assert.equal(summary.tone, 'muted');
    assert.equal(summary.canConnectLive, false);
    assert.equal(summary.offersVoicemail, true);

    const decision = routeOperatorDial(state, { name: 'Linus', id: 'p-linus' }, 2500);
    assert.equal(decision.action, 'silent_voicemail');
    assert.equal(decision.suppressRing, true);
    assert.equal(decision.ringPhone, false);
    assert.ok(decision.missedCall);
    assert.equal(decision.missedCall.callerName, 'Linus');
    assert.equal(decision.missedCall.mode, 'muted');

    // Unmuting restores the previous live mode (live_group)
    const unmuted = toggleOperatorMute(state, 3000);
    assert.equal(unmuted.config.mode, 'live_group');
    assert.equal(shouldSuppressIncomingRing(unmuted.config), false);
});

test('routing mode 4: offline shows Twitch-style Offline state and routes straight to voicemail', () => {
    let state = setOperatorMode(defaultOperatorState(), 'offline', 4000);
    state = updateOperatorGreeting(
        state,
        'Out walking the dog — drop a voice note and I will reply tonight!',
        'data:audio/webm;base64,GkXfo59ChoEBQveBAULygQRC84EIQoKEd2VibQ==',
        4100,
    );

    assert.equal(state.config.mode, 'offline');
    assert.equal(shouldSuppressIncomingRing(state.config), true);

    const summary = describeOperatorPresence(state);
    assert.equal(summary.pillLabel, '○ Offline · Voicemail');
    assert.equal(summary.tone, 'offline');
    assert.equal(summary.dotLive, false);
    assert.equal(summary.offersVoicemail, true);

    const decision = routeOperatorDial(state, { name: 'Vannevar' }, 4200);
    assert.equal(decision.action, 'voicemail');
    assert.equal(decision.suppressRing, true);
    assert.equal(decision.greetingText, 'Out walking the dog — drop a voice note and I will reply tonight!');
    assert.equal(decision.greetingAudio, 'data:audio/webm;base64,GkXfo59ChoEBQveBAULygQRC84EIQoKEd2VibQ==');

    // Unsafe non-audio URL is rejected and clearing audio removes it
    const bad = updateOperatorGreeting(state, 'Keep safe', 'javascript:alert(1)', 4300);
    assert.equal(bad.config.greetingAudio, 'data:audio/webm;base64,GkXfo59ChoEBQveBAULygQRC84EIQoKEd2VibQ==');
    const cleared = updateOperatorGreeting(state, 'Text only greeting', null, 4400);
    assert.equal(cleared.config.greetingAudio, undefined);
});

test('deep-link parser handles #/dial/0, #/dial-0, #dial=0, vannevar://dial/0, and query flags', () => {
    const r1 = parseDialRoute('#/dial/0');
    assert.equal(r1.matched, true);
    assert.equal(r1.number, '0');
    assert.equal(r1.isOperatorZero, true);
    assert.equal(r1.isNativeDeepLink, false);
    assert.equal(r1.ownerPreview, false);

    const r2 = parseDialRoute('#/dial-0?owner=1&mode=offline');
    assert.equal(r2.matched, true);
    assert.equal(r2.number, '0');
    assert.equal(r2.isOperatorZero, true);
    assert.equal(r2.ownerPreview, true);
    assert.equal(r2.modeOverride, 'offline');

    const r3 = parseDialRoute('vannevar://dial/0?mode=live_group');
    assert.equal(r3.matched, true);
    assert.equal(r3.number, '0');
    assert.equal(r3.isOperatorZero, true);
    assert.equal(r3.isNativeDeepLink, true);
    assert.equal(r3.modeOverride, 'live_group');

    const r4 = parseDialRoute('https://app.vannevar.tech/?owner=1#/dial/0');
    assert.equal(r4.matched, true);
    assert.equal(r4.number, '0');
    assert.equal(r4.isOperatorZero, true);
    assert.equal(r4.ownerPreview, true);

    const r5 = parseDialRoute('#dial=0');
    assert.equal(r5.matched, true);
    assert.equal(r5.isOperatorZero, true);

    const r6 = parseDialRoute('https://app.vannevar.tech/#/dial/666');
    assert.equal(r6.matched, true);
    assert.equal(r6.number, '666');
    assert.equal(r6.isOperatorZero, false);

    const rMiss = parseDialRoute('https://app.vannevar.tech/#/welcome');
    assert.equal(rMiss.matched, false);

    const built = buildDialDeepLink('0', 'https://app.vannevar.tech', 'vannevar');
    assert.equal(built.nativeUri, 'vannevar://dial/0');
    assert.equal(built.webUrl, 'https://app.vannevar.tech/#/dial/0');
    assert.equal(built.hashRoute, '#/dial/0');
});

test('voicemail capture, waveform normalization, queue operations, and encrypted inbox formatting', () => {
    let state = setOperatorMode(defaultOperatorState(), 'muted', 5000);
    state = recordMissedCall(state, 'Alan', 'p-alan', 'muted', 5050);
    assert.equal(state.missedCalls.length, 1);
    assert.equal(state.missedCalls[0].leftVoicemail, false);

    // Empty voicemail (no audio & no text) is ignored
    const unchanged = enqueueVoicemail(state, { callerName: 'Empty' }, 5100);
    assert.equal(unchanged.voicemails.length, 0);

    // Audio + text voicemail with waveform normalization
    const sampleAudio = 'data:audio/webm;codecs=opus;base64,T2dnUwACAAAAAAAAAAA=';
    assert.equal(isSafeAudioDataUrl(sampleAudio), true);
    assert.equal(isSafeAudioDataUrl('https://evil.example/a.mp3'), false);

    state = enqueueVoicemail(
        state,
        {
            id: 'vm-alan-1',
            callerName: 'Alan',
            callerId: 'p-alan',
            durationSec: 17.4,
            mimeType: 'audio/webm;codecs=opus',
            audioDataUrl: sampleAudio,
            waveform: [0.1, 0.9, 0.4, 1.5, -0.2],
            textNote: 'Curious about trying Memex with our lab!',
            modeAtCall: 'muted',
            deliveredToInbox: true,
        },
        Date.UTC(2026, 11, 9, 18, 30),
    );
    assert.equal(state.voicemails.length, 1);
    assert.equal(unreadVoicemailCount(state), 1);
    assert.equal(state.missedCalls[0].leftVoicemail, true);
    assert.equal(state.voicemails[0].waveform.length, 24);
    assert.ok(state.voicemails[0].waveform.every((v) => v >= 0.08 && v <= 1));

    const inboxBody = formatVoicemailInboxNote(state.voicemails[0]);
    assert.ok(inboxBody.includes('Operator 0 voicemail from Alan'));
    assert.ok(inboxBody.includes('Voice note (0:17)'));
    assert.ok(inboxBody.includes('Curious about trying Memex with our lab!'));
    assert.equal(formatDuration(75), '1:15');
    assert.equal(normalizeWaveform([], 16).length, 16);

    // Text-only fallback voicemail works without microphone
    state = enqueueVoicemail(
        state,
        {
            id: 'vm-text-2',
            callerName: 'Katherine',
            textNote: 'Ping me when Office Hours starts.',
            modeAtCall: 'offline',
        },
        Date.UTC(2026, 11, 9, 18, 35),
    );
    assert.equal(state.voicemails.length, 2);
    assert.equal(unreadVoicemailCount(state), 2);
    assert.equal(state.voicemails[0].id, 'vm-text-2');
    assert.equal(state.voicemails[0].audioDataUrl, undefined);

    // Mark listened & delete
    state = markVoicemailListened(state, 'vm-alan-1', true);
    assert.equal(unreadVoicemailCount(state), 1);
    state = deleteVoicemail(state, 'vm-text-2');
    assert.equal(state.voicemails.length, 1);
    assert.equal(unreadVoicemailCount(state), 0);
});

test('owner toggle persistence round-trip and multi-device LWW + voicemail union merge', () => {
    let phone = defaultOperatorState();
    phone = setOperatorMode(phone, 'offline', 10000);
    phone = updateOperatorGreeting(phone, 'Back at 3pm EST.', undefined, 10050);
    phone = enqueueVoicemail(phone, { id: 'vm-1', callerName: 'Sam', textNote: 'Hello from phone' }, 10100);

    const raw = serializeOperatorState(phone);
    const restored = deserializeOperatorState(raw);
    assert.equal(restored.config.mode, 'offline');
    assert.equal(restored.config.greetingText, 'Back at 3pm EST.');
    assert.equal(restored.voicemails.length, 1);
    assert.equal(restored.voicemails[0].id, 'vm-1');

    // Corrupt storage falls back cleanly to defaults
    const fallback = deserializeOperatorState('{not valid json');
    assert.equal(fallback.config.mode, 'live_direct');
    assert.equal(fallback.config.greetingText, DEFAULT_OPERATOR_GREETING);

    // Desktop flips to live_group at a newer timestamp AND receives a second voicemail
    let desktop = setOperatorMode(defaultOperatorState(), 'live_group', 12000);
    desktop = enqueueVoicemail(desktop, { id: 'vm-2', callerName: 'Maya', textNote: 'Joining the jam!' }, 12100);

    const merged = mergeOperatorState(phone, desktop);
    assert.equal(merged.config.mode, 'live_group');
    assert.equal(merged.config.updatedAt, 12000);
    assert.deepEqual(
        merged.voicemails.map((v) => v.id),
        ['vm-2', 'vm-1'],
    );
});

test('claimable extension canonicalization, reserved rejection, and live directory presence', () => {
    // Reserved numbers cannot be claimed
    for (const r of ['0', '911', '112', '999', '000', '411', '00']) {
        const v = canonicalizeExtension(r);
        assert.equal(v.valid, false, `${r} must not be claimable`);
        assert.equal(v.reserved, true, `${r} must be flagged reserved`);
        assert.equal(isReservedDialNumber(r), true);
    }
    assert.equal(isReservedExtension('0'), true);
    assert.equal(isReservedExtension('42'), false);

    // Leading zeros canonicalize cleanly without colliding
    const c007 = canonicalizeExtension('007');
    assert.equal(c007.valid, true);
    assert.equal(c007.canonical, '7');
    assert.equal(canonicalizeDialNumber('007'), '7');

    // Invalid formats rejected
    assert.equal(canonicalizeExtension('').valid, false);
    assert.equal(canonicalizeExtension('1234567').valid, false);
    assert.equal(canonicalizeExtension('abc').valid, false);

    // Arbitrary extension deep links parse cleanly
    const p42 = parseDialRoute('#/dial/42');
    assert.equal(p42.matched, true);
    assert.equal(p42.number, '42');
    assert.equal(p42.isOperatorZero, false);

    const pNative = parseDialRoute('vannevar://dial/1337');
    assert.equal(pNative.matched, true);
    assert.equal(pNative.number, '1337');
    assert.equal(pNative.isNativeDeepLink, true);

    // Directory entry for 0 ALWAYS displays "the Operator"
    const opEntry = normalizeDirectoryEntry({
        ext: '0',
        display_name: 'Should Be Overridden',
        handle: 'someone',
        is_operator: true,
        mode: 'live_direct',
        group_participants: 0,
        allow_voicemail: true,
        owner_online: true,
        is_owner: false,
        updated_at: 1000,
    });
    assert.ok(opEntry);
    assert.equal(opEntry.display_name, 'the Operator');
    assert.equal(opEntry.handle, 'operator');
    assert.ok(describeDirectoryPresence(opEntry).subLabel.includes('the Operator'));

    // Live group presence reflects real participant count
    const gEntry = normalizeDirectoryEntry({
        ext: '42',
        display_name: 'Alice',
        mode: 'live_group',
        room_name: 'Design Sync',
        group_participants: 3,
        updated_at: 2000,
    });
    assert.ok(gEntry);
    assert.equal(describeDirectoryPresence(gEntry).pillLabel, '● Live · Group Call (3 online)');

    // Live voicemail metadata normalization
    const vm = normalizeLiveVoicemail({
        id: 'vm-live-1',
        ext: '42',
        caller_name: 'Bob',
        text_note: 'Ping me back',
        mime_type: 'audio/webm',
        duration_sec: 5,
        has_audio: true,
        audio_url: 'blob:http://127.0.0.1/vm-live-1',
        created_at: 3000,
    });
    assert.ok(vm);
    assert.equal(vm.audio_url, 'blob:http://127.0.0.1/vm-live-1');
    assert.equal(vm.waveform.length, 24);
});

// r[verify dial.ext.reserved] r[verify dial.ext.lookup]
// Live bug: app.vannevar.tech had no dial backend mounted, and the dialer
// said "Extension #0 is available to claim! [Claim #0]". On the keeper a
// number reads as free only when the keeper answered the tune of
// `dial:ext:<N>` and holds no live record; a reserved number never does.
test('a reserved extension never reads as unclaimed', () => {
    for (const ext of ['0', '00', '000', '911', '112', '999', '411']) {
        assert.equal(isReservedLookup(ext), true, `${ext} is reserved`);
        // the keeper answered with nothing stored: still not claimable
        assert.equal(classifyDirectoryBacklog(ext, true, 0), 'unknown');
        // no keeper answer proves nothing
        assert.equal(classifyDirectoryBacklog(ext, false, 0), 'unknown');
    }
    // the keeper's own record for 0 is an entry (the Operator)
    assert.equal(classifyDirectoryBacklog('0', true, 1), 'entry');
});

test('a user extension is claimable only when the keeper answered empty', () => {
    assert.equal(classifyDirectoryBacklog('42', true, 0), 'unclaimed');
    assert.equal(classifyDirectoryBacklog('42', true, 1), 'entry');
    // no keeper link, or the backfill timed out: keep the offline fallback
    assert.equal(classifyDirectoryBacklog('42', false, 0), 'unknown');
    assert.equal(isReservedLookup('42'), false);
});

test('a directory record round-trips through its channel-object value', () => {
    assert.equal(dialExtObjId('42'), 'dial.ext.42');
    assert.equal(dialExtChannel('42'), 'dial:ext:42');
    assert.equal(DIAL_DIR_CHANNEL, 'dial:dir');
    assert.equal(extOfDialObjId('dial.ext.42'), '42');
    assert.equal(extOfDialObjId('dial.call.42'), '');
    const owner = 'a'.repeat(64);
    const entry = normalizeDirectoryEntry({ ext: '42', display_name: 'Ada', handle: 'ada', mode: 'offline', greeting_text: 'Leave one.' });
    assert.ok(entry);
    const value = directoryRecordValue(entry, '~ada/dial-route');
    const mine = directoryEntryFromRecord('42', owner, value, owner);
    assert.ok(mine);
    assert.equal(mine.display_name, 'Ada');
    assert.equal(mine.mode, 'offline');
    assert.equal(mine.owner_person, owner);
    assert.equal(mine.route, '~ada/dial-route');
    assert.equal(mine.is_owner, true);
    const theirs = directoryEntryFromRecord('42', owner, value, 'b'.repeat(64));
    assert.equal(theirs?.is_owner, false);
    // a record whose value names another number is not this number's entry
    assert.equal(directoryEntryFromRecord('43', owner, value, owner), null);
    assert.equal(directoryEntryFromRecord('42', owner, 'not json', owner), null);
    // 0 always reads as the Operator, whatever the record says
    const op = directoryEntryFromRecord('0', owner, JSON.stringify({ ext: '0', display_name: 'Mallory' }), '');
    assert.equal(op?.display_name, 'the Operator');
});

test('a voicemail note carries a sealed recording reference and reads back', () => {
    const audio = { hash: 'c'.repeat(64), scope: 'd'.repeat(64), size: 1234, mime: 'audio/webm' };
    const note = voicemailNoteOf({ ext: '42', caller_name: 'Bob', text_note: 'Ping me back', duration_sec: 3, waveform: [0.5, 0.2], mode_at_call: 'offline' }, audio, 5000);
    assert.equal(note.t, 'dial-vm');
    assert.equal(note.audio.hash, audio.hash);
    const vm = voicemailFromNote(JSON.parse(JSON.stringify(note)), 'e'.repeat(64), 6000, 17);
    assert.ok(vm);
    assert.equal(vm.id, 'vm-17');
    assert.equal(vm.post_id, 17);
    assert.equal(vm.ext, '42');
    assert.equal(vm.caller_name, 'Bob');
    assert.equal(vm.has_audio, true);
    assert.equal(vm.audio_ref?.scope, audio.scope);
    assert.equal(vm.created_at, 5000);
    // a text-only voicemail
    const text = voicemailFromNote(voicemailNoteOf({ ext: '42', text_note: 'hi' }, null, 1), 'f'.repeat(64), 2, 3);
    assert.equal(text?.has_audio, false);
    assert.equal(text?.caller_name, 'Anonymous caller');
    // other notes and malformed recordings are not voicemail
    assert.equal(voicemailFromNote({ t: 'note', text: 'hi' }, 'x', 1, 1), null);
    const bad = voicemailFromNote({ ...note, audio: { ...audio, mime: 'text/html' } }, 'x', 1, 1);
    assert.equal(bad?.has_audio, false);
});

test('a refused claim suggests free, claimable numbers', () => {
    const sugs = suggestAvailableExtensions('42', ['43', '44'], 4);
    assert.equal(sugs.length, 4);
    for (const s of sugs) {
        assert.equal(canonicalizeExtension(s).valid, true, s);
        assert.ok(!['42', '43', '44'].includes(s), s);
    }
    assert.ok(!suggestAvailableExtensions('910', [], 12).includes('911'));
});

test('the dialer store routes lookups through the classifier and guards reserved numbers', () => {
    const src = readFileSync(new URL('../memex/operator0.svelte.lina', import.meta.url), 'utf8');
    const lookup = src.slice(src.indexOf('async fn lookupExtension'), src.indexOf('async fn checkAvailability'));
    assert.match(lookup, /classifyDirectoryBacklog\(ext, \(recs != null\), live\)/);
    assert.doesNotMatch(lookup, /fetch\(/, 'no HTTP dial API');
    assert.doesNotMatch(src, /\/api\/dial/, 'the dial SQLite API is gone');
    const mark = src.slice(src.indexOf('fn markExtUnclaimed'), src.indexOf('fn directoryOf'));
    assert.match(mark, /isReservedLookup\(ext\)/);
    const isUnc = src.slice(src.indexOf('fn isUnclaimed'), src.indexOf('fn isOwnerOf'));
    assert.match(isUnc, /isReservedLookup\(ext\)/);
});
