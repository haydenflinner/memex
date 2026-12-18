//! `.mesh` hosts in `MEMEX_MODEL_URL`. The model and the Database
//! Explorer reach a database on another device by name:
//! `postgres://app@postgres.laptop.mesh/shop`.
//!
//! sqlx speaks only TCP, so the URL gets a loopback forward for the
//! service. `MEMEX_MESH_PEERS` turns the mesh on (see
//! `prima_tunnel::mesh::DialEnv`). WebHost binds its own endpoint, so
//! `MEMEX_KEY` must hold a keycard that reads the service's page.

use prima_tunnel::front::Forwards;
use prima_tunnel::mesh::DialEnv;
use prima_tunnel::url::mesh_url;
use tokio::sync::OnceCell;

static FORWARDS: OnceCell<Forwards> = OnceCell::const_new();

/// `url` ready for sqlx: a `.mesh` host becomes a loopback forward, and
/// any other URL comes back as it is. The error never repeats the URL,
/// which can hold a password.
// r[impl mesh.dial.url]
pub(crate) async fn rewrite(url: &str) -> Result<String, String> {
    let env = DialEnv::from_env();
    let default_peer = env.as_ref().and_then(|e| e.default_peer.as_deref());
    match mesh_url(url, default_peer) {
        Ok(None) => return Ok(url.to_string()),
        Ok(Some(_)) => {}
        Err(e) => return Err(format!("database URL: {e}")),
    }
    let Some(env) = env else {
        return Err("the database URL has a .mesh host; set MEMEX_MESH_PEERS".into());
    };
    let forwards = FORWARDS
        .get_or_try_init(|| async { env.dialer(None).await.map(Forwards::new) })
        .await
        .map_err(|e| format!("mesh: {e}"))?;
    forwards
        .rewrite(url)
        .await
        .map_err(|e| format!("mesh: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify mesh.dial.url]
    #[tokio::test]
    async fn plain_urls_pass_and_mesh_urls_need_peers() {
        if std::env::var_os("MEMEX_MESH_PEERS").is_some() {
            return;
        }
        let url = "postgres://app:pw@db.example.com/shop";
        assert_eq!(rewrite(url).await.as_deref(), Ok(url));
        assert_eq!(
            rewrite("sqlite::memory:").await.as_deref(),
            Ok("sqlite::memory:")
        );
        let e = rewrite("postgres://app:secret@postgres.laptop.mesh/shop")
            .await
            .unwrap_err();
        assert!(
            e.contains("MEMEX_MESH_PEERS") && !e.contains("secret"),
            "{e}"
        );
    }
}
