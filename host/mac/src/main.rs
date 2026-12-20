//! Open the unified Memex Mac shell (main window and/or floating panels).
#[cfg(target_os = "macos")]
fn main() {
    use memex_mac::static_server::{LaunchTarget, StaticServer, resolve_launch_target};
    use objc2::{class, msg_send, runtime::AnyObject};

    let mut agent_mode = false;
    let mut quick_mode = false;
    let mut daily_mode = false;
    let mut cli_url: Option<String> = None;
    let mut first_arg: Option<std::path::PathBuf> = None;
    let mut args = std::env::args_os().skip(1).peekable();
    while let Some(arg) = args.next() {
        if arg == "--agent" || arg == "--background" {
            agent_mode = true;
        } else if arg == "--quick" {
            quick_mode = true;
        } else if arg == "--daily-note" {
            daily_mode = true;
        } else if arg == "--url" {
            if let Some(val) = args.next() {
                cli_url = Some(val.to_string_lossy().into_owned());
            }
        } else if let Some(rest) = arg.to_str().and_then(|s| s.strip_prefix("--url=")) {
            cli_url = Some(rest.to_string());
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

    let exe_path = std::env::current_exe().ok();
    let target = resolve_launch_target(
        cli_url.as_deref(),
        |key| std::env::var(key).ok(),
        exe_path.as_deref(),
    );
    let mut _static_server: Option<StaticServer> = None;
    let url = match target {
        LaunchTarget::Explicit(url) => url,
        LaunchTarget::LocalBundle(web_dir) => match StaticServer::start(&web_dir) {
            Ok(server) => {
                let local_url = server.url();
                eprintln!(
                    "memex-mac: serving bundled web assets from {} at {}",
                    server.root().display(),
                    local_url
                );
                _static_server = Some(server);
                local_url
            }
            Err(err) => {
                eprintln!(
                    "memex-mac: failed to start local static server for {} ({err}); falling back to {}",
                    web_dir.display(),
                    memex_mac::HOSTED
                );
                memex_mac::HOSTED.into()
            }
        },
        LaunchTarget::Hosted(url) => url,
    };

    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let ground = memex_mac::system_ground();
        if agent_mode {
            memex_mac::start_agent(&url);
        }
        if quick_mode || daily_mode {
            let mut state = memex_mac::quick_panel::QuickPanelState::default();
            if quick_mode {
                let quick_url = state.quick_url(&url);
                memex_mac::summon_quick(&quick_url, &state.quick().home, ground)
                    .expect("open Memex quick panel");
            }
            if daily_mode {
                let daily = state.summon_daily(None).clone();
                let daily_url = state.daily_url(&url);
                memex_mac::summon_daily(&daily_url, &daily.home, daily.pinned, ground)
                    .expect("open Daily Note panel");
            }
        } else if !agent_mode {
            memex_mac::show(&url, false, "Memex", ground).expect("open Memex");
        }
        let _: () = msg_send![app, run];
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Memex for Mac requires macOS.");
}
