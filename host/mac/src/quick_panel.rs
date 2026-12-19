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
// r[impl daily.mac-panel]
pub const QUICK_PANEL_TITLE: &str = "Memex";
pub const QUICK_PANEL_WINDOW_ID: &str = "win-mac-quick";
pub const QUICK_PANEL_AUTOSAVE: &str = "MemexQuickPanel";
pub const QUICK_PANEL_PAGE: &str = "memex-quick";

pub const DAILY_PANEL_SLOT_ID: &str = "win-mac-daily";
pub const DAILY_PANEL_TITLE: &str = "Daily Note";
pub const DAILY_PANEL_AUTOSAVE: &str = "MemexDailyPanel";
pub const DAILY_PANEL_PAGE: &str = "parts/daily-note";
pub const DAILY_DEFAULT_HOTKEY: &str = "Option+Shift+D";

pub const MIN_QUICK_W: f64 = 360.0;
pub const MIN_QUICK_H: f64 = 240.0;
pub const DEFAULT_QUICK_W: f64 = 720.0;
pub const DEFAULT_QUICK_H: f64 = 480.0;
pub const DEFAULT_DAILY_W: f64 = 380.0;
pub const DEFAULT_DAILY_H: f64 = 520.0;

/// macOS virtual key codes for global summon/hide hotkeys.
pub const KEYCODE_A: u32 = 0;
pub const KEYCODE_D: u32 = 2;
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

    /// Default Floating Daily Note chord (`Option+Shift+D`).
    pub fn daily_default() -> Self {
        Self {
            key_code: KEYCODE_D,
            option: true,
            cmd: false,
            ctrl: false,
            shift: true,
            label: DAILY_DEFAULT_HOTKEY.to_string(),
        }
    }

    /// Parse a human-readable hotkey like `"Option+Shift+D"` or `"Alt-Shift-N"`.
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
            "n" => (45, "N"),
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
    pub pinned: bool,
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
            pinned: true,
            all_spaces: true,
            fullscreen_auxiliary: true,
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

    pub fn to_json(&self) -> Value {
        let slots: Vec<Value> = self.slots.iter().map(PanelSlotSpec::to_json).collect();
        json!({
            "title": QUICK_PANEL_TITLE,
            "window_id": QUICK_PANEL_WINDOW_ID,
            "escape_registered": self.escape_registered,
            "daily_hotkey": self.daily_hotkey.to_json(),
            "quick": self.quick().to_json(),
            "daily": self.daily().map(PanelSlotSpec::to_json),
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
/// Escape, and the configurable Floating Daily Note hotkey (`Option+Shift+D`).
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

    // r[verify daily.mac-panel]
    #[test]
    fn daily_note_summon_hide_toggle_and_pin_state() {
        let screen = ScreenFrame::default_desktop();
        let mut state = QuickPanelState::new(Some(&screen));
        assert_eq!(
            state.daily_url("http://localhost:5173/"),
            "http://localhost:5173/#/parts%2Fdaily-note"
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
        assert!(state.set_daily_hotkey("Option+Space").is_err());
        assert!(state.set_daily_hotkey("Alt-Space").is_err());
        assert!(state.set_daily_hotkey("Option+A").is_err());
        assert!(state.set_daily_hotkey("alt+a").is_err());
        assert!(state.set_daily_hotkey("D").is_err());
        assert!(state.set_daily_hotkey("").is_err());
        assert!(state.set_daily_hotkey("Option+UnknownKey").is_err());
        assert_eq!(state.daily_hotkey.label, DAILY_DEFAULT_HOTKEY);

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
            HotkeyAction::ToggleDaily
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
            route_hotkey_with_daily(45, true, false, false, true, false, &state.daily_hotkey),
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
}
