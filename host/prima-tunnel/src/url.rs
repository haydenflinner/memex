//! `.mesh` hosts in connection URLs. Pure.
//!
//! An app keeps its database or service URL as the user wrote it:
//! `postgres://app@postgres.laptop.mesh/shop`. Before it connects, it
//! asks [`mesh_url`] whether the host is a mesh name. If it is, the app
//! gets a loopback port for the service (`front::Forwards` in the native
//! build) and connects to [`MeshUrl::at`] that port instead. The user,
//! the password, the path and the query stay as written.
//!
//! The port in a `.mesh` URL is ignored: the host's `mesh_services` row
//! sets the target, so the dialer never picks one.

use crate::route::{is_mesh_name, route_host, Route, RouteError};

/// A URL whose host is a mesh name, split around the host and port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshUrl {
    pub route: Route,
    /// The scheme, `://` and the user part, up to the host.
    before: String,
    /// The path, query and fragment, after the host and port.
    after: String,
}

impl MeshUrl {
    /// The URL with its host and port replaced by `127.0.0.1:port`.
    pub fn at(&self, port: u16) -> String {
        format!("{}127.0.0.1:{port}{}", self.before, self.after)
    }
}

/// Split `url` at its host. `Ok(None)` when the URL has no `scheme://`
/// authority or its host is not a mesh name: connect to it as it is. A
/// mesh name that does not route (an unknown form, or `<service>.mesh`
/// with no default peer) is an error.
// r[impl mesh.dial.url]
pub fn mesh_url(url: &str, default_peer: Option<&str>) -> Result<Option<MeshUrl>, RouteError> {
    let Some(scheme_end) = url.find("://").map(|i| i + 3) else {
        return Ok(None);
    };
    let rest = &url[scheme_end..];
    let auth_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_len];
    let host_at = authority.rfind('@').map_or(0, |i| i + 1);
    let host_port = &authority[host_at..];
    if host_port.starts_with('[') {
        return Ok(None);
    }
    let host = host_port.rsplit_once(':').map_or(host_port, |(h, _)| h);
    if !is_mesh_name(host) {
        return Ok(None);
    }
    let route = route_host(host, default_peer)?;
    Ok(Some(MeshUrl {
        route,
        before: url[..scheme_end + host_at].to_string(),
        after: rest[auth_len..].to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(peer: &str, service: &str) -> Route {
        Route {
            peer: peer.into(),
            service: service.into(),
        }
    }

    // r[verify mesh.dial.url]
    #[test]
    fn a_mesh_url_keeps_all_but_its_host() {
        let m = mesh_url(
            "postgres://app:pw@postgres.laptop.mesh:5432/shop?sslmode=disable",
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(m.route, route("laptop", "postgres"));
        assert_eq!(
            m.at(40123),
            "postgres://app:pw@127.0.0.1:40123/shop?sslmode=disable"
        );
        let m = mesh_url("mysql://grafana.mesh", Some("nas"))
            .unwrap()
            .unwrap();
        assert_eq!(m.route, route("nas", "grafana"));
        assert_eq!(m.at(9), "mysql://127.0.0.1:9");
        let m = mesh_url("http://wiki.nas.mesh/#top", None)
            .unwrap()
            .unwrap();
        assert_eq!(m.at(80), "http://127.0.0.1:80/#top");
    }

    #[test]
    fn other_urls_pass_through() {
        for url in [
            "sqlite://shop.db",
            "sqlite:shop.db",
            "postgres://db.example.com/shop",
            "postgres://[::1]:5432/shop",
            "postgres://app@10.0.0.4/shop",
            "postgres://u@x/path.mesh",
        ] {
            assert_eq!(mesh_url(url, Some("laptop")), Ok(None), "{url}");
        }
    }

    #[test]
    fn a_mesh_name_that_does_not_route_is_an_error() {
        assert!(mesh_url("postgres://postgres.mesh/shop", None).is_err());
    }
}
