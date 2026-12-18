//! `.mesh` hosts for thin's own fetches: `📥/import` of
//! `http://wiki.nas.mesh/` reaches a service on another device by name.
//!
//! Thin's endpoint key is its device key, so a mesh host that holds the
//! person's roster admits thin by circle membership, with no keycard.
//! `MEMEX_MESH_PEERS` turns it on (see `prima_tunnel::mesh::DialEnv`).

use prima_tunnel::front::Forwards;
use prima_tunnel::mesh::DialEnv;
use std::sync::OnceLock;

static FORWARDS: OnceLock<Forwards> = OnceLock::new();

/// Build the mesh dialer on thin's endpoint when the environment names
/// a peers page. It dials nothing until a fetch names a `.mesh` host.
pub async fn init(ep: &iroh::Endpoint) {
    let Some(env) = DialEnv::from_env() else {
        return;
    };
    match env.dialer(Some(ep.clone())).await {
        Ok(d) => {
            if FORWARDS.set(Forwards::new(d)).is_ok() {
                eprintln!("thin: mesh peers from {}", env.peers_page);
            }
        }
        Err(e) => eprintln!("thin: mesh off: {e}"),
    }
}

/// `url` ready to fetch: a `.mesh` host becomes a loopback forward and
/// any other URL comes back as it is.
// r[impl mesh.dial.url]
pub async fn rewrite(url: &str) -> Result<String, String> {
    if let Some(f) = FORWARDS.get() {
        return f.rewrite(url).await;
    }
    match prima_tunnel::url::mesh_url(url, None) {
        Ok(None) => Ok(url.to_string()),
        _ => Err("a .mesh host needs MEMEX_MESH_PEERS".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify mesh.dial.url]
    #[tokio::test]
    async fn with_no_mesh_only_mesh_names_fail() {
        assert_eq!(
            rewrite("https://example.com/a").await.as_deref(),
            Ok("https://example.com/a")
        );
        assert!(rewrite("http://wiki.nas.mesh/").await.is_err());
        assert!(rewrite("http://wiki.mesh/").await.is_err());
    }
}
