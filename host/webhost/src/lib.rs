//! Embedded Laravel-for-Rust web host for Nina pages ("whole platform as a platform").
//!
//! Architecture:
//! - [`seam`] is the ONLY module that imports `laravel::*` directly (a narrow,
//!   cleavable adapter seam).
//! - [`page_core`] runs a mounted Nina/Mimas page on a dedicated thread via
//!   `literate_eval::hostcall`, with strict op budgets, declarative manifests,
//!   trampoline host-op reads/writes, and atomic live reload.
//! - [`routing`] matches declarative page routes (`:param`, `{param}`, `*rest`),
//!   middleware tags, SSE channels, and WebSocket rooms.
//! - [`ro_mount`] provides hardened read-only external SQLite mounts
//!   (`PRAGMA query_only = ON` + `rusqlite` authorizer table allowlist).
//! - [`cron`] parses 5-field UTC cron expressions and `@every` intervals.
//! - [`assets`] serves ejected static site files (`vannevar/dist`, `site/dist`)
//!   whenever the mounted Nina page returns `pass()` (`status == 0`).
//! - [`bridge`] optionally appends submissions back to a live Nina page `data`
//!   card through `thin`'s keyed `table_append` endpoint.
//! - [`feedfetch`] schedules the feed reader's polls by cadence and asks
//!   with conditional requests (`ETag` / `If-Modified-Since`).

pub mod assets;
pub mod bridge;
pub mod cron;
pub mod federation;
pub mod feedfetch;
mod mesh_url;
mod model_db;
pub mod page_core;
pub mod ro_mount;
pub mod routing;
mod seam;
pub mod tls;
pub mod x402;

pub use bridge::{csv_row, BridgeClient, BridgeConfig};
pub use cron::{CronSchedule, UtcMinute};
pub use federation::{
    CastleInvite, CastleJoinRequest, CastleRole, FedEnvelope, FedIdentity, FedManifest, PullAuth,
    QualifiedPageName, FED_PROTOCOL, FED_SUITE,
};
pub use literate_seal::pqhybrid::{HybridSignature, HybridVerifyingKey, PqSealedBox};
pub use page_core::{
    encode_form_lines, kit_source, CompiledPageInfo, PageCapabilities, PageEngine, PageRequest,
    PageTurn, WebEffect, WebResp, DEFAULT_CALL_BUDGET, FEED_KIT_LINA, FULL_PLATFORM_DEMO_MIMAS,
    LINKBLOG_MIMAS, MAX_HOST_ROUNDS, STATUS_NEED_HOST, VANNEVAR_SITE_MIMAS, WEB_KIT_MIMAS,
};
pub use ro_mount::{query_ro_mount, RoMountConfig};
pub use routing::{
    MiddlewareTag, PageManifest, PageMigration, PageRoute, PageSchedule, PageSseRoute, PageWsRoute,
};
pub use seam::{
    BoundServer, CapturedEmail, LocalRequest, LocalResponse, MailConfig, MailHook, SseHubStats,
    SseMessage, WebHost, WebHostConfig, WebHostError, WsHubStats,
};
pub use tls::{BuiltTls, TlsConfig};

/// Framework version running behind the adapter seam.
pub fn laravel_version() -> &'static str {
    laravel::VERSION
}
