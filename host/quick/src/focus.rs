//! Focus facts the panel needs from AppKit, and the one activation path.
//!
//! A dictation app (MacWhisper, macOS Dictation, Superwhisper) finds where
//! to type by asking the Accessibility API for the *frontmost application*
//! and then that application's focused element. Quick's window is a
//! non-activating `NSPanel` (`WindowKind::PopUp`): it can be key and take
//! keystrokes while macOS still reports another app as frontmost. Then the
//! dictation app looks in the wrong app, finds no text field, and cancels
//! at once (MacWhisper logs `noActiveTextFieldFound`). So a summon must make
//! Quick the frontmost app, not only the key window.
//!
//! The panel's own dismissal must also leave room for those apps: their
//! recording overlay can take key status for a moment. A lost key status
//! dismisses the panel only when a mouse button is down, that is, when the
//! person clicked somewhere else.

/// Whether macOS reports this process as the frontmost application, and
/// the frontmost application's name.
#[cfg(target_os = "macos")]
pub fn frontmost() -> (bool, String) {
    use objc2::runtime::AnyObject;
    unsafe {
        let ws: *mut AnyObject = objc2::msg_send![objc2::class!(NSWorkspace), sharedWorkspace];
        let app: *mut AnyObject = objc2::msg_send![ws, frontmostApplication];
        if app.is_null() { return (false, "none".into()); }
        let pid: i32 = objc2::msg_send![app, processIdentifier];
        let name: *mut AnyObject = objc2::msg_send![app, localizedName];
        let text = if name.is_null() { String::new() } else {
            let utf8: *const std::ffi::c_char = objc2::msg_send![name, UTF8String];
            if utf8.is_null() { String::new() } else { std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned() }
        };
        (pid == std::process::id() as i32, text)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn frontmost() -> (bool, String) { (true, String::new()) }

/// Make Quick the frontmost application. `activateIgnoringOtherApps:` is
/// deprecated since macOS 14 and its flag is ignored there; `activate` is
/// the cooperative call that a user-initiated summon (the hotkey) may make.
/// Both are sent: the old one for older systems, the new one where it exists.
#[cfg(target_os = "macos")]
pub fn activate_app() {
    use objc2::runtime::AnyObject;
    unsafe {
        let app: *mut AnyObject = objc2::msg_send![objc2::class!(NSApplication), sharedApplication];
        let _: () = objc2::msg_send![app, activateIgnoringOtherApps: true];
        let sel = objc2::sel!(activate);
        let responds: bool = objc2::msg_send![app, respondsToSelector: sel];
        if responds { let _: () = objc2::msg_send![app, activate]; }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn activate_app() {}

/// Whether a mouse button is down right now: a lost key status with a
/// button down is a click somewhere else.
#[cfg(target_os = "macos")]
pub fn mouse_down() -> bool {
    unsafe {
        let buttons: usize = objc2::msg_send![objc2::class!(NSEvent), pressedMouseButtons];
        buttons != 0
    }
}

#[cfg(not(target_os = "macos"))]
pub fn mouse_down() -> bool { true }

/// Whether losing key status dismisses the panel. A click elsewhere does;
/// a window that takes key on its own (a dictation overlay, an input
/// method's candidate window, a system prompt) does not.
pub fn dismiss_on_blur(mouse_down: bool, file_picker_open: bool) -> bool {
    mouse_down && !file_picker_open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_click_elsewhere_dismisses_on_blur() {
        assert!(dismiss_on_blur(true, false), "a click in another app");
        assert!(!dismiss_on_blur(false, false), "a dictation overlay took key status");
        assert!(!dismiss_on_blur(true, true), "the file picker is this panel's own sheet");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn appkit_focus_facts_answer_without_a_window() {
        // No assertion on the values: a test process is not frontmost. The
        // calls must answer without crashing outside an app run loop.
        let (_, _name) = frontmost();
        let _ = mouse_down();
    }
}

/// What an assistive or dictation app is told about this window's focus,
/// asked in-process through the same NSAccessibility methods the
/// Accessibility server forwards to (no permission needed in-process). The
/// first call on a window also wakes AccessKit's adapter: gpui answers that
/// first call with a tree of only the window, and sends the real tree a
/// frame later. A dictation app asks once, at the start, so a cold window
/// tells it "no text field" (MacWhisper: `noActiveTextFieldFound`). Asking
/// at summon wakes the tree before anyone else asks.
#[cfg(target_os = "macos")]
pub fn a11y_focus(ns_window: *mut objc2::runtime::AnyObject) -> String {
    use objc2::runtime::AnyObject;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Range { location: usize, length: usize }
    unsafe impl objc2::Encode for Range {
        const ENCODING: objc2::Encoding = objc2::Encoding::Struct("_NSRange", &[usize::ENCODING, usize::ENCODING]);
    }
    let text = |s: *mut AnyObject| -> String {
        if s.is_null() { return "nil".into(); }
        unsafe {
            let is_str: bool = objc2::msg_send![s, isKindOfClass: objc2::class!(NSString)];
            if !is_str { return "?".into(); }
            let utf8: *const std::ffi::c_char = objc2::msg_send![s, UTF8String];
            if utf8.is_null() { "nil".into() } else { std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned() }
        }
    };
    unsafe {
        if ns_window.is_null() { return "no-window".into(); }
        let view: *mut AnyObject = objc2::msg_send![ns_window, contentView];
        if view.is_null() { return "no-view".into(); }
        let focused: *mut AnyObject = objc2::msg_send![view, accessibilityFocusedUIElement];
        if focused.is_null() { return "focus=nil".into(); }
        let role: *mut AnyObject = objc2::msg_send![focused, accessibilityRole];
        let mut out = format!("role={}", text(role));
        let allowed = |sel: objc2::runtime::Sel| -> bool {
            let ok: bool = objc2::msg_send![focused, respondsToSelector: objc2::sel!(isAccessibilitySelectorAllowed:)];
            if !ok { return false; }
            objc2::msg_send![focused, isAccessibilitySelectorAllowed: sel]
        };
        if allowed(objc2::sel!(accessibilityValue)) {
            let value: *mut AnyObject = objc2::msg_send![focused, accessibilityValue];
            let v = text(value);
            out.push_str(&format!(" value_chars={}", if v == "nil" || v == "?" { 0 } else { v.chars().count() }));
        }
        if allowed(objc2::sel!(accessibilitySelectedTextRange)) {
            let r: Range = objc2::msg_send![focused, accessibilitySelectedTextRange];
            out.push_str(&format!(" selection={}+{}", r.location, r.length));
        } else {
            out.push_str(" selection=none");
        }
        out
    }
}

#[cfg(not(target_os = "macos"))]
pub fn a11y_focus(_ns_window: *mut std::ffi::c_void) -> String { String::new() }

/// Whether a focus report names a text field a dictation app can type into:
/// the focused element has a text role. (A selection range is reported
/// separately: gpui-kit's input does not expose one yet, see the devlog.)
pub fn is_text_target(report: &str) -> bool {
    report.starts_with("role=AXTextArea") || report.starts_with("role=AXTextField")
}

#[cfg(test)]
mod a11y_tests {
    use super::is_text_target;

    #[test]
    fn a_text_target_is_a_focused_text_role() {
        assert!(is_text_target("role=AXTextArea value_chars=0 selection=0+0"));
        assert!(is_text_target("role=AXTextArea value_chars=0 selection=none"), "what the fixed panel reports");
        assert!(!is_text_target("role=AXWindow selection=none"));
        assert!(!is_text_target("focus=nil"), "the bug: no focused element at all");
    }
}

/// The roles of the window's accessibility tree, depth first, for the
/// probe: `AXGroup(AXTextArea*,AXButton)`, a `*` on a focused node.
#[cfg(target_os = "macos")]
pub fn a11y_tree(ns_window: *mut objc2::runtime::AnyObject) -> String {
    use objc2::runtime::AnyObject;
    unsafe fn name(o: *mut AnyObject) -> String {
        let role: *mut AnyObject = objc2::msg_send![o, accessibilityRole];
        if role.is_null() { return "?".into(); }
        let utf8: *const std::ffi::c_char = objc2::msg_send![role, UTF8String];
        let mut s = std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned();
        let focused: bool = objc2::msg_send![o, isAccessibilityFocused];
        if focused { s.push('*'); }
        s
    }
    unsafe fn walk(o: *mut AnyObject, depth: usize, out: &mut String) {
        out.push_str(&name(o));
        if depth == 0 { return; }
        let kids: *mut AnyObject = objc2::msg_send![o, accessibilityChildren];
        if kids.is_null() { return; }
        let n: usize = objc2::msg_send![kids, count];
        if n == 0 { return; }
        out.push('(');
        for i in 0..n.min(40) {
            if i > 0 { out.push(','); }
            let k: *mut AnyObject = objc2::msg_send![kids, objectAtIndex: i];
            walk(k, depth - 1, out);
        }
        out.push(')');
    }
    unsafe {
        if ns_window.is_null() { return "no-window".into(); }
        let view: *mut AnyObject = objc2::msg_send![ns_window, contentView];
        let mut out = String::new();
        walk(view, 8, &mut out);
        out
    }
}
