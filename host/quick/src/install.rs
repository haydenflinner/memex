use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const LABEL: &str = "com.nina.quick";

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_string())
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn copy_binary(src: &Path, dest: &Path) -> Result<(), String> {
    if !src.exists() {
        return Err(format!("missing binary {}", src.display()));
    }
    let same = std::fs::canonicalize(src).ok() == std::fs::canonicalize(dest).ok();
    if same {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let tmp = dest.with_extension("tmp");
    std::fs::copy(src, &tmp)
        .map_err(|e| format!("copy {} to {}: {e}", src.display(), tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod {}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, dest).map_err(|e| format!("install {}: {e}", dest.display()))
}

fn plist(quick: &Path, thin: &Path, log: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n  <key>Label</key><string>{LABEL}</string>\n  <key>ProgramArguments</key><array>\n    <string>{}</string>\n    <string>--thin</string>\n    <string>{}</string>\n  </array>\n  <key>RunAtLoad</key><true/>\n  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/><key>Crashed</key><true/></dict>\n  <key>ProcessType</key><string>Interactive</string>\n  <key>LimitLoadToSessionType</key><string>Aqua</string>\n  <key>ThrottleInterval</key><integer>5</integer>\n  <key>WorkingDirectory</key><string>{}</string>\n  <key>StandardOutPath</key><string>{}</string>\n  <key>StandardErrorPath</key><string>{}</string>\n</dict></plist>\n",
        xml_escape(&quick.display().to_string()),
        xml_escape(&thin.display().to_string()),
        xml_escape(&quick.parent().unwrap_or_else(|| Path::new("/")).display().to_string()),
        xml_escape(&log.display().to_string()),
        xml_escape(&log.display().to_string())
    )
}

fn launchctl(args: &[&str]) -> Result<String, String> {
    let out = Command::new("launchctl")
        .args(args)
        .output()
        .map_err(|e| format!("launchctl: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(format!(
            "launchctl {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

fn plist_path() -> Result<PathBuf, String> {
    Ok(home()?
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

fn quick_thin_command(command: &str, state: &Path, port: u16) -> bool {
    command.contains("literate-thin")
        && command.contains("--state")
        && command.contains(&state.display().to_string())
        && command.contains("--port")
        && command.contains(&port.to_string())
}

/// Updating the copied thin binary does not affect the daemon already
/// attached on quick's port: replaced executable text belongs only to the
/// next process. Stop just the thin carrying quick's state/port so the
/// reloaded launcher starts the copy that was actually installed.
fn stop_installed_thin(home: &Path) -> Result<(), String> {
    let state = home.join(".nina").join("quick-thin-state.json");
    let port = 4464u16;
    let out = Command::new("ps")
        .args(["-axo", "pid=,command="])
        .output()
        .map_err(|e| format!("list processes before thin update: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut stopped = false;
    for line in text.lines() {
        let trimmed = line.trim();
        let Some((pid, command)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        if quick_thin_command(command.trim(), &state, port) {
            if let Ok(pid) = pid.trim().parse::<u32>() {
                if Command::new("kill").arg(pid.to_string()).output().is_ok() {
                    stopped = true;
                }
            }
        }
    }
    if !stopped {
        return Ok(());
    }
    // Do not let the reloaded quick attach to the old daemon while SIGTERM
    // is still in flight; attaching would silently defeat the thin update.
    for _ in 0..50 {
        if TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).is_err() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
        "the old quick thin still listens on port {port} after termination; refusing a pretend update"
    ))
}

fn infer_binary(
    thin: &Path,
    explicit: Option<PathBuf>,
    env: &str,
    name: &str,
    repo_rel: &str,
) -> Result<Option<PathBuf>, String> {
    if let Some(path) = explicit.or_else(|| std::env::var_os(env).map(PathBuf::from)) {
        return if path.exists() {
            Ok(Some(path))
        } else {
            Err(format!("{env} names missing binary {}", path.display()))
        };
    }
    if let Some(parent) = thin.parent() {
        let beside = parent.join(name);
        if beside.exists() {
            return Ok(Some(beside));
        }
    }
    for ancestor in thin.ancestors() {
        let candidate = ancestor.join(repo_rel);
        if candidate.exists() {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

/// Prefer an explicitly named or inferred helper binary; fall back to the
/// copy a previous install already placed at `dest` so `update` keeps the
/// local home's cold-start helpers even when the repo build is absent.
fn helper_or_installed(found: Option<PathBuf>, dest: &Path) -> Option<PathBuf> {
    match found {
        Some(path) => Some(path),
        None => dest.exists().then(|| dest.to_path_buf()),
    }
}

fn install(
    thin: PathBuf,
    keeper: Option<PathBuf>,
    relay: Option<PathBuf>,
) -> Result<String, String> {
    if std::env::consts::OS != "macos" {
        return Err("install is macOS-only: Nina Quick uses a launchd agent".into());
    }
    let thin = thin
        .canonicalize()
        .map_err(|e| format!("resolve {}: {e}", thin.display()))?;
    let keeper = infer_binary(
        &thin,
        keeper,
        "NINA_KEEPER",
        "literate-keeper",
        "host/target/debug/literate-keeper",
    )?;
    let relay = infer_binary(
        &thin,
        relay,
        "NINA_RELAY",
        "iroh-relay",
        "deps/iroh/target/debug/iroh-relay",
    )?;
    let home = home()?;
    let bin = home.join(".nina").join("bin");
    let quick_dest = bin.join("literate-quick");
    let thin_dest = bin.join("literate-thin");
    let keeper_dest = bin.join("literate-keeper");
    let relay_dest = bin.join("iroh-relay");
    // An update must not strand helpers an earlier install placed: when no
    // newer binary was named or inferred, the installed copy carries over.
    let keeper = helper_or_installed(keeper, &keeper_dest);
    let relay = helper_or_installed(relay, &relay_dest);
    let current = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    copy_binary(&current, &quick_dest)?;
    copy_binary(&thin, &thin_dest)?;
    let mut copied_home = 0;
    if let Some(keeper) = keeper {
        copy_binary(&keeper, &keeper_dest)?;
        copied_home += 1;
    }
    if let Some(relay) = relay {
        copy_binary(&relay, &relay_dest)?;
        copied_home += 1;
    }
    stop_installed_thin(&home)?;
    let log = home.join(".nina").join("quick-launchd.log");
    let plist_path = plist_path()?;
    if let Some(parent) = plist_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    std::fs::write(&plist_path, plist(&quick_dest, &thin_dest, &log))
        .map_err(|e| format!("write {}: {e}", plist_path.display()))?;
    let _ = launchctl(&["unload", &plist_path.display().to_string()]);
    launchctl(&["load", &plist_path.display().to_string()])?;
    let home_note = if copied_home == 2 {
        "; local home helpers installed".to_string()
    } else {
        "; WARNING: local home helpers incomplete, cold-start needs NINA_KEEPER and NINA_RELAY"
            .to_string()
    };
    Ok(format!(
        "installed {LABEL}; Nina Quick starts at login and launchd restarts it (plist {}, log {}){}",
        plist_path.display(),
        log.display(),
        home_note
    ))
}

fn uninstall() -> Result<String, String> {
    let path = plist_path()?;
    if path.exists() {
        let _ = launchctl(&["unload", &path.display().to_string()]);
        std::fs::remove_file(&path).map_err(|e| format!("remove {}: {e}", path.display()))?;
    }
    Ok(format!(
        "removed {LABEL}; Nina Quick state and ~/.nina/bin were left in place"
    ))
}

fn status() -> Result<String, String> {
    let path = plist_path()?;
    let mut out = if path.exists() {
        format!("plist: {}", path.display())
    } else {
        "plist: not installed".to_string()
    };
    if path.exists() {
        let uid = Command::new("id")
            .arg("-u")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if !uid.is_empty() {
            match launchctl(&["print", &format!("gui/{uid}/{LABEL}")]) {
                Ok(text) => {
                    let state = text
                        .lines()
                        .find(|line| line.trim().starts_with("state ="))
                        .map(str::trim)
                        .unwrap_or("state unknown");
                    out.push_str(&format!("\nlaunchd: {state}"));
                }
                Err(e) => out.push_str(&format!("\nlaunchd: not loaded ({e})")),
            }
        }
    }
    Ok(out)
}

pub fn run_command(
    command: &str,
    thin: Option<PathBuf>,
    keeper: Option<PathBuf>,
    relay: Option<PathBuf>,
) -> Result<String, String> {
    match command {
        "install" | "update" => install(
            thin.unwrap_or_else(|| PathBuf::from("literate-thin")),
            keeper,
            relay,
        ),
        "uninstall" => uninstall(),
        "status" => status(),
        _ => Err(format!(
            "unknown command {command}; use install, update, uninstall, or status"
        )),
    }
}

pub fn take_command() -> Option<(String, Option<PathBuf>, Option<PathBuf>, Option<PathBuf>)> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first()?.clone();
    if !matches!(
        command.as_str(),
        "install" | "update" | "uninstall" | "status"
    ) {
        return None;
    }
    let flag_path = |flag: &str, env: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|at| args.get(at + 1))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os(env).map(PathBuf::from))
    };
    let thin = flag_path("--thin", "LITERATE_THIN");
    let keeper = flag_path("--keeper", "NINA_KEEPER");
    let relay = flag_path("--relay-bin", "NINA_RELAY");
    Some((command, thin, keeper, relay))
}

#[cfg(test)]
mod tests {
    #[test]
    fn plist_keeps_login_and_alive() {
        let text = super::plist(
            std::path::Path::new("/Users/a/.nina/bin/literate-quick"),
            std::path::Path::new("/Users/a/.nina/bin/literate-thin"),
            std::path::Path::new("/Users/a/.nina/quick-launchd.log"),
        );
        assert!(text.contains("<key>RunAtLoad</key><true/>"));
        assert!(text.contains("<key>KeepAlive</key><dict>"));
        assert!(text.contains("<key>Crashed</key><true/>"));
        assert!(text.contains("literate-quick"));
        assert!(text.contains("literate-thin"));
    }

    #[test]
    fn update_stops_only_the_quick_thin_command() {
        let state = std::path::Path::new("/Users/a/.nina/quick-thin-state.json");
        let mine = "/Users/a/.nina/bin/literate-thin --host h --state /Users/a/.nina/quick-thin-state.json --port 4464";
        let other =
            "/Users/a/.nina/bin/literate-thin --host h --state /tmp/other-state.json --port 4464";
        assert!(super::quick_thin_command(mine, state, 4464));
        assert!(!super::quick_thin_command(other, state, 4464));
        assert!(!super::quick_thin_command(mine, state, 4465));
    }

    #[test]
    fn update_keeps_helpers_already_installed() {
        let dir = std::env::temp_dir().join(format!("nina-quick-helper-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("iroh-relay");
        // Nothing inferred and nothing installed: still absent.
        assert_eq!(super::helper_or_installed(None, &dest), None);
        // An earlier install's copy carries over an update with no repo paths.
        std::fs::write(&dest, b"bin").unwrap();
        assert_eq!(super::helper_or_installed(None, &dest), Some(dest.clone()));
        // A freshly built or explicitly named binary wins over the old copy.
        let fresh = dir.join("new-relay");
        std::fs::write(&fresh, b"new").unwrap();
        assert_eq!(
            super::helper_or_installed(Some(fresh.clone()), &dest),
            Some(fresh)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
