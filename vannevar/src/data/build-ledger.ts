// Git-grounded week-by-week build log and forward roadmap for Lina and the Vannevar Memex.
// Counts and commit hashes are extracted directly from `git log --no-merges` (Sep 17 to Dec 9, 2026)
// and the Lina language submodule, translated into public Vannevar Memex and Lina terminology.

export type LedgerStatus = 'shipped' | 'verified' | 'in-progress' | 'planned';

export type Subsystem =
  | 'Rust Core'
  | 'Lina'
  | 'Memex Editor'
  | 'Sync & Crypto'
  | 'Graphics & Paint'
  | 'Docs & Agents';

export const SUBSYSTEMS: Subsystem[] = [
  'Rust Core',
  'Lina',
  'Memex Editor',
  'Sync & Crypto',
  'Graphics & Paint',
  'Docs & Agents',
];

export interface MilestoneItem {
  text: string;
  commits: string[];
  subsystem: Subsystem;
}

export interface WeekEntry {
  code: string;
  isoWeekStart: string;
  shortLabel: string;
  dateRange: string;
  commits: number;
  activeDays: number;
  status: 'shipped' | 'verified';
  headline: string;
  subsystems: Subsystem[];
  milestones: MilestoneItem[];
  footprint: string[];
  callout?: string;
}

export interface RoadmapItem {
  id: string;
  status: 'in-progress' | 'planned';
  title: string;
  subsystem: Subsystem;
  scope: string;
}

export const LEDGER_SUMMARY = {
  totalCommits: 5740,
  totalWeeks: 13,
  activeDays: 80,
  windowLabel: 'Sep 17 to Dec 9, 2026',
  verifiedAt: '2026-12-09',
  linaSubmoduleHead: '6daa4f0 / 12fcd8e',
};

export const ROADMAP_ITEMS: RoadmapItem[] = [
  {
    id: 'lina-paint-engine',
    status: 'in-progress',
    title: 'Lina paint engine',
    subsystem: 'Graphics & Paint',
    scope:
      'Replace legacy paint glue with a lean brush, mask, and layer engine written in Lina and Rust for predictable memory and steady pen latency.',
  },
  {
    id: 'cold-load-diet',
    status: 'in-progress',
    title: 'Cold-load and WASM boot diet',
    subsystem: 'Rust Core',
    scope:
      'Keep first paint fast by holding heavy optional modules behind lazy boundaries and splitting WebAssembly packages into independently cached build stages.',
  },
  {
    id: 'qr-house-sync',
    status: 'in-progress',
    title: 'Multi-device QR sync and persistent MLS',
    subsystem: 'Sync & Crypto',
    scope:
      'Pair a phone, tablet, or second laptop with a local QR handoff, encrypted device-chain backup receipts, and persistent forward-secret MLS state for shared pages.',
  },
  {
    id: 'class-guest-links',
    status: 'in-progress',
    title: 'Single-link classroom and bounded guest flows',
    subsystem: 'Memex Editor',
    scope:
      'Distribute one assignment link per class that mints per-student copies with stay-on-page terms, minimal guest chrome, and private hand-in to the instructor.',
  },
  {
    id: 'public-lina-release',
    status: 'planned',
    title: 'Public Lina and Vannevar Memex source release',
    subsystem: 'Lina',
    scope:
      'Open the MIT/Apache-2.0 source repository, ship a standalone packaged Lina compiler and CLI toolchain, and publish the versioned .memex format specification.',
  },
  {
    id: 'memex-trails-bake',
    status: 'planned',
    title: 'First-class Memex trails and single-file HTML bake',
    subsystem: 'Docs & Agents',
    scope:
      'Add ordered, shareable trails linking passages across pages (honoring Bush’s 1945 memex) alongside one-command export to self-computing single-file HTML.',
  },
  {
    id: 'sensors-spatial-display',
    status: 'planned',
    title: 'Phone sensors and calibrated spatial projection',
    subsystem: 'Graphics & Paint',
    scope:
      'Expose phone accelerometer and gyroscope telemetry inside sheets and add four-corner keystone calibration for projector-backed tabletop sessions.',
  },
];

// Chronological order (W01 -> W13) for the timeline SVG; reversed in the log view so newest lands first.
export const WEEKLY_LOG_CHRONOLOGICAL: WeekEntry[] = [
  {
    code: 'W01',
    isoWeekStart: '2026-09-14',
    shortLabel: 'Sep 14',
    dateRange: 'Sep 17 to Sep 19',
    commits: 368,
    activeDays: 3,
    status: 'shipped',
    headline: 'Initial Rust host runtime, content-addressed blobs, and paint canvas',
    subsystems: ['Rust Core', 'Graphics & Paint', 'Memex Editor'],
    milestones: [
      {
        subsystem: 'Rust Core',
        text: 'Bootstrapped the literate Rust host with CRDT-backed pages, live Lina example execution, and independent step-inspection sessions.',
        commits: ['df4f701ef', '7fed79e32'],
      },
      {
        subsystem: 'Rust Core',
        text: 'Built content-addressed sidecar blob storage with hash verification, missing-blob diagnostics, and orphan accounting across namespaces.',
        commits: ['62da3a4f2', '0b19579db'],
      },
      {
        subsystem: 'Graphics & Paint',
        text: 'Wired GPUI desktop chrome beside a dedicated brush canvas with layers, color palettes, shared zoom bounds, and draw-versus-type cursors.',
        commits: ['167e5ec55', 'cbcb9ec74'],
      },
    ],
    footprint: ['host/app', 'host/store', 'host/page', 'host/eval'],
  },
  {
    code: 'W02',
    isoWeekStart: '2026-09-21',
    shortLabel: 'Sep 21',
    dateRange: 'Sep 21 to Sep 27',
    commits: 434,
    activeDays: 7,
    status: 'shipped',
    headline: 'Loro CRDT migration, live web workbench, and deterministic replay seek',
    subsystems: ['Rust Core', 'Memex Editor', 'Lina', 'Graphics & Paint'],
    callout: 'Loro CRDT',
    milestones: [
      {
        subsystem: 'Rust Core',
        text: 'Migrated the document engine from Automerge to Loro CRDT for tighter binary snapshots and faster local merges.',
        commits: ['17b7f76b7'],
      },
      {
        subsystem: 'Memex Editor',
        text: 'Shipped the browser workbench with table literals, [[link]] navigation, Atkinson Hyperlegible code typography, inline color pickers, and per-sheet printing.',
        commits: ['0d5465b1d', '55473fcb0', 'c42cacaba'],
      },
      {
        subsystem: 'Lina',
        text: 'Added deterministic input-tape recording, native session snapshots, browser-verified replay seek, and live host::* WASM bindings.',
        commits: ['1ac5553c1', '8e3b1c1d2', '4225028c3'],
      },
      {
        subsystem: 'Graphics & Paint',
        text: 'Landed URL-backed audio sample banks, editable STFT spectrogram cards, and the interactive carpentry cut-plan book.',
        commits: ['2fb6ed077', '6709e02a5', '32de3f11a'],
      },
    ],
    footprint: ['host/web', 'host/corpus-gen', 'host/eval', 'host/wasm'],
  },
  {
    code: 'W03',
    isoWeekStart: '2026-09-28',
    shortLabel: 'Sep 28',
    dateRange: 'Sep 28 to Oct 4',
    commits: 428,
    activeDays: 7,
    status: 'shipped',
    headline: 'End-to-end sealing, blind keeper, spreadsheets, and 7.4 MB lite boot',
    subsystems: ['Sync & Crypto', 'Rust Core', 'Memex Editor', 'Lina'],
    milestones: [
      {
        subsystem: 'Sync & Crypto',
        text: 'Landed client-side E2E encryption (literate-seal), blind relay keeper storage, encrypted chat cards, and Wipe History.',
        commits: ['77c044764'],
      },
      {
        subsystem: 'Rust Core',
        text: 'Cut the initial cold-boot WASM payload from 28 MB down to 7.4 MB by splitting Typst out of the boot bundle.',
        commits: ['b7ec0ee23'],
      },
      {
        subsystem: 'Memex Editor',
        text: 'Shipped live spreadsheet broadcasting, .xlsx column-width round-trips, formula autocomplete, paste special, and Nushell ANSI table rendering.',
        commits: ['14abe6d9a', '4d3c45c9f', 'bb7dd2608'],
      },
      {
        subsystem: 'Graphics & Paint',
        text: 'Added live webcam and screen-share recording cards, WebRTC channel deduplication, and property-tested capability ledgers.',
        commits: ['df863a31b', '686e0417a', '57268abb0'],
      },
    ],
    footprint: ['host/web', 'host/eval', 'host/racer', 'host/keeper'],
  },
  {
    code: 'W04',
    isoWeekStart: '2026-10-05',
    shortLabel: 'Oct 5',
    dateRange: 'Oct 5 to Oct 11',
    commits: 65,
    activeDays: 7,
    status: 'shipped',
    headline: 'Typst prose typesetting, Waffle WASM lane, and sealed commons rooms',
    subsystems: ['Lina', 'Sync & Crypto', 'Memex Editor'],
    milestones: [
      {
        subsystem: 'Memex Editor',
        text: 'Unified page prose rendering onto Typst typesetting and added the inline math preview and formatting bar.',
        commits: ['ad764faa2', '4878108ad'],
      },
      {
        subsystem: 'Lina',
        text: 'Standardized the structured WASM game compiler on the Waffle IR lane with real heap field-type tables and first-class unit declarations.',
        commits: ['04e58d2c0', 'd2ed86d9c', 'da88a7f2e'],
      },
      {
        subsystem: 'Sync & Crypto',
        text: 'Sealed shared commons pages end to end by default with writer pseudonyms, owner bans, blind rate caps, and synced workspace carry manifests.',
        commits: ['61907d959', 'd5232ac73', '5fb55e2ba'],
      },
      {
        subsystem: 'Docs & Agents',
        text: 'Introduced granular VM execution sonification and streamed live fuzz campaigns to simulation trail maps.',
        commits: ['4ee718dcb', '896aba513'],
      },
    ],
    footprint: ['host/web', 'host/eval', 'host/keeper', 'host/seal'],
  },
  {
    code: 'W05',
    isoWeekStart: '2026-10-12',
    shortLabel: 'Oct 12',
    dateRange: 'Oct 12 to Oct 17',
    commits: 81,
    activeDays: 6,
    status: 'shipped',
    headline: 'Differential WASM REPL, reader key wraps, and live peer strokes',
    subsystems: ['Sync & Crypto', 'Graphics & Paint', 'Rust Core'],
    milestones: [
      {
        subsystem: 'Sync & Crypto',
        text: 'Added reader-tier key wraps, stale-bundle rekey healing, member removal, invite links, and passcode-protected identity backup/restore.',
        commits: ['e0cd7723f', 'f6d8ac2e2'],
      },
      {
        subsystem: 'Rust Core',
        text: 'Built the content-cached differential WASM executor ([[diff]]) and shrank release WASM size with cold-crate optimization.',
        commits: ['f88a09cd5', '689de0aef'],
      },
      {
        subsystem: 'Graphics & Paint',
        text: 'Wired live peer stroke previews on animation flip cards, added 8 halftone and dither brushes, and made trapped typeset bakes recover cleanly.',
        commits: ['a4a121989', '5afd76a91', 'dd936d9f6'],
      },
    ],
    footprint: ['host/web', 'host/vendor', 'host/keeper', 'host/seal'],
  },
  {
    code: 'W06',
    isoWeekStart: '2026-10-19',
    shortLabel: 'Oct 19',
    dateRange: 'Oct 19 to Oct 25',
    commits: 98,
    activeDays: 6,
    status: 'shipped',
    headline: 'Signed rosters, device-bound Loro authorship, and rollback netplay',
    subsystems: ['Sync & Crypto', 'Rust Core', 'Memex Editor'],
    milestones: [
      {
        subsystem: 'Sync & Crypto',
        text: 'Replaced ad-hoc key wraps with signed roster chains (Envelope v2) covering persons, groups, and pages alongside a browser Keyring.',
        commits: ['9e7ef28b3', 'bfdc5a92f', '7b5a0b2a4'],
      },
      {
        subsystem: 'Rust Core',
        text: 'Bound every Loro CRDT peer to its device identity so readers reject forged operations and undo reverts only your own work.',
        commits: ['b25864c17', 'b7f819ed9'],
      },
      {
        subsystem: 'Memex Editor',
        text: 'Shipped rollback multiplayer netplay with player-indexed input and completed the first full sync, seal, and boot security audit.',
        commits: ['93becf21e', '4bd8a831d'],
      },
    ],
    footprint: ['host/web', 'host/keeper', 'host/eval', 'host/seal'],
  },
  {
    code: 'W07',
    isoWeekStart: '2026-10-26',
    shortLabel: 'Oct 26',
    dateRange: 'Oct 26 to Nov 1',
    commits: 147,
    activeDays: 7,
    status: 'verified',
    headline: 'Traced Typst specification, Opus voice rooms, GPU cards, and edit tapes',
    subsystems: ['Docs & Agents', 'Graphics & Paint', 'Sync & Crypto', 'Lina'],
    callout: 'Typst Spec',
    milestones: [
      {
        subsystem: 'Docs & Agents',
        text: 'Established the formal Typst specification for Vannevar and Lina traced directly to source and tests with tracey.',
        commits: ['5e5008e61', 'ebe4f0fdd'],
      },
      {
        subsystem: 'Sync & Crypto',
        text: 'Shipped Opus WebAssembly voice rooms with jitter-buffer audio worklets, VAD/PTT, communities, and the signed escrow ledger.',
        commits: ['577d8395e', '66edea9e4', 'f7fe6b569'],
      },
      {
        subsystem: 'Graphics & Paint',
        text: 'Landed GPU kernel cards accepting webcam and video textures, director’s-cut edit tapes over creation history, and WARC offline fetch receipts.',
        commits: ['b1bc09320', '8b68ebfd3', '46d1715cc'],
      },
      {
        subsystem: 'Lina',
        text: 'Standardized the sheet vocabulary around cards, added tagged music pattern literals, and wired Z-set delta operators.',
        commits: ['7b6add81c', '23dc51a41', '3287487d4'],
      },
    ],
    footprint: ['host/web', 'host/voice', 'spec/chapters', 'host/eval'],
  },
  {
    code: 'W08',
    isoWeekStart: '2026-11-02',
    shortLabel: 'Nov 2',
    dateRange: 'Nov 2 to Nov 8',
    commits: 55,
    activeDays: 7,
    status: 'verified',
    headline: 'Type-checked code drags, bidirectional livelits, and # commons channels',
    subsystems: ['Memex Editor', 'Lina', 'Sync & Crypto'],
    milestones: [
      {
        subsystem: 'Memex Editor',
        text: 'Shipped Alt+press code drags offering live type-checked refactoring drop zones and tokened bidirectional livelit drag gestures.',
        commits: ['adcc11c05', '32ad3e211', 'a7b92b69a'],
      },
      {
        subsystem: 'Lina',
        text: 'Made top-level let bindings display values, drawings, GPU views, and tables live beside their lines without display boilerplate.',
        commits: ['f310c92f0'],
      },
      {
        subsystem: 'Sync & Crypto',
        text: 'Added # commons channels for signed objects and sealed values, plus 3D mesh-rendering cards driven by page code.',
        commits: ['a49ed85b4', 'f670763bd'],
      },
    ],
    footprint: ['host/web', 'host/eval', 'spec/chapters', 'docs/devlog'],
  },
  {
    code: 'W09',
    isoWeekStart: '2026-11-09',
    shortLabel: 'Nov 9',
    dateRange: 'Nov 9 to Nov 15',
    commits: 189,
    activeDays: 6,
    status: 'verified',
    headline: 'Parametric CAD export, verified streaming, Krita brushes, and WebRTC repair',
    subsystems: ['Graphics & Paint', 'Lina', 'Rust Core', 'Sync & Crypto'],
    milestones: [
      {
        subsystem: 'Graphics & Paint',
        text: 'Shipped parametric solid CAD modeling with checked units and STEP/STL export, ink layer blend modes and masks, and Krita brush sensor import.',
        commits: ['29c69ab9', 'fbdf8dfd', '52b2badd4'],
      },
      {
        subsystem: 'Lina',
        text: 'Added one-line reactive table queries (sum, where, by), hash-verified streaming video playback, and resolution-independent zoomed ink.',
        commits: ['75346a03', 'abf7aefc', 'be4db4f8a'],
      },
      {
        subsystem: 'Sync & Crypto',
        text: 'Landed trickle ICE with graduated WebRTC automatic repair, offline-first connection state, and upgraded the paint stack to vello_gpu / wgpu 30.',
        commits: ['6196288a3', 'dab7ca0af', '2e019f82c'],
      },
    ],
    footprint: ['host/web', 'host/eval', 'host/vendor', 'spec/chapters'],
  },
  {
    code: 'W10',
    isoWeekStart: '2026-11-16',
    shortLabel: 'Nov 16',
    dateRange: 'Nov 16 to Nov 22',
    commits: 735,
    activeDays: 7,
    status: 'verified',
    headline: 'Z-set streams, phone reading column, PDF/UA print, and cross-references',
    subsystems: ['Lina', 'Memex Editor', 'Docs & Agents', 'Rust Core'],
    milestones: [
      {
        subsystem: 'Lina',
        text: 'Shipped Z-set relational stream notation and a live executable 1999 PageRank page that ranks page search results by local links.',
        commits: ['ae6457a31', '2283a6741', 'd66547a3'],
      },
      {
        subsystem: 'Memex Editor',
        text: 'Built the single-column phone reading layout with thumb-sized native card controls and automatic equation, figure, and heading cross-referencing.',
        commits: ['cc7d8e36', 'a0e9fcc3a', '5469f4a4'],
      },
      {
        subsystem: 'Rust Core',
        text: 'Upgraded PDF export to accessible archival PDF/UA-1 and PDF/A-2b, added browser log replay healing for lagged replicas, and wired the MCP proxy path.',
        commits: ['8ac2dd4ad', 'a2a099cfc', '52fb2ed9a'],
      },
    ],
    footprint: ['host/web', 'spec/chapters', 'host/eval', 'docs/devlog'],
  },
  {
    code: 'W11',
    isoWeekStart: '2026-11-23',
    shortLabel: 'Nov 23',
    dateRange: 'Nov 23 to Nov 29',
    commits: 622,
    activeDays: 7,
    status: 'verified',
    headline: 'Sync DST bug hunt, Metamath proofs, full keyboard a11y, and ZIP export',
    subsystems: ['Sync & Crypto', 'Lina', 'Memex Editor', 'Graphics & Paint'],
    milestones: [
      {
        subsystem: 'Sync & Crypto',
        text: 'Modeled the sync protocol as an executable deterministic simulation (sync-dst) that surfaced and verified 8 real bugs in the production protocol.',
        commits: ['6e5806773', 'ef67bd42'],
      },
      {
        subsystem: 'Lina',
        text: 'Embedded machine-checked Metamath proof verification inside browser pages and authored the proof-carrying core-calculus sheet.',
        commits: ['6aabf5914', 'fb74fb85d', '2cdfcb29c'],
      },
      {
        subsystem: 'Memex Editor',
        text: 'Shipped full keyboard Tab navigation and screen-reader labels across the app, one-command ZIP archive export/import, and smooth pen symmetry guides.',
        commits: ['cb0d10b5', 'ae0fb853', '117914861'],
      },
    ],
    footprint: ['host/web', 'host/eval', 'spec/chapters', 'docs/devlog'],
  },
  {
    code: 'W12',
    isoWeekStart: '2026-11-30',
    shortLabel: 'Nov 30',
    dateRange: 'Nov 30 to Dec 6',
    commits: 2110,
    activeDays: 7,
    status: 'shipped',
    headline: 'Live app deploy, static site eject, adaptive JIT, and Android build',
    subsystems: ['Memex Editor', 'Lina', 'Rust Core', 'Docs & Agents'],
    callout: 'Live App Ship',
    milestones: [
      {
        subsystem: 'Memex Editor',
        text: 'Shipped the major app.vannevar.tech deploy: inline prose figures, offline reload after first visit, clean tilde URLs, MIDI I/O, photo tracing, browser handwriting OCR, and Android debug APKs.',
        commits: ['983d38a7', '2fa75969', '381577d45'],
      },
      {
        subsystem: 'Docs & Agents',
        text: 'Launched vannevar.tech ejected directly from live pages with evidence-linked stamps, plus the interactive As We May Think and A Modest Proposal editions.',
        commits: ['86a3e0b94', '85f7632cc', '627bdfda'],
      },
      {
        subsystem: 'Lina',
        text: 'Landed HotSpot-style adaptive JIT tiering and leading-infix continuations in the Lina VM/JIT, scoped 24-hour agent invites, and native WebRTC calling.',
        commits: ['88bbb77', 'f7afac0', 'c6b4edeaa', '460c7a485'],
      },
    ],
    footprint: ['host/web', 'vannevar/', 'tools/paperprint', 'host/eval', 'lina/'],
  },
  {
    code: 'W13',
    isoWeekStart: '2026-12-07',
    shortLabel: 'Dec 7',
    dateRange: 'Dec 7 to Dec 9',
    commits: 408,
    activeDays: 3,
    status: 'verified',
    headline: 'Lina & .memex cutover, 100% web TypeScript self-hosting, and Diamond Foundations',
    subsystems: ['Lina', 'Rust Core', 'Sync & Crypto', 'Docs & Agents'],
    callout: 'Lina Cutover',
    milestones: [
      {
        subsystem: 'Lina',
        text: 'Completed the atomic cutover to Lina (.lina) and .memex documents, compile-time .lina syntax highlighting, and the 5-level Diamond Lattice /foundations architecture.',
        commits: ['04a6af145', '7c9687eaa', '37d5838fe'],
      },
      {
        subsystem: 'Rust Core',
        text: 'Reached 100% self-hosting of active web TypeScript modules via tsgen (zero committed .gen.* artifacts), plus sans-IO webhost backend mounting and hybrid post-quantum federation.',
        commits: ['0a4e9fd1a', '2c6dabafb', '6db51ba94'],
      },
      {
        subsystem: 'Lina',
        text: 'Landed graded usage types, unboxed value-struct inference, lexical regions, static ensures contracts, WASI P2, 2D/3D projective geometric algebra, checked GPU shader preflight, local SQLite mounts, and on-device PDF table provenance.',
        commits: ['74526b332', 'f15bb4ee1', '77c7813dc', '704e64672', '323a9f4db'],
      },
    ],
    footprint: ['host/web', 'host/tsgen', 'vannevar/', 'site/', 'docs/features'],
  },
];

// Newest week first for the readable ledger feed.
export const WEEKLY_LOG = [...WEEKLY_LOG_CHRONOLOGICAL].reverse();
