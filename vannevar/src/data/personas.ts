export type PersonaSlug =
    | 'engineers'
    | 'researchers'
    | 'analysts'
    | 'makers'
    | 'game-devs'
    | 'edutainers'
    | 'educators'
    | 'learners'
    | 'it-admins'
    | 'curious';

export type CapabilityLinkKind =
    | 'economics'
    | 'hpc-scheduler'
    | 'office-sync'
    | 'ledger'
    | 'netcode'
    | 'studio'
    | 'verification'
    | 'ledger-top'
    | 'vocabulary'
    | 'eject'
    | 'foundations-super'
    | '7guis';

/** A shipped artifact that backs a claim: an app page, a test or a devlog. */
export interface Proof {
    label: string;
    href: string;
}

export interface DeepFeature {
    kicker: string;
    title: string;
    body: string;
    linkKind?: CapabilityLinkKind;
    linkLabel?: string;
    proof?: Proof[];
}

export interface CapabilityCard {
    id: string;
    title: string;
    summary: string;
    detail: string;
    linkKind?: CapabilityLinkKind;
    linkLabel?: string;
    proof?: Proof[];
    visual:
        | 'maker-sensors'
        | 'lina-compiler'
        | 'units-regions'
        | 'sqlite-graph'
        | 'web-host'
        | 'typst-proofs'
        | 'checked-prose'
        | 'docling-pdf'
        | 'pga-units'
        | 'dec-money'
        | 'wheeler-spc'
        | 'sqlite-polars'
        | 'invoice-audit'
        | 'cad-parametric'
        | 'bento-shaders'
        | 'apriltag-desk'
        | 'physics-replay'
        | 'spaced-rep'
        | 'mind-palace'
        | 'focus-shield'
        | 'local-notebook'
        | 'it-stack-overview'
        | 'it-calling'
        | 'it-storage'
        | 'it-office'
        | 'it-email'
        | 'it-cron'
        | 'it-did'
        | 'it-hpc'
        | 'gd-studio-loop'
        | 'gd-shaders'
        | 'gd-netcode'
        | 'gd-simultaneous'
        | 'gd-worlds-physics'
        | 'gd-playtest-eject'
        | 'educator-zero-setup'
        | 'educator-heap-step'
        | 'educator-sonify'
        | 'educator-tape-ink'
        | 'edu-timeline'
        | 'edu-checked-math'
        | 'edu-pga-gpu'
        | 'edu-interactive-sheet'
        | 'operator-dial'
        | 'operator-voicemail'
        | 'curious-sandbox';
}

const REPO_BLOB = 'https://github.com/haydenflinner/memex/blob/master';

/** The shipped evidence for the three browser-native maker tools. */
const SENSOR_PROOF: Proof[] = [
    { label: 'Open the body-tracking mirror page', href: 'https://app.vannevar.tech/~nina/vannevar/mirror' },
    { label: 'Open the WebMIDI keyboard page', href: 'https://app.vannevar.tech/~nina/midiports' },
    { label: 'pose e2e test', href: `${REPO_BLOB}/host/web/e2e/pose_try.lina` },
    { label: 'MIDI ports e2e test', href: `${REPO_BLOB}/host/web/e2e/midiports_try.js` },
    { label: 'SAM cutout e2e test', href: `${REPO_BLOB}/host/web/e2e/sam_try.lina` },
];

export interface Persona {
    slug: PersonaSlug;
    shortLabel: string;
    title: string;
    accent: string;
    accentSoft: string;
    accentDark: string;
    tagline: string;
    heroHeadline: string;
    heroCopy: string;
    previewSummary: string;
    highlights: [string, string, string];
    previewVisual: CapabilityCard['visual'];
    appTarget: string;
    capabilities: CapabilityCard[];
    deepFeatures?: DeepFeature[];
}

export interface SaasReplacementRow {
    category: string;
    replacedTools: string;
    typicalSaas50: number;
    typicalNote: string;
    vannevarEquivalent: string;
    vannevarCostNote: string;
}

export const IT_SAAS_REPLACED: SaasReplacementRow[] = [
    {
        category: 'Full Office Suite',
        replacedTools: 'Google Workspace Business Standard',
        typicalSaas50: 700,
        typicalNote: '$14/seat x 50 seats',
        vannevarEquivalent: 'Local-first .memex docs, sheets, slides & drawings',
        vannevarCostNote: '$0 local',
    },
    {
        category: 'Video, Audio & Chat',
        replacedTools: 'Zoom Pro + Slack Pro',
        typicalSaas50: 1104,
        typicalNote: '$22.08/seat x 50 seats',
        vannevarEquivalent: 'WebRTC peer calls + PSTN phone dial-out',
        vannevarCostNote: '$0 peer calls ($0.012/min PSTN)',
    },
    {
        category: 'Encrypted File Storage',
        replacedTools: 'Dropbox Business',
        typicalSaas50: 750,
        typicalNote: '$15/seat x 50 seats',
        vannevarEquivalent: 'Local store, with encrypted hosted sync',
        vannevarCostNote: '$0 local ($0.018/GB deferred)',
    },
    {
        category: 'Programmable Email',
        replacedTools: 'Postmark / SendGrid',
        typicalSaas50: 78,
        typicalNote: 'Base + 50k outbound msgs',
        vannevarEquivalent: 'Free inbound and self-alerts; outbound on Pro',
        vannevarCostNote: '$0 inbound ($0.12/1k outbound)',
    },
    {
        category: 'Inbound Phone Numbers',
        replacedTools: 'Twilio / RingCentral DIDs & IVR',
        typicalSaas50: 105,
        typicalNote: '5 DIDs + 1,200 PSTN mins',
        vannevarEquivalent: 'Pro DIDs, routed by a Lina switchboard',
        vannevarCostNote: '$1.38/DID + $0.012/min',
    },
    {
        category: 'Cron & Scheduled Jobs',
        replacedTools: 'Zapier / Managed Cron SaaS',
        typicalSaas50: 89,
        typicalNote: 'Team automation plan',
        vannevarEquivalent: 'Lina cron rules with an E-Stop',
        vannevarCostNote: '$0 local ($0.036/vCPU-hr deferred)',
    },
    {
        category: 'HPC & Batch Compute',
        replacedTools: 'Managed CI & GPU Runner SaaS',
        typicalSaas50: 140,
        typicalNote: '150 vCPU-hrs + 15 GPU-hrs',
        vannevarEquivalent: 'Cached scheduler, local and remote GPU workers',
        vannevarCostNote: '$0 local ($0.66/GPU-hr deferred)',
    },
];

export const IT_SAAS_50_TOTAL = IT_SAAS_REPLACED.reduce((s, r) => s + r.typicalSaas50, 0);
export const IT_VANNEVAR_50_ESTIMATE = 351; // The 50-seat preset in /economics: $300 Pro base + $42.85 wholesale + $8.57 margin

export const PERSONAS: Persona[] = [
    {
        slug: 'engineers',
        shortLabel: 'Engineers',
        title: 'Engineers and tool builders',
        accent: '#1d4ed8',
        accentSoft: 'rgba(29, 78, 216, 0.10)',
        accentDark: '#6ea8ff',
        tagline: 'Compile as you type, check units and regions, query code as data, and publish static pages.',
        heroHeadline: 'Code, checks and running systems on one sheet.',
        heroCopy: 'Write Lina with checked units, grades and memory regions. Query your code as a SQLite graph, and publish to the web.',
        previewSummary: 'Compiler checks, code queries and the published page live on one sheet. Edit a rule and the checks, graphs and hosted page update with it.',
        highlights: [
            'Lina compiles as you type, with inline checks and replay',
            'Units, grades and memory regions checked before the code runs',
            'SQLite queries over your code, and static hosting',
        ],
        previewVisual: 'sqlite-graph',
        appTarget: 'https://app.vannevar.tech/',
        capabilities: [
            {
                id: 'lina-compiler',
                title: 'Live compiler and deterministic replay',
                summary: 'Each keystroke compiles in milliseconds. Values print in the margin, and a failing check marks its line.',
                detail: 'Lina is named for the astronomer Caroline "Lina" Herschel. It has Rust-shaped types and deterministic execution, so a bug replays from its seed.',
                visual: 'lina-compiler',
            },
            {
                id: 'units-regions',
                title: 'Units, grades and memory regions',
                summary: 'The compiler catches mismatched dimensions, wrong algebraic grades and region leaks.',
                detail: 'Write 25kW * 8h * 0.14usd/kWh in the source. Adding watts to seconds does not compile.',
                visual: 'units-regions',
            },
            {
                id: 'sqlite-graph',
                title: 'SQLite over your code',
                summary: 'Query modules, call edges and schema tables with SQLite, beside the functions that define them.',
                detail: 'Trace callers and audit dependencies in the right margin.',
                visual: 'sqlite-graph',
            },
            {
                id: 'web-host',
                title: 'Web hosting and eject',
                summary: 'Publish a tool from a sheet, or eject it to a plain static codebase.',
                detail: 'Export any page to git, static HTML, TypeScript and Svelte 5, or WASI Preview 2 components.',
                linkKind: 'eject',
                linkLabel: 'See the ejection exhibits',
                visual: 'web-host',
            },
        ],
        deepFeatures: [
            {
                kicker: 'Web and self-hosting',
                title: 'html {}, nested style {}, PEP 750 t"..." and Svelte 5 ejection',
                body: 'Write HTML and nested CSS in Lina. The Vannevar web app is written this way and ejects to 194,180 lines of TypeScript and Svelte 5, with 0 tsc errors and 0 Svelte compiler warnings.',
                linkKind: 'eject',
                linkLabel: 'See the ejection exhibits',
            },
            {
                kicker: 'Effects, contracts and WASI P2',
                title: 'ensures contracts, pure needs {} pages and WASI Preview 2',
                body: 'A page that declares needs {} is pure: a call that reaches the network, the clock or a device fails to compile. Interval analysis discharges where/ensures at compile time, JSON diagnostics cite 1,269 spec rules, and WASI P2 compiles to validated wasi:http/incoming-handler@0.2.0 components.',
                linkKind: 'foundations-super',
                linkLabel: 'More in Foundations',
            },
            {
                kicker: 'Refactoring, terminals and CLIs',
                title: 'Alt+press code drags, tty cards and tyro-kit CLIs',
                body: 'Alt+press an expression to see the places it can move to. Dropping it rewires every call site across cards. Put an Alacritty tty card on a sheet, or turn structs and enums into --kebab-case CLIs with tyro-kit.',
            },
            {
                kicker: 'Incremental data and a server host',
                title: 'DBSP Z-sets, recursion schemes and host/webhost',
                body: 'zset keeps views up to date incrementally. Higher-kinded types fuse streams into one loop. host/webhost serves sans-IO pages behind Tokio, Axum and SQLx, with SQLite, auth, SSE, WebSockets, queues and cron. It works locally and is not packaged yet.',
            },
        ],
    },
    {
        slug: 'researchers',
        shortLabel: 'Researchers',
        title: 'Researchers, scientists and math writers',
        accent: '#9f0f80',
        accentSoft: 'rgba(159, 15, 128, 0.10)',
        accentDark: '#f385d1',
        tagline: 'Typeset proofs, put computed numbers in the prose, and trace a PDF citation to its box on the page.',
        heroHeadline: 'Papers whose numbers come from the code.',
        heroCopy: 'Typst typesetting, #m.* values in the prose, Docling PDF import that keeps each source box, and 2D/3D PGA with units.',
        previewSummary: 'Each figure, theorem check and PDF table citation stays linked to the computation or source box it came from, so you copy no numbers by hand.',
        highlights: [
            'Typst math typesetting, with checked #m.* values in the prose',
            'Docling PDF and table import that keeps each source box',
            '2D/3D projective geometric algebra and SI units',
        ],
        previewVisual: 'docling-pdf',
        appTarget: 'https://app.vannevar.tech/',
        capabilities: [
            {
                id: 'typst-proofs',
                title: 'Typst proofs and typesetting',
                summary: 'Write equations and theorems in Typst beside the code that derives them.',
                detail: 'Zoom to any scale, and paginate to A4 or Letter without cutting a card in half.',
                visual: 'typst-proofs',
            },
            {
                id: 'checked-prose',
                title: 'Checked numbers in the prose',
                summary: 'Write #m.peak_stress or #m.p_value in a sentence, and the sentence shows the value the model computes.',
                detail: 'Change an input or the sample size, and every sentence, table cell and check updates.',
                visual: 'checked-prose',
            },
            {
                id: 'docling-pdf',
                title: 'PDF import that keeps the source box',
                summary: 'Import tables and passages from a PDF. Click one to see its box on the source page.',
                detail: 'Each extracted value keeps its page and box, so a reviewer can check it in one click.',
                visual: 'docling-pdf',
            },
            {
                id: 'pga-units',
                title: '2D/3D projective geometric algebra and units',
                summary: 'Points, lines, planes and motors are values you can compose.',
                detail: 'Compose rigid motions in 2D and 3D while the compiler checks meters, radians, newtons and joules.',
                visual: 'pga-units',
            },
        ],
        deepFeatures: [
            {
                kicker: 'Classic papers you can run',
                title: 'Walk on Stars, PageRank, E-graphs and the nh compressor',
                body: 'Drag rays in Sawhney and Crane’s Walk on Stars. Step through 1999 PageRank and E-graphs. Watch the bits per character change in the nh context-mixing compressor. Read the 124 chapters of Open Music Theory and the 26 plates of the Engineering Alphabet.',
                linkKind: 'foundations-super',
                linkLabel: 'More in Foundations',
            },
            {
                kicker: 'Scientific computing',
                title: 'Tensor ∇ calculus, FFT and Dual autodiff',
                body: 'N-D gradients, Laplacians and divergence. Radix-2 fft(), ifft() and spectrum(). Forward-mode autodiff with Dual (autodiff_grad). Transpose Aᵀ, Kronecker products A ⊠ B and DBSP Z-sets.',
            },
            {
                kicker: 'Genomics and maps',
                title: 'bio:: sequence analysis and offline map cards',
                body: 'Parse FASTA and FASTQ, and run Needleman-Wunsch and Smith-Waterman alignments with units (base, aa, Da, kDa). Drop GeoJSON on a Natural Earth map card, query it, and draw on it. The ink stays in place when you pan and zoom.',
            },
            {
                kicker: 'Talks and diagrams',
                title: 'Speaker notes on your phone, 3D slides and impl Drag',
                body: 'Present from the paper itself, with plots the audience can watch you change. Your phone shows the speaker notes (?mode=speaker). With impl Drag, dragging a figure rewrites the expression behind it.',
            },
        ],
    },
    {
        slug: 'analysts',
        shortLabel: 'Analysts',
        title: 'Analysts, finance and operations',
        accent: '#0f766e',
        accentSoft: 'rgba(15, 118, 110, 0.11)',
        accentDark: '#45d1c0',
        tagline: 'Exact decimal money, Wheeler process charts, SQLite and Polars tables, and invoices you can trace to the PDF.',
        heroHeadline: 'Models that balance to the cent.',
        heroCopy: 'Exact #dec money, Wheeler 3-sigma process charts, SQLite and Polars tables, and line items linked to their invoices.',
        previewSummary: 'One sheet in place of a stack of spreadsheet tabs. Money uses exact decimals, process charts flag real shifts, and each line item links to its PDF invoice.',
        highlights: [
            'Exact #dec money, with no binary rounding',
            'Wheeler 3-sigma charts that separate signal from noise',
            'SQLite and Polars tables linked to boxes on the PDF invoice',
        ],
        previewVisual: 'wheeler-spc',
        appTarget: 'https://app.vannevar.tech/',
        capabilities: [
            {
                id: 'dec-money',
                title: 'Exact #dec money with currency units',
                summary: 'Base-10 decimals carry currency and rate units, so no penny goes missing to floating point.',
                detail: 'Write dec<usd/lb> and dec<usd/h>. Totals balance to the cent, and adding dollars to hours does not compile.',
                visual: 'dec-money',
            },
            {
                id: 'wheeler-spc',
                title: 'Wheeler 3-sigma charts',
                summary: 'Donald Wheeler’s XmR limits separate routine noise from a real change in the process.',
                detail: 'Watch throughput, defect rates or unit costs without reacting to month-to-month wobble.',
                visual: 'wheeler-spc',
            },
            {
                id: 'sqlite-polars',
                title: 'SQLite and Polars tables',
                summary: 'Paste a CSV or load an Excel workbook. Polars pipelines and SQLite queries run again on every edit.',
                detail: 'Filter, group and join, then export Parquet, CSV or Excel. The figures that depend on a table update with it.',
                visual: 'sqlite-polars',
            },
            {
                id: 'invoice-audit',
                title: 'Line items traced to the invoice',
                summary: 'Hover a line item to see its total cropped from the vendor’s PDF invoice.',
                detail: 'A quarterly reconciliation becomes a click per line instead of a search through folders.',
                visual: 'invoice-audit',
            },
        ],
        deepFeatures: [
            {
                kicker: 'Incremental views',
                title: 'DBSP Z-sets (zset, ∫, Δ)',
                body: 'Additions, reversals and streaming diffs are typed Z-sets, so aggregates and joins update without recomputing whole tables.',
            },
            {
                kicker: 'Spatial tables',
                title: 'Offline map cards and spatial filters',
                body: 'LatLon coordinates, GeoJSON, Natural Earth maps and within, nearest and overlap joins, beside your financial tables.',
            },
            {
                kicker: 'Spend over time',
                title: 'A ¢/s burn ticker and correlation graph',
                body: 'Track compute and API spend as a table, with a ticker in cents per second and a graph that correlates tokens, spend, output and revenue.',
            },
            {
                kicker: 'Textbook',
                title: 'The Work textbook',
                body: 'Tables, joins, exact decimal money, mileage logs and Schedule C bookkeeping, with checks on every exercise.',
                linkKind: 'vocabulary',
                linkLabel: 'The keyword checklist and the Work textbook',
            },
        ],
    },
    {
        slug: 'makers',
        shortLabel: 'Makers',
        title: 'Makers, CAD and fabrication',
        accent: '#c2410c',
        accentSoft: 'rgba(194, 65, 12, 0.11)',
        accentDark: '#fb923c',
        tagline: 'Webcam body tracking, WebMIDI instruments, on-device SAM cutouts, parametric 3D CAD and checked tolerances, all in the browser.',
        heroHeadline: 'Play it with your body, a keyboard, or a photo.',
        heroCopy: 'Drive a page from 17 tracked body joints, a MIDI keyboard or a cutout photo. Nothing installs and nothing uploads. Then build parametric CAD solids, check tolerances at compile time, and wire AprilTag desk triggers.',
        previewSummary: 'A page reads a body from the camera, notes from a MIDI controller, and cutouts from a photo, all on your own device. The same canvas holds parametric CAD, checked units and AprilTag bench triggers.',
        highlights: [
            '17-joint MoveNet body tracking from any webcam, read with host::pose()',
            'WebMIDI in and out, with each device behind a permission you grant',
            'One-click SAM cutouts on-device, plus parametric CAD with STL and STEP export',
        ],
        previewVisual: 'maker-sensors',
        appTarget: 'https://app.vannevar.tech/#/cad',
        capabilities: [
            {
                id: 'maker-sensors',
                title: 'Body tracking, WebMIDI and SAM cutouts, in the browser',
                summary: 'host::pose() gives a page 17 named body joints from a webcam, mirrored and y down, each with a score. midi::ports opens MIDI controllers you grant, and the ✂ tag cuts the subject out of any image card.',
                detail: 'MoveNet and SlimSAM run in browser workers, so no camera frame or photo leaves the device. Notes and joints arrive as plain values a page can draw, test and replay.',
                visual: 'maker-sensors',
                proof: SENSOR_PROOF,
            },
            {
                id: 'cad-parametric',
                title: 'Parametric 3D CAD with STL and STEP export',
                summary: 'Build exact B-Rep solids in millimeters or inches, then export to your slicer or CNC mill.',
                detail: 'Drag a wall thickness or a hole radius, and the solid and the cut list follow.',
                visual: 'cad-parametric',
            },
            {
                id: 'maker-tolerances',
                title: 'Units, clearances and cut lists',
                summary: 'Each wall thickness, bolt pitch, torque and stock length carries a checked SI or imperial unit.',
                detail: 'Mixing inches with millimeters, or going past a fastener clearance, fails at compile time.',
                visual: 'units-regions',
            },
            {
                id: 'apriltag-desk',
                title: 'AprilTag triggers on the bench',
                summary: 'Print AprilTags for your bench, and a phone camera turns their positions into sheet values.',
                detail: 'Slide a card or turn a dial token. A shop tablet pairs peer to peer, with no cloud setup.',
                visual: 'apriltag-desk',
            },
            {
                id: 'physics-replay',
                title: 'Deterministic kinematics and replay',
                summary: 'Record an input tape, change the load, friction or spring stiffness, and replay the linkage from frame zero.',
                detail: 'Each tick is a pure function, so clearances and actuator limits replay the same way every time.',
                visual: 'physics-replay',
            },
        ],
        deepFeatures: [
            {
                kicker: 'Brushes you can fork',
                title: 'The brush studio',
                body: 'Each brush (Ink Pen, Rough Watercolor, Charcoal, Pencil, Sponge, Calligraphy) is a page you can edit and fork. Drag the softness rings, nib angle, pressure curve or grain pads on the WebGL2 scratchpad, and the brush’s Lina source changes to match.',
            },
            {
                kicker: 'Drag to edit',
                title: 'impl Drag',
                body: 'List the states a drag may reach in DragSpec. As you drag a handle, Nelder-Mead search finds the dimensions and writes them into the source.',
                linkKind: '7guis',
                linkLabel: 'See it in the 7GUIs and the drag-todo board',
            },
            {
                kicker: 'Pages that edit themselves',
                title: 'The page:: API and #[kind] card types',
                body: 'A sheet can read, move and splice its own cards, give a card a click handler, and define new card kinds with #[kind].',
            },
            {
                kicker: 'On-device vision',
                title: 'Mirage Vision on your device',
                body: 'A 21.6 MB vision model runs locally and writes object and OCR boxes into data cards you can query. Nothing uploads.',
            },
        ],
    },
    {
        slug: 'game-devs',
        shortLabel: 'Game Devs',
        title: 'Game developers and studios',
        accent: '#be185d',
        accentSoft: 'rgba(190, 24, 93, 0.10)',
        accentDark: '#f472b6',
        tagline: 'GPU shaders, rollback netcode, art, music and code on one shared sheet, 2D/3D physics, and playtests in the browser.',
        heroHeadline: 'Draw, score, shade and playtest on one sheet.',
        heroCopy: 'Shokado and Bento shaders, rollback netcode with simulator fuzzing, art and music on the same shared sheet, 2D/3D physics, and a browser build when you ship.',
        previewSummary: 'Paint sprites, write music, edit GPU shaders and test rollback netplay with friends, all on one deterministic sheet.',
        highlights: [
            'Shokado and Bento GPU shaders, with loop bounds that stop hangs',
            'Rollback netcode, shared worlds, and fuzzing in a deterministic simulator',
            'Art, music and 2D/3D physics, with playtests in the browser',
        ],
        previewVisual: 'gd-studio-loop',
        appTarget: 'https://app.vannevar.tech/',
        capabilities: [
            {
                id: 'gd-shaders',
                title: 'Shokado and Bento GPU shaders',
                summary: 'Write shaders beside the gameplay code and drag their uniforms. Static loop bounds and the checked VM keep a shader from hanging the tab or the driver.',
                detail: 'They compile to WGSL and GLSL for WebGPU and WebGL2. A paint layer or a webcam can be a texture, and frame times show in the margin.',
                linkKind: 'hpc-scheduler',
                linkLabel: 'GPU speed in Foundations',
                visual: 'gd-shaders',
            },
            {
                id: 'gd-netcode',
                title: 'Rollback netcode and deterministic fuzzing',
                summary: 'Rollback netplay runs on a world that syncs peer to peer. A deterministic simulator throws packet drops, latency spikes, partitions and crashes at it.',
                detail: 'Each playtest records its seed and input tape, so a rare desync replays from frame zero on any laptop.',
                linkKind: 'netcode',
                linkLabel: 'Netcode in Foundations',
                visual: 'gd-netcode',
            },
            {
                id: 'gd-simultaneous',
                title: 'Art, music and code on one sheet',
                summary: 'Paint characters and tilemaps with the GPU brushes, play music in the drawing, and tune the mechanics while teammates playtest the same sheet.',
                detail: 'Artists, musicians and designers work on the same file, so nobody re-imports assets or merges binaries.',
                linkKind: 'studio',
                linkLabel: 'The shared studio in Foundations',
                visual: 'gd-simultaneous',
            },
            {
                id: 'gd-worlds-physics',
                title: '2D and 3D worlds with deterministic physics',
                summary: '2D scenes, 3D worlds and rigid or soft-body physics run on pure ticks. Scrub forward and back while you edit the constants.',
                detail: 'Change a jump curve, friction or camera damping while a playtest tape replays.',
                linkKind: 'verification',
                linkLabel: 'Tape Replay in Foundations',
                visual: 'gd-worlds-physics',
            },
            {
                id: 'gd-playtest-eject',
                title: 'Browser playtests and eject',
                summary: 'Send a link, and playtesters open a 60 fps browser build with no install or account. When you ship, eject to a standalone web build, WASM or Git.',
                detail: 'The game stays in plain .memex and .lina files. There are no runtime royalties.',
                linkKind: 'ledger-top',
                linkLabel: 'Game milestones in the Build Ledger',
                visual: 'gd-playtest-eject',
            },
        ],
    },
    {
        slug: 'edutainers',
        shortLabel: 'Edutainers',
        title: 'Edutainers and technical explainers',
        accent: '#be123c',
        accentSoft: 'rgba(190, 18, 60, 0.11)',
        accentDark: '#fb7185',
        tagline: 'Explainers drawn from checked Lina, which viewers can open and scrub themselves.',
        heroHeadline: 'Explainers your viewers can open and change.',
        heroCopy: 'Lina draws SVG, Canvas, WebGL2 and GPU visuals from checked math. Record the video, then give viewers the sheet it came from.',
        previewSummary: 'Remotion renders a React tree in headless Chromium, one screenshot per frame. Here Lina draws each frame directly, so a change shows at once, the math is checked, and viewers can open the same sheet and scrub it.',
        highlights: [
            'SVG, Canvas, WebGL2 and GPU passes drawn straight from Lina state',
            'Units, exact decimals and inline checks test every label',
            'Publish the clip with the .memex sheet or slide deck behind it',
        ],
        previewVisual: 'edu-timeline',
        appTarget: 'https://app.vannevar.tech/#/shader-math-10-levels',
        capabilities: [
            {
                id: 'edu-timeline',
                title: 'Frames drawn straight from Lina',
                summary: 'SVG, Canvas, WebGL2 and Shokado GPU passes draw from Lina state. No browser takes a screenshot of each frame.',
                detail: 'Scrub the timeline as you edit. Change an equation or a camera move in one place. Tape stepping makes every take repeat exactly, with no sleep timers.',
                visual: 'edu-timeline',
            },
            {
                id: 'edu-interactive-sheet',
                title: 'Viewers get the sheet too',
                summary: 'Publish the video and the .memex page or slide deck it came from, with a way into the running code.',
                detail: 'Viewers open the sheet in their browser, drag the sliders, edit the equations and try edge cases. Nothing installs.',
                visual: 'edu-interactive-sheet',
            },
            {
                id: 'edu-checked-math',
                title: 'Checked math and labels',
                summary: 'Lina computes each number, curve, vector and caption, with units, exact decimals and inline checks.',
                detail: 'Captions read #m.* values, and the checks run before you record, so a stale figure or a unit slip shows up first.',
                visual: 'edu-checked-math',
            },
            {
                id: 'edu-pga-gpu',
                title: '2D/3D geometric algebra and GPU shaders',
                summary: 'Animate points, lines, planes, motors and volume fields with 2D/3D PGA and Shokado or Bento kernels.',
                detail: 'Loop bounds in the checked VM keep a shader from stalling the GPU while you scrub.',
                visual: 'edu-pga-gpu',
            },
        ],
        deepFeatures: [
            {
                kicker: 'Presenting',
                title: 'Speaker notes on your phone, and 3D slides',
                body: 'Present any .memex sheet with its widgets working (F5 or ?mode=present). Your phone shows the timer and the next slide. Switch between flat slides and a 3D gallery (CamMode::Pres and CamMode::World3D).',
            },
            {
                kicker: 'Direct manipulation',
                title: 'impl Drag and Enum::Variant pickers',
                body: 'Drag a diagram and Nelder-Mead search rewrites the source. Click an Enum::Variant in the code to pick another one from a menu.',
            },
            {
                kicker: 'Library',
                title: 'Walk on Stars, PageRank, Open Music Theory and the Engineering Alphabet',
                body: 'Fork running editions of classic CS papers, the nh context-mixing compressor, the 124 chapters of Open Music Theory and the 26 plates of the Engineering Alphabet, and start a new explainer from one.',
                linkKind: 'foundations-super',
                linkLabel: 'More in Foundations',
            },
        ],
    },
    {
        slug: 'educators',
        shortLabel: 'Educators',
        title: 'Educators and CS instructors',
        accent: '#166534',
        accentSoft: 'rgba(22, 101, 52, 0.10)',
        accentDark: '#4ade80',
        tagline: 'Browser sheets with nothing to install, heap diagrams, debugging by sound, and keystroke replay.',
        heroHeadline: 'A language with no warts to work around.',
        heroCopy: 'Tired of explaining if __name__ == "__main__":, setting up VMs, or drawing pointer diagrams by hand? Open a sheet in the browser and try debugging by sound.',
        previewSummary: 'Teach algorithms and data structures in a small language. Each sheet draws the heap beside the code and lets you step back in time. Loops can play as sound, and Tape Replay shows how a student typed their answer.',
        highlights: [
            'Sheets run in the browser, with no VM or toolchain to set up',
            'Heap diagrams you can step back through, and debugging by sound',
            'Keystroke-level Tape Replay, so you can coach the process',
        ],
        previewVisual: 'educator-heap-step',
        appTarget: 'https://app.vannevar.tech/',
        capabilities: [
            {
                id: 'educator-no-warts',
                title: 'Nothing to install',
                summary: 'Students open a link and run checked Lina in the browser. Nobody debugs a PATH on day one.',
                detail: 'An assignment is one sheet with the typeset prompt, starter code and checks. It works offline and needs no account.',
                visual: 'educator-zero-setup',
            },
            {
                id: 'educator-heap',
                title: 'Heap diagrams and stepping back in time',
                summary: 'Linked lists, trees and pointer changes draw themselves beside the code as the values change.',
                detail: 'Step forward and back to see the heap at any moment, and check a mental model against it.',
                visual: 'educator-heap-step',
            },
            {
                id: 'educator-sonify',
                title: 'Debugging by sound',
                summary: 'Loops, comparisons, swaps and recursion depth play as sound, so a runaway loop or an off-by-one is something you hear.',
                detail: 'Mute or solo one function’s voice, and use it with stepping in the sorting, search and linked-list labs.',
                visual: 'educator-sonify',
            },
            {
                id: 'educator-replay-ink',
                title: 'Tape Replay, and handwritten code later',
                summary: 'Tape Replay plays back how a student built a solution, keystroke by keystroke, so you can coach the way they work.',
                detail: 'Planned: write code with a stylus and run it, with the handwriting read on the device.',
                visual: 'educator-tape-ink',
            },
        ],
        deepFeatures: [
            {
                kicker: '34 keywords',
                title: 'A printable keyword checklist and four textbooks',
                body: 'Week 1 uses 14 keywords, and by week 14 students know all 34. Four books (How to Code, The Lina Book, Work, Drawing) run in the browser and print to PDF/UA-1. Their checks turn green as the answer becomes right, and --answers prints the instructor key.',
                linkKind: 'vocabulary',
                linkLabel: 'The keyword checklist',
            },
            {
                kicker: 'Homework',
                title: '?assign links, QR codes and a gradebook',
                body: 'Make an ?assign link and QR code from any template sheet. A student presses "Make my copy" and gets their own fork, such as @sam-hw1. Submissions and passing checks show up in the class gradebook.',
            },
            {
                kicker: 'Presenting',
                title: 'Speaker notes on your phone, and 3D slides',
                body: 'Present any lesson sheet as slides (F5 or ?mode=present). A phone or tablet shows the notes, the timer and the next slide, and can switch to the 3D view (CamMode::World3D).',
            },
            {
                kicker: 'Dragging and refactoring',
                title: 'impl Drag and Alt+press code drags',
                body: 'With impl Drag, dragging a diagram handle rewrites the expression behind it. Alt+press an argument or parameter to see the places it can move to, and every call site follows the move.',
            },
        ],
    },
    {
        slug: 'learners',
        shortLabel: 'Learners',
        title: 'Lifelong learners',
        accent: '#4338ca',
        accentSoft: 'rgba(67, 56, 202, 0.10)',
        accentDark: '#a5b4fc',
        tagline: 'Spaced repetition in ten seconds a day, a 3D memory palace, a focus timer, and notebooks that stay on your device.',
        heroHeadline: 'Remember what you study in a calm space you own.',
        heroCopy: 'Review for ten seconds a day, walk through a 3D memory palace, and keep a private notebook on your own device.',
        previewSummary: 'A personal Memex for years of study. Turn notes into recall cards, place ideas in rooms you can walk through, and keep every file on your device.',
        highlights: [
            'Spaced repetition inside your notes, ten seconds a day',
            'A 3D memory palace with trails between ideas',
            'A focus timer in a private notebook',
        ],
        previewVisual: 'mind-palace',
        appTarget: 'https://app.vannevar.tech/',
        capabilities: [
            {
                id: 'spaced-rep',
                title: 'Spaced repetition in your notes',
                summary: 'Mark a line as you read, and it joins a short daily review. No separate flashcard app.',
                detail: 'The schedule brings each idea back just before you would forget it.',
                visual: 'spaced-rep',
            },
            {
                id: 'mind-palace',
                title: 'A 3D memory palace and trails',
                summary: 'Put ideas in rooms and on trails, after the method of loci and Vannevar Bush.',
                detail: 'Walk from sheet to sheet, so a large subject has a shape you can recall.',
                visual: 'mind-palace',
            },
            {
                id: 'focus-shield',
                title: 'A focus timer',
                summary: 'A timed study session with no badges, streaks or notifications.',
                detail: 'Set the session length and keep only the current sheet in view.',
                visual: 'focus-shield',
            },
            {
                id: 'local-notebook',
                title: 'A notebook on your device',
                summary: 'Sheets, sketches and links save on your device, work offline, and export at any time.',
                detail: 'You need no account to start. When you share, devices sync peer to peer.',
                visual: 'local-notebook',
            },
        ],
        deepFeatures: [
            {
                kicker: '34 keywords',
                title: 'A small language and four books',
                body: 'Start with 14 keywords and work up to all 34 across How to Code, The Lina Book, Work and Drawing. Each exercise has checks that turn green when your answer is right.',
                linkKind: 'vocabulary',
                linkLabel: 'The keyword checklist and the books',
            },
            {
                kicker: 'Library',
                title: 'Open Music Theory, the Engineering Alphabet and classic papers',
                body: 'Open Music Theory (124 chapters, 597-term glossary), the 26 plates of the Engineering Alphabet (Amplifier to Zener Diode), Walk on Stars, 1999 PageRank, E-graphs and the nh context-mixing compressor, all as pages you can run.',
            },
            {
                kicker: 'Direct manipulation',
                title: 'impl Drag and Alt+press code drags',
                body: 'Drag a diagram to rewrite the expression behind it. Alt+press a term in the code to see the refactorings that still type-check.',
            },
            {
                kicker: 'On-device models',
                title: 'Vision, handwriting, search and WebMIDI on your device',
                body: 'A 21.6 MB vision model turns scanned notes and diagrams into tables. Lasso handwriting to turn it into text. Search your notebook by meaning with 768-dimension embeddings. Plug in a MIDI keyboard. All of it runs locally.',
            },
        ],
    },
    {
        slug: 'it-admins',
        shortLabel: 'IT Admins',
        title: 'IT admins and operations',
        accent: '#6d28d9',
        accentSoft: 'rgba(109, 40, 217, 0.10)',
        accentDark: '#c4b5fd',
        tagline: 'Office documents, calls, mail, cron and compute in one encrypted platform that runs on your own machines.',
        heroHeadline: 'One platform in place of seven SaaS bills.',
        heroCopy: 'WebRTC and PSTN calls, encrypted file storage, office documents, programmable email, Lina cron jobs, inbound DIDs and batch compute.',
        previewSummary: 'Vannevar runs on your team’s own devices at no server cost. When you hand storage, compute, phone calls or outside email to our servers, we bill the wholesale cost plus 20%.',
        highlights: [
            'Video and audio calls to peers and to ordinary phone numbers',
            'End-to-end encrypted storage, office files that diff in Git, and Lina cron jobs',
            'Inbound mail and alerts to yourself are free. Pro adds outside mail, DIDs and burst compute',
        ],
        previewVisual: 'it-stack-overview',
        appTarget: 'https://app.vannevar.tech/',
        capabilities: [
            {
                id: 'it-calling',
                title: 'Video and audio calls, including phone numbers',
                summary: 'Call a person by their key over WebRTC, in a browser or on Android, or dial out to an ordinary phone number.',
                detail: 'Peer-to-peer calls are encrypted and cost nothing. Calls to the phone network are on Pro, billed at the carrier’s rate plus 20%.',
                linkKind: 'economics',
                linkLabel: 'Model PSTN calling minutes in Economics',
                visual: 'it-calling',
            },
            {
                id: 'it-storage',
                title: 'Encrypted file storage and backup',
                summary: 'Team documents stay on your own hardware. You can add encrypted hosted sync and backup for the data you choose.',
                detail: 'Each page and file is encrypted on the device before it leaves. The relay and the object store hold data they cannot read.',
                linkKind: 'economics',
                linkLabel: 'Estimate deferred storage costs',
                visual: 'it-storage',
            },
            {
                id: 'it-office',
                title: 'Office files in one .memex format',
                summary: 'Documents, spreadsheets with units, slides and drawings share one format. It diffs in Git and merges when two people edit at once.',
                detail: 'Export PDF/UA, CSV, Parquet, Markdown or static HTML when you need to.',
                linkKind: 'office-sync',
                linkLabel: 'How sync works, in Foundations',
                visual: 'it-office',
            },
            {
                id: 'it-email',
                title: 'Programmable email',
                summary: 'The free tier runs a page when mail arrives (at @vannevar or your own domain), and sends alerts only to your own verified addresses, so it cannot send spam.',
                detail: 'Pro sends mail to anyone, with its own DKIM and SPF, at $0.12 per 1,000 messages (wholesale $0.10 plus 20%).',
                linkKind: 'economics',
                linkLabel: 'Free and Pro email prices',
                visual: 'it-email',
            },
            {
                id: 'it-cron',
                title: 'Cron schedules and Lina jobs',
                summary: 'Write 5-field UTC cron rules, @every intervals and event triggers in a Lina table. An E-Stop halts them, and a job whose inputs have not changed does not run again.',
                detail: 'Each run writes a receipt. Jobs on your own machines cost nothing.',
                linkKind: 'hpc-scheduler',
                linkLabel: 'Scheduling and compute',
                visual: 'it-cron',
            },
            {
                id: 'it-did',
                title: 'Phone numbers (DIDs) for menus and support lines',
                summary: 'Rent numbers on Pro for phone menus, support queues and SMS, routed by signed address books.',
                detail: 'A number costs $1.38 a month (wholesale $1.15 plus 20%). Callers are checked against known keys.',
                linkKind: 'economics',
                linkLabel: 'Price numbers in the cost model',
                visual: 'it-did',
            },
            {
                id: 'it-hpc',
                title: 'Batch compute on your machines and ours',
                summary: 'Batch simulations, builds and GPU kernels run on your own workstations first, and move to hosted workers only when those are busy.',
                detail: 'Results are cached by the hash of their inputs across machines. Lina GPU kernels reach the hardware’s memory bandwidth on WebGPU and Metal.',
                linkKind: 'hpc-scheduler',
                linkLabel: 'GPU speed in Foundations',
                visual: 'it-hpc',
            },
        ],
        deepFeatures: [
            {
                kicker: 'A phone system on a page',
                title: 'Call routing on ~user/dial-route, with an E-Stop',
                body: 'Extension routing is a page (~<handle>/dial-route) with a call simulator. If your page fails, calls fall back to ~vannevar/dial-route. An answering-machine bot and agent::ask questions to a human both sit behind an E-Stop that you own.',
            },
            {
                kicker: 'Post-quantum links',
                title: 'Castle federation with X-Wing and ML-DSA-65',
                body: 'Traffic between castles uses X-Wing (X25519 + ML-KEM-768), Ed25519 with FIPS 204 ML-DSA-65, and AES-256-GCM, so recorded traffic stays safe from a later quantum computer. It passes local loopback tests and is not packaged yet.',
            },
            {
                kicker: 'Audit',
                title: 'Verified streaming, a key log and an access audit',
                body: 'Large media starts playing at once while a service worker checks each 64 KiB BLAKE3 chunk. Each #keys registration goes into a hash-chained log. Access Audit lists every chain of capabilities that can read a sheet.',
            },
            {
                kicker: 'Server host and spend',
                title: 'host/webhost and a ¢/s spend ticker',
                body: 'Serve sans-IO pages behind Tokio, Axum and SQLx, with SQLite migrations, bcrypt auth, encrypted sessions, queues and cron. It works locally and is not packaged yet. A ticker shows API and compute spend in cents per second.',
                linkKind: 'eject',
                linkLabel: 'webhost and ejection',
            },
        ],
    },
    {
        slug: 'curious',
        shortLabel: 'The Curious',
        title: 'The curious',
        accent: '#7c3aed',
        accentSoft: 'rgba(124, 58, 237, 0.11)',
        accentDark: '#c4b5fd',
        tagline: 'Dial 0 to call the Operator, join an open group call, or leave an encrypted voice note.',
        heroHeadline: 'Curious? Dial 0 and call the Operator.',
        heroCopy: 'Dial 0 on this page to ring the Operator in the Vannevar app or the browser. You can also join a group call that is already running, or leave an encrypted voice note.',
        previewSummary: 'Operator 0 is a page that works as a phone line. When the Operator is online, 0 rings them or puts you in the open group call. When they are away, you leave an encrypted voice note.',
        highlights: [
            'Dial 0 with vannevar://dial/0, or in the browser at app.vannevar.tech',
            'Ring the Operator, or join the group call when one is open',
            'When the line is off, leave a voice note that only the Operator can open',
        ],
        previewVisual: 'operator-dial',
        appTarget: 'https://app.vannevar.tech/',
        capabilities: [
            {
                id: 'curious-operator-zero',
                title: 'Dial 0 to ring the Operator directly',
                summary: 'Press 0 to open vannevar://dial/0 in the app, or the dialer in the browser if the app is not installed.',
                detail: 'A call to 0 rings the Operator. If a group call is running on Operator 0, you join it.',
                visual: 'operator-dial',
            },
            {
                id: 'curious-voicemail-mute',
                title: 'Online, muted or away',
                summary: 'The Operator sets the line in the app: online, group call open, muted, or away.',
                detail: 'When the line is away or muted, leave a voice note. It is encrypted on your device and goes to the Operator’s inbox.',
                visual: 'operator-voicemail',
            },
            {
                id: 'curious-play-body',
                title: 'Wave at the camera, play a MIDI keyboard, cut out a photo',
                summary: 'Open the mirror page and your webcam drives the picture through 17 tracked joints. Plug in a MIDI keyboard and a page plays it. Tap ✂ on a photo and the subject lifts out.',
                detail: 'All three run on your own device in the browser. The camera picture and the photo never leave it.',
                visual: 'maker-sensors',
                proof: SENSOR_PROOF,
            },
            {
                id: 'curious-live-tour',
                title: 'Try a sheet without signing up',
                summary: 'Drag a slider, edit a line of Lina or change a GPU shader in your browser. One click resets the sheet.',
                detail: 'To make music, drag across the piano keys or tap a step to change the beat. For the FM-1 synth, press Start in the emulator.',
                visual: 'curious-sandbox',
                proof: [
                    { label: 'Play the FM-1 synth emulator', href: 'https://joakimeriksson.github.io/fm1-emu/?fw=fm1dock' },
                    { label: 'Play the piano', href: 'https://app.vannevar.tech/~nina/music/piano' },
                    { label: 'Build a beat in the sequencer', href: 'https://app.vannevar.tech/~nina/music/seq' },
                ],
            },
            {
                id: 'curious-share-trail',
                title: 'Look at the same sheet together while you talk',
                summary: 'Send a sheet link during a call, and both of you see the same calculations, diagrams or code as they change.',
                detail: 'Keep a copy on your device, or export HTML, PDF or Git files.',
                visual: 'local-notebook',
            },
        ],
        deepFeatures: [
            {
                kicker: 'Programmable phone line',
                title: 'Call routing on a page, agent::ask and an E-Stop',
                body: 'Call routing is a page you can fork. Test rules in the call simulator. If a rule fails, calls fall back to ~vannevar/dial-route. An answering-machine bot sits behind an E-Stop, and a program can stop and ask a human with agent::ask.',
            },
            {
                kicker: 'Brushes and custom cards',
                title: 'The brush studio and #[kind] cards',
                body: 'Fork a paint brush. Its page rewrites the brush’s Lina source as you change the nib angle and wetness. Or define new card kinds with page:: and #[kind].',
            },
            {
                kicker: 'Library',
                title: 'Walk on Stars, PageRank, Open Music Theory and the Engineering Alphabet',
                body: 'Run classic papers, watch the bits per character change in the nh compressor, or read whole books in your browser.',
                linkKind: 'foundations-super',
                linkLabel: 'More in Foundations',
            },
        ],
    },
];

export const PERSONA_MAP: Record<PersonaSlug, Persona> = Object.fromEntries(
    PERSONAS.map((p) => [p.slug, p]),
) as Record<PersonaSlug, Persona>;
