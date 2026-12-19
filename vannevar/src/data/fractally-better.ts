// The 12 facets for the diamond and /foundations, the numbers for the
// 3.5M-game chess GPU benchmark, the 1M-entity ECS vs. Rust Bevy
// benchmark numbers, and the Apple M3 Max Trapping Rain Water benchmark
// numbers (Lina VM interpreter, C++20, and Shokado Native Metal AIR).

export type ClusterId = 'language' | 'data-speed' | 'studio-sync' | 'proof-class';

export interface FacetCluster {
  id: ClusterId;
  label: string;
  short: string;
  color: string;
  rgb: [number, number, number];
  side: 'left' | 'right';
  slotY: number;
  summary: string;
}

export interface FractalFacet {
  num: number;
  id: string;
  cluster: ClusterId;
  chip: string;
  replaces: string;
  title: string;
  shortDesc: string;
  color: string;
  rgb: [number, number, number];
  pos: [number, number, number];
  yaw: number;
  pitch: number;
}

export const FACET_CLUSTERS: FacetCluster[] = [
  {
    id: 'language',
    label: 'Language and notation',
    short: 'Language',
    color: '#70b8ff',
    rgb: [0.44, 0.72, 1.0],
    side: 'left',
    slotY: 0.27,
    summary: 'Many compile targets, units, Unicode and color, and tables in the language.',
  },
  {
    id: 'studio-sync',
    label: 'Studio and sync',
    short: 'Studio and sync',
    color: '#f385d1',
    rgb: [0.95, 0.52, 0.82],
    side: 'left',
    slotY: 0.73,
    summary: 'Drawing, music and games together, encrypted office files, and CRDTs with rollback netcode.',
  },
  {
    id: 'proof-class',
    label: 'Checks and classroom',
    short: 'Checks and class',
    color: '#45d9b8',
    rgb: [0.27, 0.85, 0.72],
    side: 'right',
    slotY: 0.27,
    summary: 'MC/DC, fuzzing, mutation testing, Tape Replay, and CS in the browser.',
  },
  {
    id: 'data-speed',
    label: 'Data and speed',
    short: 'Data and speed',
    color: '#fcbe57',
    rgb: [0.99, 0.74, 0.34],
    side: 'right',
    slotY: 0.73,
    summary: 'PRQL pipelines, Ascent Datalog, and GPU kernels written in Lina.',
  },
];

export const FRACTAL_FACETS: FractalFacet[] = [
  {
    num: 1,
    id: 'facet-scripting',
    cluster: 'language',
    chip: 'Scripting',
    replaces: 'Better than your scripting language',
    title: 'GPU shaders, Rust, TypeScript, interpreter and JIT',
    shortDesc: 'Compiles to GPU shaders, Rust and TypeScript. While you edit, the interpreter and JIT rerun at once.',
    color: '#70b8ff',
    rgb: [0.44, 0.72, 1.0],
    pos: [-0.30, 0.24, 0.16],
    yaw: 0.42,
    pitch: 0.20,
  },
  {
    num: 2,
    id: 'facet-units-editor',
    cluster: 'language',
    chip: 'Units & editor',
    replaces: 'Better than your programming language',
    title: 'Units, a live editor, references by hash',
    shortDesc: 'Checked units and exact base-10 money. Drag numbers in the code, read values in the margin, and pin imports by hash.',
    color: '#5cc8ff',
    rgb: [0.36, 0.78, 1.0],
    pos: [-0.42, 0.08, 0.22],
    yaw: 0.56,
    pitch: 0.10,
  },
  {
    num: 3,
    id: 'facet-unicode-color',
    cluster: 'language',
    chip: 'Unicode & color',
    replaces: 'Better than your programming language',
    title: 'Unicode notation and oklch color',
    shortDesc: 'Write Δθ, Σ and ≤ in the code, and colors as oklch values.',
    color: '#93c5fd',
    rgb: [0.58, 0.77, 0.99],
    pos: [-0.18, 0.30, -0.18],
    yaw: 0.78,
    pitch: 0.24,
  },
  {
    num: 4,
    id: 'facet-tables',
    cluster: 'language',
    chip: 'Tables',
    replaces: 'Better than your programming language',
    title: 'Tables in the language',
    shortDesc: 'Typed tables with unit columns are part of the language, after the clay ledgers of Uruk.',
    color: '#818cf8',
    rgb: [0.51, 0.55, 0.97],
    pos: [-0.34, 0.14, -0.10],
    yaw: 0.28,
    pitch: 0.16,
  },
  {
    num: 5,
    id: 'facet-data',
    cluster: 'data-speed',
    chip: 'PRQL & Datalog',
    replaces: 'Better than your database or data lake',
    title: 'PRQL pipelines and Ascent Datalog',
    shortDesc: 'Queries as PRQL pipelines, and recursive rules in Ascent Datalog.',
    color: '#fbbf24',
    rgb: [0.98, 0.75, 0.14],
    pos: [0.34, -0.22, 0.20],
    yaw: -0.50,
    pitch: -0.06,
  },
  {
    num: 6,
    id: 'facet-drawing',
    cluster: 'studio-sync',
    chip: 'Studio',
    replaces: 'Better than your drawing app',
    title: 'Drawing, music, visuals and games together',
    shortDesc: 'Play music in the picture you draw while friends draw beside you, code visuals, and turn them into a game.',
    color: '#f385d1',
    rgb: [0.95, 0.52, 0.82],
    pos: [-0.34, -0.20, 0.20],
    yaw: 0.48,
    pitch: -0.05,
  },
  {
    num: 7,
    id: 'facet-office',
    cluster: 'studio-sync',
    chip: 'Encrypted office',
    replaces: 'Better than your personal office suite',
    title: 'Encrypted and synced peer to peer',
    shortDesc: 'Sheets, tables and drawings are encrypted on the device and sync peer to peer between your own devices.',
    color: '#e879f9',
    rgb: [0.91, 0.47, 0.98],
    pos: [-0.22, -0.44, 0.14],
    yaw: 0.34,
    pitch: -0.14,
  },
  {
    num: 8,
    id: 'facet-netcode',
    cluster: 'studio-sync',
    chip: 'CRDT and rollback',
    replaces: 'Better than your networked-app stack',
    title: 'CRDTs, rollback netcode and simulation',
    shortDesc: 'CRDTs for documents, rollback netcode for games, and a deterministic simulator that fuzzes both.',
    color: '#c4b5fd',
    rgb: [0.77, 0.71, 0.99],
    pos: [-0.14, -0.58, -0.10],
    yaw: 0.64,
    pitch: -0.18,
  },
  {
    num: 9,
    id: 'facet-verification',
    cluster: 'proof-class',
    chip: 'Verification',
    replaces: 'Better than your application platform',
    title: 'MC/DC, fuzzing, differential and mutation testing',
    shortDesc: 'MC/DC coverage, fuzzing, differential and mutation testing, and check and ensures contracts.',
    color: '#45d9b8',
    rgb: [0.27, 0.85, 0.72],
    pos: [0.30, 0.24, 0.16],
    yaw: -0.42,
    pitch: 0.20,
  },
  {
    num: 10,
    id: 'facet-teaching',
    cluster: 'proof-class',
    chip: 'Tape replay',
    replaces: 'Better than your teaching platform',
    title: 'Keystroke-level Tape Replay',
    shortDesc: 'Replay every keystroke from first draft to final check, and see whether the work was written or pasted.',
    color: '#2dd4bf',
    rgb: [0.18, 0.83, 0.75],
    pos: [0.40, 0.08, 0.18],
    yaw: -0.58,
    pitch: 0.12,
  },
  {
    num: 11,
    id: 'facet-cs-toolchain',
    cluster: 'proof-class',
    chip: 'CS in the browser',
    replaces: 'Better than your CS class toolchain',
    title: 'Nothing to install',
    shortDesc: 'Open a link and compile code, shaders, proofs and tables, with no toolchain, Makefile or Docker image to set up.',
    color: '#34d399',
    rgb: [0.20, 0.83, 0.60],
    pos: [0.22, 0.30, -0.16],
    yaw: -0.76,
    pitch: 0.24,
  },
  {
    num: 12,
    id: 'facet-speed',
    cluster: 'data-speed',
    chip: 'GPU speed',
    replaces: 'Better than your tool on raw speed',
    title: 'From the GPU straight to the problem',
    shortDesc: '3.5M chess games scanned in 1.20 ms in Chrome WebGPU (0.263 ms on native Metal AIR). That is 7.68x faster than in-memory DuckDB and 1,641x faster than 14-core mawk on the same M3 Max.',
    color: '#fcbe57',
    rgb: [0.99, 0.74, 0.34],
    pos: [0.20, -0.52, 0.14],
    yaw: -0.26,
    pitch: -0.14,
  },
];

export interface DrakeBenchmarkRow {
  label: string;
  platform: string;
  wallMs: string;
  vsDrakeTuned: string;
  vsSameMacMawk: string;
  vsDuckDbParquet: string;
  vsDuckDbRam: string;
  highlight?: boolean;
}

export const DRAKE_HARDWARE_SPEC = {
  testMachine: 'Apple M3 Max (Mac15,11, 14-core CPU [10P+4E], 30-core GPU, 36 GB unified memory)',
  testBandwidthGbps: 300,
  testFp32Tflops: 10.6,
  drakeBaseline: '2014 quad-core Intel Haswell mobile i7 (DDR3L-1600 dual-channel; exact SKU omitted in original post)',
  drakeBandwidthGbps: 25.6,
  drakeFp32Tflops: 0.2,
  bandwidthRatio: '11.72×',
  fp32Ratio: '53.0×',
  empiricalMawk1CoreMs: '3,853.8 ms',
  empiricalMawk1CoreRatio: '3.11×',
  empiricalMawk14CoreMs: '431.5 ms',
  empiricalMawk14CoreMinMs: '388.2 ms',
  empiricalMawkMultiplier: '2.64×',
  duckDbVersion: 'DuckDB v2.0.1 (14 CPU threads)',
  duckDbCsvMs: '62.42 ms',
  duckDbParquetMs: '5.75 ms',
  duckDbParquetFilterMs: '16.76 ms',
  duckDbRamMs: '2.02 ms',
  duckDbRamFilterMs: '9.34 ms',
  rawPgnMb: '1,502.1 MB',
  parquetMb: '13.0 MB (ZSTD)',
  vortexMb: '13.13 MB (113.9× smaller)',
  skdcolMb: '14.00 MB (107.3× smaller, 1 u32/game, nothing to decode)',
  scale80xWallMs: '4.437 ms',
  scale80xGpuMs: '4.268 ms',
  scale80xGbps: '262.4 GB/s',
  scale80xPctPeak: '87.5%',
  scale80xVsCluster: '23.1×',
  airVsMawk14Core: '1,641×',
  webGpuVsMawk14Core: '360×',
  airVsDuckDbParquet: '21.9×',
  airVsDuckDbRam: '7.68×',
  airVsDuckDbRamFilter: '35.5×',
  webGpuVsDuckDbParquet: '4.79×',
  webGpuVsDuckDbRam: '1.68×',
};

export interface DrakeLogBar {
  labelTop: string;
  labelBottom: string;
  ms: number;
  display: string;
  group: 'legacy' | 'unix' | 'duckdb' | 'lina' | 'lina-hero';
}

export const DRAKE_LOG_BARS: DrakeLogBar[] = [
  { labelTop: 'Hadoop', labelBottom: '7-node · 2014', ms: 1560000, display: '26 min', group: 'legacy' },
  { labelTop: 'Mac awk', labelBottom: 'M3 Max PGN', ms: 69500, display: '69.5 s', group: 'unix' },
  { labelTop: 'Drake 2014', labelBottom: 'initial mawk', ms: 12000, display: '12 s', group: 'legacy' },
  { labelTop: 'Mac mawk', labelBottom: '1-core PGN', ms: 3853.8, display: '3.85 s', group: 'unix' },
  { labelTop: 'Drake 2014', labelBottom: 'tuned mawk', ms: 1140, display: '1.14 s', group: 'legacy' },
  { labelTop: 'Mac mawk', labelBottom: '14-core PGN', ms: 431.5, display: '431.5 ms', group: 'unix' },
  { labelTop: 'DuckDB', labelBottom: 'CSV (14t)', ms: 62.42, display: '62.4 ms', group: 'duckdb' },
  { labelTop: 'DuckDB', labelBottom: 'Parquet (14t)', ms: 5.75, display: '5.75 ms', group: 'duckdb' },
  { labelTop: 'DuckDB', labelBottom: 'warm RAM', ms: 2.02, display: '2.02 ms', group: 'duckdb' },
  { labelTop: 'Lina WebGPU', labelBottom: 'Chrome', ms: 1.2, display: '1.20 ms', group: 'lina' },
  { labelTop: 'Lina Metal', labelBottom: 'Native AIR', ms: 0.263, display: '0.263 ms', group: 'lina-hero' },
];

export const DRAKE_BENCHMARK_ROWS: DrakeBenchmarkRow[] = [
  {
    label: 'Adam Drake 2014 Unix mawk (initial)',
    platform: '2014 laptop CPU · 1-core raw PGN (1,502 MB)',
    wallMs: '12,000 ms',
    vsDrakeTuned: '0.10×',
    vsSameMacMawk: '0.04×',
    vsDuckDbParquet: '—',
    vsDuckDbRam: '—',
  },
  {
    label: 'Adam Drake 2014 Unix mawk (tuned)',
    platform: '2014 laptop CPU · parallel raw PGN (1,502 MB)',
    wallMs: '1,140 ms',
    vsDrakeTuned: '1×',
    vsSameMacMawk: '0.38×',
    vsDuckDbParquet: '—',
    vsDuckDbRam: '—',
  },
  {
    label: 'Same-Mac LC_ALL=C mawk (1-core)',
    platform: 'M3 Max 1 P-core · raw PGN (1,502 MB)',
    wallMs: '3,853.8 ms',
    vsDrakeTuned: '0.30×',
    vsSameMacMawk: '0.11×',
    vsDuckDbParquet: '—',
    vsDuckDbRam: '—',
  },
  {
    label: 'Same-Mac LC_ALL=C mawk (tuned 14-core)',
    platform: 'M3 Max xargs -P 14 · raw PGN (1,502 MB · 2.64× vs. 2014)',
    wallMs: '431.5 ms',
    vsDrakeTuned: '2.64×',
    vsSameMacMawk: '1×',
    vsDuckDbParquet: '0.01×',
    vsDuckDbRam: '0.005×',
  },
  {
    label: 'Same-Mac DuckDB v2.0.1 (Parquet scan)',
    platform: 'M3 Max 14 CPU threads · 13.0 MB ZSTD Parquet (WHERE + GROUP BY)',
    wallMs: '5.75 ms',
    vsDrakeTuned: '198×',
    vsSameMacMawk: '75.0×',
    vsDuckDbParquet: '1×',
    vsDuckDbRam: '0.35×',
  },
  {
    label: 'Same-Mac DuckDB v2.0.1 (warm in-memory)',
    platform: 'M3 Max 14 CPU threads · warm RAM table (9.34 ms for 5-counter FILTER)',
    wallMs: '2.02 ms',
    vsDrakeTuned: '564×',
    vsSameMacMawk: '214×',
    vsDuckDbParquet: '2.85×',
    vsDuckDbRam: '1×',
  },
  {
    label: 'Lina in Chrome WebGPU (shokado-wasm)',
    platform: 'M3 Max browser WebGPU · 14.0 MB .skdcol (all 5 counters)',
    wallMs: '1.20 ms',
    vsDrakeTuned: '950×',
    vsSameMacMawk: '360×',
    vsDuckDbParquet: '4.79×',
    vsDuckDbRam: '1.68×',
    highlight: true,
  },
  {
    label: 'Lina via wgpu Metal (warm VRAM)',
    platform: 'M3 Max native wgpu · 14.0 MB .skdcol (all 5 counters)',
    wallMs: '0.73 ms',
    vsDrakeTuned: '1,562×',
    vsSameMacMawk: '591×',
    vsDuckDbParquet: '7.88×',
    vsDuckDbRam: '2.77×',
  },
  {
    label: 'Lina Native Metal AIR (mmap zero-copy)',
    platform: 'M3 Max Metal AIR · 14.0 MB .skdcol (0.105 ms GPU · all 5 counters)',
    wallMs: '0.263 ms',
    vsDrakeTuned: '4,335×',
    vsSameMacMawk: '1,641×',
    vsDuckDbParquet: '21.9×',
    vsDuckDbRam: '7.68×',
    highlight: true,
  },
];

export interface EcsLogBar {
  mode: string;
  labelTop: string;
  labelBottom: string;
  ms: number;
  display: string;
  eps: string;
  vsFastest: string;
  group: 'cpu' | 'bevy' | 'fused' | 'lina' | 'lina-hero';
}

export const ECS_BENCH_SPEC = {
  machine: 'Apple M3 Max (14 CPU cores, 30 GPU cores, 36 GB unified memory, Metal 4)',
  entities: '1,000,000',
  frames: '300',
  systems: 'gravity, integrate, bounce (f32)',
  mask: 'every 10th entity tagged Frozen (ecs_mask)',
  command:
    'cargo run --release --features bevy,metal-air -- --entities 1000000 --frames 300 --modes oop,soa_systems,soa_fused,soa_fused_mt,bevy,bevy_par,wgpu,metal_air,dxil',
  commandDir: 'host/shokado-cluster/ecs-bench',
  checksum: '624272812.368',
  maxDiff: '0',
  bevyDelta: '2.0e-6',
  vmLanes: 16,
  wgpuLowerMs: '1.248 ms',
  wgpuUploadMs: '2.491 ms',
  wgpuBytes: '2,180 B WGSL',
  airLowerMs: '1.902 ms',
  airBytes: '2,733 B AIR blob',
  airSlots: '0..5',
  dxilLowerMs: '0.876 ms',
  dxilBytes: '3,036 B DXIL blob',
  vsOop: '27.2×',
  vsBevy1T: '27.1×',
  vsBevy14T: '6.6×',
  vsFused14T: '4.2×',
  vsWgpu: '1.8×',
};

export const ECS_LOG_BARS: EcsLogBar[] = [
  {
    mode: 'oop',
    labelTop: 'OOP CPU',
    labelBottom: '1 thread',
    ms: 1.974,
    display: '1.9740 ms',
    eps: '506.6M/s',
    vsFastest: '27.2×',
    group: 'cpu',
  },
  {
    mode: 'bevy',
    labelTop: 'Rust Bevy',
    labelBottom: 'bevy_ecs 0.19.1 · 1T',
    ms: 1.9691,
    display: '1.9691 ms',
    eps: '507.8M/s',
    vsFastest: '27.1×',
    group: 'bevy',
  },
  {
    mode: 'bevy_par',
    labelTop: 'Rust Bevy',
    labelBottom: 'par_iter_mut · 14T',
    ms: 0.4833,
    display: '0.4833 ms',
    eps: '2.07B/s',
    vsFastest: '6.6×',
    group: 'bevy',
  },
  {
    mode: 'soa_fused_mt',
    labelTop: 'Fused SoA',
    labelBottom: 'CPU · 14T',
    ms: 0.3079,
    display: '0.3079 ms',
    eps: '3.25B/s',
    vsFastest: '4.2×',
    group: 'fused',
  },
  {
    mode: 'wgpu',
    labelTop: 'Lina WGSL',
    labelBottom: 'wgpu Metal',
    ms: 0.1337,
    display: '0.1337 ms',
    eps: '7.48B/s',
    vsFastest: '1.8×',
    group: 'lina',
  },
  {
    mode: 'metal_air',
    labelTop: 'Lina Metal',
    labelBottom: 'Native AIR',
    ms: 0.0727,
    display: '0.0727 ms',
    eps: '13.75B/s',
    vsFastest: '1.0×',
    group: 'lina-hero',
  },
];

export interface RainWaterLogBar {
  mode: string;
  labelTop: string;
  labelBottom: string;
  ms: number;
  display: string;
  gbps: string;
  vsFastest: string;
  group: 'lina-vm' | 'cpp' | 'cpp-opt' | 'lina-hero';
}

// r[impl bench.rain-water.homepage]
// Real Apple M3 Max measurements from tools/rain-bench/run_m3_bench.sh
// (N=10M and N=100M bars, seed 2654435769, exact u64 checksum agreement).
export const RAIN_WATER_SPEC = {
  machine: 'Apple M3 Max (14 CPU cores, 30 GPU cores, 36 GB unified memory, Metal 4)',
  bars10m: '10,000,000',
  bars100m: '100,000,000',
  seed: '2654435769',
  heightRange: '0..1023 (u32, xorshift32)',
  warmupRuns: '30 warmup / 30 timed runs (C++20 & Metal AIR); 5/10 at 10M and 0/1 at 100M (Lina VM)',
  commandDir: 'tools/rain-bench',
  command: 'N=100000000 WARMUP=30 RUNS=30 LINA_WARMUP=0 LINA_RUNS=1 ./run_m3_bench.sh',
  linaWords: 'h.running(max).zip(h.running_back(max), min).zip(h, -).sum()',
  linaGlyphs: 'h.🏃‍➡️(max).🤐(h.🏃(max), min).🤐(h, -).sum()',
  checksum10m: '5116974418',
  checksum100m: '51153357956',
  maxDiff: '0',
  airPasses: '4 Shokado IR kernels (block 1024, superblock 256)',
  airBytes: '10,322 B AIR',
  lowerMs: '5.51 ms',
  gpu100mMs: '3.23 ms',
  gpu100mGbps: '123.8 GB/s',
  wall10mAirMs: '0.653 ms',
  wall10mAirGbps: '61.2 GB/s',
  wall10mTwoPtrMs: '5.59 ms',
  wall10mNumericMs: '7.50 ms',
  wall10mLinaVmMs: '7,330.5 ms',
  vsNumericScan: '20.2×',
  vsTwoPointer: '15.6×',
  vsNumericScan10m: '11.5×',
  vsTwoPointer10m: '8.6×',
};

export const RAIN_WATER_LOG_BARS: RainWaterLogBar[] = [
  {
    mode: 'lina_vm',
    labelTop: 'Lina VM 1-liner',
    labelBottom: 'interpreter · words/glyphs',
    ms: 74108.0,
    display: '74.1 s',
    gbps: '0.0054 GB/s',
    vsFastest: '21,651×',
    group: 'lina-vm',
  },
  {
    mode: 'cpp_numeric_scan',
    labelTop: 'C++20 <numeric>',
    labelBottom: 'inclusive_scan · 1T',
    ms: 69.201,
    display: '69.20 ms',
    gbps: '5.78 GB/s',
    vsFastest: '20.2×',
    group: 'cpp',
  },
  {
    mode: 'cpp_two_pointer',
    labelTop: 'C++20 2-pointer',
    labelBottom: 'O(1) space · 1T',
    ms: 53.4286,
    display: '53.43 ms',
    gbps: '7.49 GB/s',
    vsFastest: '15.6×',
    group: 'cpp-opt',
  },
  {
    mode: 'metal_air_4pass',
    labelTop: 'Lina Metal',
    labelBottom: 'Native AIR · 4-pass',
    ms: 3.4228,
    display: '3.42 ms',
    gbps: '116.9 GB/s',
    vsFastest: '1.0×',
    group: 'lina-hero',
  },
];
