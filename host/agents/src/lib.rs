//! `memex-agents`: headless daemon implementing `memex.agents.v1`.
//!
//! Selective MIT extraction of driver, account-isolation, and guard patterns
//! from `nodelike/sikemux` (MIT, Copyright (c) 2026 nodelike), re-homed behind
//! Memex's Keycard verifier (`literate-seal`), `0600` loopback Unix socket,
//! RFC 8949 CBOR event stream (`ciborium`), and system `git` subprocess helpers.

pub mod accounts;
pub mod auth;
pub mod coordinator;
pub mod driver;
pub mod drivers;
pub mod ext_adapter;
pub mod guard;
pub mod http;
pub mod ipc;
pub mod otel;
pub mod pairing;
pub mod protocol;
pub mod pty_bridge;

pub const PROTOCOL: &str = protocol::AGENTS_PROTOCOL;
