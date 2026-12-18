//! Names to services. Pure.
//!
//! A dialer names a service as `<service>.<peer>.mesh`, or as
//! `<service>.mesh` when it has a default peer. The port in a SOCKS5 or
//! HTTP CONNECT request is ignored: the host's registry picks the
//! target. Any other name is outside the mesh, and the proxy refuses
//! it. Tier 1 has no exit node, so a mesh proxy never reaches the open
//! internet for a dialer.
//!
//! A localhost forward binds one loopback port to one service:
//! `127.0.0.1:15432=postgres@laptop`, or `udp:127.0.0.1:5353=dns@laptop`.

use crate::wire::{service_name_ok, Proto};
use std::net::SocketAddr;

/// The suffix that marks a mesh name.
pub const SUFFIX: &str = "mesh";

/// One service on one peer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Route {
    pub peer: String,
    pub service: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteError {
    /// Not a `.mesh` name: the proxy does not reach it.
    Outside(String),
    BadName(String),
    NoPeer(String),
    BadForward(String),
    /// A forward on a non-loopback address would share the service with
    /// the whole network.
    NotLoopback(SocketAddr),
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RouteError::Outside(h) => write!(f, "{h} is not a .mesh name"),
            RouteError::BadName(h) => write!(f, "{h} is not <service>.<peer>.mesh"),
            RouteError::NoPeer(h) => write!(f, "{h} names no peer and there is no default peer"),
            RouteError::BadForward(s) => {
                write!(
                    f,
                    "forward {s:?} is not [udp:]<loopback ip:port>=<service>@<peer>"
                )
            }
            RouteError::NotLoopback(a) => write!(f, "forward address {a} is not loopback"),
        }
    }
}

impl std::error::Error for RouteError {}

/// Is `host` a mesh name? Case and one trailing dot are ignored.
pub fn is_mesh_name(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == SUFFIX || h.ends_with(".mesh")
}

/// Route a host name from a proxy request or an in-app dial.
// r[impl mesh.route.names]
pub fn route_host(host: &str, default_peer: Option<&str>) -> Result<Route, RouteError> {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    let Some(stem) = h.strip_suffix(".mesh") else {
        return Err(RouteError::Outside(host.to_string()));
    };
    let labels: Vec<&str> = stem.split('.').collect();
    let (service, peer) = match labels.as_slice() {
        [s] => match default_peer {
            Some(p) => (*s, p),
            None => return Err(RouteError::NoPeer(host.to_string())),
        },
        [s, p] => (*s, *p),
        _ => return Err(RouteError::BadName(host.to_string())),
    };
    if !service_name_ok(service) || !service_name_ok(peer) {
        return Err(RouteError::BadName(host.to_string()));
    }
    Ok(Route {
        peer: peer.to_string(),
        service: service.to_string(),
    })
}

/// One localhost forward.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forward {
    pub proto: Proto,
    pub listen: SocketAddr,
    pub route: Route,
}

/// Parse `[udp:|tcp:]<ip:port>=<service>@<peer>`. The address must be
/// loopback.
// r[impl mesh.proxy.loopback]
pub fn parse_forward(s: &str) -> Result<Forward, RouteError> {
    let bad = || RouteError::BadForward(s.to_string());
    let (proto, rest) = if let Some(r) = s.strip_prefix("udp:") {
        (Proto::Udp, r)
    } else if let Some(r) = s.strip_prefix("tcp:") {
        (Proto::Tcp, r)
    } else {
        (Proto::Tcp, s)
    };
    let (addr, name) = rest.split_once('=').ok_or_else(bad)?;
    let listen: SocketAddr = addr.parse().map_err(|_| bad())?;
    let (service, peer) = name.split_once('@').ok_or_else(bad)?;
    if !service_name_ok(service) || !service_name_ok(peer) {
        return Err(bad());
    }
    if !listen.ip().is_loopback() {
        return Err(RouteError::NotLoopback(listen));
    }
    Ok(Forward {
        proto,
        listen,
        route: Route {
            peer: peer.to_string(),
            service: service.to_string(),
        },
    })
}

/// A proxy listener address must be loopback too.
// r[impl mesh.proxy.loopback]
pub fn check_listener(addr: SocketAddr) -> Result<SocketAddr, RouteError> {
    if addr.ip().is_loopback() {
        Ok(addr)
    } else {
        Err(RouteError::NotLoopback(addr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(peer: &str, service: &str) -> Route {
        Route {
            peer: peer.into(),
            service: service.into(),
        }
    }

    // r[verify mesh.route.names]
    #[test]
    fn mesh_names_route_to_a_service_on_a_peer() {
        assert_eq!(
            route_host("postgres.laptop.mesh", None),
            Ok(r("laptop", "postgres"))
        );
        assert_eq!(
            route_host("Postgres.Laptop.MESH.", None),
            Ok(r("laptop", "postgres"))
        );
        assert_eq!(
            route_host("postgres.mesh", Some("nas")),
            Ok(r("nas", "postgres"))
        );
        assert_eq!(
            route_host("postgres.mesh", None),
            Err(RouteError::NoPeer("postgres.mesh".into()))
        );
        assert!(matches!(
            route_host("a.b.c.mesh", None),
            Err(RouteError::BadName(_))
        ));
        assert!(matches!(
            route_host("under_score.laptop.mesh", None),
            Err(RouteError::BadName(_))
        ));
        assert!(matches!(
            route_host(".laptop.mesh", None),
            Err(RouteError::BadName(_))
        ));
    }

    // r[verify mesh.route.names]
    #[test]
    fn other_names_are_outside_the_mesh() {
        for h in [
            "example.com",
            "localhost",
            "10.0.0.1",
            "meshy",
            "notmesh",
            "x.mesh.example.com",
        ] {
            assert_eq!(
                route_host(h, Some("p")),
                Err(RouteError::Outside(h.to_string())),
                "{h}"
            );
            assert!(!is_mesh_name(h), "{h}");
        }
        assert!(is_mesh_name("db.nas.mesh"));
        assert!(is_mesh_name("DB.NAS.MESH."));
    }

    // r[verify mesh.proxy.loopback]
    #[test]
    fn forwards_parse_and_stay_on_loopback() {
        let f = parse_forward("127.0.0.1:15432=postgres@laptop").unwrap();
        assert_eq!(f.proto, Proto::Tcp);
        assert_eq!(f.listen, "127.0.0.1:15432".parse().unwrap());
        assert_eq!(f.route, r("laptop", "postgres"));
        let u = parse_forward("udp:[::1]:5353=dns@nas").unwrap();
        assert_eq!(u.proto, Proto::Udp);
        assert_eq!(u.route, r("nas", "dns"));
        assert_eq!(
            parse_forward("tcp:127.0.0.1:1=a@b").unwrap().proto,
            Proto::Tcp
        );
        assert_eq!(
            parse_forward("0.0.0.0:15432=postgres@laptop"),
            Err(RouteError::NotLoopback("0.0.0.0:15432".parse().unwrap()))
        );
        assert!(matches!(
            parse_forward("192.168.1.2:1=a@b"),
            Err(RouteError::NotLoopback(_))
        ));
        for bad in [
            "127.0.0.1:1",
            "127.0.0.1:1=a",
            "x=a@b",
            "127.0.0.1:1=A@b",
            "sctp:127.0.0.1:1=a@b",
        ] {
            assert!(
                matches!(parse_forward(bad), Err(RouteError::BadForward(_))),
                "{bad}"
            );
        }
        assert!(check_listener("127.0.0.1:1080".parse().unwrap()).is_ok());
        assert!(check_listener("0.0.0.0:1080".parse().unwrap()).is_err());
    }
}
