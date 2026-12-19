//! Open the unified Memex Mac shell (main window and/or floating quick panel).
#[cfg(target_os = "macos")]
fn main() {
    use objc2::{class, msg_send, runtime::AnyObject};
    let mut quick_mode = false;
    let mut first_arg: Option<std::path::PathBuf> = None;
    for arg in std::env::args_os().skip(1) {
        if arg == "--quick" {
            quick_mode = true;
        } else if first_arg.is_none() {
            first_arg = Some(std::path::PathBuf::from(arg));
        }
    }
    // AppKit can supply launch arguments such as -psn_… alongside its
    // document events. Accept a real file or directory as the first argument.
    if let Some(path) = first_arg {
        if path.is_dir() || path.extension().is_some_and(|ext| ext == "memex") {
            memex_mac::select(path);
        }
    }
    let bundled = std::env::current_exe().is_ok_and(|path| {
        path.parent()
            .is_some_and(|dir| dir.ends_with("Contents/MacOS"))
    });
    let url = std::env::var("NINA_QUICK_MEMEX_URL").unwrap_or_else(|_| {
        if bundled {
            memex_mac::HOSTED.into()
        } else {
            "http://localhost:5173/".into()
        }
    });
    let url = std::env::var("MEMEX_MAC_URL").unwrap_or(url);
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if quick_mode {
            let state = memex_mac::quick_panel::QuickPanelState::default();
            let quick_url = state.quick_url(&url);
            memex_mac::summon_quick(&quick_url, &state.quick().home, (1., 1., 1.))
                .expect("open Memex quick panel");
        } else {
            memex_mac::show(&url, false, "Memex", (1., 1., 1.)).expect("open Memex");
        }
        let _: () = msg_send![app, run];
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Memex for Mac requires macOS.");
}
