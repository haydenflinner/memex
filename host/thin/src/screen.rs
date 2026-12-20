//! Native screen capture for the `screenshare` op
//! (`host/web/lessons/devlog-screen-share-2026-12-04.memex`).
//!
//! The browser shares a screen with `getDisplayMedia` into the live
//! call. This is the second way: the native client grabs the screen
//! itself and puts each frame on a page as an `image` card, so the
//! frames reach the page's members through the page's own sealed sync.
//! It is a slow share (about one frame a second), not live video.
//!
//! macOS gives Screen Recording to the *responsible app*: the app that
//! started this process (Terminal, Orca, or a launch agent's binary).
//! `permission()` asks CoreGraphics first, so a missing grant fails with
//! a sentence that names the process to grant, not with an empty image.
//! `LIT_SCREEN_STANDIN=<image file>` replaces the capture with that file
//! (tests, and a machine with no grant yet).

use std::path::PathBuf;
use std::process::Command;

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// Who macOS asks about: this binary and the process that started it.
fn who() -> String {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "literate-thin".into());
    #[cfg(unix)]
    {
        let ppid = std::os::unix::process::parent_id();
        let parent = Command::new("ps")
            .args(["-o", "comm=", "-p", &ppid.to_string()])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("pid {ppid}"));
        if parent.ends_with("launchd") {
            // Re-parented (nohup, a dead shell) or a launch agent: macOS still
            // asks about the app that first started it, or this binary itself
            // when launchd started it.
            return format!("{exe} (parent now launchd: the app that started it, or this binary if a launch agent runs it)");
        }
        format!("{exe} (started by {parent})")
    }
    #[cfg(not(unix))]
    {
        exe
    }
}

/// Ok when this process may capture the screen. Without a grant it asks
/// macOS once (the system prompt names the responsible app) and fails.
pub fn permission() -> Result<(), String> {
    if std::env::var_os("LIT_SCREEN_STANDIN").is_some() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        // SAFETY: both are argument-free CoreGraphics queries.
        if unsafe { CGPreflightScreenCaptureAccess() } {
            return Ok(());
        }
        unsafe { CGRequestScreenCaptureAccess() };
        Err(format!(
            "screenshare: macOS has not given Screen Recording to {}. Open System Settings → Privacy & Security → Screen Recording and turn on the app that started this thin, then restart it. A rebuilt unsigned binary loses the grant (macOS keys it to the code signature).",
            who()
        ))
    }
    #[cfg(not(target_os = "macos"))]
    Err("screenshare: native capture exists on macOS only in this spike; share from the browser (🖥) instead".into())
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("nina-screen-{}-{name}", std::process::id()))
}

/// One frame of display `display` (1 = main) as JPEG, scaled so its
/// longer side is at most `width`, at `quality` (1–100).
pub fn capture_jpeg(display: u32, width: u32, quality: u32) -> Result<Vec<u8>, String> {
    if let Some(p) = std::env::var_os("LIT_SCREEN_STANDIN") {
        return std::fs::read(&p).map_err(|e| format!("screenshare: LIT_SCREEN_STANDIN {}: {e}", PathBuf::from(p).display()));
    }
    let raw = tmp("raw.jpg");
    let out = tmp("out.jpg");
    let cap = Command::new("/usr/sbin/screencapture")
        .args(["-x", "-t", "jpg", "-D", &display.to_string()])
        .arg(&raw)
        .output()
        .map_err(|e| format!("screenshare: run screencapture: {e}"))?;
    if !cap.status.success() || !raw.exists() {
        let why = String::from_utf8_lossy(&cap.stderr).trim().to_string();
        return Err(format!("screenshare: screencapture failed ({why}); Screen Recording for {} is the usual cause", who()));
    }
    let scale = Command::new("/usr/bin/sips")
        .args(["-Z", &width.to_string(), "-s", "format", "jpeg", "-s", "formatOptions", &quality.clamp(1, 100).to_string()])
        .arg(&raw)
        .arg("--out")
        .arg(&out)
        .output()
        .map_err(|e| format!("screenshare: run sips: {e}"))?;
    let _ = std::fs::remove_file(&raw);
    if !scale.status.success() {
        return Err(format!("screenshare: sips failed: {}", String::from_utf8_lossy(&scale.stderr).trim()));
    }
    let bytes = std::fs::read(&out).map_err(|e| format!("screenshare: read frame: {e}"))?;
    let _ = std::fs::remove_file(&out);
    Ok(bytes)
}
