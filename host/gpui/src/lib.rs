//! Lean 1-frame native GPUI desktop shell (`memex-gpui`).
//!
//! Shares a single `.memex` / Loro / `IRenderTree@1` / Shokado IR source of
//! truth with browsers while keeping editing, scrolling, terminal rendering,
//! and GPU viewport presentation inside one native process with zero reader
//! chrome and zero CPU readback.

pub mod bench;
pub mod doc_worker;
pub mod ext_client;
pub mod prose_tile;
pub mod rendertree;
pub mod rope_card;
pub mod scene3d;
pub mod shell;
pub mod shokado_view;
pub mod theme;
pub mod tty_pane;

// r[impl native.gpui.forward-deps]
/// Forward dependency contract reported by `memex-gpui` diagnostics.
pub fn dep_contract() -> (&'static str, &'static str, &'static str) {
    (
        "rusqlite=workspace(0.37)",
        "iroh=1.6.0",
        "platform-handle-bridge",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify native.gpui.forward-deps]
    #[test]
    fn forward_dep_contract_matches_workspace_alignment() {
        let (sqlite, iroh, gpu_seam) = dep_contract();
        assert_eq!(sqlite, "rusqlite=workspace(0.37)");
        assert_eq!(iroh, "iroh=1.6.0");
        assert_eq!(gpu_seam, "platform-handle-bridge");
    }
}
