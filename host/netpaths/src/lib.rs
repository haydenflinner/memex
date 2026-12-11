//! The one iroh endpoint builder every Nina endpoint starts from.
//!
//! iroh's `presets::N0` publishes each endpoint's address record to
//! number 0's pkarr service (`dns.iroh.link`), looks peers up there,
//! and uses n0's public relays when no relay is set. Nina runs its own
//! relay and its own discovery server (an `iroh-dns-server`, at
//! `https://nina.family/pkarr` for nina.family), so every endpoint
//! builds from [`builder`] instead: the relay and the discovery server
//! come from configuration, and an endpoint without one has none.
//! Nothing here falls back to n0.

use iroh::{
    address_lookup::{PkarrPublisher, PkarrResolver},
    endpoint::{presets, Builder},
    RelayMode, RelayUrl,
};

pub use url::Url;

/// An endpoint builder with `relay` as its only relay and `discovery`
/// as its only address lookup (publish and resolve), both optional.
///
/// - `relay: None` disables relays. It never means "n0's relays".
/// - `discovery: None` adds no address lookup: the endpoint publishes
///   nothing, and a dial needs a full address (a ticket), not a bare
///   endpoint id.
///
/// The crypto provider comes from `presets::Minimal` (ring), the one
/// mandatory option. Callers add their own key, ALPNs, transport config
/// and custom transports.
// r[impl net.paths.relay]
// r[impl net.paths.discovery]
pub fn builder(relay: Option<RelayUrl>, discovery: Option<Url>) -> Builder {
    let mut b = iroh::Endpoint::builder(presets::Minimal);
    b = match relay {
        Some(url) => b.relay_mode(RelayMode::custom([url])),
        None => b.relay_mode(RelayMode::Disabled),
    };
    if let Some(url) = discovery {
        // The publisher signs and PUTs this endpoint's record (its home
        // relay only, iroh's default `relay_only` filter) every 5 min
        // and on change; the resolver GETs a peer's record by id.
        b = b
            .address_lookup(PkarrPublisher::builder(url.clone()))
            .address_lookup(PkarrResolver::builder(url));
    }
    b
}

/// Parse a discovery server URL from configuration (a flag, a
/// `library.json` field). Empty means none. The URL is the pkarr base
/// that record paths go under, `https://nina.family/pkarr` →
/// `https://nina.family/pkarr/<z32 id>`. A trailing `/` is dropped:
/// iroh appends the id as a path segment, and `/pkarr/` would give
/// `/pkarr//<id>`.
pub fn parse_discovery(s: &str) -> Result<Option<Url>, String> {
    let s = s.trim().trim_end_matches('/');
    if s.is_empty() {
        return Ok(None);
    }
    let url = Url::parse(s).map_err(|e| format!("discovery URL {s:?}: {e}"))?;
    match url.scheme() {
        "https" | "http" => Ok(Some(url)),
        other => Err(format!("discovery URL {s:?}: scheme {other:?} is not http or https")),
    }
}

/// Parse a relay URL from configuration. Empty means none.
pub fn parse_relay(s: &str) -> Result<Option<RelayUrl>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    s.parse::<RelayUrl>()
        .map(Some)
        .map_err(|e| format!("relay URL {s:?}: {e}"))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn discovery_urls() {
        assert_eq!(parse_discovery("").unwrap(), None);
        assert_eq!(parse_discovery("  ").unwrap(), None);
        let u = parse_discovery("https://nina.family/pkarr/").unwrap().unwrap();
        assert_eq!(u.as_str(), "https://nina.family/pkarr");
        assert!(parse_discovery("ftp://x/pkarr").is_err());
        assert!(parse_discovery("not a url").is_err());
    }
}
