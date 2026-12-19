//! Curated local model catalog for Memex's native LLM bridge.
//!
//! No model weights are bundled in the app binary. Users opt into downloads
//! into `~/Library/Application Support/Memex/models/<id>/` (0700).

use serde_json::{Value, json};

// r[impl host.native.llm-tiers]
/// Logical routing tier exposed to Memex pages and `mlxkit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelTier {
    /// Low-latency, low-power always-ready tier (~2-3 W on ANE).
    Fast,
    /// High-capability multimodal / tool-calling tier (local Metal or LAN peer).
    Deep,
}

impl ModelTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Deep => "deep",
        }
    }

    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("fast" | "ane" | "litert_ane") => Self::Fast,
            Some("deep" | "gpu" | "metal" | "llama_metal" | "lan_peer") => Self::Deep,
            _ => Self::Fast,
        }
    }
}

/// Execution backend for a catalog entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// Prebuilt LiteRT C API targeting Apple Neural Engine.
    LiteRtAne,
    /// Lazy-spawned loopback `llama-server` targeting Apple Silicon Metal.
    LlamaMetal,
    /// Optional remote OpenAI-compatible `llama-server` over Tailscale / prima-tunnel.
    LanPeer,
}

impl Backend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LiteRtAne => "litert_ane",
            Self::LlamaMetal => "llama_metal",
            Self::LanPeer => "lan_peer",
        }
    }
}

/// Curated entry returned by the `catalog` bridge operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub tier: ModelTier,
    pub backend: Backend,
    pub approx_bytes: u64,
    pub approx_power_watts: Option<&'static str>,
    pub license: &'static str,
    pub multimodal: bool,
    pub tool_calling: bool,
    pub context_tokens: u32,
    pub filename: &'static str,
    pub download_url: Option<&'static str>,
    /// Expected lowercase hex SHA-256 once pinned for release distribution.
    /// Empty means the user must supply or verify a manifest digest before use.
    pub sha256: &'static str,
    pub notes: &'static str,
}

impl CatalogEntry {
    pub fn to_json(self) -> Value {
        json!({
            "id": self.id,
            "label": self.label,
            "tier": self.tier.as_str(),
            "backend": self.backend.as_str(),
            "approxBytes": self.approx_bytes,
            "approxPower": self.approx_power_watts,
            "license": self.license,
            "multimodal": self.multimodal,
            "toolCalling": self.tool_calling,
            "contextTokens": self.context_tokens,
            "filename": self.filename,
            "downloadUrl": self.download_url,
            "sha256": (!self.sha256.is_empty()).then_some(self.sha256),
            "notes": self.notes,
        })
    }
}

pub const GEMMA_4_E2B_ID: &str = "gemma-4-e2b";
pub const MUSE_GLIMMER_30B_Q4_ID: &str = "muse-glimmer-30b-q4";
pub const LAN_PEER_ID: &str = "lan-peer";

const CATALOG: [CatalogEntry; 3] = [
    CatalogEntry {
        id: GEMMA_4_E2B_ID,
        label: "Gemma 4 E2B · ANE ~2W",
        tier: ModelTier::Fast,
        backend: Backend::LiteRtAne,
        approx_bytes: 1_800_000_000,
        approx_power_watts: Some("2-3 W"),
        license: "Gemma",
        multimodal: true,
        tool_calling: false,
        context_tokens: 32_768,
        filename: "gemma-4-e2b.litertlm",
        download_url: Some(
            "https://huggingface.co/litert-community/gemma-4-E2B-it-litert-lm/resolve/main/gemma-4-E2B-it.litertlm",
        ),
        sha256: "",
        notes: "Tier-0 multimodal assistant running via optional prebuilt LiteRT ANE runtime.",
    },
    CatalogEntry {
        id: MUSE_GLIMMER_30B_Q4_ID,
        label: "Meta Muse Glimmer 30B · Metal ~18 GB",
        tier: ModelTier::Deep,
        backend: Backend::LlamaMetal,
        approx_bytes: 18_500_000_000,
        approx_power_watts: Some("18-45 W"),
        license: "Apache-2.0",
        multimodal: true,
        tool_calling: true,
        context_tokens: 65_536,
        filename: "muse-glimmer-30b-q4_k_m.gguf",
        download_url: Some(
            "https://huggingface.co/meta-llama/Muse-Glimmer-30B-GGUF/resolve/main/muse-glimmer-30b-q4_k_m.gguf",
        ),
        sha256: "",
        notes: "30B dense multimodal + tool-calling model served by loopback llama-server on Metal.",
    },
    CatalogEntry {
        id: LAN_PEER_ID,
        label: "LAN RTX Peer",
        tier: ModelTier::Deep,
        backend: Backend::LanPeer,
        approx_bytes: 0,
        approx_power_watts: Some("LAN"),
        license: "Remote",
        multimodal: true,
        tool_calling: true,
        context_tokens: 65_536,
        filename: "",
        download_url: None,
        sha256: "",
        notes: "Optional Windows RTX llama-server over Tailscale or host/prima-tunnel; falls back locally when offline.",
    },
];

pub fn catalog_entries() -> &'static [CatalogEntry] {
    &CATALOG
}

pub fn find_entry(id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|entry| entry.id == id)
}

/// Choose the preferred catalog entry for a requested tier, optionally routing
/// `Deep` requests to a healthy configured LAN peer before local Metal.
pub fn select_for_tier(tier: ModelTier, lan_peer_healthy: bool) -> &'static CatalogEntry {
    match tier {
        ModelTier::Fast => find_entry(GEMMA_4_E2B_ID).expect("gemma-4-e2b in catalog"),
        ModelTier::Deep if lan_peer_healthy => {
            find_entry(LAN_PEER_ID).expect("lan-peer in catalog")
        }
        ModelTier::Deep => find_entry(MUSE_GLIMMER_30B_Q4_ID).expect("muse-glimmer in catalog"),
    }
}

/// Explicit fallback target when a remote `LanPeer` cannot be reached.
pub fn fallback_for_lan_peer() -> &'static CatalogEntry {
    find_entry(MUSE_GLIMMER_30B_Q4_ID).expect("muse-glimmer in catalog")
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify host.native.llm-tiers]
    #[test]
    fn catalog_contains_curated_tiers_and_backends() {
        let entries = catalog_entries();
        assert_eq!(entries.len(), 3);

        let gemma = find_entry(GEMMA_4_E2B_ID).expect("gemma present");
        assert_eq!(gemma.tier, ModelTier::Fast);
        assert_eq!(gemma.backend, Backend::LiteRtAne);
        assert!(gemma.multimodal);
        assert!(gemma.approx_bytes > 1_000_000_000 && gemma.approx_bytes < 3_000_000_000);

        let muse = find_entry(MUSE_GLIMMER_30B_Q4_ID).expect("muse present");
        assert_eq!(muse.tier, ModelTier::Deep);
        assert_eq!(muse.backend, Backend::LlamaMetal);
        assert_eq!(muse.license, "Apache-2.0");
        assert!(muse.multimodal && muse.tool_calling);
        assert!(muse.approx_bytes > 15_000_000_000 && muse.approx_bytes < 22_000_000_000);

        let peer = find_entry(LAN_PEER_ID).expect("lan-peer present");
        assert_eq!(peer.tier, ModelTier::Deep);
        assert_eq!(peer.backend, Backend::LanPeer);
        assert_eq!(peer.download_url, None);
    }

    #[test]
    fn tier_selection_prefers_healthy_lan_peer_and_falls_back_to_metal() {
        assert_eq!(select_for_tier(ModelTier::Fast, false).id, GEMMA_4_E2B_ID);
        assert_eq!(select_for_tier(ModelTier::Fast, true).id, GEMMA_4_E2B_ID);
        assert_eq!(select_for_tier(ModelTier::Deep, true).id, LAN_PEER_ID);
        assert_eq!(
            select_for_tier(ModelTier::Deep, false).id,
            MUSE_GLIMMER_30B_Q4_ID
        );
        assert_eq!(fallback_for_lan_peer().id, MUSE_GLIMMER_30B_Q4_ID);
    }

    #[test]
    fn tier_parser_handles_aliases() {
        assert_eq!(ModelTier::parse(Some("fast")), ModelTier::Fast);
        assert_eq!(ModelTier::parse(Some("ANE")), ModelTier::Fast);
        assert_eq!(ModelTier::parse(Some("deep")), ModelTier::Deep);
        assert_eq!(ModelTier::parse(Some("metal")), ModelTier::Deep);
        assert_eq!(ModelTier::parse(Some("lan_peer")), ModelTier::Deep);
        assert_eq!(ModelTier::parse(None), ModelTier::Fast);
    }
}
