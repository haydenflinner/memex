//! Native floating `NSPanel` host for the unified `"Memex"` Option-Space
//! quick-view window and sibling panel slots (such as floating Daily Notes).
//!
//! Uses only AppKit and WebKit selectors via `objc2` with zero GPUI and zero
//! extra Cargo crates.

use super::*;
use crate::host_bridge::{WindowBounds, WindowHome};
use crate::quick_panel::{
    clamp_bounds_to_screen, daily_window_level, PanelShapeConfig, ScreenFrame,
    DAILY_PANEL_AUTOSAVE, DAILY_PANEL_SLOT_ID, DAILY_PANEL_TITLE, FLOATING_WINDOW_LEVEL,
    NORMAL_WINDOW_LEVEL, QUICK_PANEL_AUTOSAVE, QUICK_PANEL_TITLE, SHAPED_PANEL_AUTOSAVE,
    SHAPED_PANEL_SLOT_ID, SHAPED_PANEL_TITLE,
};
use std::collections::HashMap;

// r[impl host.mac.quick-panel]
// r[impl daily.mac-panel]
// r[impl ui.shaped.mac-nspanel]
// NSWindowStyleMask: titled | closable | resizable | utilityWindow | fullSizeContentView.
// Deliberately omits nonactivatingPanel so dictation apps find the focused text field.
const QUICK_PANEL_STYLE: usize = crate::QUICK_PANEL_STYLE;
// NSWindowCollectionBehavior: canJoinAllSpaces | fullScreenAuxiliary | transient.
const QUICK_COLLECTION_BEHAVIOR: usize = (1 << 0) | (1 << 8) | (1 << 3);

struct PanelSlotHandle {
    panel: *mut AnyObject,
    web: *mut AnyObject,
    _delegate: *mut AnyObject,
}

thread_local! {
    static PANELS: RefCell<HashMap<String, PanelSlotHandle>> = RefCell::new(HashMap::new());
}

unsafe fn current_screen_frame() -> ScreenFrame {
    unsafe {
        let screen: *mut AnyObject = msg_send![class!(NSScreen), mainScreen];
        if screen.is_null() {
            return ScreenFrame::default_desktop();
        }
        let rect: Rect = msg_send![screen, visibleFrame];
        ScreenFrame {
            x: rect.origin.x,
            y: rect.origin.y,
            w: rect.size.w,
            h: rect.size.h,
        }
    }
}

/// Read the active main display visible frame in AppKit points.
#[allow(dead_code)]
pub fn visible_screen_frame() -> ScreenFrame {
    unsafe { current_screen_frame() }
}

unsafe fn apply_frame(panel: *mut AnyObject, bounds: &WindowBounds) {
    let rect = Rect {
        origin: Point {
            x: bounds.x,
            y: bounds.y,
        },
        size: Size {
            w: bounds.w,
            h: bounds.h,
        },
    };
    unsafe {
        let _: () = msg_send![panel, setFrame: rect, display: true];
    }
}

unsafe fn activate_for_dictation() {
    unsafe {
        let application = app();
        let _: () = msg_send![application, activateIgnoringOtherApps: true];
        let activate_sel = sel!(activate);
        if responds(application, activate_sel) {
            let _: () = msg_send![application, activate];
        }
    }
}

extern "C-unwind" fn editable_panel_perform_key_equivalent(
    this: &AnyObject,
    _sel: Sel,
    event: *mut AnyObject,
) -> objc2::runtime::Bool {
    unsafe {
        if dispatch_edit_key_equivalent(this, event) {
            return objc2::runtime::Bool::YES;
        }
        msg_send![super(this, class!(NSPanel)), performKeyEquivalent: event]
    }
}

fn editable_panel_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        let name = c"MemexEditablePanel";
        if let Some(existing) = AnyClass::get(name) {
            return existing;
        }
        let mut builder =
            ClassBuilder::new(name, class!(NSPanel)).expect("register MemexEditablePanel subclass");
        unsafe {
            builder.add_method(
                sel!(performKeyEquivalent:),
                editable_panel_perform_key_equivalent as extern "C-unwind" fn(_, _, _) -> _,
            );
        }
        builder.register()
    })
}

unsafe fn apply_panel_shape(
    panel: *mut AnyObject,
    web: *mut AnyObject,
    shape: &PanelShapeConfig,
    ground: (f64, f64, f64),
) {
    unsafe {
        if shape.transparent {
            let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
            let _: () = msg_send![panel, setOpaque: false];
            let _: () = msg_send![panel, setBackgroundColor: clear];
            let _: () = msg_send![panel, setHasShadow: shape.has_shadow];
            let _: () = msg_send![panel, setMovableByWindowBackground: shape.movable_by_background];
            let _: () =
                msg_send![web, setValue: ns_bool(false), forKey: ns_string("drawsBackground")];
            if responds(web, sel!(setUnderPageBackgroundColor:)) {
                let _: () = msg_send![web, setUnderPageBackgroundColor: clear];
            }
            if shape.click_through_clear && responds(panel, sel!(setIgnoresMouseEvents:)) {
                // Keep window interactive for painted SVG silhouette hits while
                // transparent pixels pass through AppKit's alpha hit-test.
                let _: () = msg_send![panel, setIgnoresMouseEvents: false];
            }
        } else {
            let (r, g, b) = ground;
            let bg: *mut AnyObject = msg_send![class!(NSColor),
                colorWithSRGBRed: r, green: g, blue: b, alpha: 1.0f64];
            let _: () = msg_send![panel, setOpaque: true];
            let _: () = msg_send![panel, setBackgroundColor: bg];
            let _: () = msg_send![panel, setHasShadow: shape.has_shadow];
            let _: () = msg_send![panel, setMovableByWindowBackground: shape.movable_by_background];
            if responds(web, sel!(setUnderPageBackgroundColor:)) {
                let _: () = msg_send![web, setUnderPageBackgroundColor: bg];
            }
        }
    }
}

unsafe fn make_panel(
    url: &str,
    title: &str,
    autosave_name: &str,
    bounds: &WindowBounds,
    pinned: bool,
    shape: &PanelShapeConfig,
    ground: (f64, f64, f64),
) -> Result<PanelSlotHandle, String> {
    unsafe {
        let frame = Rect {
            origin: Point {
                x: bounds.x,
                y: bounds.y,
            },
            size: Size {
                w: bounds.w,
                h: bounds.h,
            },
        };
        let style_mask = if shape.transparent {
            shape.style_mask()
        } else {
            QUICK_PANEL_STYLE
        };
        let panel: *mut AnyObject = msg_send![editable_panel_class(), alloc];
        let panel: *mut AnyObject = msg_send![panel,
            initWithContentRect: frame,
            styleMask: style_mask,
            backing: BUFFERED,
            defer: false];
        if panel.is_null() {
            return Err("AppKit refused to make the Memex quick panel".into());
        }
        let _: () = msg_send![panel, setReleasedWhenClosed: false];
        let _: () = msg_send![panel, setTitle: ns_string(title)];
        let _: () = msg_send![panel, setFloatingPanel: pinned];
        let _: () = msg_send![panel, setLevel: daily_window_level(pinned)];
        let _: () = msg_send![panel, setCollectionBehavior: QUICK_COLLECTION_BEHAVIOR];
        let _: () = msg_send![panel, setHidesOnDeactivate: false];
        let min_size = if shape.transparent {
            Size { w: 280.0, h: 200.0 }
        } else {
            Size { w: 360.0, h: 240.0 }
        };
        let _: () = msg_send![panel, setContentMinSize: min_size];
        if !shape.transparent {
            apply_transparent_titlebar(panel);
            // Hide unused miniaturize (1) and zoom (2) utility buttons for a sleek single-dot floating panel.
            for button_kind in [1usize, 2usize] {
                let btn: *mut AnyObject = msg_send![panel, standardWindowButton: button_kind];
                if !btn.is_null() {
                    let _: () = msg_send![btn, setHidden: true];
                }
            }
        }
        let _: bool = msg_send![panel, setFrameAutosaveName: ns_string(autosave_name)];

        let config: *mut AnyObject = msg_send![class!(WKWebViewConfiguration), new];
        inject_window_inset_script(
            config,
            if shape.transparent { "shaped" } else { "panel" },
            if shape.transparent { 0 } else { 34 },
        );
        let delegate: *mut AnyObject = msg_send![delegate_class(), new];
        bridge::attach(config, delegate, url);
        if ephemeral() {
            let store: *mut AnyObject =
                msg_send![class!(WKWebsiteDataStore), nonPersistentDataStore];
            let _: () = msg_send![config, setWebsiteDataStore: store];
        }
        let prefs: *mut AnyObject = msg_send![config, preferences];
        let _: () =
            msg_send![prefs, setValue: ns_bool(true), forKey: ns_string("developerExtrasEnabled")];

        let web: *mut AnyObject = msg_send![class!(WKWebView), alloc];
        let web: *mut AnyObject = msg_send![web, initWithFrame: frame, configuration: config];
        if web.is_null() {
            return Err("WebKit refused to make the Memex quick web view".into());
        }
        let _: () = msg_send![web, setAutoresizingMask: FILL];
        let _: () = msg_send![web, setValue: ns_bool(false), forKey: ns_string("drawsBackground")];
        apply_panel_shape(panel, web, shape, ground);
        if responds(web, sel!(setInspectable:)) {
            let _: () = msg_send![web, setInspectable: true];
        }
        let _: () = msg_send![web, setNavigationDelegate: delegate];
        let _: () = msg_send![panel, setContentView: web];
        load(web, url)?;
        Ok(PanelSlotHandle {
            panel,
            web,
            _delegate: delegate,
        })
    }
}

/// Summon or create a floating `NSPanel` slot, clamped to the visible screen.
pub fn summon_slot(
    slot_id: &str,
    url: &str,
    title: &str,
    autosave_name: &str,
    home: &WindowHome,
    ground: (f64, f64, f64),
) -> Result<WindowBounds, String> {
    summon_slot_with_shape(
        slot_id,
        url,
        title,
        autosave_name,
        home,
        true,
        &PanelShapeConfig::rectangular(),
        ground,
    )
}

/// Summon or create a floating `NSPanel` slot with explicit pin-on-top level.
pub fn summon_slot_with_pin(
    slot_id: &str,
    url: &str,
    title: &str,
    autosave_name: &str,
    home: &WindowHome,
    pinned: bool,
    ground: (f64, f64, f64),
) -> Result<WindowBounds, String> {
    summon_slot_with_shape(
        slot_id,
        url,
        title,
        autosave_name,
        home,
        pinned,
        &PanelShapeConfig::rectangular(),
        ground,
    )
}

/// Summon or create a floating `NSPanel` slot with opt-in shaped transparent
/// chrome (`setOpaque:NO`, `NSColor.clearColor`, `setHasShadow:NO`).
#[allow(clippy::too_many_arguments)]
pub fn summon_slot_with_shape(
    slot_id: &str,
    url: &str,
    title: &str,
    autosave_name: &str,
    home: &WindowHome,
    pinned: bool,
    shape: &PanelShapeConfig,
    ground: (f64, f64, f64),
) -> Result<WindowBounds, String> {
    let screen = unsafe { current_screen_frame() };
    let desired = home.bounds.clone().unwrap_or(WindowBounds {
        x: screen.x + (screen.w - 720.0).max(0.0) * 0.5,
        y: screen.y + (screen.h - 480.0).max(0.0) * 0.5,
        w: 720.0,
        h: 480.0,
    });
    let bounds = clamp_bounds_to_screen(&desired, &screen);

    PANELS.with(|slots| {
        let mut map = slots.borrow_mut();
        if let Some(handle) = map.get(slot_id) {
            unsafe {
                let _: () = msg_send![handle.panel, setTitle: ns_string(title)];
                let _: () = msg_send![handle.panel, setFloatingPanel: pinned];
                let _: () = msg_send![handle.panel, setLevel: daily_window_level(pinned)];
                apply_panel_shape(handle.panel, handle.web, shape, ground);
                apply_frame(handle.panel, &bounds);
                let _: () = msg_send![handle.panel, makeKeyAndOrderFront: std::ptr::null_mut::<AnyObject>()];
                activate_for_dictation();
            }
            return Ok(bounds);
        }
        let handle =
            unsafe { make_panel(url, title, autosave_name, &bounds, pinned, shape, ground)? };
        unsafe {
            let _: () = msg_send![handle.panel, makeKeyAndOrderFront: std::ptr::null_mut::<AnyObject>()];
            activate_for_dictation();
        }
        map.insert(slot_id.to_string(), handle);
        Ok(bounds)
    })
}

/// Summon the opt-in shaped transparent `NSPanel` (`win-mac-shaped`).
pub fn summon_shaped(
    url: &str,
    home: &WindowHome,
    pinned: bool,
    shape: &PanelShapeConfig,
    ground: (f64, f64, f64),
) -> Result<WindowBounds, String> {
    summon_slot_with_shape(
        SHAPED_PANEL_SLOT_ID,
        url,
        SHAPED_PANEL_TITLE,
        SHAPED_PANEL_AUTOSAVE,
        home,
        pinned,
        shape,
        ground,
    )
}

/// Update live transparent/shaped chrome on an existing `NSPanel` slot.
pub fn set_slot_shape(slot_id: &str, shape: &PanelShapeConfig, ground: (f64, f64, f64)) {
    PANELS.with(|slots| {
        if let Some(handle) = slots.borrow().get(slot_id) {
            unsafe {
                apply_panel_shape(handle.panel, handle.web, shape, ground);
            }
        }
    });
}

/// Hide the shaped transparent `NSPanel` without dropping its web session.
pub fn hide_shaped() {
    hide_slot(SHAPED_PANEL_SLOT_ID);
}

/// Summon the unified Option-Space `"Memex"` quick-view floating `NSPanel`.
pub fn summon_quick(
    url: &str,
    home: &WindowHome,
    ground: (f64, f64, f64),
) -> Result<WindowBounds, String> {
    summon_slot(
        crate::quick_panel::QUICK_PANEL_WINDOW_ID,
        url,
        QUICK_PANEL_TITLE,
        QUICK_PANEL_AUTOSAVE,
        home,
        ground,
    )
}

/// Summon the always-on-top Floating Daily Note `NSPanel` (`win-mac-daily`).
pub fn summon_daily(
    url: &str,
    home: &WindowHome,
    pinned: bool,
    ground: (f64, f64, f64),
) -> Result<WindowBounds, String> {
    summon_slot_with_pin(
        DAILY_PANEL_SLOT_ID,
        url,
        DAILY_PANEL_TITLE,
        DAILY_PANEL_AUTOSAVE,
        home,
        pinned,
        ground,
    )
}

/// Update pin-on-top window level on a live floating `NSPanel` slot.
pub fn set_slot_pinned(slot_id: &str, pinned: bool) {
    let level = if pinned {
        FLOATING_WINDOW_LEVEL
    } else {
        NORMAL_WINDOW_LEVEL
    };
    PANELS.with(|slots| {
        if let Some(handle) = slots.borrow().get(slot_id) {
            unsafe {
                let _: () = msg_send![handle.panel, setFloatingPanel: pinned];
                let _: () = msg_send![handle.panel, setLevel: level];
            }
        }
    });
}

/// Hide a floating `NSPanel` slot without destroying its web session.
pub fn hide_slot(slot_id: &str) {
    PANELS.with(|slots| {
        if let Some(handle) = slots.borrow().get(slot_id) {
            unsafe {
                let _: () = msg_send![handle.panel, orderOut: std::ptr::null_mut::<AnyObject>()];
            }
        }
    });
}

/// Update frame bounds on an existing floating `NSPanel` slot.
pub fn set_slot_bounds(slot_id: &str, bounds: &WindowBounds) {
    PANELS.with(|slots| {
        if let Some(handle) = slots.borrow().get(slot_id) {
            unsafe {
                apply_frame(handle.panel, bounds);
            }
        }
    });
}

/// Hide the unified `"Memex"` quick-view panel.
pub fn hide_quick() {
    hide_slot(crate::quick_panel::QUICK_PANEL_WINDOW_ID);
}

/// Hide the Floating Daily Note sticky panel without dropping its web session.
pub fn hide_daily() {
    hide_slot(DAILY_PANEL_SLOT_ID);
}

/// Return whether the specified `NSPanel` slot is currently visible.
pub fn is_slot_visible(slot_id: &str) -> bool {
    PANELS.with(|slots| {
        slots.borrow().get(slot_id).is_some_and(|handle| unsafe {
            let visible: bool = msg_send![handle.panel, isVisible];
            visible
        })
    })
}

/// Reload or navigate an existing panel slot's `WKWebView` without recreating it.
pub fn navigate_slot(slot_id: &str, url: &str) -> Result<(), String> {
    PANELS.with(|slots| {
        if let Some(handle) = slots.borrow().get(slot_id) {
            unsafe { load(handle.web, url)? };
        }
        Ok(())
    })
}
