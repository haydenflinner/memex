// node test/slides.test.ts
// Verifies first-class Memex slides (`host/web/memex/slides.lina`) and inline
// enum variant dropdowns (`host/web/memex/enumdrop.lina`), including:
//   1. `.memex` slide parsing and strict speaker-notes separation on the keynote deck
//   2. Card-level slide extraction (both spatial `slide` frames and literate `.memex` cards)
//   3. View role URL parsing & building (Editor, Presentation Stage, Phone/2nd-Screen Speaker)
//   4. Stage <-> Speaker sync over BroadcastChannel AND real Loro PageHandle CRDT deltas
//   5. Inline enum declaration extraction, token detection, rewrite, and live portal round-trip

import { readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import initLite, { PageHandle } from '../../wasm/pkg-lite/literate_wasm.js';
import {
    parseLitSlides,
    extractCardSlides,
    isSpeakerNoteCard,
    stripNotesFromProse,
    extractNotesFromProse,
    parseViewRole,
    buildRoleUrl,
    parseCamMode,
    camModeToken,
    formatTalkTimer,
    slideProgressPct,
    encodeSlideSync,
    decodeSlideSync,
    mergeSlideSync,
    applySlideRemoteCmd,
    SlideSyncHub,
    SLIDE_SYNC_META_KEY,
    type SlideChannelLike,
    type SlideSyncState,
} from '../src/slides.gen.ts';
import {
    extractEnumDefs,
    findEnumTokens,
    enumTokenAt,
    replaceEnumVariant,
    enumPortalRoundTrip,
} from '../src/enumdrop.gen.ts';

const here = dirname(fileURLToPath(import.meta.url));
const webDir = join(here, '..');

await initLite({ module_or_path: readFileSync(join(webDir, '../wasm/pkg-lite/literate_wasm_bg.wasm')) });

let passed = 0;
let failed = 0;
const check = (name: string, ok: boolean, detail = '') => {
    if (ok) {
        passed++;
    } else {
        failed++;
        console.error(`FAIL ${name}${detail ? ` — ${detail}` : ''}`);
    }
};

// Helper: in-memory BroadcastChannel bus linking two tabs (Stage + Speaker)
function makeBusPair(): [SlideChannelLike, SlideChannelLike] {
    let a: SlideChannelLike;
    let b: SlideChannelLike;
    a = {
        onmessage: null,
        postMessage(data: unknown) {
            b.onmessage?.({ data });
        },
        close() {
            a.onmessage = null;
        },
    };
    b = {
        onmessage: null,
        postMessage(data: unknown) {
            a.onmessage?.({ data });
        },
        close() {
            b.onmessage = null;
        },
    };
    return [a, b];
}

// ---------------------------------------------------------------------------
// 1. Keynote `.memex` Slide Parsing & Speaker-Notes Separation
// ---------------------------------------------------------------------------
{
    const keynoteSrc = readFileSync(join(webDir, 'lessons/medium-is-the-message.memex'), 'utf8');
    const slides = parseLitSlides(keynoteSrc);

    check('keynote deck parses into exactly 7 slides', slides.length === 7, `got ${slides.length}`);
    check('slide 1 title parsed cleanly', slides[0]?.title === 'The Medium Is the Message', slides[0]?.title);
    check('slide 7 title parsed cleanly', slides[6]?.title.includes('Open the Slide Engine Live'), slides[6]?.title);
    check('every keynote slide has non-empty private speaker notes', slides.every((s) => s.notes.length > 40));
    check('speaker notes are stripped from stage body on every slide', slides.every((s) => !s.body.includes('```notes') && !s.body.includes('Hold up your phone')));
    check('slide 7 flags live portal and CamMode::Pres hint', slides[6]?.hasPortal === true && slides[6]?.camModeHint === 'pres');
    check('slide 7 code block contains CamMode::Pres', slides[6]?.codeBlocks.some((c) => c.includes('CamMode::Pres')) === true);

    const proseWithNotes = 'Visible stage prose.\n\n```notes\nPrivate cue for phone only.\n```\n\nMore stage prose.';
    check('stripNotesFromProse removes ```notes fence', stripNotesFromProse(proseWithNotes) === 'Visible stage prose.\n\n\nMore stage prose.' || (!stripNotesFromProse(proseWithNotes).includes('Private cue') && stripNotesFromProse(proseWithNotes).includes('Visible stage prose.')));
    check('extractNotesFromProse recovers private note', extractNotesFromProse(proseWithNotes) === 'Private cue for phone only.');
}

// ---------------------------------------------------------------------------
// 2. Card-Level Extraction (Spatial `slide` Frames & Literate `.memex` Cards)
// ---------------------------------------------------------------------------
{
    // Spatial `slide` frames with separate `notes` card
    const spatialCards = [
        { id: 'f1', kind: 'slide', x: 0, y: 0, w: 1280, h: 720, text: '1. Opening\nnotes:\nFrame note one' },
        { id: 'c1', kind: 'prose', x: 40, y: 60, w: 600, h: 200, text: 'Hello stage!' },
        { id: 'n1', kind: 'notes', x: 40, y: 300, w: 400, h: 120, text: 'Sidecar private note' },
        { id: 'f2', kind: 'slide', x: 0, y: 800, w: 1280, h: 720, text: '2. Portal Finale' },
        { id: 'c2', kind: 'code', x: 40, y: 860, w: 600, h: 200, text: 'let cam = CamMode::World3D;' },
    ];
    const spSlides = extractCardSlides(spatialCards);
    check('spatial deck finds 2 slides', spSlides.length === 2, `got ${spSlides.length}`);
    check('spatial slide 1 hides notes card in noteCardIds', spSlides[0].noteCardIds.includes('n1') && !spSlides[0].cardIds.includes('n1'));
    check('spatial slide 1 merges frame + sidecar notes', spSlides[0].notes.includes('Frame note one') && spSlides[0].notes.includes('Sidecar private note'));
    check('spatial slide 2 detects CamMode::World3D hint', spSlides[1].camModeHint === 'world3d' && spSlides[1].hasPortal);

    // Literate `.memex` cards (no `slide` frames)
    const litCards = [
        { id: 'p1', kind: 'prose', x: 0, y: 0, w: 680, h: 120, text: '== 1 First Beat\nStage text here.' },
        { id: 'pn1', kind: 'notes', x: 0, y: 140, w: 680, h: 80, text: 'Whisper this on phone.' },
        { id: 'p2', kind: 'prose', x: 0, y: 260, w: 680, h: 120, text: '== 2 Live Code\n```notes\nInline cue\n```\nVisible line.' },
        { id: 'code2', kind: 'code', x: 0, y: 400, w: 680, h: 140, text: 'let cam = CamMode::Pres;' },
    ];
    const litSlides = extractCardSlides(litCards);
    check('literate deck partitions into 2 slides', litSlides.length === 2, `got ${litSlides.length}`);
    check('literate slide 1 separates noteCardIds from stage cardIds', litSlides[0].noteCardIds.includes('pn1') && !litSlides[0].cardIds.includes('pn1'));
    check('literate slide 2 extracts inline ```notes block and strips from body', litSlides[1].notes === 'Inline cue' && !litSlides[1].body.includes('Inline cue'));
    check('isSpeakerNoteCard recognizes notes kind and notes: prefix', isSpeakerNoteCard(litCards[1]) && isSpeakerNoteCard({ id: 'x', kind: 'prose', text: 'notes:\nhello' }) && !isSpeakerNoteCard(litCards[0]));
}

// ---------------------------------------------------------------------------
// 3. View Roles, URL Builders, Timer & Progress Helpers
// ---------------------------------------------------------------------------
{
    check('default search resolves to editor role', parseViewRole('') === 'editor');
    check('?mode=present resolves to present role', parseViewRole('?mode=present') === 'present');
    check('?mode=speaker resolves to speaker role', parseViewRole('?mode=speaker') === 'speaker');
    check('legacy ?presenter resolves to speaker role', parseViewRole('?presenter') === 'speaker');

    const base = 'https://memex.local/medium-is-the-message?foo=1';
    const speakerUrl = buildRoleUrl(base, 'speaker');
    const presentUrl = buildRoleUrl(speakerUrl, 'present');
    const editorUrl = buildRoleUrl(presentUrl, 'editor');
    check('buildRoleUrl sets ?mode=speaker preserving other params', speakerUrl.includes('foo=1') && speakerUrl.includes('mode=speaker'));
    check('buildRoleUrl switches cleanly to ?mode=present', presentUrl.includes('mode=present') && !presentUrl.includes('mode=speaker'));
    check('buildRoleUrl strips mode for editor', !editorUrl.includes('mode=') && editorUrl.includes('foo=1'));

    check('formatTalkTimer formats elapsed mm:ss', formatTalkTimer(1000, 126_000) === '2:05', formatTalkTimer(1000, 126_000));
    check('slideProgressPct calculates 1/7..7/7 cleanly', Math.abs(slideProgressPct(0, 7) - (100 / 7)) < 0.01 && slideProgressPct(6, 7) === 100);
    check('parseCamMode & camModeToken round-trip', camModeToken(parseCamMode('CamMode::World3D')) === 'CamMode::World3D' && camModeToken(parseCamMode('overview')) === 'CamMode::Overview' && camModeToken(parseCamMode('pres')) === 'CamMode::Pres');
}

// ---------------------------------------------------------------------------
// 4. Stage <-> Speaker Sync (BroadcastChannel + Real Loro CRDT PageHandle)
// ---------------------------------------------------------------------------
{
    // A. Same-browser BroadcastChannel (2nd monitor)
    const [stageChan, speakerChan] = makeBusPair();
    const stageHub = new SlideSyncHub('deck-1', 'stage-mac', stageChan, null);
    const speakerHub = new SlideSyncHub('deck-1', 'speaker-2nd', speakerChan, null);

    let speakerSeen: SlideSyncState | null = null;
    speakerHub.onState((st) => {
        speakerSeen = st;
    });
    let stageCmds: string[] = [];
    stageHub.onCommand((cmd) => {
        stageCmds.push(`${cmd.action}:${cmd.camMode ?? ''}`);
    });

    stageHub.publish({
        page: 'deck-1',
        slideIdx: 6,
        step: 0,
        camMode: 'pres',
        timerStartMs: 5000,
        active: true,
        rev: 1,
        sender: 'stage-mac',
    });
    check('BroadcastChannel delivers stage slideIdx=6 to speaker tab', speakerSeen !== null && (speakerSeen as SlideSyncState).slideIdx === 6 && (speakerSeen as SlideSyncState).camMode === 'pres');

    speakerHub.sendCommand('set_cam', undefined, 'world3d', 6200);
    speakerHub.sendCommand('next', undefined, undefined, 6500);
    check('BroadcastChannel delivers speaker remote commands to stage', stageCmds.length === 2 && stageCmds[0] === 'set_cam:world3d' && stageCmds[1] === 'next:', stageCmds.join(','));

    stageHub.close();
    speakerHub.close();

    // B. Cross-device Loro CRDT sync (Laptop Stage <-> Phone Speaker Notes)
    const laptopPage = new PageHandle();
    const phonePage = new PageHandle();
    const laptopMeta = {
        getMeta: (k: string) => laptopPage.metaGet(k),
        setMeta: (k: string, v: string) => laptopPage.metaSet(k, v),
    };
    const phoneMeta = {
        getMeta: (k: string) => phonePage.metaGet(k),
        setMeta: (k: string, v: string) => phonePage.metaSet(k, v),
    };

    const laptopHub = new SlideSyncHub('deck-keynote', 'laptop', null, laptopMeta);
    const phoneHub = new SlideSyncHub('deck-keynote', 'iphone', null, phoneMeta);

    const s1 = laptopHub.publish({
        page: 'deck-keynote',
        slideIdx: 2,
        step: 0,
        camMode: 'pres',
        timerStartMs: 10_000,
        active: true,
        rev: 1,
        sender: 'laptop',
    });

    // Replicate real Loro binary delta from laptop -> phone
    const delta1 = laptopPage.exportSince(phonePage.vvBytes());
    phonePage.importUpdate(delta1);
    const syncedOnPhone = phoneHub.syncFromMeta();
    check('Loro CRDT syncs slide_idx=2 and timer_start_ms to phone', syncedOnPhone?.slideIdx === 2 && syncedOnPhone?.timerStartMs === 10_000 && syncedOnPhone?.camMode === 'pres');

    // Phone flips CamMode::Pres -> CamMode::World3D and advances to Slide 7 (idx 6)
    const vvBeforePhoneEdit = laptopPage.vvBytes();
    const nextState = applySlideRemoteCmd(
        applySlideRemoteCmd(s1, { page: 'deck-keynote', action: 'goto', slideIdx: 6, sender: 'iphone', ts: 20_000 }, 7, 20_000),
        { page: 'deck-keynote', action: 'set_cam', camMode: 'world3d', sender: 'iphone', ts: 20_500 },
        7,
        20_500,
    );
    phoneHub.publish(nextState);

    // Replicate incremental Loro delta phone -> laptop
    const delta2 = phonePage.exportSince(vvBeforePhoneEdit);
    laptopPage.importUpdate(delta2);
    const syncedOnLaptop = laptopHub.syncFromMeta();
    check('Loro CRDT syncs phone CamMode::World3D + slideIdx=6 back to laptop stage', syncedOnLaptop?.slideIdx === 6 && syncedOnLaptop?.camMode === 'world3d' && (syncedOnLaptop?.rev ?? 0) > s1.rev);

    // Commutative merge law & codec round-trip
    const rawMeta = laptopPage.metaGet(SLIDE_SYNC_META_KEY);
    const decoded = decodeSlideSync(rawMeta);
    check('SLIDE_SYNC_META_KEY JSON codec round-trips cleanly', decoded !== null && encodeSlideSync(decoded) === rawMeta);
    const mA = mergeSlideSync(s1, syncedOnLaptop);
    const mB = mergeSlideSync(syncedOnLaptop, s1);
    check('mergeSlideSync is commutative and keeps higher rev', mA?.rev === mB?.rev && mA?.camMode === 'world3d' && mB?.camMode === 'world3d');
}

// ---------------------------------------------------------------------------
// 5. Inline Enum Variant Dropdown Picker (Extract, Detect, Rewrite, Portal Round-Trip)
// ---------------------------------------------------------------------------
{
    const moduleSrc = `
// Slide runner types
pub enum CamMode {
    Pres,
    World3D,
    Overview,
}

enum RenderStyle {
    Flat,
    Iso { tilt: float },
    Wireframe(int),
}
`;
    const cardSrc = `
// CamMode::Overview inside comment must be ignored
let note = "CamMode::Pres inside string must be ignored";
let cam = CamMode::Pres;
let style = RenderStyle::Iso;
let theme = Theme::Dark;
`;

    const defs = extractEnumDefs([moduleSrc, cardSrc], true);
    check('extractEnumDefs parses declared CamMode variants', defs.get('CamMode')?.join(',') === 'Pres,World3D,Overview');
    check('extractEnumDefs parses struct & tuple enum variants', defs.get('RenderStyle')?.join(',') === 'Flat,Iso,Wireframe', defs.get('RenderStyle')?.join(','));
    check('extractEnumDefs includes built-in Theme enum', defs.get('Theme')?.includes('Dark') === true && defs.get('Theme')?.includes('Light') === true);

    const tokens = findEnumTokens(cardSrc, defs);
    check('findEnumTokens finds exactly 3 live tokens and skips comment/string', tokens.length === 3, `got ${tokens.length}: ${tokens.map((t) => `${t.enumName}::${t.variant}`).join(', ')}`);
    check('first token is CamMode::Pres with exact span', cardSrc.slice(tokens[0].from, tokens[0].to) === 'CamMode::Pres');
    check('second token is RenderStyle::Iso', cardSrc.slice(tokens[1].from, tokens[1].to) === 'RenderStyle::Iso');
    check('third token is Theme::Dark', cardSrc.slice(tokens[2].from, tokens[2].to) === 'Theme::Dark');

    // Hit test at middle of `CamMode::Pres`
    const midPos = tokens[0].from + 4;
    const hit = enumTokenAt(cardSrc, midPos, defs);
    check('enumTokenAt locates CamMode::Pres at cursor offset', hit !== null && hit.enumName === 'CamMode' && hit.variant === 'Pres');

    // In-place replacement + invalid variant guard
    const rewritten = replaceEnumVariant(cardSrc, hit!, 'World3D');
    check('replaceEnumVariant rewrites CamMode::Pres -> CamMode::World3D cleanly', rewritten.includes('let cam = CamMode::World3D;') && !rewritten.includes('let cam = CamMode::Pres;'));
    check('replaceEnumVariant keeps comment and string literal untouched', rewritten.includes('// CamMode::Overview inside comment') && rewritten.includes('"CamMode::Pres inside string'));
    check('replaceEnumVariant ignores unknown variant names', replaceEnumVariant(cardSrc, hit!, 'DoesNotExist') === cardSrc);

    // Live slide portal round-trip: portal only has snippet, enum lives on page/module
    const portalSnippet = 'let cam = CamMode::Pres;\nrender_stage(deck, idx, cam)';
    const clickAt = portalSnippet.indexOf('CamMode::Pres') + 9;
    const rt1 = enumPortalRoundTrip(portalSnippet, [moduleSrc], clickAt, 'World3D');
    check('portal round-trip 1: CamMode::Pres -> CamMode::World3D', rt1.changed && rt1.hit?.enumName === 'CamMode' && rt1.nextSrc.startsWith('let cam = CamMode::World3D;'));

    const clickAt2 = rt1.nextSrc.indexOf('CamMode::World3D') + 2;
    const rt2 = enumPortalRoundTrip(rt1.nextSrc, [moduleSrc], clickAt2, 'Overview');
    check('portal round-trip 2: CamMode::World3D -> CamMode::Overview', rt2.changed && rt2.nextSrc.startsWith('let cam = CamMode::Overview;'));

    const rt3 = enumPortalRoundTrip(rt2.nextSrc, [moduleSrc], 0, 'Pres');
    check('portal round-trip misses safely when clicking non-enum text', !rt3.changed && rt3.hit === null && rt3.nextSrc === rt2.nextSrc);
}

console.log(`slides.test.ts: ${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
