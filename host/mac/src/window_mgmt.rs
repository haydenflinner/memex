//! Thin native macOS window-tiling and workspace-placement edge (`memex.host.v1`).
//!
//! Pure-Rust deterministic display geometry, 10 tiling presets, multi-display
//! wrapping, fail-closed Keycard `cap.window` gating, and Accessibility /
//! `osascript` application hooks. Zero new Cargo dependencies, zero GPUI,
//! Rust 2021 syntax throughout.

use crate::host_bridge::WindowBounds;
use crate::quick_panel::{
    check_surface_keycard, clamp_bounds_to_screen, PanelSlotSpec, QuickPanelState, ScreenFrame,
    DAILY_PANEL_SLOT_ID,
};
use serde_json::{json, Value};

// r[impl window.mgmt.native-edge]
// r[impl window.mgmt.keycard-gate]
// r[impl window.mgmt.tiling-geometry]

pub const CAP_WINDOW: &str = "cap.window";
pub const MAX_GAP_PX: f64 = 64.0;

/// Connected display work-area in AppKit points.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayInfo {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub primary: bool,
}

impl DisplayInfo {
    pub fn default_primary() -> Self {
        Self {
            id: "display-primary".to_string(),
            x: 0.0,
            y: 0.0,
            w: 1440.0,
            h: 900.0,
            primary: true,
        }
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("display-unknown")
            .to_string();
        let x = v.get("x")?.as_f64()?;
        let y = v.get("y")?.as_f64()?;
        let w = v.get("w")?.as_f64()?;
        let h = v.get("h")?.as_f64()?;
        let primary = v.get("primary").and_then(Value::as_bool).unwrap_or(false);
        Some(Self {
            id,
            x,
            y,
            w,
            h,
            primary,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "x": self.x,
            "y": self.y,
            "w": self.w,
            "h": self.h,
            "primary": self.primary,
        })
    }

    pub fn to_screen_frame(&self) -> ScreenFrame {
        ScreenFrame {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
        }
    }
}

/// All 10 supported deterministic tiling presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TilePreset {
    LeftHalf,
    RightHalf,
    Center,
    LeftThird,
    CenterThird,
    RightThird,
    LeftTwoThirds,
    RightTwoThirds,
    AlmostMaximize,
    NextDisplay,
}

impl TilePreset {
    pub const ALL_NAMES: &'static [&'static str] = &[
        "left_half",
        "right_half",
        "center",
        "left_third",
        "center_third",
        "right_third",
        "left_two_thirds",
        "right_two_thirds",
        "almost_maximize",
        "next_display",
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LeftHalf => "left_half",
            Self::RightHalf => "right_half",
            Self::Center => "center",
            Self::LeftThird => "left_third",
            Self::CenterThird => "center_third",
            Self::RightThird => "right_third",
            Self::LeftTwoThirds => "left_two_thirds",
            Self::RightTwoThirds => "right_two_thirds",
            Self::AlmostMaximize => "almost_maximize",
            Self::NextDisplay => "next_display",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "left_half" => Some(Self::LeftHalf),
            "right_half" => Some(Self::RightHalf),
            "center" => Some(Self::Center),
            "left_third" => Some(Self::LeftThird),
            "center_third" => Some(Self::CenterThird),
            "right_third" => Some(Self::RightThird),
            "left_two_thirds" => Some(Self::LeftTwoThirds),
            "right_two_thirds" => Some(Self::RightTwoThirds),
            "almost_maximize" => Some(Self::AlmostMaximize),
            "next_display" => Some(Self::NextDisplay),
            _ => None,
        }
    }
}

/// Reject non-finite or non-positive display frames.
pub fn validate_display(display: &DisplayInfo) -> Result<(), String> {
    if !display.x.is_finite()
        || !display.y.is_finite()
        || !display.w.is_finite()
        || !display.h.is_finite()
    {
        return Err("Display frame must contain only finite coordinates".to_string());
    }
    if display.w <= 0.0 || display.h <= 0.0 {
        return Err("Display width and height must be positive".to_string());
    }
    Ok(())
}

/// Clamp window-tiling outer/inner gap to `[0.0, MAX_GAP_PX]`.
pub fn clamp_gap(gap_px: f64) -> f64 {
    if !gap_px.is_finite() || gap_px < 0.0 {
        0.0
    } else if gap_px > MAX_GAP_PX {
        MAX_GAP_PX
    } else {
        gap_px
    }
}

/// Compute the deterministic integer-rounded target rectangle for `preset`
/// inside `display` with clamped `gap_px`. Matches pure-Lina
/// `ws_compute_tile_rect` in `host/web/memex/workspace-kit.lina` identically.
pub fn compute_tile_rect(
    display: &DisplayInfo,
    preset: TilePreset,
    gap_px: f64,
) -> Result<WindowBounds, String> {
    validate_display(display)?;
    let dx = display.x;
    let dy = display.y;
    let dw = display.w;
    let dh = display.h;

    let mut g = clamp_gap(gap_px);
    let max_h_gap = ((dh - 1.0) / 2.0).max(0.0);
    let max_w_gap = match preset {
        TilePreset::LeftThird
        | TilePreset::CenterThird
        | TilePreset::RightThird
        | TilePreset::LeftTwoThirds
        | TilePreset::RightTwoThirds => ((dw - 3.0) / 4.0).max(0.0),
        TilePreset::LeftHalf | TilePreset::RightHalf => ((dw - 2.0) / 3.0).max(0.0),
        TilePreset::Center | TilePreset::AlmostMaximize | TilePreset::NextDisplay => {
            ((dw - 1.0) / 2.0).max(0.0)
        }
    };
    if g > max_w_gap {
        g = max_w_gap;
    }
    if g > max_h_gap {
        g = max_h_gap;
    }

    let inner_h = (dh - 2.0 * g).max(1.0);
    let top_y = dy + g;
    let half_w = ((dw - 3.0 * g) / 2.0).max(1.0);
    let third_w = ((dw - 4.0 * g) / 3.0).max(1.0);

    let (x, y, w, h) = match preset {
        TilePreset::LeftHalf => (dx + g, top_y, half_w, inner_h),
        TilePreset::RightHalf => (dx + 2.0 * g + half_w, top_y, half_w, inner_h),
        TilePreset::Center => {
            let cw = ((dw - 2.0 * g) * 0.7).max(1.0);
            let ch = (inner_h * 0.85).max(1.0);
            (dx + (dw - cw) / 2.0, dy + (dh - ch) / 2.0, cw, ch)
        }
        TilePreset::LeftThird => (dx + g, top_y, third_w, inner_h),
        TilePreset::CenterThird => (dx + 2.0 * g + third_w, top_y, third_w, inner_h),
        TilePreset::RightThird => (dx + 3.0 * g + 2.0 * third_w, top_y, third_w, inner_h),
        TilePreset::LeftTwoThirds => (dx + g, top_y, third_w * 2.0 + g, inner_h),
        TilePreset::RightTwoThirds => (dx + 2.0 * g + third_w, top_y, third_w * 2.0 + g, inner_h),
        TilePreset::AlmostMaximize | TilePreset::NextDisplay => {
            (dx + g, top_y, (dw - 2.0 * g).max(1.0), inner_h)
        }
    };

    Ok(WindowBounds {
        x: x.round(),
        y: y.round(),
        w: w.round(),
        h: h.round(),
    })
}

/// Choose the next display index wrapping cleanly across connected monitors.
pub fn next_display_index(displays: &[DisplayInfo], current_id: Option<&str>) -> Option<usize> {
    if displays.is_empty() {
        return None;
    }
    if let Some(id) = current_id {
        let trimmed = id.trim();
        if let Some(pos) = displays.iter().position(|d| d.id == trimmed) {
            return Some((pos + 1) % displays.len());
        }
    }
    Some(0)
}

/// Resolve display list from optional request override or host OS enumeration.
pub fn resolve_displays(req: &Value) -> Vec<DisplayInfo> {
    if let Some(arr) = req.get("displays").and_then(Value::as_array) {
        let parsed: Vec<DisplayInfo> = arr.iter().filter_map(DisplayInfo::from_json).collect();
        if !parsed.is_empty() {
            return parsed;
        }
    }
    query_os_displays()
}

/// Query connected macOS screens via `NSScreen` (`objc2`, zero new crates).
#[cfg(target_os = "macos")]
pub fn query_os_displays() -> Vec<DisplayInfo> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send, Encode, Encoding};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgSize {
        w: f64,
        h: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgRect {
        origin: CgPoint,
        size: CgSize,
    }
    unsafe impl Encode for CgPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl Encode for CgSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl Encode for CgRect {
        const ENCODING: Encoding =
            Encoding::Struct("CGRect", &[CgPoint::ENCODING, CgSize::ENCODING]);
    }

    let mut out: Vec<DisplayInfo> = Vec::new();
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if !screens.is_null() {
            let count: usize = msg_send![screens, count];
            for i in 0..count {
                let scr: *mut AnyObject = msg_send![screens, objectAtIndex: i];
                if scr.is_null() {
                    continue;
                }
                let vf: CgRect = msg_send![scr, visibleFrame];
                if vf.size.w.is_finite()
                    && vf.size.h.is_finite()
                    && vf.size.w > 0.0
                    && vf.size.h > 0.0
                {
                    out.push(DisplayInfo {
                        id: if i == 0 {
                            "display-primary".to_string()
                        } else {
                            format!("display-{}", i + 1)
                        },
                        x: vf.origin.x.round(),
                        y: vf.origin.y.round(),
                        w: vf.size.w.round(),
                        h: vf.size.h.round(),
                        primary: i == 0,
                    });
                }
            }
        }
    }
    if out.is_empty() {
        vec![DisplayInfo::default_primary()]
    } else {
        out
    }
}

#[cfg(not(target_os = "macos"))]
pub fn query_os_displays() -> Vec<DisplayInfo> {
    vec![DisplayInfo::default_primary()]
}

/// Sanitize an app name before inserting into an AppleScript string literal.
#[cfg(target_os = "macos")]
fn escape_applescript_string(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', " ")
        .replace('\n', " ")
}

/// Apply a window rect on macOS via `osascript` / System Events Accessibility bridge.
/// Fails closed if macOS Accessibility permission is denied or `osascript` exits non-zero.
#[cfg(target_os = "macos")]
fn apply_rect_via_osascript(app_name: Option<&str>, rect: &WindowBounds) -> Result<(), String> {
    let x = rect.x.round() as i64;
    let y = rect.y.round() as i64;
    let r = (rect.x + rect.w).round() as i64;
    let b = (rect.y + rect.h).round() as i64;
    let script = if let Some(name) = app_name {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Target application name must not be empty".to_string());
        }
        let esc = escape_applescript_string(trimmed);
        format!(
            "tell application \"System Events\" to tell process \"{esc}\" to set bounds of front window to {{{x}, {y}, {r}, {b}}}"
        )
    } else {
        format!(
            "tell application \"System Events\" to tell (first process whose frontmost is true) to set bounds of front window to {{{x}, {y}, {r}, {b}}}"
        )
    };
    let out = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| format!("osascript unavailable: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.is_empty() {
            return Err("Accessibility denied or target window unavailable".to_string());
        }
        return Err(stderr);
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn apply_rect_via_osascript(_app_name: Option<&str>, _rect: &WindowBounds) -> Result<(), String> {
    Err("Native macOS Accessibility tiling requires macOS".to_string())
}

/// Handle `window.list_displays` gated on Keycard `cap.window`.
pub fn handle_list_displays(req: &Value) -> Value {
    if let Err(denied) = check_surface_keycard(req, CAP_WINDOW) {
        return denied;
    }
    let displays = resolve_displays(req);
    let list: Vec<Value> = displays.iter().map(DisplayInfo::to_json).collect();
    json!({
        "ok": true,
        "count": list.len(),
        "displays": list,
    })
}

/// Handle `window.tile_active` gated on Keycard `cap.window`.
pub fn handle_tile_active(req: &Value) -> Value {
    if let Err(denied) = check_surface_keycard(req, CAP_WINDOW) {
        return denied;
    }
    let raw_preset = req.get("preset").and_then(Value::as_str).unwrap_or("");
    let Some(preset) = TilePreset::parse(raw_preset) else {
        return json!({
            "ok": false,
            "code": "invalid_preset",
            "error": format!("Unknown tiling preset '{raw_preset}'"),
            "supported_presets": TilePreset::ALL_NAMES,
        });
    };
    let displays = resolve_displays(req);
    let current_id = req.get("display_id").and_then(Value::as_str);
    let target_display = if preset == TilePreset::NextDisplay {
        let Some(idx) = next_display_index(&displays, current_id) else {
            return json!({
                "ok": false,
                "code": "no_displays",
                "error": "No connected displays available",
            });
        };
        displays[idx].clone()
    } else if let Some(id) = current_id {
        let trimmed = id.trim();
        if let Some(found) = displays.iter().find(|d| d.id == trimmed) {
            found.clone()
        } else {
            displays[0].clone()
        }
    } else {
        displays[0].clone()
    };
    let gap_px = req.get("gap_px").and_then(Value::as_f64).unwrap_or(0.0);
    let rect = match compute_tile_rect(&target_display, preset, gap_px) {
        Ok(r) => r,
        Err(reason) => {
            return json!({
                "ok": false,
                "code": "invalid_display",
                "error": reason,
            });
        }
    };
    let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let app_name = req.get("app").and_then(Value::as_str);
    if !dry_run && cfg!(target_os = "macos") {
        if let Err(err) = apply_rect_via_osascript(app_name, &rect) {
            return json!({
                "ok": false,
                "code": "accessibility_denied",
                "error": err,
                "preset": preset.as_str(),
                "display_id": target_display.id,
                "rect": rect.to_json(),
            });
        }
    }
    json!({
        "ok": true,
        "preset": preset.as_str(),
        "display_id": target_display.id,
        "gap_px": clamp_gap(gap_px),
        "rect": rect.to_json(),
        "dry_run": dry_run || !cfg!(target_os = "macos"),
    })
}

/// Handle `window.apply_workspace` gated on Keycard `cap.window`.
/// Places named multi-app windows via Accessibility/`osascript` and positions
/// Memex's Floating Daily Note (`win-mac-daily`) natively alongside them.
pub fn handle_apply_workspace(req: &Value, quick: &mut QuickPanelState) -> Value {
    if let Err(denied) = check_surface_keycard(req, CAP_WINDOW) {
        return denied;
    }
    let workspace_name = req
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled Workspace");
    let Some(zones) = req.get("zones").and_then(Value::as_array) else {
        return json!({
            "ok": false,
            "code": "invalid_zones",
            "error": "window.apply_workspace requires a zones array",
        });
    };
    if zones.is_empty() {
        return json!({
            "ok": false,
            "code": "invalid_zones",
            "error": "window.apply_workspace requires at least one zone",
        });
    }
    let displays = resolve_displays(req);
    let gap_px = req.get("gap_px").and_then(Value::as_f64).unwrap_or(8.0);
    let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);

    let mut applied: Vec<Value> = Vec::new();
    let mut daily_placed: Option<Value> = None;

    for zone in zones {
        let app = zone
            .get("app")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let window_id = zone
            .get("window_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let is_daily = zone
            .get("is_daily_note")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || window_id == DAILY_PANEL_SLOT_ID;
        let preset_raw = zone
            .get("preset")
            .and_then(Value::as_str)
            .unwrap_or("right_third");
        let Some(preset) = TilePreset::parse(preset_raw) else {
            return json!({
                "ok": false,
                "code": "invalid_preset",
                "error": format!("Unknown tiling preset '{preset_raw}'"),
                "app": app,
            });
        };
        let display_id = zone.get("display_id").and_then(Value::as_str);
        let display = if let Some(id) = display_id {
            let trimmed = id.trim();
            if let Some(found) = displays.iter().find(|d| d.id == trimmed) {
                found.clone()
            } else {
                displays[0].clone()
            }
        } else {
            displays[0].clone()
        };
        let rect = match compute_tile_rect(&display, preset, gap_px) {
            Ok(r) => r,
            Err(reason) => {
                return json!({
                    "ok": false,
                    "code": "invalid_display",
                    "error": reason,
                });
            }
        };

        if is_daily {
            let screen = display.to_screen_frame();
            let clamped = clamp_bounds_to_screen(&rect, &screen);
            let slot: PanelSlotSpec = quick.summon_daily(Some(&screen)).clone();
            let mut home = slot.home.clone();
            home.bounds = Some(clamped.clone());
            let _ = quick.set_daily_home(home, Some(&screen));
            let pinned = zone.get("pinned").and_then(Value::as_bool).unwrap_or(true);
            let updated = quick.set_daily_pinned(Some(pinned)).clone();
            let entry = json!({
                "kind": "daily_note",
                "window_id": updated.id,
                "app": "Daily Note",
                "page": updated.home.page,
                "preset": preset.as_str(),
                "display_id": display.id,
                "pinned": updated.pinned,
                "visible": updated.visible,
                "rect": updated.bounds.to_json(),
            });
            daily_placed = Some(entry.clone());
            applied.push(entry);
        } else {
            if app.is_empty() {
                return json!({
                    "ok": false,
                    "code": "invalid_zone_app",
                    "error": "Each non-daily zone must specify an app name",
                });
            }
            let mut status = "planned";
            if !dry_run && cfg!(target_os = "macos") {
                if let Err(err) = apply_rect_via_osascript(Some(app), &rect) {
                    return json!({
                        "ok": false,
                        "code": "accessibility_denied",
                        "error": err,
                        "app": app,
                        "preset": preset.as_str(),
                    });
                }
                status = "applied";
            }
            applied.push(json!({
                "kind": "app",
                "app": app,
                "bundle_id": zone.get("bundle_id").and_then(Value::as_str).unwrap_or(""),
                "preset": preset.as_str(),
                "display_id": display.id,
                "status": status,
                "rect": rect.to_json(),
            }));
        }
    }

    json!({
        "ok": true,
        "workspace": workspace_name,
        "gap_px": clamp_gap(gap_px),
        "applied_count": applied.len(),
        "daily_note": daily_placed,
        "placements": applied,
        "dry_run": dry_run || !cfg!(target_os = "macos"),
    })
}

/// Enumerate running visible macOS applications via `NSWorkspace` fail-closed.
#[cfg(target_os = "macos")]
fn query_visible_apps() -> Result<Vec<Value>, String> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    let mut apps: Vec<Value> = Vec::new();
    unsafe {
        let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        if ws.is_null() {
            return Err("NSWorkspace unavailable".to_string());
        }
        let running: *mut AnyObject = msg_send![ws, runningApplications];
        if running.is_null() {
            return Err("NSWorkspace runningApplications unavailable".to_string());
        }
        let count: usize = msg_send![running, count];
        for i in 0..count {
            let app: *mut AnyObject = msg_send![running, objectAtIndex: i];
            if app.is_null() {
                continue;
            }
            // NSApplicationActivationPolicyRegular == 0 (visible user apps only).
            let policy: isize = msg_send![app, activationPolicy];
            if policy != 0 {
                continue;
            }
            let pid: i32 = msg_send![app, processIdentifier];
            let active: bool = msg_send![app, isActive];
            let name_obj: *mut AnyObject = msg_send![app, localizedName];
            let bundle_obj: *mut AnyObject = msg_send![app, bundleIdentifier];
            let name = ns_obj_to_string(name_obj);
            let bundle_id = ns_obj_to_string(bundle_obj);
            if !name.is_empty() || !bundle_id.is_empty() {
                apps.push(json!({
                    "name": name,
                    "bundle_id": bundle_id,
                    "pid": pid,
                    "active": active,
                }));
            }
        }
    }
    Ok(apps)
}

#[cfg(target_os = "macos")]
unsafe fn ns_obj_to_string(obj: *mut objc2::runtime::AnyObject) -> String {
    use objc2::msg_send;
    if obj.is_null() {
        return String::new();
    }
    unsafe {
        let utf8: *const std::ffi::c_char = msg_send![obj, UTF8String];
        if utf8.is_null() {
            return String::new();
        }
        std::ffi::CStr::from_ptr(utf8)
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(not(target_os = "macos"))]
fn query_visible_apps() -> Result<Vec<Value>, String> {
    Err("window.list_apps requires macOS NSWorkspace".to_string())
}

/// Handle `window.list_apps` gated on Keycard `cap.window`.
pub fn handle_list_apps(req: &Value) -> Value {
    if let Err(denied) = check_surface_keycard(req, CAP_WINDOW) {
        return denied;
    }
    let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    if dry_run {
        let fixture = req
            .get("apps")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        return json!({
            "ok": true,
            "count": fixture.len(),
            "apps": fixture,
            "dry_run": true,
        });
    }
    match query_visible_apps() {
        Ok(apps) => json!({
            "ok": true,
            "count": apps.len(),
            "apps": apps,
            "dry_run": false,
        }),
        Err(err) => json!({
            "ok": false,
            "code": "apps_unavailable",
            "error": err,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn primary_1440() -> DisplayInfo {
        DisplayInfo {
            id: "display-primary".to_string(),
            x: 0.0,
            y: 0.0,
            w: 1440.0,
            h: 900.0,
            primary: true,
        }
    }

    fn secondary_left() -> DisplayInfo {
        DisplayInfo {
            id: "display-2".to_string(),
            x: -1920.0,
            y: 0.0,
            w: 1920.0,
            h: 1080.0,
            primary: false,
        }
    }

    fn window_kc() -> Value {
        json!({ "caps": [CAP_WINDOW], "revoked": false })
    }

    // r[verify window.mgmt.tiling-geometry]
    #[test]
    fn all_ten_presets_compute_deterministic_rects() {
        let d = primary_1440();
        let g = 8.0;

        let lh = compute_tile_rect(&d, TilePreset::LeftHalf, g).unwrap();
        let rh = compute_tile_rect(&d, TilePreset::RightHalf, g).unwrap();
        assert_eq!(lh.x, 8.0);
        assert_eq!(lh.y, 8.0);
        assert_eq!(lh.w, 708.0);
        assert_eq!(lh.h, 884.0);
        assert_eq!(rh.x, 724.0);
        assert_eq!(rh.w, 708.0);
        assert_eq!(lh.w + g + rh.w, d.w - 2.0 * g);

        let lt = compute_tile_rect(&d, TilePreset::LeftThird, g).unwrap();
        let ct = compute_tile_rect(&d, TilePreset::CenterThird, g).unwrap();
        let rt = compute_tile_rect(&d, TilePreset::RightThird, g).unwrap();
        assert_eq!(lt.x, 8.0);
        assert_eq!(lt.w, 469.0);
        assert_eq!(ct.x, 485.0);
        assert_eq!(ct.w, 469.0);
        assert_eq!(rt.x, 963.0);
        assert_eq!(rt.w, 469.0);

        let l2 = compute_tile_rect(&d, TilePreset::LeftTwoThirds, g).unwrap();
        let r2 = compute_tile_rect(&d, TilePreset::RightTwoThirds, g).unwrap();
        assert_eq!(l2.x, 8.0);
        assert_eq!(l2.w, 947.0);
        assert_eq!(r2.x, 485.0);
        assert_eq!(r2.w, 947.0);

        let c = compute_tile_rect(&d, TilePreset::Center, g).unwrap();
        assert_eq!(c.x, 222.0);
        assert_eq!(c.y, 74.0);
        assert_eq!(c.w, 997.0);
        assert_eq!(c.h, 751.0);

        let am = compute_tile_rect(&d, TilePreset::AlmostMaximize, g).unwrap();
        assert_eq!(
            am,
            WindowBounds {
                x: 8.0,
                y: 8.0,
                w: 1424.0,
                h: 884.0
            }
        );

        let nd = compute_tile_rect(&d, TilePreset::NextDisplay, g).unwrap();
        assert_eq!(nd, am);
    }

    // r[verify window.mgmt.tiling-geometry]
    #[test]
    fn gap_clamping_and_invalid_display_rejection() {
        assert_eq!(clamp_gap(-10.0), 0.0);
        assert_eq!(clamp_gap(f64::NAN), 0.0);
        assert_eq!(clamp_gap(f64::INFINITY), 0.0);
        assert_eq!(clamp_gap(120.0), MAX_GAP_PX);

        let tiny = DisplayInfo {
            id: "tiny".to_string(),
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            primary: false,
        };
        let rect = compute_tile_rect(&tiny, TilePreset::LeftThird, 64.0).unwrap();
        assert!(rect.w >= 1.0 && rect.h >= 1.0);

        let zero_w = DisplayInfo {
            id: "bad-w".to_string(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 900.0,
            primary: false,
        };
        assert!(compute_tile_rect(&zero_w, TilePreset::LeftHalf, 8.0).is_err());

        let neg_h = DisplayInfo {
            id: "bad-h".to_string(),
            x: 0.0,
            y: 0.0,
            w: 1440.0,
            h: -10.0,
            primary: false,
        };
        assert!(compute_tile_rect(&neg_h, TilePreset::RightHalf, 8.0).is_err());

        let nan_x = DisplayInfo {
            id: "nan".to_string(),
            x: f64::NAN,
            y: 0.0,
            w: 1440.0,
            h: 900.0,
            primary: false,
        };
        assert!(compute_tile_rect(&nan_x, TilePreset::Center, 0.0).is_err());
    }

    // r[verify window.mgmt.tiling-geometry]
    #[test]
    fn next_display_wraps_and_supports_negative_origins() {
        assert_eq!(next_display_index(&[], Some("display-primary")), None);

        let one = vec![primary_1440()];
        assert_eq!(next_display_index(&one, Some("display-primary")), Some(0));

        let two = vec![primary_1440(), secondary_left()];
        assert_eq!(next_display_index(&two, Some("display-primary")), Some(1));
        assert_eq!(next_display_index(&two, Some("display-2")), Some(0));
        assert_eq!(next_display_index(&two, Some("unknown")), Some(0));

        let sec_rect = compute_tile_rect(&two[1], TilePreset::LeftHalf, 0.0).unwrap();
        assert_eq!(sec_rect.x, -1920.0);
        assert_eq!(sec_rect.w, 960.0);
        assert_eq!(sec_rect.h, 1080.0);
    }

    // r[verify window.mgmt.keycard-gate]
    #[test]
    fn keycard_cap_window_fails_closed() {
        let mut quick = QuickPanelState::default();
        assert_eq!(handle_list_displays(&json!({}))["code"], "keycard_missing");
        assert_eq!(
            handle_tile_active(&json!({ "preset": "left_half", "dry_run": true }))["code"],
            "keycard_missing"
        );
        assert_eq!(
            handle_apply_workspace(&json!({ "zones": [], "dry_run": true }), &mut quick)["code"],
            "keycard_missing"
        );
        assert_eq!(
            handle_list_apps(&json!({ "dry_run": true }))["code"],
            "keycard_missing"
        );

        let wrong_cap = json!({ "keycard": { "caps": ["cap.screen"] }, "dry_run": true });
        assert_eq!(handle_tile_active(&wrong_cap)["code"], "keycard_denied");

        let revoked = json!({ "keycard": { "caps": [CAP_WINDOW], "revoked": true } });
        assert_eq!(handle_list_displays(&revoked)["code"], "keycard_revoked");

        let expired = json!({
            "keycard": { "caps": [CAP_WINDOW], "expires_ms": 100.0 },
            "now_ms": 200.0,
        });
        assert_eq!(
            handle_apply_workspace(&expired, &mut quick)["code"],
            "keycard_expired"
        );
        assert_eq!(handle_list_apps(&revoked)["code"], "keycard_revoked");
    }

    // r[verify window.mgmt.native-edge]
    #[test]
    fn apply_workspace_places_daily_note_alongside_apps() {
        let mut quick = QuickPanelState::default();
        let req = json!({
            "keycard": window_kc(),
            "name": "Coding + Daily Note",
            "gap_px": 8.0,
            "dry_run": true,
            "displays": [primary_1440().to_json()],
            "zones": [
                { "app": "Editor", "bundle_id": "com.example.editor", "preset": "left_two_thirds" },
                { "app": "Daily Note", "window_id": DAILY_PANEL_SLOT_ID, "is_daily_note": true, "preset": "right_third", "pinned": true }
            ]
        });
        let res = handle_apply_workspace(&req, &mut quick);
        assert_eq!(res["ok"], true);
        assert_eq!(res["workspace"], "Coding + Daily Note");
        assert_eq!(res["applied_count"], 2);
        assert_eq!(res["daily_note"]["window_id"], DAILY_PANEL_SLOT_ID);
        assert_eq!(res["daily_note"]["pinned"], true);
        assert_eq!(res["daily_note"]["visible"], true);
        assert_eq!(res["daily_note"]["rect"]["x"], 963.0);

        let daily_slot = quick.daily().expect("daily slot created");
        assert!(daily_slot.visible);
        assert!(daily_slot.pinned);
        assert_eq!(daily_slot.bounds.x, 963.0);
    }

    // r[verify window.mgmt.native-edge]
    #[test]
    fn tile_active_and_list_apps_dry_run_work() {
        let displays = vec![primary_1440().to_json(), secondary_left().to_json()];
        let tile = handle_tile_active(&json!({
            "keycard": window_kc(),
            "preset": "next_display",
            "display_id": "display-primary",
            "gap_px": 8.0,
            "displays": displays,
            "dry_run": true
        }));
        assert_eq!(tile["ok"], true);
        assert_eq!(tile["display_id"], "display-2");
        assert_eq!(tile["rect"]["x"], -1912.0);

        let bad_preset = handle_tile_active(&json!({
            "keycard": window_kc(),
            "preset": "diagonal_split",
            "dry_run": true
        }));
        assert_eq!(bad_preset["ok"], false);
        assert_eq!(bad_preset["code"], "invalid_preset");

        let apps = handle_list_apps(&json!({
            "keycard": window_kc(),
            "dry_run": true,
            "apps": [
                { "name": "Browser", "bundle_id": "com.apple.Safari", "pid": 42, "active": true }
            ]
        }));
        assert_eq!(apps["ok"], true);
        assert_eq!(apps["count"], 1);
    }
}
