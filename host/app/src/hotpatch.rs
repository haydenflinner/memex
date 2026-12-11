//! Subsecond hot-patch client.
//!
//! `dioxus_devtools::connect_subsecond` does exactly this, but pulling that
//! crate in unifies `slotmap/serde` (via `dioxus-core`) into our dependency
//! graph. Speaking the same wire protocol ourselves avoids pulling extra
//! devserver deps: the devserver pushes JSON `DevserverMsg`s over a websocket and
//! we apply any `HotReload` jump table addressed to our pid.

use serde::Deserialize;
use subsecond::JumpTable;

#[derive(Deserialize)]
enum DevserverMsg {
    HotReload(HotReloadMsg),
    HotPatchStart,
    FullReloadStart,
    FullReloadFailed,
    FullReloadCommand,
    Shutdown,
}

#[derive(Deserialize)]
struct HotReloadMsg {
    #[serde(default)]
    jump_table: Option<JumpTable>,
    #[serde(default)]
    for_pid: Option<u32>,
}

/// Connect to the `dx serve` devserver and apply Subsecond patches as they
/// arrive. No-op unless the devserver env vars are set, so it's safe to call
/// unconditionally at startup.
pub fn connect() {
    let (Ok(ip), Ok(port)) = (
        std::env::var("DIOXUS_DEVSERVER_IP"),
        std::env::var("DIOXUS_DEVSERVER_PORT"),
    ) else {
        return;
    };
    let build_id: u64 = std::env::var("DIOXUS_BUILD_ID")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    std::thread::spawn(move || {
        let uri = format!(
            "ws://{ip}:{port}/_dioxus?aslr_reference={}&build_id={}&pid={}",
            subsecond::aslr_reference(),
            build_id,
            std::process::id()
        );
        let Ok((mut ws, _)) = tungstenite::connect(uri) else {
            return;
        };
        log::info!("hotpatch: connected to devserver");
        while let Ok(tungstenite::Message::Text(text)) = ws.read() {
            if let Ok(DevserverMsg::HotReload(msg)) = serde_json::from_str(&text) {
                if let Some(table) = msg.jump_table {
                    if msg.for_pid == Some(std::process::id()) {
                        if let Err(e) = unsafe { subsecond::apply_patch(table) } {
                            log::warn!("hotpatch: apply_patch failed: {e}");
                        } else {
                            log::info!("hotpatch: applied");
                        }
                    }
                }
            }
        }
        log::info!("hotpatch: devserver disconnected");
    });
}
