//! Optional write-back client to a Nina `thin` bridge (`POST /agent/issue`).
//!
//! Keeps the state split explicit: operational state (rate limits, notification
//! claims, queues) stays in SQLite, while human-owned submission rows can flow
//! back into a live Nina page `data` card via keyed, idempotent `table_append`.

use serde::{Deserialize, Serialize};
use serde_json::json;

/// Configuration for writing page-owned state back to a Nina `thin` body.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeConfig {
    /// Base URL of the `thin` bridge, e.g. `http://127.0.0.1:4110`.
    pub url: String,
    /// Bearer token for the bridge (never logged or passed to Mimas).
    pub token: String,
    /// Optional default target page for waitlist write-back.
    #[serde(default)]
    pub waitlist_page: Option<String>,
    /// Optional default target `data` card ID for waitlist write-back.
    #[serde(default)]
    pub waitlist_card: Option<String>,
}

/// Client for sending keyed `table_append` ops to a `thin` bridge.
#[derive(Debug, Clone)]
pub struct BridgeClient {
    cfg: BridgeConfig,
    http: reqwest::Client,
}

impl BridgeClient {
    pub fn new(cfg: BridgeConfig) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .map_err(|e| format!("bridge http client: {e}"))?;
        Ok(Self { cfg, http })
    }

    pub fn config(&self) -> &BridgeConfig {
        &self.cfg
    }

    /// Append one CSV/TSV row to `card` on `page` with an `idempotency_key`.
    pub async fn table_append(
        &self,
        page: &str,
        card: &str,
        row: &str,
        idempotency_key: &str,
    ) -> Result<(), String> {
        let endpoint = format!("{}/agent/issue", self.cfg.url.trim_end_matches('/'));
        let payload = json!({
            "op": "table_append",
            "page": page,
            "card": card,
            "rows": [row],
            "idempotency_key": idempotency_key,
        });
        let resp = self
            .http
            .post(&endpoint)
            .bearer_auth(&self.cfg.token)
            .header("content-type", "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("bridge request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("bridge returned HTTP {}", resp.status().as_u16()));
        }
        Ok(())
    }
}

/// Format a waitlist row as one safe CSV line for a Nina `data` card.
pub fn csv_row(fields: &[&str]) -> String {
    fields
        .iter()
        .map(|f| {
            if f.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", f.replace('"', "\"\""))
            } else {
                (*f).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}
