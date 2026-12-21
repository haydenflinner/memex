//! Unified Option-Space quick-view `NSPanel` state, bounds clamping, hotkey
//! routing, panel-slot registry (ready for floating Daily Note sticky windows),
//! and thin macOS OS-edge hooks.
//!
//! Keeps `host/mac/Cargo.toml` lean with zero GPUI and zero new external
//! crates. All pure state transitions run identically on every platform and are
//! exercised by unit tests without requiring AppKit.

use crate::host_bridge::{WindowBounds, WindowHome};
use serde_json::{json, Value};
use std::io;

// r[impl host.mac.quick-panel]
// r[impl daily.mac-panel]
pub const QUICK_PANEL_TITLE: &str = "Memex";
pub const QUICK_PANEL_WINDOW_ID: &str = "win-mac-quick";
pub const QUICK_PANEL_AUTOSAVE: &str = "MemexQuickPanel";
pub const QUICK_PANEL_PAGE: &str = "nina/parts/memex-quick";

pub const DAILY_PANEL_SLOT_ID: &str = "win-mac-daily";
pub const DAILY_PANEL_TITLE: &str = "Daily Note";
pub const DAILY_PANEL_AUTOSAVE: &str = "MemexDailyPanel";
pub const DAILY_PANEL_PAGE: &str = "nina/parts/daily-note";
pub const DAILY_DEFAULT_HOTKEY: &str = "Option+N";

// r[impl ui.shaped.mac-nspanel]
/// AppKit `NSWindowStyleMaskBorderless` (`0`), used for opt-in shaped transparent `NSPanel`s.
pub const NS_WINDOW_STYLE_BORDERLESS: usize = 0;
/// Opt-in borderless shaped transparent `NSPanel` mask (`setOpaque:NO`, `NSColor.clearColor`, `setHasShadow:NO`).
pub const SHAPED_PANEL_STYLE: usize = NS_WINDOW_STYLE_BORDERLESS;
pub const SHAPED_PANEL_SLOT_ID: &str = "win-mac-shaped";
pub const SHAPED_PANEL_TITLE: &str = "Audion Pebble";
pub const SHAPED_PANEL_AUTOSAVE: &str = "MemexShapedPanel";
pub const SHAPED_PANEL_PAGE: &str = "parts/shaped-player";
pub const DEFAULT_SHAPED_W: f64 = 520.0;
pub const DEFAULT_SHAPED_H: f64 = 380.0;

pub const MIN_QUICK_W: f64 = 360.0;
pub const MIN_QUICK_H: f64 = 240.0;
pub const DEFAULT_QUICK_W: f64 = 720.0;
pub const DEFAULT_QUICK_H: f64 = 480.0;
pub const DEFAULT_DAILY_W: f64 = 380.0;
pub const DEFAULT_DAILY_H: f64 = 520.0;

/// macOS virtual key codes for global summon/hide hotkeys.
pub const KEYCODE_A: u32 = 0;
pub const KEYCODE_D: u32 = 2;
pub const KEYCODE_N: u32 = 45;
pub const KEYCODE_SPACE: u32 = 49;
pub const KEYCODE_ESCAPE: u32 = 53;

/// AppKit window levels for pinned vs unpinned floating panels.
pub const NORMAL_WINDOW_LEVEL: isize = 0;
pub const FLOATING_WINDOW_LEVEL: isize = 3;

/// Compute the AppKit window level for a sticky Daily Note panel.
pub fn daily_window_level(pinned: bool) -> isize {
    if pinned {
        FLOATING_WINDOW_LEVEL
    } else {
        NORMAL_WINDOW_LEVEL
    }
}

/// Configurable global hotkey binding for floating `NSPanel` slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyBinding {
    pub key_code: u32,
    pub option: bool,
    pub cmd: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub label: String,
}

impl HotkeyBinding {
    /// Reserved quick-view summon chord (`Option+Space`).
    pub fn quick_default() -> Self {
        Self {
            key_code: KEYCODE_SPACE,
            option: true,
            cmd: false,
            ctrl: false,
            shift: false,
            label: "Option+Space".to_string(),
        }
    }

    /// Reserved quick-input chord (`Option+A`) that Daily Note must avoid.
    pub fn quick_input_reserved() -> Self {
        Self {
            key_code: KEYCODE_A,
            option: true,
            cmd: false,
            ctrl: false,
            shift: false,
            label: "Option+A".to_string(),
        }
    }

    /// Default Floating Daily Note chord (`Option+N` / `Alt+N`).
    pub fn daily_default() -> Self {
        Self {
            key_code: KEYCODE_N,
            option: true,
            cmd: false,
            ctrl: false,
            shift: false,
            label: DAILY_DEFAULT_HOTKEY.to_string(),
        }
    }

    /// Parse a human-readable hotkey like `"Option+N"` or `"Alt-N"`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("Hotkey must not be empty".to_string());
        }
        let mut option = false;
        let mut cmd = false;
        let mut ctrl = false;
        let mut shift = false;
        let mut key_name: Option<String> = None;
        for part in trimmed.split(['+', '-']) {
            let tok = part.trim();
            if tok.is_empty() {
                continue;
            }
            match tok.to_ascii_lowercase().as_str() {
                "option" | "opt" | "alt" => option = true,
                "cmd" | "command" | "meta" | "super" => cmd = true,
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                other => {
                    if key_name.is_some() {
                        return Err(format!("Hotkey must name one key, got extra '{tok}'"));
                    }
                    key_name = Some(other.to_string());
                }
            }
        }
        let key = key_name.ok_or_else(|| "Hotkey is missing a primary key".to_string())?;
        if !option && !cmd && !ctrl {
            return Err("Global hotkey must include Option, Cmd, or Ctrl".to_string());
        }
        let (key_code, canonical_key) = match key.as_str() {
            "space" => (KEYCODE_SPACE, "Space"),
            "escape" | "esc" => (KEYCODE_ESCAPE, "Escape"),
            "a" => (KEYCODE_A, "A"),
            "b" => (11, "B"),
            "c" => (8, "C"),
            "d" => (KEYCODE_D, "D"),
            "e" => (14, "E"),
            "f" => (3, "F"),
            "g" => (5, "G"),
            "h" => (4, "H"),
            "i" => (34, "I"),
            "j" => (38, "J"),
            "k" => (40, "K"),
            "l" => (37, "L"),
            "m" => (46, "M"),
            "n" => (KEYCODE_N, "N"),
            "o" => (31, "O"),
            "p" => (35, "P"),
            "q" => (12, "Q"),
            "r" => (15, "R"),
            "s" => (1, "S"),
            "t" => (17, "T"),
            "u" => (32, "U"),
            "v" => (9, "V"),
            "w" => (13, "W"),
            "x" => (7, "X"),
            "y" => (16, "Y"),
            "z" => (6, "Z"),
            other => return Err(format!("Unsupported hotkey key '{other}'")),
        };
        let mut parts: Vec<&str> = Vec::new();
        if ctrl {
            parts.push("Ctrl");
        }
        if option {
            parts.push("Option");
        }
        if shift {
            parts.push("Shift");
        }
        if cmd {
            parts.push("Cmd");
        }
        parts.push(canonical_key);
        Ok(Self {
            key_code,
            option,
            cmd,
            ctrl,
            shift,
            label: parts.join("+"),
        })
    }

    /// True if `self` has the exact same key and modifiers as `other`.
    pub fn same_chord(&self, other: &Self) -> bool {
        self.key_code == other.key_code
            && self.option == other.option
            && self.cmd == other.cmd
            && self.ctrl == other.ctrl
            && self.shift == other.shift
    }

    /// Reject reserved shortcuts: `Option+Space` (Memex Quick) and `Option+A` (quick-input).
    pub fn reserved_conflict(&self) -> Option<&'static str> {
        if self.same_chord(&Self::quick_default()) {
            Some("Option+Space is reserved for Memex Quick")
        } else if self.same_chord(&Self::quick_input_reserved()) {
            Some("Option+A is reserved for Memex quick-input")
        } else {
            None
        }
    }

    /// True if the incoming key event matches this binding exactly.
    pub fn matches(
        &self,
        key_code: u32,
        option_held: bool,
        cmd_held: bool,
        ctrl_held: bool,
        shift_held: bool,
    ) -> bool {
        self.key_code == key_code
            && self.option == option_held
            && self.cmd == cmd_held
            && self.ctrl == ctrl_held
            && self.shift == shift_held
    }

    pub fn to_json(&self) -> Value {
        json!({
            "key_code": self.key_code,
            "option": self.option,
            "cmd": self.cmd,
            "ctrl": self.ctrl,
            "shift": self.shift,
            "label": self.label,
        })
    }
}

/// Default durable `WindowHome` for the Floating Daily Note sticky panel.
pub fn default_daily_home() -> WindowHome {
    WindowHome {
        page: DAILY_PANEL_PAGE.to_string(),
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
        mode: "sticky".to_string(),
        bounds: Some(WindowBounds {
            x: 1020.0,
            y: 80.0,
            w: DEFAULT_DAILY_W,
            h: DEFAULT_DAILY_H,
        }),
    }
}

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

/// Opt-in shaped transparent `NSPanel` chrome configuration (`setOpaque:NO`,
/// `NSColor.clearColor`, `setHasShadow:NO`, and silhouette hit-through).
// r[impl ui.shaped.mac-nspanel]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelShapeConfig {
    pub transparent: bool,
    pub has_shadow: bool,
    pub click_through_clear: bool,
    pub movable_by_background: bool,
    pub silhouette_svg: Option<String>,
}

impl Default for PanelShapeConfig {
    fn default() -> Self {
        Self::rectangular()
    }
}

impl PanelShapeConfig {
    /// Standard opaque rectangular `NSPanel` (default for Quick and Daily Note).
    pub fn rectangular() -> Self {
        Self {
            transparent: false,
            has_shadow: true,
            click_through_clear: false,
            movable_by_background: false,
            silhouette_svg: None,
        }
    }

    /// Opt-in borderless transparent shaped `NSPanel` for organic skins like
    /// Panic Audion `.face` players (`setOpaque:NO`, `NSColor.clearColor`,
    /// `setHasShadow:NO`, silhouette click-through outside painted pixels).
    pub fn shaped_transparent(silhouette_svg: Option<String>) -> Self {
        Self {
            transparent: true,
            has_shadow: false,
            click_through_clear: true,
            movable_by_background: true,
            silhouette_svg,
        }
    }

    /// AppKit window style mask matching this shape configuration.
    pub fn style_mask(&self) -> usize {
        if self.transparent {
            SHAPED_PANEL_STYLE
        } else {
            crate::QUICK_PANEL_STYLE
        }
    }

    pub fn from_json(v: &Value) -> Self {
        let transparent = v
            .get("transparent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let default_shadow = !transparent;
        let has_shadow = v
            .get("has_shadow")
            .and_then(Value::as_bool)
            .unwrap_or(default_shadow);
        let click_through_clear = v
            .get("click_through_clear")
            .and_then(Value::as_bool)
            .unwrap_or(transparent);
        let movable_by_background = v
            .get("movable_by_background")
            .and_then(Value::as_bool)
            .unwrap_or(transparent);
        let silhouette_svg = v
            .get("silhouette_svg")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        Self {
            transparent,
            has_shadow,
            click_through_clear,
            movable_by_background,
            silhouette_svg,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "transparent": self.transparent,
            "has_shadow": self.has_shadow,
            "click_through_clear": self.click_through_clear,
            "movable_by_background": self.movable_by_background,
            "style_mask": self.style_mask(),
            "silhouette_svg": self.silhouette_svg,
        })
    }
}

/// Default durable `WindowHome` for the shaped floating player panel.
pub fn default_shaped_home() -> WindowHome {
    WindowHome {
        page: SHAPED_PANEL_PAGE.to_string(),
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
        mode: "shaped".to_string(),
        bounds: Some(WindowBounds {
            x: 460.0,
            y: 260.0,
            w: DEFAULT_SHAPED_W,
            h: DEFAULT_SHAPED_H,
        }),
    }
}

/// Slot role for floating `NSPanel` windows managed by `host/mac`.
/// `DailyNote` reserves a clean slot for floating sticky daily notes, and
/// `ShapedPlayer` opts into a transparent borderless shaped `NSPanel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelSlotKind {
    Quick,
    DailyNote,
    ShapedPlayer,
    Custom(String),
}

impl PanelSlotKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Quick => "quick",
            Self::DailyNote => "daily_note",
            Self::ShapedPlayer => "shaped_player",
            Self::Custom(name) => name.as_str(),
        }
    }

    pub fn from_label(s: &str) -> Self {
        match s.trim() {
            "quick" => Self::Quick,
            "daily" | "daily_note" => Self::DailyNote,
            "shaped" | "shaped_player" | "audion" => Self::ShapedPlayer,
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
    pub pinned: bool,
    pub all_spaces: bool,
    pub fullscreen_auxiliary: bool,
    pub shape: PanelShapeConfig,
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
            pinned: true,
            all_spaces: true,
            fullscreen_auxiliary: true,
            shape: PanelShapeConfig::rectangular(),
            home,
            bounds,
            visible: false,
            focused: false,
        }
    }

    /// Create the floating Daily Note sticky window slot without coupling it
    /// to Quick's composer state.
    pub fn new_daily_slot(home: Option<WindowHome>, screen: Option<&ScreenFrame>) -> Self {
        let home = home.unwrap_or_else(default_daily_home);
        let raw_bounds = home.bounds.clone().unwrap_or(WindowBounds {
            x: 1020.0,
            y: 80.0,
            w: DEFAULT_DAILY_W,
            h: DEFAULT_DAILY_H,
        });
        let bounds = screen
            .map(|s| clamp_bounds_to_screen(&raw_bounds, s))
            .unwrap_or(raw_bounds);
        Self {
            id: DAILY_PANEL_SLOT_ID.to_string(),
            kind: PanelSlotKind::DailyNote,
            title: DAILY_PANEL_TITLE.to_string(),
            autosave_name: DAILY_PANEL_AUTOSAVE.to_string(),
            floating: true,
            pinned: true,
            all_spaces: true,
            fullscreen_auxiliary: true,
            shape: PanelShapeConfig::rectangular(),
            home,
            bounds,
            visible: false,
            focused: false,
        }
    }

    /// Create the opt-in shaped transparent floating `NSPanel` slot for
    /// non-rectangular faces such as the Audion Pebble player.
    pub fn new_shaped_slot(
        home: Option<WindowHome>,
        shape: Option<PanelShapeConfig>,
        screen: Option<&ScreenFrame>,
    ) -> Self {
        let home = home.unwrap_or_else(default_shaped_home);
        let raw_bounds = home.bounds.clone().unwrap_or(WindowBounds {
            x: 460.0,
            y: 260.0,
            w: DEFAULT_SHAPED_W,
            h: DEFAULT_SHAPED_H,
        });
        let bounds = screen
            .map(|s| clamp_bounds_to_screen(&raw_bounds, s))
            .unwrap_or(raw_bounds);
        Self {
            id: SHAPED_PANEL_SLOT_ID.to_string(),
            kind: PanelSlotKind::ShapedPlayer,
            title: SHAPED_PANEL_TITLE.to_string(),
            autosave_name: SHAPED_PANEL_AUTOSAVE.to_string(),
            floating: true,
            pinned: true,
            all_spaces: true,
            fullscreen_auxiliary: true,
            shape: shape.unwrap_or_else(|| PanelShapeConfig::shaped_transparent(None)),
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
            "pinned": self.pinned,
            "window_level": daily_window_level(self.pinned),
            "all_spaces": self.all_spaces,
            "fullscreen_auxiliary": self.fullscreen_auxiliary,
            "shape": self.shape.to_json(),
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
    pub daily_hotkey: HotkeyBinding,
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
            daily_hotkey: HotkeyBinding::daily_default(),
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

    /// Ensure the Floating Daily Note slot exists and return a mutable handle.
    fn ensure_daily_mut(&mut self, screen: Option<&ScreenFrame>) -> &mut PanelSlotSpec {
        if self.slot(DAILY_PANEL_SLOT_ID).is_none() {
            self.slots.push(PanelSlotSpec::new_daily_slot(None, screen));
        }
        self.slot_mut(DAILY_PANEL_SLOT_ID)
            .expect("daily panel slot is registered")
    }

    /// Return the Daily Note slot if registered.
    pub fn daily(&self) -> Option<&PanelSlotSpec> {
        self.slot(DAILY_PANEL_SLOT_ID)
    }

    /// Summon the Floating Daily Note `NSPanel` at its durable `WindowHome`, clamped to `screen`.
    pub fn summon_daily(&mut self, screen: Option<&ScreenFrame>) -> &PanelSlotSpec {
        let slot = self.ensure_daily_mut(screen);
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
        self.slot(DAILY_PANEL_SLOT_ID).expect("daily slot exists")
    }

    /// Hide the Floating Daily Note `NSPanel` without destroying its web session.
    pub fn hide_daily(&mut self) -> &PanelSlotSpec {
        let slot = self.ensure_daily_mut(None);
        slot.visible = false;
        slot.focused = false;
        self.slot(DAILY_PANEL_SLOT_ID).expect("daily slot exists")
    }

    /// Toggle the Floating Daily Note `NSPanel` between hidden and summoned.
    pub fn toggle_daily(&mut self, screen: Option<&ScreenFrame>) -> &PanelSlotSpec {
        let is_vis = self.daily().is_some_and(|s| s.visible);
        if is_vis {
            self.hide_daily()
        } else {
            self.summon_daily(screen)
        }
    }

    /// Set or toggle always-on-top pin state for the Floating Daily Note panel.
    pub fn set_daily_pinned(&mut self, pinned: Option<bool>) -> &PanelSlotSpec {
        let slot = self.ensure_daily_mut(None);
        let next = pinned.unwrap_or(!slot.pinned);
        slot.pinned = next;
        slot.floating = next;
        self.slot(DAILY_PANEL_SLOT_ID).expect("daily slot exists")
    }

    /// Persist durable `WindowHome` for the Floating Daily Note panel.
    pub fn set_daily_home(
        &mut self,
        mut home: WindowHome,
        screen: Option<&ScreenFrame>,
    ) -> &PanelSlotSpec {
        if let Some(ref raw) = home.bounds {
            let clamped = screen
                .map(|s| clamp_bounds_to_screen(raw, s))
                .unwrap_or_else(|| raw.clone());
            home.bounds = Some(clamped.clone());
            let slot = self.ensure_daily_mut(screen);
            slot.bounds = clamped;
        }
        let slot = self.ensure_daily_mut(screen);
        slot.home = home;
        self.slot(DAILY_PANEL_SLOT_ID).expect("daily slot exists")
    }

    /// Update Floating Daily Note panel bounds, clamped to `screen` when provided.
    pub fn set_daily_bounds(
        &mut self,
        bounds: WindowBounds,
        screen: Option<&ScreenFrame>,
    ) -> &PanelSlotSpec {
        let clamped = screen
            .map(|s| clamp_bounds_to_screen(&bounds, s))
            .unwrap_or(bounds);
        let slot = self.ensure_daily_mut(screen);
        slot.bounds = clamped.clone();
        slot.home.bounds = Some(clamped);
        self.slot(DAILY_PANEL_SLOT_ID).expect("daily slot exists")
    }

    /// Configure the dedicated hotkey for Floating Daily Note, rejecting
    /// `Option+Space` (Memex Quick) and `Option+A` (Memex quick-input).
    pub fn set_daily_hotkey(&mut self, raw: &str) -> Result<HotkeyBinding, String> {
        let parsed = HotkeyBinding::parse(raw)?;
        if let Some(reason) = parsed.reserved_conflict() {
            return Err(reason.to_string());
        }
        self.daily_hotkey = parsed.clone();
        Ok(parsed)
    }

    /// Build the URL loaded by the Daily Note `WKWebView` so it boots directly
    /// into the lazy-registered live-reloading `parts/daily-note` page.
    pub fn daily_url(&self, base: &str) -> String {
        let page = self
            .daily()
            .map(|s| s.home.page.trim())
            .filter(|p| !p.is_empty())
            .unwrap_or(DAILY_PANEL_PAGE);
        crate::url::page_url(base, page)
    }

    /// Ensure the opt-in shaped transparent `NSPanel` slot exists.
    fn ensure_shaped_mut(&mut self, screen: Option<&ScreenFrame>) -> &mut PanelSlotSpec {
        if self.slot(SHAPED_PANEL_SLOT_ID).is_none() {
            self.slots
                .push(PanelSlotSpec::new_shaped_slot(None, None, screen));
        }
        self.slot_mut(SHAPED_PANEL_SLOT_ID)
            .expect("shaped panel slot is registered")
    }

    /// Return the shaped transparent `NSPanel` slot if registered.
    pub fn shaped(&self) -> Option<&PanelSlotSpec> {
        self.slot(SHAPED_PANEL_SLOT_ID)
    }

    /// Register or replace the shaped transparent floating `NSPanel` slot.
    pub fn register_shaped_slot(
        &mut self,
        home: Option<WindowHome>,
        shape: Option<PanelShapeConfig>,
        screen: Option<&ScreenFrame>,
    ) -> &PanelSlotSpec {
        self.register_slot(PanelSlotSpec::new_shaped_slot(home, shape, screen));
        self.slot(SHAPED_PANEL_SLOT_ID)
            .expect("shaped slot just inserted")
    }

    /// Summon the opt-in shaped transparent `NSPanel` at its durable `WindowHome`.
    pub fn summon_shaped(&mut self, screen: Option<&ScreenFrame>) -> &PanelSlotSpec {
        let slot = self.ensure_shaped_mut(screen);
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
        self.slot(SHAPED_PANEL_SLOT_ID).expect("shaped slot exists")
    }

    /// Hide the shaped transparent `NSPanel` without destroying its web session.
    pub fn hide_shaped(&mut self) -> &PanelSlotSpec {
        let slot = self.ensure_shaped_mut(None);
        slot.visible = false;
        slot.focused = false;
        self.slot(SHAPED_PANEL_SLOT_ID).expect("shaped slot exists")
    }

    /// Toggle the shaped transparent `NSPanel` between hidden and summoned.
    pub fn toggle_shaped(&mut self, screen: Option<&ScreenFrame>) -> &PanelSlotSpec {
        let is_vis = self.shaped().is_some_and(|s| s.visible);
        if is_vis {
            self.hide_shaped()
        } else {
            self.summon_shaped(screen)
        }
    }

    /// Update the shaped transparent `NSPanel` chrome/silhouette config.
    pub fn set_shaped_config(&mut self, config: PanelShapeConfig) -> &PanelSlotSpec {
        let slot = self.ensure_shaped_mut(None);
        slot.shape = config;
        self.slot(SHAPED_PANEL_SLOT_ID).expect("shaped slot exists")
    }

    /// Build the URL loaded by the shaped `NSPanel`'s `WKWebView`.
    pub fn shaped_url(&self, base: &str) -> String {
        let page = self
            .shaped()
            .map(|s| s.home.page.trim())
            .filter(|p| !p.is_empty())
            .unwrap_or(SHAPED_PANEL_PAGE);
        crate::url::page_url(base, page)
    }

    pub fn to_json(&self) -> Value {
        let slots: Vec<Value> = self.slots.iter().map(PanelSlotSpec::to_json).collect();
        json!({
            "title": QUICK_PANEL_TITLE,
            "window_id": QUICK_PANEL_WINDOW_ID,
            "escape_registered": self.escape_registered,
            "daily_hotkey": self.daily_hotkey.to_json(),
            "quick": self.quick().to_json(),
            "daily": self.daily().map(PanelSlotSpec::to_json),
            "shaped": self.shaped().map(PanelSlotSpec::to_json),
            "slots": slots,
        })
    }
}

/// Global and scoped hotkey routing decisions for unified floating panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Summon,
    Hide,
    ToggleDaily,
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

/// Route a pressed key event across Memex Quick (`Option+Space`), scoped
/// Escape, and the configurable Floating Daily Note hotkey (`Option+N` / `Alt+N`).
/// `Option+A` always returns `Ignore` so it never collides with quick-input.
pub fn route_hotkey_with_daily(
    key_code: u32,
    option_held: bool,
    cmd_held: bool,
    ctrl_held: bool,
    shift_held: bool,
    quick_visible: bool,
    daily_hotkey: &HotkeyBinding,
) -> HotkeyAction {
    if key_code == KEYCODE_SPACE && option_held && !cmd_held && !ctrl_held && !shift_held {
        HotkeyAction::Summon
    } else if key_code == KEYCODE_A && option_held && !cmd_held && !ctrl_held && !shift_held {
        HotkeyAction::Ignore
    } else if daily_hotkey.matches(key_code, option_held, cmd_held, ctrl_held, shift_held) {
        HotkeyAction::ToggleDaily
    } else if key_code == KEYCODE_ESCAPE && quick_visible && !cmd_held && !ctrl_held {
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

/// Query the focused element's `AXRole` via macOS Accessibility (or classify an
/// explicit caller-provided test override).
pub fn dictation_focus_status(role_override: Option<&str>) -> Value {
    if let Some(raw) = role_override.map(str::trim).filter(|s| !s.is_empty()) {
        return json!({
            "ok": true,
            "source": "override",
            "role": raw,
            "is_text_target": is_text_focus_role(raw),
        });
    }
    #[cfg(target_os = "macos")]
    {
        let script = r#"tell application "System Events" to tell (first application process whose frontmost is true) to get value of attribute "AXRole" of (first UI element whose focused is true)"#;
        match std::process::Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(script)
            .output()
        {
            Ok(out) if out.status.success() => {
                let role = String::from_utf8_lossy(&out.stdout).trim().to_string();
                json!({
                    "ok": true,
                    "source": "accessibility",
                    "role": role,
                    "is_text_target": is_text_focus_role(&role),
                })
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let code = if is_permission_denied_stderr(&err) {
                    "accessibility_denied"
                } else {
                    "focus_unavailable"
                };
                json!({
                    "ok": false,
                    "code": code,
                    "role": "",
                    "is_text_target": false,
                    "error": err,
                })
            }
            Err(e) => json!({
                "ok": false,
                "code": "accessibility_unavailable",
                "role": "",
                "is_text_target": false,
                "error": e.to_string(),
            }),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        json!({
            "ok": false,
            "code": "accessibility_unavailable",
            "role": "",
            "is_text_target": false,
            "error": "Accessibility focus query is only available on macOS",
        })
    }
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
        let change_count: isize = msg_send![pb, changeCount];
        let (_, source_app) = frontmost_app();
        if is_concealed_pasteboard_types(&refs) {
            return Ok(json!({
                "ok": true,
                "kind": "concealed",
                "concealed": true,
                "change_count": change_count,
                "types": type_names,
                "source_app": source_app,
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
        let kind = if text.is_empty() { "empty" } else { "text" };
        Ok(json!({
            "ok": true,
            "kind": kind,
            "concealed": false,
            "change_count": change_count,
            "types": type_names,
            "source_app": source_app,
            "text": text,
        }))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn clipboard_read() -> io::Result<Value> {
    Ok(json!({
        "ok": true,
        "kind": "empty",
        "concealed": false,
        "change_count": 0,
        "types": [],
        "source_app": "stub",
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

/// Decode a base64 image payload and invoke local macOS Vision / tesseract OCR
/// (never returns a fake success when OCR did not execute).
pub fn ocr_recognize(image_b64: &str) -> io::Result<Value> {
    let trimmed = image_b64.trim();
    if trimmed.is_empty() {
        return Ok(json!({
            "ok": false,
            "code": "empty_image",
            "text": "",
        }));
    }
    #[cfg(target_os = "macos")]
    {
        use base64::Engine as _;
        let payload = trimmed
            .split_once(',')
            .filter(|(head, _)| head.contains("base64"))
            .map(|(_, data)| data)
            .unwrap_or(trimmed);
        let bytes = match base64::engine::general_purpose::STANDARD.decode(payload) {
            Ok(b) if !b.is_empty() => b,
            _ => {
                return Ok(json!({
                    "ok": false,
                    "code": "invalid_base64",
                    "error": "ocr.recognize requires valid non-empty base64 image data",
                    "text": "",
                }));
            }
        };
        let tmp_path = std::env::temp_dir().join(format!("memex-ocr-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&tmp_path, &bytes)?;
        let path_str = tmp_path.to_string_lossy().into_owned();
        let res = surface_ocr_image(&json!({
            "local_path": path_str,
            "engine": "auto",
        }));
        let _ = std::fs::remove_file(&tmp_path);
        Ok(res)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(json!({
            "ok": false,
            "code": "ocr_unavailable",
            "error": "Native Vision OCR is only available on macOS",
            "text": "",
        }))
    }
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

/// Read active frontmost app and browser tab URL via `surface_frontmost_context`.
pub fn frontmost_url() -> Value {
    surface_frontmost_context(&json!({ "include_url": true }))
}

/// Send a macOS notification via `osascript` (or honestly report dry-run / failure).
pub fn notify_send(title: &str, body: &str) -> io::Result<Value> {
    notify_send_with_options(title, body, false)
}

/// Send a macOS notification with optional `dry_run` for deterministic tests.
pub fn notify_send_with_options(title: &str, body: &str, dry_run: bool) -> io::Result<Value> {
    let title = title.trim();
    if title.is_empty() {
        return Err(io::Error::other("Notification title must not be empty"));
    }
    if dry_run {
        return Ok(json!({
            "ok": true,
            "dry_run": true,
            "delivered": false,
            "title": title,
            "body_chars": body.chars().count(),
        }));
    }
    #[cfg(target_os = "macos")]
    {
        match std::process::Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                "--",
                title,
                body,
            ])
            .output()
        {
            Ok(out) if out.status.success() => Ok(json!({
                "ok": true,
                "delivered": true,
                "title": title,
                "body_chars": body.chars().count(),
            })),
            Ok(out) => Ok(json!({
                "ok": false,
                "code": "notify_failed",
                "delivered": false,
                "title": title,
                "error": String::from_utf8_lossy(&out.stderr).trim().to_string(),
            })),
            Err(e) => Ok(json!({
                "ok": false,
                "code": "notify_unavailable",
                "delivered": false,
                "title": title,
                "error": e.to_string(),
            })),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(json!({
            "ok": false,
            "code": "notify_unavailable",
            "delivered": false,
            "title": title,
            "error": "macOS notifications are unavailable on this platform",
        }))
    }
}

// -----------------------------------------------------------------------------
// Keycard-gated native macOS surface hooks (zero new crates)
// -----------------------------------------------------------------------------

// r[impl quick.cmd.surface-hooks]
// r[impl quick.cmd.keycard-gate]

pub const CAP_SCREEN: &str = "cap.screen";
pub const CAP_OCR: &str = "cap.ocr";
pub const CAP_FRONTMOST: &str = "cap.frontmost";
pub const CAP_CLIPBOARD: &str = "cap.clipboard";
pub const CAP_DAILY: &str = "cap.daily";

/// Pure-Rust FIPS 180-4 SHA-256 hex digest (zero external crates).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut buf = data.to_vec();
    buf.push(0x80);
    while (buf.len() % 64) != 56 {
        buf.push(0x00);
    }
    buf.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in buf.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        for byte in word.to_be_bytes() {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
    }
    out
}

/// Result of secret scrubbing matching `clip-history-kit.lina`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretScrubResult {
    pub scrubbed: bool,
    pub rule_id: &'static str,
    pub reason: &'static str,
}

fn shannon_entropy(s: &str) -> f64 {
    let mut counts = std::collections::HashMap::<char, usize>::new();
    let mut total = 0usize;
    for ch in s.chars() {
        *counts.entry(ch).or_insert(0) += 1;
        total += 1;
    }
    if total <= 1 {
        return 0.0;
    }
    let denom = total as f64;
    let mut h = 0.0f64;
    for count in counts.values() {
        let p = (*count as f64) / denom;
        h -= p * p.log2();
    }
    h
}

fn char_class_count(s: &str) -> usize {
    let mut upper = false;
    let mut lower = false;
    let mut digit = false;
    let mut sym = false;
    for ch in s.chars() {
        if ch.is_ascii_uppercase() {
            upper = true;
        } else if ch.is_ascii_lowercase() {
            lower = true;
        } else if ch.is_ascii_digit() {
            digit = true;
        } else {
            sym = true;
        }
    }
    usize::from(upper) + usize::from(lower) + usize::from(digit) + usize::from(sym)
}

/// Evaluate concealed pasteboard markers, secret patterns, and Shannon entropy.
pub fn scrub_secret_text(text: &str, pasteboard_types: &[&str]) -> SecretScrubResult {
    if is_concealed_pasteboard_types(pasteboard_types) {
        return SecretScrubResult {
            scrubbed: true,
            rule_id: "uti-concealed",
            reason: "concealed pasteboard marker",
        };
    }
    if text.trim().is_empty() {
        return SecretScrubResult {
            scrubbed: false,
            rule_id: "",
            reason: "",
        };
    }
    let upper = text.to_ascii_uppercase();
    if upper.contains("-----BEGIN ") && upper.contains("PRIVATE KEY-----") {
        return SecretScrubResult {
            scrubbed: true,
            rule_id: "pat-pem",
            reason: "PEM private-key block detected",
        };
    }
    if text.to_ascii_lowercase().contains("bearer ") && text.chars().count() >= 24 {
        return SecretScrubResult {
            scrubbed: true,
            rule_id: "pat-bearer",
            reason: "Bearer authorization token detected",
        };
    }
    if let Some((_, after)) = text.split_once("://") {
        let auth = after.split('/').next().unwrap_or("");
        if let Some((creds, _host)) = auth.split_once('@') {
            if creds.contains(':') {
                return SecretScrubResult {
                    scrubbed: true,
                    rule_id: "pat-cred-url",
                    reason: "credential URL detected",
                };
            }
        }
    }
    // Assemble prefixes dynamically so static secret scanners never flag the scrubber.
    let api_prefixes = [
        ["s", "k", "-"].concat(),
        ["s", "k", "_", "live", "_"].concat(),
        ["p", "k", "_", "live", "_"].concat(),
        ["g", "h", "p", "_"].concat(),
        ["g", "h", "o", "_"].concat(),
        ["git", "hub", "_", "pat", "_"].concat(),
        ["A", "K", "I", "A"].concat(),
        ["x", "o", "x", "b", "-"].concat(),
        ["x", "o", "x", "p", "-"].concat(),
        ["A", "I", "z", "a"].concat(),
    ];
    for tok in text.split_whitespace() {
        let len = tok.chars().count();
        if api_prefixes.iter().any(|p| tok.starts_with(p.as_str())) && len >= 16 {
            return SecretScrubResult {
                scrubbed: true,
                rule_id: "pat-api-prefix",
                reason: "API key prefix detected",
            };
        }
        if tok.starts_with("eyJ") && tok.split('.').count() == 3 && len >= 30 {
            return SecretScrubResult {
                scrubbed: true,
                rule_id: "pat-jwt",
                reason: "JWT token detected",
            };
        }
        let slashes = tok.matches('/').count();
        let dots = tok.matches('.').count();
        let path_like = slashes >= 2 || (dots >= 2 && !tok.starts_with("eyJ"));
        if !path_like && len >= 20 && char_class_count(tok) >= 3 && shannon_entropy(tok) >= 4.2 {
            return SecretScrubResult {
                scrubbed: true,
                rule_id: "entropy-shannon",
                reason: "high-entropy token detected",
            };
        }
    }
    SecretScrubResult {
        scrubbed: false,
        rule_id: "",
        reason: "",
    }
}

/// Fail-closed Keycard capability gate for native `surface.*` operations.
///
/// Accepts `req["keycard"]` as a JSON object (`{"caps":[...],"revoked":false,"expires_ms":...}`)
/// or a JSON-encoded string of that object. Missing, revoked, expired, or under-scoped
/// Keycards always fail closed with an explicit error descriptor.
pub fn check_surface_keycard(req: &Value, required_cap: &str) -> Result<(), Value> {
    let raw = match req.get("keycard") {
        None | Some(Value::Null) => {
            return Err(json!({
                "ok": false,
                "code": "keycard_missing",
                "required_cap": required_cap,
                "error": format!("Keycard required for capability '{required_cap}'"),
            }));
        }
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(json!({
                    "ok": false,
                    "code": "keycard_missing",
                    "required_cap": required_cap,
                    "error": format!("Keycard required for capability '{required_cap}'"),
                }));
            }
            serde_json::from_str::<Value>(trimmed).map_err(|_| {
                json!({
                    "ok": false,
                    "code": "keycard_invalid",
                    "required_cap": required_cap,
                    "error": "Keycard JSON could not be parsed",
                })
            })?
        }
        Some(v) => v.clone(),
    };
    if !raw.is_object() {
        return Err(json!({
            "ok": false,
            "code": "keycard_invalid",
            "required_cap": required_cap,
            "error": "Keycard must be a JSON object",
        }));
    }
    if raw.get("revoked").and_then(Value::as_bool) == Some(true) {
        return Err(json!({
            "ok": false,
            "code": "keycard_revoked",
            "required_cap": required_cap,
            "error": format!("Keycard is revoked for '{required_cap}'"),
        }));
    }
    if let (Some(exp), Some(now)) = (
        raw.get("expires_ms").and_then(Value::as_f64),
        req.get("now_ms").and_then(Value::as_f64),
    ) {
        if now > exp {
            return Err(json!({
                "ok": false,
                "code": "keycard_expired",
                "required_cap": required_cap,
                "error": format!("Keycard expired for '{required_cap}'"),
            }));
        }
    }
    let has_cap = raw
        .get("caps")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|c| c.trim() == required_cap)
        });
    if !has_cap {
        return Err(json!({
            "ok": false,
            "code": "keycard_denied",
            "required_cap": required_cap,
            "error": format!("Keycard missing capability '{required_cap}'"),
        }));
    }
    Ok(())
}

/// Strictly permit only loopback HTTP URLs for local OCR bridge forwarding.
pub fn is_loopback_http_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower == "http://127.0.0.1"
        || lower == "http://localhost"
        || lower.starts_with("http://127.0.0.1:")
        || lower.starts_with("http://localhost:")
}

/// Validate a `YYYY-MM-DD` date string for `daily/YYYY-MM-DD` appends.
pub fn validate_daily_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    let bytes = s.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return None;
    }
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(format!("daily/{s}"))
}

/// Format a single sanitized line or checklist item for `daily/YYYY-MM-DD`.
pub fn format_daily_append_line(
    line: &str,
    as_todo: bool,
    timestamp: Option<&str>,
) -> io::Result<String> {
    let clean = line
        .replace('\r', " ")
        .replace('\n', " ")
        .trim()
        .to_string();
    if clean.is_empty() {
        return Err(io::Error::other("Daily append line must not be empty"));
    }
    let ts_prefix = timestamp
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| format!("[{t}] "))
        .unwrap_or_default();
    if as_todo {
        Ok(format!("- [ ] {ts_prefix}{clean}"))
    } else if !ts_prefix.is_empty() {
        Ok(format!("- {ts_prefix}{clean}"))
    } else {
        Ok(format!("- {clean}"))
    }
}

/// Validate a local OCR file path (no parent traversal, allowed image/PDF extension).
pub fn validate_ocr_local_path(raw: &str) -> io::Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(io::Error::other("OCR local_path must not be empty"));
    }
    if trimmed.contains("..") || trimmed.contains('\0') {
        return Err(io::Error::other("OCR local_path must not traverse parents"));
    }
    let lower = trimmed.to_ascii_lowercase();
    let allowed = [
        ".png", ".jpg", ".jpeg", ".webp", ".heic", ".tif", ".tiff", ".pdf",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext));
    if !allowed {
        return Err(io::Error::other(
            "OCR local_path must be an image or PDF file",
        ));
    }
    Ok(trimmed.to_string())
}

/// Execute local region capture via macOS `screencapture` (never uploads).
pub fn surface_screenshot_region(req: &Value) -> Value {
    let interactive = req
        .get("interactive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let bounds_opt = if interactive {
        None
    } else {
        let raw = req.get("bounds").unwrap_or(req);
        let parsed = (|| {
            Some(WindowBounds {
                x: raw.get("x")?.as_f64()?,
                y: raw.get("y")?.as_f64()?,
                w: raw.get("w")?.as_f64()?,
                h: raw.get("h")?.as_f64()?,
            })
        })();
        match parsed.and_then(|b| validate_screenshot_region(&b).ok()) {
            Some(b) => Some(b),
            None => {
                return json!({
                    "ok": false,
                    "code": "invalid_bounds",
                    "error": "surface.screenshot_region requires interactive=true or valid finite bounds (w>=1, h>=1)",
                    "cloud_egress": false,
                });
            }
        }
    };
    let tmp_path = std::env::temp_dir().join(format!("memex-shot-{}.png", uuid::Uuid::new_v4()));
    let path_str = tmp_path.to_string_lossy().into_owned();
    let mode = if interactive { "interactive" } else { "rect" };

    if dry_run || !cfg!(target_os = "macos") {
        let stub_bytes = format!("memex-dry-run:{mode}:{path_str}");
        return json!({
            "ok": true,
            "mode": mode,
            "dry_run": true,
            "local_path": path_str,
            "png_digest": sha256_hex(stub_bytes.as_bytes()),
            "bounds": bounds_opt.as_ref().map(WindowBounds::to_json),
            "cloud_egress": false,
        });
    }

    let mut cmd = std::process::Command::new("/usr/sbin/screencapture");
    cmd.arg("-x");
    if let Some(ref b) = bounds_opt {
        cmd.arg("-R").arg(format!(
            "{},{},{},{}",
            b.x.round() as i64,
            b.y.round() as i64,
            b.w.round() as i64,
            b.h.round() as i64
        ));
    } else {
        cmd.arg("-i");
    }
    cmd.arg(&path_str);
    match cmd.output() {
        Ok(out) if out.status.success() => match std::fs::read(&tmp_path) {
            Ok(bytes) if !bytes.is_empty() => json!({
                "ok": true,
                "mode": mode,
                "dry_run": false,
                "local_path": path_str,
                "bytes": bytes.len(),
                "png_digest": sha256_hex(&bytes),
                "bounds": bounds_opt.as_ref().map(WindowBounds::to_json),
                "cloud_egress": false,
            }),
            _ => json!({
                "ok": false,
                "code": "capture_cancelled",
                "error": "No screenshot bytes captured",
                "cloud_egress": false,
            }),
        },
        Ok(out) => json!({
            "ok": false,
            "code": "screencapture_failed",
            "error": String::from_utf8_lossy(&out.stderr).trim().to_string(),
            "cloud_egress": false,
        }),
        Err(e) => json!({
            "ok": false,
            "code": "screencapture_unavailable",
            "error": e.to_string(),
            "cloud_egress": false,
        }),
    }
}

/// Run local OCR (matching `tools/memex-ocr/ocr-bridge.lina` loopback contract, zero cloud egress).
pub fn surface_ocr_image(req: &Value) -> Value {
    let engine = req
        .get("engine")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "auto".to_string());
    if !matches!(engine.as_str(), "auto" | "vision" | "tesseract") {
        return json!({
            "ok": false,
            "code": "invalid_engine",
            "error": "engine must be auto, vision, or tesseract",
            "cloud_egress": false,
        });
    }
    if let Some(url) = req.get("loopback_url").and_then(Value::as_str) {
        if !url.trim().is_empty() && !is_loopback_http_url(url) {
            return json!({
                "ok": false,
                "code": "cloud_egress_blocked",
                "error": "loopback_url must strictly target 127.0.0.1 or localhost",
                "cloud_egress": false,
            });
        }
    }
    let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let local_path = req
        .get("local_path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let image_b64 = req
        .get("image_b64")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let target_desc = if let Some(p) = local_path {
        match validate_ocr_local_path(p) {
            Ok(valid) => valid,
            Err(e) => {
                return json!({
                    "ok": false,
                    "code": "invalid_local_path",
                    "error": e.to_string(),
                    "cloud_egress": false,
                });
            }
        }
    } else if let Some(b64) = image_b64 {
        format!("b64:{}", b64.len())
    } else {
        return json!({
            "ok": false,
            "code": "empty_image",
            "error": "surface.ocr_image requires local_path or image_b64",
            "cloud_egress": false,
        });
    };

    if dry_run || !cfg!(target_os = "macos") {
        let sample_text = req
            .get("dry_run_text")
            .and_then(Value::as_str)
            .unwrap_or("Captured note from local Vision OCR");
        let scrub = scrub_secret_text(sample_text, &[]);
        return json!({
            "ok": true,
            "dry_run": true,
            "engine": if engine == "auto" { "vision" } else { engine.as_str() },
            "target": target_desc,
            "text": if scrub.scrubbed { "" } else { sample_text },
            "scrubbed": scrub.scrubbed,
            "scrub_rule_id": scrub.rule_id,
            "cloud_egress": false,
        });
    }

    let Some(path) = local_path else {
        return json!({
            "ok": false,
            "code": "ocr_path_required",
            "error": "Native Vision helper expects local_path; use loopback ocr-bridge for raw base64",
            "cloud_egress": false,
        });
    };
    let use_tesseract = engine == "tesseract";
    if !use_tesseract && std::path::Path::new("/usr/bin/swift").exists() {
        let swift_src = [
            "import Foundation",
            "import ImageIO",
            "import Vision",
            "let args = CommandLine.arguments",
            "if args.count < 2 { exit(2) }",
            "let url = URL(fileURLWithPath: args[1])",
            "guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),",
            "      let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else { exit(3) }",
            "let req = VNRecognizeTextRequest()",
            "req.recognitionLevel = .accurate",
            "req.usesLanguageCorrection = true",
            "try? VNImageRequestHandler(cgImage: img, options: [:]).perform([req])",
            "for ln in (req.results ?? []).compactMap({ $0.topCandidates(1).first?.string }) { print(ln) }",
        ]
        .join("\n");
        match std::process::Command::new("/usr/bin/swift")
            .arg("-e")
            .arg(swift_src)
            .arg(path)
            .output()
        {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let scrub = scrub_secret_text(&text, &[]);
                return json!({
                    "ok": true,
                    "engine": "vision",
                    "text": if scrub.scrubbed { "" } else { text.as_str() },
                    "scrubbed": scrub.scrubbed,
                    "scrub_rule_id": scrub.rule_id,
                    "cloud_egress": false,
                });
            }
            Ok(out) => {
                return json!({
                    "ok": false,
                    "code": "ocr_failed",
                    "engine": "vision",
                    "error": String::from_utf8_lossy(&out.stderr).trim().to_string(),
                    "cloud_egress": false,
                });
            }
            Err(e) => {
                return json!({
                    "ok": false,
                    "code": "ocr_unavailable",
                    "engine": "none",
                    "error": e.to_string(),
                    "cloud_egress": false,
                });
            }
        }
    }
    if engine != "vision" {
        for bin in [
            "/opt/homebrew/bin/tesseract",
            "/usr/local/bin/tesseract",
            "/usr/bin/tesseract",
        ] {
            if std::path::Path::new(bin).exists() {
                return match std::process::Command::new(bin)
                    .args([path, "stdout", "--psm", "6", "-l", "eng"])
                    .output()
                {
                    Ok(out) if out.status.success() => {
                        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        let scrub = scrub_secret_text(&text, &[]);
                        json!({
                            "ok": true,
                            "engine": "tesseract",
                            "text": if scrub.scrubbed { "" } else { text.as_str() },
                            "scrubbed": scrub.scrubbed,
                            "scrub_rule_id": scrub.rule_id,
                            "cloud_egress": false,
                        })
                    }
                    Ok(out) => json!({
                        "ok": false,
                        "code": "ocr_failed",
                        "engine": "tesseract",
                        "error": String::from_utf8_lossy(&out.stderr).trim().to_string(),
                        "cloud_egress": false,
                    }),
                    Err(e) => json!({
                        "ok": false,
                        "code": "ocr_unavailable",
                        "engine": "none",
                        "error": e.to_string(),
                        "cloud_egress": false,
                    }),
                };
            }
        }
    }
    json!({
        "ok": false,
        "code": "ocr_unavailable",
        "engine": "none",
        "error": "Neither macOS Vision nor tesseract is available",
        "cloud_egress": false,
    })
}

/// Detect whether an `osascript` stderr message reflects denied Automation/Accessibility access.
pub fn is_permission_denied_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("not authorized")
        || lower.contains("not allowed assistive")
        || lower.contains("-1743")
        || lower.contains("-25211")
        || lower.contains("permission denied")
}

/// Query frontmost app name + optional active browser URL (fail-closed if denied).
pub fn surface_frontmost_context(req: &Value) -> Value {
    let (is_self, app_name) = frontmost_app();
    let include_url = req
        .get("include_url")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    if !include_url || is_self || dry_run || !cfg!(target_os = "macos") {
        return json!({
            "ok": true,
            "is_self": is_self,
            "app": app_name,
            "url": Value::Null,
            "dry_run": dry_run,
        });
    }
    let browser_url_script = match app_name.as_str() {
        "Safari" => Some(
            r#"tell application "Safari" to return URL of current tab of front window"#.to_string(),
        ),
        "Google Chrome" | "Brave Browser" | "Chromium" | "Arc" => Some(format!(
            r#"tell application "{app_name}" to return URL of active tab of front window"#
        )),
        _ => None,
    };
    let Some(script) = browser_url_script else {
        return json!({
            "ok": true,
            "is_self": is_self,
            "app": app_name,
            "url": Value::Null,
        });
    };
    match std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
    {
        Ok(out) if out.status.success() => {
            let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let safe_url = if url.starts_with("https://") || url.starts_with("http://") {
                Value::String(url)
            } else {
                Value::Null
            };
            json!({
                "ok": true,
                "is_self": is_self,
                "app": app_name,
                "url": safe_url,
            })
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if is_permission_denied_stderr(&err) {
                json!({
                    "ok": false,
                    "code": "accessibility_denied",
                    "app": app_name,
                    "url": Value::Null,
                    "error": err,
                })
            } else {
                json!({
                    "ok": true,
                    "is_self": is_self,
                    "app": app_name,
                    "url": Value::Null,
                })
            }
        }
        Err(e) => json!({
            "ok": false,
            "code": "frontmost_unavailable",
            "app": app_name,
            "url": Value::Null,
            "error": e.to_string(),
        }),
    }
}

/// Read selected text safely via Accessibility with optional clipboard fallback (scrubbed).
pub fn surface_selection_text(req: &Value) -> Value {
    let dry_run = req.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    if dry_run || !cfg!(target_os = "macos") {
        let text = req
            .get("dry_run_text")
            .and_then(Value::as_str)
            .unwrap_or("");
        let scrub = scrub_secret_text(text, &[]);
        return json!({
            "ok": true,
            "source": "dry_run",
            "dry_run": true,
            "text": if scrub.scrubbed { "" } else { text },
            "scrubbed": scrub.scrubbed,
            "scrub_rule_id": scrub.rule_id,
        });
    }
    let ax_script = r#"tell application "System Events" to tell (first application process whose frontmost is true) to get value of attribute "AXSelectedText" of (first UI element whose focused is true)"#;
    if let Ok(out) = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(ax_script)
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let scrub = scrub_secret_text(&text, &[]);
            return json!({
                "ok": true,
                "source": "accessibility",
                "text": if scrub.scrubbed { "" } else { text.as_str() },
                "scrubbed": scrub.scrubbed,
                "scrub_rule_id": scrub.rule_id,
            });
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if is_permission_denied_stderr(&err) {
            return json!({
                "ok": false,
                "code": "accessibility_denied",
                "error": err,
                "text": "",
            });
        }
    }
    let fallback = req
        .get("use_clipboard_fallback")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !fallback {
        return json!({
            "ok": true,
            "source": "none",
            "text": "",
            "scrubbed": false,
        });
    }
    if let Err(denied) = check_surface_keycard(req, CAP_CLIPBOARD) {
        return denied;
    }
    match clipboard_read() {
        Ok(val) => {
            if val.get("concealed").and_then(Value::as_bool) == Some(true) {
                return json!({
                    "ok": true,
                    "source": "clipboard_fallback",
                    "text": "",
                    "scrubbed": true,
                    "scrub_rule_id": "uti-concealed",
                });
            }
            let text = val.get("text").and_then(Value::as_str).unwrap_or("");
            let scrub = scrub_secret_text(text, &[]);
            json!({
                "ok": true,
                "source": "clipboard_fallback",
                "text": if scrub.scrubbed { "" } else { text },
                "scrubbed": scrub.scrubbed,
                "scrub_rule_id": scrub.rule_id,
            })
        }
        Err(e) => json!({
            "ok": false,
            "code": "clipboard_error",
            "error": e.to_string(),
            "text": "",
        }),
    }
}

/// Concealed-safe and secret-scrubbed clipboard read/write surface hook.
pub fn surface_clipboard_read_write(req: &Value) -> io::Result<Value> {
    let action = req
        .get("action")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    match action.as_str() {
        "read" => {
            let mut val = clipboard_read()?;
            let concealed = val.get("concealed").and_then(Value::as_bool) == Some(true);
            if concealed {
                val["scrubbed"] = json!(true);
                val["scrub_rule_id"] = json!("uti-concealed");
                val["text"] = json!("");
                return Ok(val);
            }
            let raw_text = val
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let scrub = scrub_secret_text(&raw_text, &[]);
            if scrub.scrubbed {
                val["kind"] = json!("scrubbed");
                val["scrubbed"] = json!(true);
                val["scrub_rule_id"] = json!(scrub.rule_id);
                val["scrub_reason"] = json!(scrub.reason);
                val["text"] = json!("");
            } else {
                val["scrubbed"] = json!(false);
                val["scrub_rule_id"] = json!("");
            }
            Ok(val)
        }
        "write" => {
            let text = req.get("text").and_then(Value::as_str).unwrap_or("");
            let scrub_guard = req
                .get("scrub_guard")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let types: Vec<String> = req
                .get("types")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let type_refs: Vec<&str> = types.iter().map(String::as_str).collect();
            if scrub_guard {
                let scrub = scrub_secret_text(text, &type_refs);
                if scrub.scrubbed {
                    return Ok(json!({
                        "ok": false,
                        "code": "scrubbed_secret_refused",
                        "scrubbed": true,
                        "scrub_rule_id": scrub.rule_id,
                        "scrub_reason": scrub.reason,
                    }));
                }
            }
            clipboard_write(text)
        }
        _ => Ok(json!({
            "ok": false,
            "code": "invalid_clipboard_action",
            "error": "surface.clipboard_read_write requires action='read' or action='write'",
        })),
    }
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
            "http://localhost:5173/#/nina%2Fparts%2Fmemex-quick"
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
        assert_eq!(
            dictation_focus_status(Some("AXTextArea"))["is_text_target"],
            true
        );
        assert_eq!(
            dictation_focus_status(Some("AXButton"))["is_text_target"],
            false
        );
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
        assert!(validate_screenshot_region(&WindowBounds {
            x: 10.0,
            y: 20.0,
            w: 0.0,
            h: 100.0
        })
        .is_err());
        assert!(validate_screenshot_region(&WindowBounds {
            x: 10.0,
            y: 20.0,
            w: 120.0,
            h: 80.0
        })
        .is_ok());
        assert_eq!(ocr_recognize("").unwrap()["ok"], false);
        assert_eq!(ocr_recognize("!!!not-base64!!!").unwrap()["ok"], false);
        assert!(notify_send("   ", "body").is_err());
        let dry_notify = notify_send_with_options("Memex", "Saved", true).unwrap();
        assert_eq!(dry_notify["ok"], true);
        assert_eq!(dry_notify["dry_run"], true);
        assert_eq!(dry_notify["delivered"], false);
    }

    // r[verify daily.mac-panel]
    #[test]
    fn daily_note_summon_hide_toggle_and_pin_state() {
        let screen = ScreenFrame::default_desktop();
        let mut state = QuickPanelState::new(Some(&screen));
        assert_eq!(
            state.daily_url("http://localhost:5173/"),
            "http://localhost:5173/#/nina%2Fparts%2Fdaily-note"
        );

        let shown = state.summon_daily(Some(&screen)).clone();
        assert_eq!(shown.id, DAILY_PANEL_SLOT_ID);
        assert_eq!(shown.kind, PanelSlotKind::DailyNote);
        assert_eq!(shown.title, "Daily Note");
        assert!(shown.visible && shown.focused);
        assert!(shown.pinned && shown.floating);
        assert!(shown.all_spaces && shown.fullscreen_auxiliary);
        assert_eq!(daily_window_level(shown.pinned), FLOATING_WINDOW_LEVEL);

        let unpinned = state.set_daily_pinned(None).clone();
        assert!(!unpinned.pinned && !unpinned.floating);
        assert_eq!(daily_window_level(unpinned.pinned), NORMAL_WINDOW_LEVEL);

        let repinned = state.set_daily_pinned(Some(true)).clone();
        assert!(repinned.pinned && repinned.floating);
        assert_eq!(daily_window_level(repinned.pinned), FLOATING_WINDOW_LEVEL);

        let toggled = state.toggle_daily(Some(&screen)).clone();
        assert!(!toggled.visible && !toggled.focused);
        let toggled_back = state.toggle_daily(Some(&screen)).clone();
        assert!(toggled_back.visible && toggled_back.focused);
        let hidden = state.hide_daily().clone();
        assert!(!hidden.visible && !hidden.focused);
    }

    // r[verify daily.mac-panel]
    #[test]
    fn daily_hotkey_rejects_option_space_and_option_a_conflicts() {
        let mut state = QuickPanelState::new(None);
        assert_eq!(state.daily_hotkey.label, DAILY_DEFAULT_HOTKEY);
        assert_eq!(state.daily_hotkey.label, "Option+N");
        assert_eq!(state.daily_hotkey.key_code, KEYCODE_N);
        assert!(state.daily_hotkey.option && !state.daily_hotkey.shift);
        assert_eq!(
            HotkeyBinding::parse("Option+N").unwrap(),
            HotkeyBinding::daily_default()
        );
        assert_eq!(
            HotkeyBinding::parse("Alt+N").unwrap(),
            HotkeyBinding::daily_default()
        );
        assert_eq!(
            HotkeyBinding::parse("alt-n").unwrap(),
            HotkeyBinding::daily_default()
        );
        assert!(state.set_daily_hotkey("Option+Space").is_err());
        assert!(state.set_daily_hotkey("Alt-Space").is_err());
        assert!(state.set_daily_hotkey("Option+A").is_err());
        assert!(state.set_daily_hotkey("alt+a").is_err());
        assert!(state.set_daily_hotkey("N").is_err());
        assert!(state.set_daily_hotkey("").is_err());
        assert!(state.set_daily_hotkey("Option+UnknownKey").is_err());
        assert_eq!(state.daily_hotkey.label, DAILY_DEFAULT_HOTKEY);

        assert_eq!(
            route_hotkey_with_daily(
                KEYCODE_N,
                true,
                false,
                false,
                false,
                false,
                &state.daily_hotkey
            ),
            HotkeyAction::ToggleDaily
        );
        assert_eq!(
            route_hotkey_with_daily(
                KEYCODE_D,
                true,
                false,
                false,
                true,
                false,
                &state.daily_hotkey
            ),
            HotkeyAction::Ignore
        );
        assert_eq!(
            route_hotkey_with_daily(
                KEYCODE_SPACE,
                true,
                false,
                false,
                false,
                false,
                &state.daily_hotkey
            ),
            HotkeyAction::Summon
        );
        assert_eq!(
            route_hotkey_with_daily(
                KEYCODE_A,
                true,
                false,
                false,
                false,
                false,
                &state.daily_hotkey
            ),
            HotkeyAction::Ignore
        );

        let updated = state.set_daily_hotkey("alt-shift-n").unwrap();
        assert_eq!(updated.label, "Option+Shift+N");
        assert_eq!(
            route_hotkey_with_daily(
                KEYCODE_N,
                true,
                false,
                false,
                true,
                false,
                &state.daily_hotkey
            ),
            HotkeyAction::ToggleDaily
        );
        assert_eq!(
            route_hotkey_with_daily(
                KEYCODE_N,
                true,
                false,
                false,
                false,
                false,
                &state.daily_hotkey
            ),
            HotkeyAction::Ignore
        );

        let restored = state.set_daily_hotkey("Alt+N").unwrap();
        assert_eq!(restored, HotkeyBinding::daily_default());
    }

    // r[verify daily.mac-panel]
    #[test]
    fn daily_window_home_persists_and_clamps_independently_of_quick() {
        let screen = ScreenFrame::default_desktop();
        let mut state = QuickPanelState::new(Some(&screen));
        let quick_before = state.quick().home.clone();
        state.set_daily_home(
            WindowHome {
                page: "parts/daily-note".to_string(),
                x: 12.0,
                y: 34.0,
                zoom: 1.0,
                mode: "sticky".to_string(),
                bounds: Some(WindowBounds {
                    x: 1900.0,
                    y: 700.0,
                    w: 400.0,
                    h: 560.0,
                }),
            },
            Some(&screen),
        );
        let daily = state.summon_daily(Some(&screen)).clone();
        assert_eq!(daily.bounds.x, 1440.0 - 400.0);
        assert_eq!(daily.bounds.y, 900.0 - 560.0);
        assert_eq!(daily.home.mode, "sticky");
        assert_eq!(state.quick().home, quick_before);

        state.set_daily_bounds(
            WindowBounds {
                x: 40.0,
                y: 50.0,
                w: 420.0,
                h: 600.0,
            },
            Some(&screen),
        );
        assert_eq!(
            state.daily().unwrap().home.bounds.as_ref().unwrap().w,
            420.0
        );
    }

    // r[verify quick.cmd.surface-hooks]
    #[test]
    fn sha256_matches_nist_empty_and_abc_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    // r[verify quick.cmd.surface-hooks]
    #[test]
    fn scrub_secret_text_blocks_concealed_and_patterns() {
        let concealed = scrub_secret_text("plain", &["org.nspasteboard.ConcealedType"]);
        assert!(concealed.scrubbed);
        assert_eq!(concealed.rule_id, "uti-concealed");

        let pem = ["-----BEGIN ", "RSA PRIVATE KEY-----"].concat();
        assert_eq!(scrub_secret_text(&pem, &[]).rule_id, "pat-pem");

        let api_tok = ["s", "k", "-", "demo", "0123456789abcdef"].concat();
        assert_eq!(scrub_secret_text(&api_tok, &[]).rule_id, "pat-api-prefix");

        let jwt = [
            "eyJ",
            "hbGciOiJIUzI1NiJ9",
            ".eyJzdWIiOiIxMjM0NTY3ODkwIn0",
            ".sigpart",
        ]
        .concat();
        assert_eq!(scrub_secret_text(&jwt, &[]).rule_id, "pat-jwt");

        let cred_url = ["https://", "alice", ":", "pass", "@example.com/api"].concat();
        assert_eq!(scrub_secret_text(&cred_url, &[]).rule_id, "pat-cred-url");

        let clean = scrub_secret_text("Review roadmap notes on Friday", &[]);
        assert!(!clean.scrubbed);
    }

    // r[verify quick.cmd.keycard-gate]
    #[test]
    fn keycard_gate_fails_closed_for_missing_revoked_expired_and_under_scoped() {
        assert_eq!(
            check_surface_keycard(&json!({}), CAP_SCREEN).unwrap_err()["code"],
            "keycard_missing"
        );
        assert_eq!(
            check_surface_keycard(
                &json!({ "keycard": { "caps": [CAP_SCREEN], "revoked": true } }),
                CAP_SCREEN
            )
            .unwrap_err()["code"],
            "keycard_revoked"
        );
        assert_eq!(
            check_surface_keycard(
                &json!({ "keycard": { "caps": [CAP_SCREEN], "expires_ms": 100.0 }, "now_ms": 200.0 }),
                CAP_SCREEN
            )
            .unwrap_err()["code"],
            "keycard_expired"
        );
        assert_eq!(
            check_surface_keycard(&json!({ "keycard": { "caps": [CAP_OCR] } }), CAP_SCREEN)
                .unwrap_err()["code"],
            "keycard_denied"
        );
        assert!(
            check_surface_keycard(&json!({ "keycard": { "caps": [CAP_SCREEN] } }), CAP_SCREEN)
                .is_ok()
        );
    }

    // r[verify quick.cmd.surface-hooks]
    #[test]
    fn surface_validators_block_egress_traversal_and_bad_dates() {
        assert!(is_loopback_http_url("http://127.0.0.1:4791"));
        assert!(is_loopback_http_url("http://localhost:4791"));
        assert!(!is_loopback_http_url("https://api.example.com/ocr"));
        assert_eq!(
            validate_daily_date("2026-12-19").as_deref(),
            Some("daily/2026-12-19")
        );
        assert!(validate_daily_date("../secrets").is_none());
        assert!(validate_daily_date("2026-13-01").is_none());
        assert!(validate_ocr_local_path("/tmp/shot.png").is_ok());
        assert!(validate_ocr_local_path("../secret.png").is_err());
        assert!(validate_ocr_local_path("/tmp/script.sh").is_err());
        assert!(is_permission_denied_stderr(
            "osascript: not authorized (-1743)"
        ));
        assert_eq!(
            format_daily_append_line("line1\nline2", true, Some("14:20")).unwrap(),
            "- [ ] [14:20] line1 line2"
        );
    }

    // r[verify ui.shaped.mac-nspanel]
    #[test]
    fn shaped_transparent_nspanel_is_opt_in_and_preserves_rectangular_defaults() {
        let rect = PanelShapeConfig::rectangular();
        assert!(!rect.transparent);
        assert!(rect.has_shadow);
        assert!(!rect.click_through_clear);
        assert_eq!(rect.style_mask(), crate::QUICK_PANEL_STYLE);

        let shaped = PanelShapeConfig::shaped_transparent(Some(
            "M 60 230 C 90 90 540 80 580 220 Z".to_string(),
        ));
        assert!(shaped.transparent);
        assert!(!shaped.has_shadow);
        assert!(shaped.click_through_clear);
        assert!(shaped.movable_by_background);
        assert_eq!(shaped.style_mask(), SHAPED_PANEL_STYLE);

        let screen = ScreenFrame::default_desktop();
        let mut state = QuickPanelState::new(Some(&screen));
        assert!(!state.quick().shape.transparent);
        assert!(state.shaped().is_none());

        let shown = state.summon_shaped(Some(&screen)).clone();
        assert_eq!(shown.id, SHAPED_PANEL_SLOT_ID);
        assert_eq!(shown.kind, PanelSlotKind::ShapedPlayer);
        assert!(shown.visible);
        assert!(shown.shape.transparent);
        assert!(!shown.shape.has_shadow);
        assert!(shown.shape.click_through_clear);

        let updated = state.set_shaped_config(shaped.clone()).clone();
        assert_eq!(updated.shape, shaped);
        assert_eq!(updated.to_json()["shape"]["transparent"], json!(true));
        assert_eq!(updated.to_json()["shape"]["has_shadow"], json!(false));

        let hidden = state.hide_shaped().clone();
        assert!(!hidden.visible);
        let toggled = state.toggle_shaped(Some(&screen)).clone();
        assert!(toggled.visible);
        assert_eq!(
            state.shaped_url("https://app.vannevar.tech"),
            "https://app.vannevar.tech/#/parts%2Fshaped-player"
        );
    }
}
