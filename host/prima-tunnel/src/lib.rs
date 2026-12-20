//! Named services over iroh: the `memex/mesh/0` service mesh.
//!
//! A host publishes services as rows on a Memex page. A dialer reaches
//! them by name, `postgres.laptop.mesh`, through a loopback SOCKS5 or
//! HTTP CONNECT proxy, a localhost forward, or an in-app call. Keycards
//! and page rosters (circles) decide who may open what. No part of it
//! installs a VPN, a TUN device, a route or a DNS setting.
//!
//! The crate keeps the pure rules apart from the sockets:
//!
//! - [`wire`]: frames. [`registry`]: the page's service rows.
//!   [`gate`]: the capability check. [`route`]: names to services.
//!   [`socks`], [`connect`]: proxy requests. [`flows`]: limits and UDP
//!   flow ids. [`url`]: `.mesh` hosts in connection URLs. All pure, with
//!   unit tests.
//! - [`handshake`]: the frame exchange and the splice over any byte
//!   stream, tested over in-memory pipes.
//! - [`mesh`]: the iroh host and dialer. [`front`]: the loopback
//!   frontends. [`ticket`]: peer addresses as text.
//!
//! The binary also keeps the prima.cpp spike's raw TCP adapter
//! (`listen` and `connect` modes) on its own ALPN.
//!
//! The `native` feature (on by default) holds every module that needs
//! sockets, iroh or seal. Without it the crate builds for the browser:
//! `host/net` uses [`wire`], [`route`] and, with the `ticket` feature,
//! `ticket` to dial from a tab.

pub mod connect;
pub mod ephemeral;
pub mod flows;
#[cfg(feature = "native")]
pub mod front;
#[cfg(feature = "native")]
pub mod gate;
#[cfg(feature = "native")]
pub mod handshake;
#[cfg(feature = "native")]
pub mod mesh;
pub mod registry;
pub mod route;
pub mod socks;
pub mod split_dns;
#[cfg(feature = "ticket")]
pub mod ticket;
pub mod url;
pub mod wire;
