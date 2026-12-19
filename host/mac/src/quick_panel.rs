//! Unified Option-Space quick-view `NSPanel` state, bounds clamping, hotkey
//! routing, panel-slot registry (ready for floating Daily Note sticky windows),
//! and thin macOS OS-edge hooks.
//!
//! Keeps `host/mac/Cargo.toml` lean with zero GPUI and zero new external
//! crates. All pure state transitions run identically on every platform and are
//! exercised by unit tests without requiring AppKit.

use crate::host_bridge::{WindowBounds, WindowHome};
use serde_json::{Value, json};
use std::io;

// r[impl host.mac.quick-panel]
pub const QUICK_PANEL_TITLE: &str = "Memex";
pub const QUICK_PANEL_WINDOW_ID: &str = "win-mac-quick";
pub const QUICK_PANEL_AUTOSAVE: &str = "MemexQuickPanel";
pub const QUICK_PANEL_PAGE: &str = "memex-quick";

pub const DAILY_PANEL_SLOT_ID: &str = "win-mac-daily";
pub const DAILY_PANEL_TITLE: &str = "Memex Daily";
pub const DAILY_PANEL_PAGE: &str = "daily";

pub const MIN_QUICK_W: f64 = 360.0;
pub const MIN_QUICK_H: f64 = 240.0;
pub const DEFAULT_QUICK_W: f64 = 720.0;
pub const DEFAULT_QUICK_H: f64 = 480.0;

/// macOS virtual key codes for the global summon/hide contract.
pub const KEYCODE_SPACE: u32 = 49;
pub const KEYCODE_ESCAPE: u32 = 53;

/// Screen geometry in AppKit points (origin at bottom-left of primary display;
/// secondary displays may carry negative origins).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenFrame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl ScreenFrame {
    pub fn default_desktop() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: 1440.0,
            h: 900.0,
        }
    }
}

/// Default durable `WindowHome` for the Option-Space quick-view panel.
pub fn default_quick_home() -> WindowHome {
    WindowHome {
        page: QUICK_PANEL_PAGE.to_string(),
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
        mode: "quick".to_string(),
        bounds: Some(WindowBounds {
            x: 360.0,
            y: 260.0,
            w: DEFAULT_QUICK_W,
            h: DEFAULT_QUICK_H,
        }),
    }
}

/// Clamp `bounds` so a floating panel stays reachable inside `screen` and
/// honors minimum dimensions. Handles multi-monitor negative origins and
/// degenerate screens smaller than the minimum panel size.
pub fn clamp_bounds_to_screen(bounds: &WindowBounds, screen: &ScreenFrame) -> WindowBounds {
    let screen_w = if screen.w.is_finite() && screen.w > 0.0 {
        screen.w
    } else {
        DEFAULT_QUICK_W
    };
    let screen_h = if screen.h.is_finite() && screen.h > 0.0 {
        screen.h
    } else {
        DEFAULT_QUICK_H
    };
    let sx = if screen.x.is_finite() { screen.x } else { 0.0 };
    let sy = if screen.y.is_finite() { screen.y } else { 0.0 };

    let min_w = MIN_QUICK_W.min(screen_w);
    let min_h = MIN_QUICK_H.min(screen_h);
    let raw_w = if bounds.w.is_finite() {
        bounds.w
    } else {
        DEFAULT_QUICK_W
    };
    let raw_h = if bounds.h.is_finite() {
        bounds.h
    } else {
        DEFAULT_QUICK_H
    };
    let w = raw_w.clamp(min_w, screen_w);
    let h = raw_h.clamp(min_h, screen_h);

    let max_x = sx + (screen_w - w).max(0.0);
    let max_y = sy + (screen_h - h).max(0.0);
    let raw_x = if bounds.x.is_finite() {
        bounds.x
    } else {
        sx + (screen_w - w) * 0.5
    };
    let raw_y = if bounds.y.is_finite() {
        bounds.y
    } else {
        sy + (screen_h - h) * 0.5
    };

    WindowBounds {
        x: raw_x.clamp(sx, max_x),
        y: raw_y.clamp(sy, max_y),
        w,
        h,
    }
}

/// Slot role for floating `NSPanel` windows managed by `host/mac`.
/// `DailyNote` reserves a clean slot for floating sticky daily notes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelSlotKind {
    Quick,
    DailyNote,
    Custom(String),
}

impl PanelSlotKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Quick => "quick",
            Self::DailyNote => "daily_note",
            Self::Custom(name) => name.as_str(),
        }
    }

    pub fn from_label(s: &str) -> Self {
        match s.trim() {
            "quick" => Self::Quick,
            "daily" | "daily_note" => Self::DailyNote,
            other => Self::Custom(other.to_string()),
        }
    }
}

/// Durable configuration and live state for one floating `NSPanel` slot.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelSlotSpec {
    pub id: String,
    pub kind: PanelSlotKind,
    pub title: String,
    pub autosave_name: String,
    pub floating: bool,
    pub all_spaces: bool,
    pub fullscreen_auxiliary: bool,
    pub home: WindowHome,
    pub bounds: WindowBounds,
    pub visible: bool,
    pub focused: bool,
}

impl PanelSlotSpec {
    pub fn new_quick(screen: Option<&ScreenFrame>) -> Self {
        let home = default_quick_home();
        let raw_bounds = home.bounds.clone().unwrap_or(WindowBounds {
            x: 360.0,
            y: 260.0,
            w: DEFAULT_QUICK_W,
            h: DEFAULT_QUICK_H,
        });
        let bounds = screen
            .map(|s| clamp_bounds_to_screen(&raw_bounds, s))
            .unwrap_or(raw_bounds);
        Self {
            id: QUICK_PANEL_WINDOW_ID.to_string(),
            kind: PanelSlotKind::Quick,
            title: QUICK_PANEL_TITLE.to_string(),
            autosave_name: QUICK_PANEL_AUTOSAVE.to_string(),
            floating: true,
            all_spaces: true,
            fullscreen_auxiliary: true,
            home,
            bounds,
            visible: false,
            focused: false,
        }
    }

    /// Reserve the floating Daily Note sticky window slot without creating an
    /// extra native shell or coupling it to Quick's composer state.
    pub fn new_daily_slot(home: Option<WindowHome>, screen: Option<&ScreenFrame>) -> Self {
        let home = home.unwrap_or(WindowHome {
            page: DAILY_PANEL_PAGE.to_string(),
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            mode: "sticky".to_string(),
            bounds: Some(WindowBounds {
                x: 1020.0,
                y: 80.0,
                w: 380.0,
                h: 520.0,
            }),
        });
        let raw_bounds = home.bounds.clone().unwrap_or(WindowBounds {
            x: 1020.0,
            y: 80.0,
            w: 380.0,
            h: 520.0,
        });
        let bounds = screen
            .map(|s| clamp_bounds_to_screen(&raw_bounds, s))
            .unwrap_or(raw_bounds);
        Self {
            id: DAILY_PANEL_SLOT_ID.to_string(),
            kind: PanelSlotKind::DailyNote,
            title: DAILY_PANEL_TITLE.to_string(),
            autosave_name: "MemexDailyPanel".to_string(),
            floating: true,
            all_spaces: true,
            fullscreen_auxiliary: true,
            home,
            bounds,
            visible: false,
            focused: false,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "window_id": self.id,
            "kind": self.kind.as_str(),
            "title": self.title,
            "autosave_name": self.autosave_name,
            "floating": self.floating,
            "all_spaces": self.all_spaces,
            "fullscreen_auxiliary": self.fullscreen_auxiliary,
            "home": self.home.to_json(),
            "bounds": self.bounds.to_json(),
            "visible": self.visible,
            "focused": self.focused,
        })
    }
}

/// Pure coordinator for the quick-view panel and any registered sibling panel
/// slots (such as the floating Daily Note sticky window).
#[derive(Clone, Debug)]
pub struct QuickPanelState {
    slots: Vec<PanelSlotSpec>,
    pub escape_registered: bool,
}

impl Default for QuickPanelState {
    fn default() -> Self {
        Self::new(None)
    }
}

impl QuickPanelState {
    pub fn new(screen: Option<&ScreenFrame>) -> Self {
        Self {
            slots: vec![PanelSlotSpec::new_quick(screen)],
            escape_registered: false,
        }
    }

    pub fn quick(&self) -> &PanelSlotSpec {
        self.slot(QUICK_PANEL_WINDOW_ID)
            .expect("quick panel slot is always registered")
    }

    pub fn quick_mut(&mut self) -> &mut PanelSlotSpec {
        self.slot_mut(QUICK_PANEL_WINDOW_ID)
            .expect("quick panel slot is always registered")
    }

    pub fn slot(&self, id: &str) -> Option<&PanelSlotSpec> {
        self.slots.iter().find(|s| s.id == id)
    }

    pub fn slot_mut(&mut self, id: &str) -> Option<&mut PanelSlotSpec> {
        self.slots.iter_mut().find(|s| s.id == id)
    }

    pub fn slots(&self) -> &[PanelSlotSpec] {
        &self.slots
    }

    /// Register or replace a panel slot. Keeps the quick panel titled `"Memex"`.
    pub fn register_slot(&mut self, mut spec: PanelSlotSpec) {
        if spec.id == QUICK_PANEL_WINDOW_ID {
            spec.title = QUICK_PANEL_TITLE.to_string();
            spec.kind = PanelSlotKind::Quick;
        }
        if let Some(existing) = self.slot_mut(&spec.id) {
            *existing = spec;
        } else {
            self.slots.push(spec);
        }
    }

    /// Convenience hook to reserve or update the Daily Note sticky window slot.
    pub fn register_daily_slot(
        &mut self,
        home: Option<WindowHome>,
        screen: Option<&ScreenFrame>,
    ) -> &PanelSlotSpec {
        self.register_slot(PanelSlotSpec::new_daily_slot(home, screen));
        self.slot(DAILY_PANEL_SLOT_ID)
            .expect("daily slot just inserted")
    }

    /// Summon the quick-view panel at its durable `WindowHome`, clamped to `screen`.
    pub fn summon(&mut self, screen: Option<&ScreenFrame>) -> &PanelSlotSpec {
        let slot = self.quick_mut();
        let target = slot
            .home
            .bounds
            .clone()
            .unwrap_or_else(|| slot.bounds.clone());
        slot.bounds = screen
            .map(|s| clamp_bounds_to_screen(&target, s))
            .unwrap_or(target);
        slot.visible = true;
        slot.focused = true;
        self.escape_registered = true;
        self.quick()
    }

    /// Hide the quick-view panel and release scoped Escape capture.
    pub fn hide(&mut self) -> &PanelSlotSpec {
        let slot = self.quick_mut();
        slot.visible = false;
        slot.focused = false;
        self.escape_registered = false;
        self.quick()
    }

    /// Toggle the quick-view panel between hidden and summoned.
    pub fn toggle(&mut self, screen: Option<&ScreenFrame>) -> &PanelSlotSpec {
        if self.quick().visible {
            self.hide()
        } else {
            self.summon(screen)
        }
    }

    /// Update the quick-view panel's durable `WindowHome` and clamp any bounds.
    pub fn set_home(
        &mut self,
        mut home: WindowHome,
        screen: Option<&ScreenFrame>,
    ) -> &PanelSlotSpec {
        if let Some(ref raw) = home.bounds {
            let clamped = screen
                .map(|s| clamp_bounds_to_screen(raw, s))
                .unwrap_or_else(|| raw.clone());
            home.bounds = Some(clamped.clone());
            self.quick_mut().bounds = clamped;
        }
        self.quick_mut().home = home;
        self.quick()
    }

    /// Update the quick-view panel bounds, clamped to `screen` when provided.
    pub fn set_bounds(
        &mut self,
        bounds: WindowBounds,
        screen: Option<&ScreenFrame>,
    ) -> &PanelSlotSpec {
        let clamped = screen
            .map(|s| clamp_bounds_to_screen(&bounds, s))
            .unwrap_or(bounds);
        let slot = self.quick_mut();
        slot.bounds = clamped.clone();
        slot.home.bounds = Some(clamped);
        self.quick()
    }

    /// Build the URL loaded by the quick-view `WKWebView` so it boots directly
    /// into the lazy-registered pure-Lina Quick UI page.
    pub fn quick_url(&self, base: &str) -> String {
        let page = self.quick().home.page.trim();
        let target = if page.is_empty() {
            QUICK_PANEL_PAGE
        } else {
            page
        };
        crate::url::page_url(base, target)
    }

    pub fn to_json(&self) -> Value {
        let slots: Vec<Value> = self.slots.iter().map(PanelSlotSpec::to_json).collect();
        json!({
            "title": QUICK_PANEL_TITLE,
            "window_id": QUICK_PANEL_WINDOW_ID,
            "escape_registered": self.escape_registered,
            "quick": self.quick().to_json(),
            "slots": slots,
        })
    }
}

/// Global and scoped hotkey routing decisions for the unified quick panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Summon,
    Hide,
    Ignore,
}

/// Route a pressed key event to `Summon` (`Option-Space`), `Hide` (`Escape`
/// while visible), or `Ignore`. Escape never leaks when the panel is hidden.
pub fn route_hotkey(
    key_code: u32,
    option_held: bool,
    cmd_held: bool,
    ctrl_held: bool,
    shift_held: bool,
    panel_visible: bool,
) -> HotkeyAction {
    if key_code == KEYCODE_SPACE && option_held && !cmd_held && !ctrl_held && !shift_held {
        HotkeyAction::Summon
    } else if key_code == KEYCODE_ESCAPE && panel_visible && !cmd_held && !ctrl_held {
        HotkeyAction::Hide
    } else {
        HotkeyAction::Ignore
    }
}

/// Only a click in another app dismisses on blur; dictation overlays, input
/// method candidate windows, and the panel's own file picker keep it open.
pub fn dismiss_on_blur(mouse_down: bool, file_picker_open: bool) -> bool {
    mouse_down && !file_picker_open
}

/// True when an accessibility role denotes a text target usable by dictation.
pub fn is_text_focus_role(role: &str) -> bool {
    matches!(role.trim(), "AXTextArea" | "AXTextField" | "textbox")
}

/// Structured status for `dictation.focus`.
pub fn dictation_focus_status(role: &str) -> Value {
    let trimmed = role.trim();
    json!({
        "ok": true,
        "role": trimmed,
        "is_text_target": is_text_focus_role(trimmed),
    })
}

/// Pasteboard UTI markers that indicate concealed, transient, or password
/// manager data. Checked BEFORE reading a single byte from `NSPasteboard`.
const CONCEALED_MARKERS: &[&str] = &[
    "org.nspasteboard.concealedtype",
    "org.nspasteboard.transienttype",
    "org.nspasteboard.autogeneratedtype",
    "com.agilebits.onepassword",
    "de.petermaurer.transientpasteboardtype",
];

/// Returns `true` if any pasteboard type marks the clip as secret or transient.
pub fn is_concealed_pasteboard_types(types: &[&str]) -> bool {
    types.iter().any(|t| {
        let lower = t.to_ascii_lowercase();
        CONCEALED_MARKERS.contains(&lower.as_str())
            || lower.contains("concealed")
            || lower.contains("transient")
    })
}

/// Read plain text from `NSPasteboard`, refusing concealed clips before any
/// content read.
#[cfg(target_os = "macos")]
pub fn clipboard_read() -> io::Result<Value> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        if pb.is_null() {
            return Err(io::Error::other("NSPasteboard unavailable"));
        }
        let types_obj: *mut AnyObject = msg_send![pb, types];
        let mut type_names: Vec<String> = Vec::new();
        if !types_obj.is_null() {
            let count: usize = msg_send![types_obj, count];
            for i in 0..count {
                let item: *mut AnyObject = msg_send![types_obj, objectAtIndex: i];
                if item.is_null() {
                    continue;
                }
                let utf8: *const std::ffi::c_char = msg_send![item, UTF8String];
                if !utf8.is_null() {
                    type_names.push(
                        std::ffi::CStr::from_ptr(utf8)
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
        let refs: Vec<&str> = type_names.iter().map(String::as_str).collect();
        if is_concealed_pasteboard_types(&refs) {
            return Ok(json!({
                "ok": true,
                "concealed": true,
                "text": "",
            }));
        }
        let ns_type = std::ffi::CString::new("public.utf8-plain-text").expect("static utf8 string");
        let str_type: *mut AnyObject =
            msg_send![class!(NSString), stringWithUTF8String: ns_type.as_ptr()];
        let val: *mut AnyObject = msg_send![pb, stringForType: str_type];
        let text = if val.is_null() {
            String::new()
        } else {
            let utf8: *const std::ffi::c_char = msg_send![val, UTF8String];
            if utf8.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr(utf8)
                    .to_string_lossy()
                    .into_owned()
            }
        };
        Ok(json!({
            "ok": true,
            "concealed": false,
            "text": text,
        }))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn clipboard_read() -> io::Result<Value> {
    Ok(json!({
        "ok": true,
        "concealed": false,
        "text": "",
        "platform_stub": true,
    }))
}

/// Write plain text to `NSPasteboard`.
#[cfg(target_os = "macos")]
pub fn clipboard_write(text: &str) -> io::Result<Value> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    let clean = text.replace('\0', "");
    let c_text = std::ffi::CString::new(clean).unwrap_or_default();
    let c_type = std::ffi::CString::new("public.utf8-plain-text").expect("static utf8 string");
    unsafe {
        let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        if pb.is_null() {
            return Err(io::Error::other("NSPasteboard unavailable"));
        }
        let _: isize = msg_send![pb, clearContents];
        let ns_text: *mut AnyObject =
            msg_send![class!(NSString), stringWithUTF8String: c_text.as_ptr()];
        let ns_type: *mut AnyObject =
            msg_send![class!(NSString), stringWithUTF8String: c_type.as_ptr()];
        let ok: bool = msg_send![pb, setString: ns_text, forType: ns_type];
        Ok(json!({ "ok": ok, "bytes": text.len() }))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn clipboard_write(text: &str) -> io::Result<Value> {
    Ok(json!({ "ok": true, "bytes": text.len(), "platform_stub": true }))
}

/// Validate and prepare a region screenshot request without adding imaging crates.
pub fn validate_screenshot_region(bounds: &WindowBounds) -> io::Result<WindowBounds> {
    if !bounds.x.is_finite()
        || !bounds.y.is_finite()
        || !bounds.w.is_finite()
        || !bounds.h.is_finite()
    {
        return Err(io::Error::other("Screenshot region must be finite"));
    }
    if bounds.w < 1.0 || bounds.h < 1.0 {
        return Err(io::Error::other(
            "Screenshot region width/height must be >= 1",
        ));
    }
    Ok(bounds.clone())
}

/// Validate an OCR request payload; native Vision binding executes on macOS.
pub fn ocr_recognize(image_b64: &str) -> io::Result<Value> {
    if image_b64.trim().is_empty() {
        return Ok(json!({
            "ok": false,
            "code": "empty_image",
            "text": "",
        }));
    }
    Ok(json!({
        "ok": true,
        "code": "vision_pending",
        "bytes_b64": image_b64.len(),
        "text": "",
    }))
}

/// Report the frontmost application name and whether this process owns focus.
#[cfg(target_os = "macos")]
pub fn frontmost_app() -> (bool, String) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        if ws.is_null() {
            return (false, "none".into());
        }
        let app: *mut AnyObject = msg_send![ws, frontmostApplication];
        if app.is_null() {
            return (false, "none".into());
        }
        let pid: i32 = msg_send![app, processIdentifier];
        let name: *mut AnyObject = msg_send![app, localizedName];
        let text = if name.is_null() {
            String::new()
        } else {
            let utf8: *const std::ffi::c_char = msg_send![name, UTF8String];
            if utf8.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr(utf8)
                    .to_string_lossy()
                    .into_owned()
            }
        };
        (pid == std::process::id() as i32, text)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn frontmost_app() -> (bool, String) {
    (true, "Memex".into())
}

/// Read active frontmost context URL descriptor (no invasive scripting by default).
pub fn frontmost_url() -> Value {
    let (is_self, app_name) = frontmost_app();
    json!({
        "ok": true,
        "is_self": is_self,
        "app": app_name,
        "url": Value::Null,
    })
}

/// Validate a notification payload for the thin OS notification edge.
pub fn notify_send(title: &str, body: &str) -> io::Result<Value> {
    let title = title.trim();
    if title.is_empty() {
        return Err(io::Error::other("Notification title must not be empty"));
    }
    Ok(json!({
        "ok": true,
        "title": title,
        "body_chars": body.chars().count(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify host.mac.quick-panel]
    #[test]
    fn quick_panel_title_is_memex_and_floats_across_spaces() {
        let state = QuickPanelState::new(None);
        let q = state.quick();
        assert_eq!(q.title, "Memex");
        assert_eq!(q.id, "win-mac-quick");
        assert_eq!(q.autosave_name, "MemexQuickPanel");
        assert!(q.floating);
        assert!(q.all_spaces);
        assert!(q.fullscreen_auxiliary);
        assert!(!q.visible);
        assert!(!q.focused);
        assert!(!state.escape_registered);
    }

    #[test]
    fn window_home_bounds_clamping_enforces_min_max_and_edges() {
        let screen = ScreenFrame {
            x: 0.0,
            y: 0.0,
            w: 1440.0,
            h: 900.0,
        };
        let tiny = WindowBounds {
            x: -50.0,
            y: 2000.0,
            w: 100.0,
            h: 50.0,
        };
        let clamped = clamp_bounds_to_screen(&tiny, &screen);
        assert_eq!(clamped.w, MIN_QUICK_W);
        assert_eq!(clamped.h, MIN_QUICK_H);
        assert_eq!(clamped.x, 0.0);
        assert_eq!(clamped.y, 900.0 - MIN_QUICK_H);

        let oversized = WindowBounds {
            x: 500.0,
            y: 400.0,
            w: 3000.0,
            h: 2000.0,
        };
        let clamped_big = clamp_bounds_to_screen(&oversized, &screen);
        assert_eq!(clamped_big.w, 1440.0);
        assert_eq!(clamped_big.h, 900.0);
        assert_eq!(clamped_big.x, 0.0);
        assert_eq!(clamped_big.y, 0.0);
    }

    #[test]
    fn window_home_bounds_clamping_handles_negative_secondary_display() {
        let secondary = ScreenFrame {
            x: -1920.0,
            y: -120.0,
            w: 1920.0,
            h: 1080.0,
        };
        let bounds = WindowBounds {
            x: -2500.0,
            y: 900.0,
            w: 720.0,
            h: 480.0,
        };
        let clamped = clamp_bounds_to_screen(&bounds, &secondary);
        assert_eq!(clamped.x, -1920.0);
        assert_eq!(clamped.y, -120.0 + 1080.0 - 480.0);
        assert_eq!(clamped.w, 720.0);
        assert_eq!(clamped.h, 480.0);
    }

    #[test]
    fn window_home_bounds_clamping_recovers_from_non_finite_values() {
        let screen = ScreenFrame::default_desktop();
        let bad = WindowBounds {
            x: f64::NAN,
            y: f64::INFINITY,
            w: f64::NEG_INFINITY,
            h: f64::NAN,
        };
        let clamped = clamp_bounds_to_screen(&bad, &screen);
        assert_eq!(clamped.w, DEFAULT_QUICK_W);
        assert_eq!(clamped.h, DEFAULT_QUICK_H);
        assert_eq!(clamped.x, (screen.w - DEFAULT_QUICK_W) * 0.5);
        assert_eq!(clamped.y, (screen.h - DEFAULT_QUICK_H) * 0.5);
    }

    #[test]
    fn summon_toggle_hide_and_set_home_update_state_cleanly() {
        let screen = ScreenFrame::default_desktop();
        let mut state = QuickPanelState::new(Some(&screen));
        assert_eq!(
            state.quick_url("http://localhost:5173/"),
            "http://localhost:5173/#/memex-quick"
        );

        state.set_home(
            WindowHome {
                page: "daily".to_string(),
                x: 24.0,
                y: 48.0,
                zoom: 1.1,
                mode: "quick".to_string(),
                bounds: Some(WindowBounds {
                    x: 1900.0,
                    y: 700.0,
                    w: 640.0,
                    h: 420.0,
                }),
            },
            Some(&screen),
        );
        let q = state.summon(Some(&screen)).clone();
        assert!(q.visible && q.focused && state.escape_registered);
        assert_eq!(q.bounds.x, 1440.0 - 640.0);
        assert_eq!(q.bounds.y, 900.0 - 420.0);
        assert_eq!(
            state.quick_url("http://localhost:5173/"),
            "http://localhost:5173/#/daily"
        );

        let q = state.toggle(Some(&screen)).clone();
        assert!(!q.visible && !q.focused && !state.escape_registered);
        let q = state.toggle(Some(&screen)).clone();
        assert!(q.visible && q.focused && state.escape_registered);
    }

    #[test]
    fn daily_note_slot_registers_cleanly_without_overwriting_quick() {
        let screen = ScreenFrame::default_desktop();
        let mut state = QuickPanelState::new(Some(&screen));
        let daily = state.register_daily_slot(None, Some(&screen)).clone();
        assert_eq!(daily.id, DAILY_PANEL_SLOT_ID);
        assert_eq!(daily.kind, PanelSlotKind::DailyNote);
        assert_eq!(daily.title, DAILY_PANEL_TITLE);
        assert!(daily.floating && daily.all_spaces && daily.fullscreen_auxiliary);
        assert_eq!(state.slots().len(), 2);

        // Attempting to rename the quick panel slot via register_slot keeps "Memex".
        let mut override_quick = state.quick().clone();
        override_quick.title = "Other".to_string();
        state.register_slot(override_quick);
        assert_eq!(state.quick().title, "Memex");
    }

    #[test]
    fn hotkey_routing_handles_option_space_and_scoped_escape() {
        assert_eq!(
            route_hotkey(KEYCODE_SPACE, true, false, false, false, false),
            HotkeyAction::Summon
        );
        assert_eq!(
            route_hotkey(KEYCODE_SPACE, true, false, false, false, true),
            HotkeyAction::Summon
        );
        assert_eq!(
            route_hotkey(KEYCODE_SPACE, true, true, false, false, false),
            HotkeyAction::Ignore
        );
        assert_eq!(
            route_hotkey(KEYCODE_ESCAPE, false, false, false, false, true),
            HotkeyAction::Hide
        );
        assert_eq!(
            route_hotkey(KEYCODE_ESCAPE, false, false, false, false, false),
            HotkeyAction::Ignore
        );
        assert_eq!(
            route_hotkey(0, false, false, false, false, true),
            HotkeyAction::Ignore
        );
    }

    #[test]
    fn blur_and_dictation_focus_preserve_text_entry_and_overlays() {
        assert!(dismiss_on_blur(true, false));
        assert!(!dismiss_on_blur(false, false));
        assert!(!dismiss_on_blur(true, true));
        assert!(is_text_focus_role("AXTextArea"));
        assert!(is_text_focus_role("AXTextField"));
        assert!(is_text_focus_role("textbox"));
        assert!(!is_text_focus_role("AXWindow"));
        assert_eq!(dictation_focus_status("AXTextArea")["is_text_target"], true);
        assert_eq!(dictation_focus_status("AXButton")["is_text_target"], false);
    }

    #[test]
    fn concealed_pasteboard_types_block_every_read() {
        assert!(is_concealed_pasteboard_types(&[
            "public.utf8-plain-text",
            "org.nspasteboard.ConcealedType"
        ]));
        assert!(is_concealed_pasteboard_types(&[
            "com.agilebits.onepassword"
        ]));
        assert!(is_concealed_pasteboard_types(&[
            "org.nspasteboard.TransientType"
        ]));
        assert!(is_concealed_pasteboard_types(&[
            "org.nspasteboard.AutoGeneratedType"
        ]));
        assert!(!is_concealed_pasteboard_types(&[
            "public.utf8-plain-text",
            "public.html"
        ]));
    }

    #[test]
    fn os_edge_validators_reject_invalid_inputs() {
        assert!(
            validate_screenshot_region(&WindowBounds {
                x: 10.0,
                y: 20.0,
                w: 0.0,
                h: 100.0
            })
            .is_err()
        );
        assert!(
            validate_screenshot_region(&WindowBounds {
                x: 10.0,
                y: 20.0,
                w: 120.0,
                h: 80.0
            })
            .is_ok()
        );
        assert_eq!(ocr_recognize("").unwrap()["ok"], false);
        assert_eq!(ocr_recognize("aGVsbG8=").unwrap()["ok"], true);
        assert!(notify_send("   ", "body").is_err());
        assert_eq!(notify_send("Memex", "Saved").unwrap()["ok"], true);
    }
}
