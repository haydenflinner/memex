// Transparent deployment burn-rate ledger and interactive deferred-server pricing model.
// Shared identically between vannevar/ and site/.

export type BurnCategory = 'ai-compute' | 'infrastructure';

export interface BurnLineItem {
    id: string;
    label: string;
    category: BurnCategory;
    categoryLabel: string;
    monthlyUsd: number;
    basis: 'Stated plan' | 'Operational baseline';
    color: string;
    detail: string;
}

export const BURN_LINE_ITEMS: BurnLineItem[] = [
    {
        id: 'ai-seats',
        label: 'AI engineering subscriptions (3 seats)',
        category: 'ai-compute',
        categoryLabel: 'Development & AI compute',
        monthlyUsd: 600,
        basis: 'Stated plan',
        color: '#9f0f80',
        detail: 'Three flat-rate coding and reasoning plans ($200/mo each) powering daily compiler, runtime, and verification work.',
    },
    {
        id: 'ai-burst',
        label: 'On-demand AI API & evaluation sweeps',
        category: 'ai-compute',
        categoryLabel: 'Development & AI compute',
        monthlyUsd: 120,
        basis: 'Operational baseline',
        color: '#6d28d9',
        detail: 'Metered evaluation bursts, regression harness sweeps, and multimodal test runs beyond flat-rate seat quotas.',
    },
    {
        id: 'vps-relay',
        label: 'Keeper VPS, Iroh QUIC relay & NixOS build node',
        category: 'infrastructure',
        categoryLabel: 'Infrastructure & servers',
        monthlyUsd: 80,
        basis: 'Operational baseline',
        color: '#1d4ed8',
        detail: 'OVH Debian keeper and Iroh QUIC relay host plus the shared 8-core / 62 GB NixOS remote build and verification worker.',
    },
    {
        id: 'telephony-mail',
        label: 'Telephony DID reserve & outbound DKIM mail relay',
        category: 'infrastructure',
        categoryLabel: 'Infrastructure & servers',
        monthlyUsd: 60,
        basis: 'Operational baseline',
        color: '#0f766e',
        detail: 'Wholesale SIP trunking, inbound DID number pool, and isolated transactional outbound mail infrastructure.',
    },
    {
        id: 'storage-edge',
        label: 'Encrypted object storage (R2), edge CDN & DNS/TLS',
        category: 'infrastructure',
        categoryLabel: 'Infrastructure & servers',
        monthlyUsd: 20,
        basis: 'Operational baseline',
        color: '#c2410c',
        detail: 'Cloudflare R2 encrypted blob mirror, static edge distribution, DNS, and automated TLS certificate management.',
    },
];

export const SECONDS_PER_MONTH = 30 * 24 * 3600; // 2,592,000 s

export const BURN_TOTAL_MONTHLY_USD = BURN_LINE_ITEMS.reduce((sum, item) => sum + item.monthlyUsd, 0);
export const BURN_INFRA_MONTHLY_USD = BURN_LINE_ITEMS
    .filter((i) => i.category === 'infrastructure')
    .reduce((sum, item) => sum + item.monthlyUsd, 0);
export const BURN_AI_MONTHLY_USD = BURN_LINE_ITEMS
    .filter((i) => i.category === 'ai-compute')
    .reduce((sum, item) => sum + item.monthlyUsd, 0);
export const BURN_CENTS_PER_SEC = (BURN_TOTAL_MONTHLY_USD * 100) / SECONDS_PER_MONTH;
export const BURN_USD_PER_HOUR = (BURN_CENTS_PER_SEC * 3600) / 100;

// Real telemetry snapshot read directly from host/web/lessons/agent-token-usage.lit (as of 2026-12-09).
export const TELEMETRY_SNAPSHOT = {
    asOfDate: '2026-12-09',
    windowLabel: 'Nov 2 to Dec 9, 2026 (38 days)',
    totalTokensLabel: '63.6B',
    outputTokensLabel: '210.7M',
    agentHoursLabel: '1,443.2 hrs',
    orchestrationSessions: 382,
    spawnedRuns: 7178,
};

export interface PricingRateRow {
    id: string;
    label: string;
    unit: string;
    freeIncluded: string;
    wholesaleUsd: number;
    billedUsd: number;
    notes: string;
}

export const MARGIN_MULTIPLIER = 1.2; // Wholesale + transparent 20% margin
export const PRO_BASE_PER_SEAT_USD = 6.0;
export const FREE_STORAGE_ALLOWANCE_GB = 10;

export const PRICING_RATES: PricingRateRow[] = [
    {
        id: 'local',
        label: 'Local-first sheets, Lina/GPU compute & P2P sync',
        unit: 'unlimited',
        freeIncluded: 'Unlimited ($0)',
        wholesaleUsd: 0,
        billedUsd: 0,
        notes: 'Runs on your laptops, tablets, and phones. Zero server load on Vannevar.',
    },
    {
        id: 'inbound-mail',
        label: 'Inbound email triggers & verified self-alerts',
        unit: 'events',
        freeIncluded: 'Free tier ($0)',
        wholesaleUsd: 0,
        billedUsd: 0,
        notes: 'Free inbound triggers plus outbound email strictly to your own verified email addresses (anti-spam by construction).',
    },
    {
        id: 'storage',
        label: 'Deferred encrypted cloud storage & backup',
        unit: 'per GB / mo',
        freeIncluded: '10 GB free',
        wholesaleUsd: 0.015,
        billedUsd: 0.018,
        notes: 'Client-side sealed before upload. R2/B2 wholesale ($0.015/GB) + 20% margin.',
    },
    {
        id: 'vcpu',
        label: 'Deferred server / batch CPU compute',
        unit: 'per vCPU-hr',
        freeIncluded: 'Run locally ($0)',
        wholesaleUsd: 0.03,
        billedUsd: 0.036,
        notes: 'Only billed when you offload scheduled cron or batch jobs to Vannevar workers.',
    },
    {
        id: 'gpu',
        label: 'Deferred HPC / GPU compute',
        unit: 'per GPU-hr',
        freeIncluded: 'Local WebGPU ($0)',
        wholesaleUsd: 0.55,
        billedUsd: 0.66,
        notes: 'On-demand cloud GPU workers when a batch workload outgrows local silicon.',
    },
    {
        id: 'outbound-email',
        label: 'Pro external outbound email',
        unit: 'per 1,000 msgs',
        freeIncluded: 'Self-alerts free',
        wholesaleUsd: 0.1,
        billedUsd: 0.12,
        notes: 'Dedicated DKIM/SPF isolation at SES-class wholesale ($0.10/1k) + 20% margin.',
    },
    {
        id: 'dids',
        label: 'Pro inbound phone numbers (DIDs)',
        unit: 'per number / mo',
        freeIncluded: 'Pro add-on',
        wholesaleUsd: 1.15,
        billedUsd: 1.38,
        notes: 'Dedicated programmable numbers for IVR, support routing, and voice/SMS flows.',
    },
    {
        id: 'pstn',
        label: 'PSTN calling minutes (real phone network)',
        unit: 'per minute',
        freeIncluded: 'WebRTC P2P free',
        wholesaleUsd: 0.01,
        billedUsd: 0.012,
        notes: 'Peer WebRTC audio/video is $0. Only PSTN carrier minutes incur pass-through cost.',
    },
];

export interface ModelerPreset {
    id: string;
    label: string;
    summary: string;
    seats: number;
    localSharePct: number;
    storageGb: number;
    vcpuHrs: number;
    gpuHrs: number;
    outboundEmailK: number;
    dids: number;
    pstnMins: number;
    proEnabled: boolean;
}

export const MODELER_PRESETS: ModelerPreset[] = [
    {
        id: 'solo',
        label: 'Solo local-first (1)',
        summary: 'All sheets, compute, and P2P sync stay on your devices. $0/mo.',
        seats: 1,
        localSharePct: 100,
        storageGb: 5,
        vcpuHrs: 0,
        gpuHrs: 0,
        outboundEmailK: 0,
        dids: 0,
        pstnMins: 0,
        proEnabled: false,
    },
    {
        id: 'studio',
        label: 'Small team (15)',
        summary: '15 seats with E2E backup, 2 support DIDs, and light scheduled jobs.',
        seats: 15,
        localSharePct: 80,
        storageGb: 150,
        vcpuHrs: 40,
        gpuHrs: 4,
        outboundEmailK: 10,
        dids: 2,
        pstnMins: 300,
        proEnabled: true,
    },
    {
        id: 'org',
        label: 'IT org (50)',
        summary: '50 seats replacing Workspace, Zoom, Slack, Dropbox, Postmark, Twilio, and cron.',
        seats: 50,
        localSharePct: 75,
        storageGb: 500,
        vcpuHrs: 150,
        gpuHrs: 15,
        outboundEmailK: 50,
        dids: 5,
        pstnMins: 1200,
        proEnabled: true,
    },
    {
        id: 'enterprise',
        label: 'Enterprise (250)',
        summary: '250 seats with multi-terabyte encrypted sync, 20 DIDs, and batch HPC bursts.',
        seats: 250,
        localSharePct: 70,
        storageGb: 2500,
        vcpuHrs: 800,
        gpuHrs: 60,
        outboundEmailK: 250,
        dids: 20,
        pstnMins: 6000,
        proEnabled: true,
    },
];
