//! The full Memex window: the Memex web editor in a standard, resizable
//! Mac window, opened from the Quick launcher.
//!
//! The panel is a doorway. When a thought needs the whole editor,
//! `⌘⏎`, the "Open Full Memex" button or the `memex [page]` command opens
//! this window, or brings it forward if it is already open. The window is
//! a native `NSWindow` whose content view is a `WKWebView`; both come from
//! the system frameworks through the `objc2` messaging Quick already uses,
//! and the same window also runs without the capture panel.
//!
//! - The window keeps its web view across close and reopen. Closing it
//!   hides it; the next open shows the same session, scrolled where it was.
//! - It opens at 1280×840 the first time, then where the user last left it
//!   (AppKit frame autosave).
//! - It paints the theme ground before the first web frame, so it never
//!   flashes white on a dark Mac or black on a light one.
//! - While it is open Quick is a regular app: it has a Dock icon, Cmd-Tab
//!   reaches it and the menu bar carries Edit (copy and paste reach the web
//!   view through the responder chain). When it closes Quick goes back to
//!   a menu-bar-less accessory.

pub mod agents_sock;
pub mod host_bridge;
pub mod llm;
pub mod notify;
pub mod quick_panel;
pub mod static_server;
pub mod url;
pub mod window_mgmt;

/// AppKit `NSWindowStyleMaskFullSizeContentView` bit (`1 << 15`).
pub const NS_WINDOW_STYLE_FULL_SIZE_CONTENT_VIEW: usize = 1 << 15;
/// Main Memex window mask: titled | closable | miniaturizable | resizable | fullSizeContentView.
pub const MAIN_WINDOW_STYLE: usize = 1 | 2 | 4 | 8 | NS_WINDOW_STYLE_FULL_SIZE_CONTENT_VIEW;
/// Floating Quick / Daily Note panel mask: titled | closable | resizable | utilityWindow | fullSizeContentView.
/// Deliberately omits nonactivatingPanel so dictation apps find the focused text field.
pub const QUICK_PANEL_STYLE: usize = 1 | 2 | 8 | (1 << 4) | NS_WINDOW_STYLE_FULL_SIZE_CONTENT_VIEW;
/// AppKit `NSWindowTitleHidden` enum value (`1`).
pub const NS_WINDOW_TITLE_HIDDEN: isize = 1;

/// AppKit `NSEventModifierFlagShift` (`1 << 17`).
pub const NS_EVENT_MODIFIER_SHIFT: usize = 1 << 17;
/// AppKit `NSEventModifierFlagControl` (`1 << 18`).
pub const NS_EVENT_MODIFIER_CONTROL: usize = 1 << 18;
/// AppKit `NSEventModifierFlagOption` (`1 << 19`).
pub const NS_EVENT_MODIFIER_OPTION: usize = 1 << 19;
/// AppKit `NSEventModifierFlagCommand` (`1 << 20`).
pub const NS_EVENT_MODIFIER_COMMAND: usize = 1 << 20;
/// Device-independent modifier flags mask (`Shift | Control | Option | Command`).
pub const NS_EVENT_MODIFIER_MASK: usize = NS_EVENT_MODIFIER_SHIFT
    | NS_EVENT_MODIFIER_CONTROL
    | NS_EVENT_MODIFIER_OPTION
    | NS_EVENT_MODIFIER_COMMAND;

/// Map standard macOS Command editing shortcuts (`Cmd+A/C/V/X/Z`, `Cmd+Shift+Z`)
/// to their AppKit responder-chain selector names so floating Accessory-mode
/// `NSPanel`s and `NSWindow`s always forward them to the key `WKWebView`.
pub fn edit_selector_for_key_equivalent(
    chars: &str,
    modifier_flags: usize,
) -> Option<&'static str> {
    let mods = modifier_flags & NS_EVENT_MODIFIER_MASK;
    if mods == NS_EVENT_MODIFIER_COMMAND {
        match chars.to_ascii_lowercase().as_str() {
            "a" => Some("selectAll:"),
            "c" => Some("copy:"),
            "v" => Some("paste:"),
            "x" => Some("cut:"),
            "z" => Some("undo:"),
            _ => None,
        }
    } else if mods == (NS_EVENT_MODIFIER_COMMAND | NS_EVENT_MODIFIER_SHIFT) {
        match chars.to_ascii_lowercase().as_str() {
            "z" => Some("redo:"),
            _ => None,
        }
    } else {
        None
    }
}

/// Memex dark-plum canvas ground (`--bg: #170712` in `host/web/src/app/styles/theme.css`).
pub const DARK_GROUND: (f64, f64, f64) = (23.0 / 255.0, 7.0 / 255.0, 18.0 / 255.0);
/// Memex light canvas ground (`--bg: #e3e5ea` in `host/web/src/app/styles/theme.css`).
pub const LIGHT_GROUND: (f64, f64, f64) = (227.0 / 255.0, 229.0 / 255.0, 234.0 / 255.0);

/// Return the native window background RGB tuple matching Memex's dark or light theme.
pub fn ground_for_dark_mode(is_dark: bool) -> (f64, f64, f64) {
    if is_dark {
        DARK_GROUND
    } else {
        LIGHT_GROUND
    }
}

/// Small document-start script that informs Memex web CSS of the macOS
/// transparent-titlebar traffic-light inset so the top-left `V` mark never overlaps.
/// Uses `DOMContentLoaded` + `MutationObserver` fallback because document-start
/// user scripts run before `document.documentElement` exists.
pub fn window_inset_user_script(kind: &str, left_px: u32) -> String {
    let mut script = format!(
        "(function(){{function a(){{var r=document.documentElement;if(!r)return false;r.dataset.memexMacWindow={kind:?};r.style.setProperty('--memex-mac-titlebar-left','{left_px}px');return true;}}if(!a()){{document.addEventListener('DOMContentLoaded',a,{{once:true}});var m=new MutationObserver(function(){{if(a())m.disconnect();}});m.observe(document,{{childList:true}});}}}})();"
    );
    if let Ok(home) = std::env::var("HOME") {
        let tok_path = std::path::PathBuf::from(home)
            .join(".memex")
            .join("ext-adapter.token");
        if let Ok(raw) = std::fs::read_to_string(&tok_path) {
            let tok = raw.trim();
            if tok.len() >= 16
                && tok
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                script.push_str(&format!(
                    "window.__memexExtAdapterUrl=\"http://127.0.0.1:8793\";window.__memexExtAdapterToken={tok:?};"
                ));
            }
        }
    }
    script
}
#[cfg(target_os = "macos")]
mod project;
#[cfg(target_os = "macos")]
pub use mac::select;
/// Which web app the window loads. The order is: an explicit
/// `NINA_QUICK_MEMEX_URL`, then Quick's own web base (`--web`,
/// `NINA_QUICK_WEB`, or the local dev server when the hub is local). When
/// that base is the implicit local default and the local server does not
/// answer, the window falls back to the hosted editor
/// (`NINA_QUICK_MEMEX_FALLBACK`, default [`HOSTED`]) instead of a blank
/// error page.
pub const HOSTED: &str = "https://app.vannevar.tech/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The base URL to try first.
    pub base: String,
    /// The base to use when `base` is a loopback server that is down.
    /// `None` when the user named the base and wants exactly that one.
    pub fallback: Option<String>,
}

/// Decide the window's source from the environment and Quick's web base.
/// `explicit_web` is true when `--web` or `NINA_QUICK_WEB` named the base.
pub fn source(web_base: &str, explicit_web: bool, env: impl Fn(&str) -> Option<String>) -> Source {
    if let Some(url) = env("NINA_QUICK_MEMEX_URL").filter(|u| !u.trim().is_empty()) {
        return Source {
            base: url.trim().to_string(),
            fallback: None,
        };
    }
    let fallback = (!explicit_web).then(|| {
        env("NINA_QUICK_MEMEX_FALLBACK")
            .filter(|u| !u.trim().is_empty())
            .map(|u| u.trim().to_string())
            .unwrap_or_else(|| HOSTED.to_string())
    });
    Source {
        base: web_base.to_string(),
        fallback,
    }
}

/// The URL for `page` under `base`, or `base` itself for the editor's own
/// start page. A full URL passes through unchanged.
pub fn url_for(base: &str, page: Option<&str>) -> String {
    match page.map(str::trim).filter(|p| !p.is_empty()) {
        None => base.to_string(),
        Some(p) if p.starts_with("http://") || p.starts_with("https://") => p.to_string(),
        Some(p) => {
            let (page, _) = crate::url::split_summon_target(p);
            crate::url::page_url(base, &page)
        }
    }
}

/// The window title for a page, so Mission Control and the Window menu
/// say which page the window shows.
pub fn title_for(page: Option<&str>) -> String {
    match page.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) if !p.contains("://") => format!("Memex — {p}"),
        _ => "Memex".to_string(),
    }
}

/// What a request to show the window did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The window did not exist and was made.
    Opened,
    /// The window existed, hidden or behind; it is in front again.
    Raised,
    /// The window existed and was told to go to a new page.
    Navigated,
}

thread_local! {
    // The base the open window loaded: later page opens stay on it, so a
    // window that fell back to the hosted editor does not jump to a
    // loopback server mid-session.
    static CHOSEN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The base the window was opened on, once it has been opened.
pub fn chosen_base() -> Option<String> {
    CHOSEN.with(|c| c.borrow().clone())
}

pub fn choose_base(base: &str) {
    CHOSEN.with(|c| *c.borrow_mut() = Some(base.to_string()));
}

#[cfg(target_os = "macos")]
pub use mac::{
    accessibility_trusted, hide_daily, hide_quick, hide_slot, is_slot_visible, navigate_slot,
    register_hotkeys, set_slot_pinned, settle_activation, show, start_agent, summon_daily,
    summon_quick, summon_slot, system_ground,
};

#[cfg(not(target_os = "macos"))]
pub fn show(
    _url: &str,
    _navigate: bool,
    _title: &str,
    _ground: (f64, f64, f64),
) -> Result<Shown, String> {
    Err("the full Memex window needs macOS WebKit; use `fullscreen` to open the browser".into())
}
#[cfg(not(target_os = "macos"))]
pub fn settle_activation() {}
#[cfg(not(target_os = "macos"))]
pub fn summon_quick(
    _url: &str,
    _home: &host_bridge::WindowHome,
    _ground: (f64, f64, f64),
) -> Result<host_bridge::WindowBounds, String> {
    Err("the Memex quick panel needs macOS AppKit".into())
}
#[cfg(not(target_os = "macos"))]
pub fn summon_slot(
    _slot_id: &str,
    _url: &str,
    _title: &str,
    _autosave_name: &str,
    _home: &host_bridge::WindowHome,
    _ground: (f64, f64, f64),
) -> Result<host_bridge::WindowBounds, String> {
    Err("floating Memex panels need macOS AppKit".into())
}
#[cfg(not(target_os = "macos"))]
pub fn hide_quick() {}
#[cfg(not(target_os = "macos"))]
pub fn hide_daily() {}
#[cfg(not(target_os = "macos"))]
pub fn summon_daily(
    _url: &str,
    _home: &host_bridge::WindowHome,
    _pinned: bool,
    _ground: (f64, f64, f64),
) -> Result<host_bridge::WindowBounds, String> {
    Err("the Floating Daily Note panel needs macOS AppKit".into())
}
#[cfg(not(target_os = "macos"))]
pub fn set_slot_pinned(_slot_id: &str, _pinned: bool) {}
#[cfg(not(target_os = "macos"))]
pub fn hide_slot(_slot_id: &str) {}
#[cfg(not(target_os = "macos"))]
pub fn is_slot_visible(_slot_id: &str) -> bool {
    false
}
#[cfg(not(target_os = "macos"))]
pub fn navigate_slot(_slot_id: &str, _url: &str) -> Result<(), String> {
    Ok(())
}
#[cfg(not(target_os = "macos"))]
pub fn accessibility_trusted() -> bool {
    false
}
#[cfg(not(target_os = "macos"))]
pub fn start_agent(_url: &str) {}
#[cfg(not(target_os = "macos"))]
pub fn system_ground() -> (f64, f64, f64) {
    DARK_GROUND
}

#[cfg(target_os = "macos")]
mod mac {
    mod bridge;
    pub(crate) mod hotkeys;
    mod panel;
    pub use bridge::select;
    pub use hotkeys::{accessibility_trusted, register_default_hotkeys as register_hotkeys};
    pub use panel::{
        hide_daily, hide_quick, hide_slot, is_slot_visible, navigate_slot, set_slot_pinned,
        summon_daily, summon_quick, summon_slot,
    };
    use std::cell::RefCell;
    use std::ffi::CString;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    static AGENT_MODE: AtomicBool = AtomicBool::new(false);
    static AGENT_URL: OnceLock<String> = OnceLock::new();

    pub(super) fn is_agent_mode() -> bool {
        AGENT_MODE.load(Ordering::Acquire)
    }

    pub(super) fn agent_base_url() -> String {
        AGENT_URL
            .get()
            .cloned()
            .unwrap_or_else(|| crate::HOSTED.to_string())
    }

    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
    use objc2::{class, msg_send, sel, Encode, Encoding};

    use super::Shown;

    // The standalone window links AppKit without loading GPUI.
    #[link(name = "AppKit", kind = "framework")]
    #[link(name = "WebKit", kind = "framework")]
    unsafe extern "C" {}

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        w: f64,
        h: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        origin: Point,
        size: Size,
    }

    unsafe impl Encode for Point {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl Encode for Size {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    unsafe impl Encode for Rect {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
    }

    const DEFAULT: Size = Size {
        w: 1280.0,
        h: 840.0,
    };
    const MIN: Size = Size { w: 720.0, h: 480.0 };
    const AUTOSAVE: &str = "MemexFullWindow";

    // NSWindowStyleMask: titled | closable | miniaturizable | resizable | fullSizeContentView.
    const STYLE: usize = crate::MAIN_WINDOW_STYLE;
    // NSBackingStoreBuffered.
    const BUFFERED: usize = 2;
    // NSViewWidthSizable | NSViewHeightSizable.
    const FILL: usize = 2 | 16;
    // NSApplicationActivationPolicyRegular / Accessory.
    const REGULAR: isize = 0;
    const ACCESSORY: isize = 1;

    /// Query macOS effective appearance so native window backgrounds match
    /// Memex's dark-plum (`#170712`) or light (`#e3e5ea`) canvas on first frame.
    pub fn system_ground() -> (f64, f64, f64) {
        unsafe {
            let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
            let style: *mut AnyObject =
                msg_send![defaults, stringForKey: ns_string("AppleInterfaceStyle")];
            if !style.is_null() {
                let bytes: *const std::ffi::c_char = msg_send![style, UTF8String];
                if !bytes.is_null() {
                    let s = std::ffi::CStr::from_ptr(bytes).to_string_lossy();
                    if s.eq_ignore_ascii_case("dark") {
                        return crate::DARK_GROUND;
                    }
                }
            }
            let application = app();
            if responds(application, sel!(effectiveAppearance)) {
                let appearance: *mut AnyObject = msg_send![application, effectiveAppearance];
                if !appearance.is_null() {
                    let name: *mut AnyObject = msg_send![appearance, name];
                    if !name.is_null() {
                        let bytes: *const std::ffi::c_char = msg_send![name, UTF8String];
                        if !bytes.is_null() {
                            let s = std::ffi::CStr::from_ptr(bytes).to_string_lossy();
                            return crate::ground_for_dark_mode(s.contains("Dark"));
                        }
                    }
                }
            }
            crate::DARK_GROUND
        }
    }

    pub(super) unsafe fn apply_transparent_titlebar(window: *mut AnyObject) {
        unsafe {
            let _: () = msg_send![window, setTitlebarAppearsTransparent: true];
            let _: () = msg_send![window, setTitleVisibility: crate::NS_WINDOW_TITLE_HIDDEN];
            let _: () = msg_send![window, setMovableByWindowBackground: true];
        }
    }

    pub(super) unsafe fn inject_window_inset_script(
        config: *mut AnyObject,
        kind: &str,
        left_px: u32,
    ) {
        unsafe {
            let controller: *mut AnyObject = msg_send![config, userContentController];
            if controller.is_null() {
                return;
            }
            let source = crate::window_inset_user_script(kind, left_px);
            let script: *mut AnyObject = msg_send![class!(WKUserScript), alloc];
            // WKUserScriptInjectionTimeAtDocumentStart = 0
            let script: *mut AnyObject = msg_send![script,
                initWithSource: ns_string(&source),
                injectionTime: 0isize,
                forMainFrameOnly: true];
            if !script.is_null() {
                let _: () = msg_send![controller, addUserScript: script];
            }
        }
    }

    struct Memex {
        window: *mut AnyObject,
        web: *mut AnyObject,
        // The web view holds its navigation delegate weakly; this keeps it.
        _delegate: *mut AnyObject,
    }

    // ── WebCrypto master key, without the keychain ───────────────────────
    //
    // When the page stores a CryptoKey (IndexedDB structured clone), WebKit
    // wraps it with a per-app master key. With no delegate answer WebKit
    // keeps that key in the login keychain as
    // `com.apple.WebKit.WebCrypto.master+literate-quick`. For a bare,
    // unsigned binary that means system dialogs: "Keychain Not Found" when
    // `$HOME` has no keychain, and an access prompt after every rebuild or
    // update changes the binary. Quick answers WebKit's navigation-delegate
    // request itself, so WebKit never touches the keychain.

    /// WebKit wraps with AES key wrap; its own master keys are 16 bytes.
    const MASTER_KEY_BYTES: usize = 16;
    const MASTER_KEY_FILE: &str = "memex-webcrypto.key";

    static MASTER_KEY: std::sync::OnceLock<Option<[u8; MASTER_KEY_BYTES]>> =
        std::sync::OnceLock::new();
    static EPHEMERAL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

    /// An evidence run, or a `$HOME` that is not the account's real home,
    /// keeps nothing: a non-persistent web data store and a master key that
    /// lives only in memory.
    fn ephemeral() -> bool {
        *EPHEMERAL.get_or_init(|| std::env::var_os("NINA_QUICK_SHOW").is_some() || !home_is_real())
    }

    fn home_is_real() -> bool {
        let Some(home) = std::env::var_os("HOME") else {
            return false;
        };
        unsafe {
            let pw = libc::getpwuid(libc::getuid());
            if pw.is_null() || (*pw).pw_dir.is_null() {
                return false;
            }
            let dir = std::ffi::CStr::from_ptr((*pw).pw_dir);
            std::path::Path::new(&home)
                == std::path::Path::new(std::ffi::OsStr::from_encoded_bytes_unchecked(
                    dir.to_bytes(),
                ))
        }
    }

    fn random_key() -> [u8; MASTER_KEY_BYTES] {
        let mut key = [0u8; MASTER_KEY_BYTES];
        unsafe { libc::arc4random_buf(key.as_mut_ptr().cast(), key.len()) };
        key
    }

    /// The key from `~/.nina/memex-webcrypto.key` (owner-only), made on
    /// first use. The same key across runs keeps stored CryptoKeys readable.
    fn persistent_key() -> Result<[u8; MASTER_KEY_BYTES], String> {
        let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
        key_in(&std::path::Path::new(&home).join(".nina"))
    }

    pub(super) fn key_in(dir: &std::path::Path) -> Result<[u8; MASTER_KEY_BYTES], String> {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let path = dir.join(MASTER_KEY_FILE);
        if let Ok(bytes) = std::fs::read(&path) {
            return bytes.as_slice().try_into().map_err(|_| {
                format!(
                    "{} is not a {MASTER_KEY_BYTES}-byte key; move it aside",
                    path.display()
                )
            });
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let key = random_key();
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("create {}: {e}", path.display()))?;
        file.write_all(&key)
            .map_err(|e| format!("write {}: {e}", path.display()))?;
        Ok(key)
    }

    fn master_key() -> Option<[u8; MASTER_KEY_BYTES]> {
        *MASTER_KEY.get_or_init(|| {
            if ephemeral() {
                return Some(random_key());
            }
            match persistent_key() {
                Ok(key) => Some(key),
                Err(e) => {
                    // No key means the page cannot store a CryptoKey; that
                    // beats a keychain dialog on the owner's screen.
                    eprintln!("nina-quick: Memex WebCrypto key: {e}");
                    None
                }
            }
        })
    }

    unsafe fn master_key_data() -> *mut AnyObject {
        let Some(key) = master_key() else {
            return std::ptr::null_mut();
        };
        unsafe {
            msg_send![class!(NSData), dataWithBytes: key.as_ptr().cast::<std::ffi::c_void>(), length: key.len()]
        }
    }

    /// `- (NSData *)_webCryptoMasterKeyForWebView:(WKWebView *)webView`
    extern "C-unwind" fn master_key_sync(
        _this: &AnyObject,
        _sel: Sel,
        _web: *mut AnyObject,
    ) -> *mut AnyObject {
        unsafe { master_key_data() }
    }

    /// The block ABI's fixed header: enough to call `void (^)(NSData *)`.
    #[repr(C)]
    struct BlockHeader {
        isa: *const std::ffi::c_void,
        flags: i32,
        reserved: i32,
        invoke: unsafe extern "C" fn(*mut BlockHeader, *mut AnyObject),
    }

    /// `- (void)_webCryptoMasterKeyForWebView:(WKWebView *)webView
    ///        completionHandler:(void (^)(NSData *))completionHandler`
    extern "C-unwind" fn master_key_async(
        _this: &AnyObject,
        _sel: Sel,
        _web: *mut AnyObject,
        done: *mut std::ffi::c_void,
    ) {
        if done.is_null() {
            return;
        }
        unsafe {
            let block = done.cast::<BlockHeader>();
            ((*block).invoke)(block, master_key_data());
        }
    }

    extern "C-unwind" fn standalone_closed(_: &AnyObject, _: Sel, _: *mut AnyObject) {
        if is_agent_mode() {
            settle_activation();
            return;
        }
        unsafe {
            let _: () = msg_send![app(), terminate: std::ptr::null_mut::<AnyObject>()];
        }
    }

    extern "C-unwind" fn reopen_app(
        _: &AnyObject,
        _: Sel,
        _: *mut AnyObject,
        has_visible: objc2::runtime::Bool,
    ) -> objc2::runtime::Bool {
        if !has_visible.as_bool() {
            let url = agent_base_url();
            let _ = show(&url, false, "Memex", system_ground());
        }
        objc2::runtime::Bool::new(true)
    }

    fn delegate_class() -> &'static AnyClass {
        static CLASS: std::sync::OnceLock<&'static AnyClass> = std::sync::OnceLock::new();
        CLASS.get_or_init(|| {
            let name = c"NinaQuickMemexNavigationDelegate";
            if let Some(existing) = AnyClass::get(name) {
                return existing;
            }
            let mut builder = ClassBuilder::new(name, class!(NSObject))
                .expect("register the Memex navigation delegate");
            unsafe {
                bridge::methods(&mut builder);
                builder.add_method(
                    sel!(windowWillClose:),
                    standalone_closed as extern "C-unwind" fn(_, _, _),
                );
                builder.add_method(
                    sel!(applicationShouldHandleReopen:hasVisibleWindows:),
                    reopen_app as extern "C-unwind" fn(_, _, _, _) -> _,
                );
                builder.add_method(
                    sel!(_webCryptoMasterKeyForWebView:),
                    master_key_sync as extern "C-unwind" fn(_, _, _) -> _,
                );
                builder.add_method(
                    sel!(_webCryptoMasterKeyForWebView:completionHandler:),
                    master_key_async as extern "C-unwind" fn(_, _, _, _),
                );
            }
            builder.register()
        })
    }

    thread_local! {
        // AppKit objects belong to the main thread, which is GPUI's UI
        // thread on the Mac; every entry point runs there.
        static MEMEX: RefCell<Option<Memex>> = const { RefCell::new(None) };
        static AGENT_DELEGATE: RefCell<Option<*mut AnyObject>> = const { RefCell::new(None) };
    }

    pub(super) unsafe fn dispatch_edit_key_equivalent(
        window: &AnyObject,
        event: *mut AnyObject,
    ) -> bool {
        if event.is_null() {
            return false;
        }
        unsafe {
            // NSEventTypeKeyDown = 10
            let ev_type: usize = msg_send![event, type];
            if ev_type != 10 {
                return false;
            }
            let flags: usize = msg_send![event, modifierFlags];
            let chars_ns: *mut AnyObject = msg_send![event, charactersIgnoringModifiers];
            if chars_ns.is_null() {
                return false;
            }
            let bytes: *const std::ffi::c_char = msg_send![chars_ns, UTF8String];
            if bytes.is_null() {
                return false;
            }
            let chars = std::ffi::CStr::from_ptr(bytes).to_string_lossy();
            let Some(sel_name) = crate::edit_selector_for_key_equivalent(&chars, flags) else {
                return false;
            };
            let action = match sel_name {
                "selectAll:" => sel!(selectAll:),
                "copy:" => sel!(copy:),
                "paste:" => sel!(paste:),
                "cut:" => sel!(cut:),
                "undo:" => sel!(undo:),
                "redo:" => sel!(redo:),
                _ => return false,
            };
            let application = app();
            let handled: bool = msg_send![
                application,
                sendAction: action,
                to: std::ptr::null_mut::<AnyObject>(),
                from: window
            ];
            if handled {
                return true;
            }
            let responder: *mut AnyObject = msg_send![window, firstResponder];
            if !responder.is_null() && responds(responder, action) {
                let direct: bool = msg_send![
                    application,
                    sendAction: action,
                    to: responder,
                    from: window
                ];
                return direct;
            }
            false
        }
    }

    extern "C-unwind" fn editable_window_perform_key_equivalent(
        this: &AnyObject,
        _sel: Sel,
        event: *mut AnyObject,
    ) -> objc2::runtime::Bool {
        unsafe {
            if dispatch_edit_key_equivalent(this, event) {
                return objc2::runtime::Bool::YES;
            }
            msg_send![super(this, class!(NSWindow)), performKeyEquivalent: event]
        }
    }

    fn editable_window_class() -> &'static AnyClass {
        static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
        CLASS.get_or_init(|| {
            let name = c"MemexEditableWindow";
            if let Some(existing) = AnyClass::get(name) {
                return existing;
            }
            let mut builder = ClassBuilder::new(name, class!(NSWindow))
                .expect("register MemexEditableWindow subclass");
            unsafe {
                builder.add_method(
                    sel!(performKeyEquivalent:),
                    editable_window_perform_key_equivalent as extern "C-unwind" fn(_, _, _) -> _,
                );
            }
            builder.register()
        })
    }

    /// Boot the unified thin `Memex.app` LaunchAgent in Accessory mode:
    /// attaches to `~/.memex/agents.sock`, registers `Option+Space` (Memex Quick)
    /// and `Option+N` (Floating Daily Note) global hotkeys, installs the Cocoa
    /// Edit menu so `Cmd+A/C/V/X/Z` work in floating panels before any main
    /// window opens, and keeps the process alive when windows close.
    pub fn start_agent(url: &str) {
        AGENT_MODE.store(true, Ordering::Release);
        let _ = AGENT_URL.set(url.to_string());
        crate::choose_base(url);
        unsafe {
            let application = app();
            let _: bool = msg_send![application, setActivationPolicy: ACCESSORY];
            let delegate: *mut AnyObject = msg_send![delegate_class(), new];
            let _: () = msg_send![application, setDelegate: delegate];
            install_menu(delegate);
            AGENT_DELEGATE.with(|slot| *slot.borrow_mut() = Some(delegate));
        }
        let attach = bridge::ensure_agents_attached();
        eprintln!(
            "memex-mac: started unified agent (url={}, agents_attached={}, socket={})",
            url,
            attach.attached,
            attach.socket_path.display()
        );
        let _ = hotkeys::register_default_hotkeys(url);
    }

    unsafe fn ns_string(s: &str) -> *mut AnyObject {
        let c = CString::new(s.replace('\0', "")).unwrap_or_default();
        unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
    }

    unsafe fn ns_bool(v: bool) -> *mut AnyObject {
        unsafe { msg_send![class!(NSNumber), numberWithBool: v] }
    }

    unsafe fn responds(obj: *mut AnyObject, sel: objc2::runtime::Sel) -> bool {
        unsafe { msg_send![obj, respondsToSelector: sel] }
    }

    unsafe fn app() -> *mut AnyObject {
        unsafe { msg_send![class!(NSApplication), sharedApplication] }
    }

    unsafe fn load(web: *mut AnyObject, url: &str) -> Result<(), String> {
        unsafe {
            let ns_url: *mut AnyObject = msg_send![class!(NSURL), URLWithString: ns_string(url)];
            if ns_url.is_null() {
                return Err(format!("not a URL: {url}"));
            }
            let request: *mut AnyObject = msg_send![class!(NSURLRequest), requestWithURL: ns_url];
            let _: *mut AnyObject = msg_send![web, loadRequest: request];
        }
        Ok(())
    }

    unsafe fn make(url: &str, title: &str, ground: (f64, f64, f64)) -> Result<Memex, String> {
        unsafe {
            let frame = Rect {
                origin: Point { x: 0.0, y: 0.0 },
                size: DEFAULT,
            };
            let window: *mut AnyObject = msg_send![editable_window_class(), alloc];
            let window: *mut AnyObject = msg_send![window,
                initWithContentRect: frame,
                styleMask: STYLE,
                backing: BUFFERED,
                defer: false];
            if window.is_null() {
                return Err("AppKit refused to make the Memex window".into());
            }
            // Quick keeps the one window for the life of the process, so a
            // close hides it and the next open shows the same session.
            let _: () = msg_send![window, setReleasedWhenClosed: false];
            let _: () = msg_send![window, setTitle: ns_string(title)];
            let _: () = msg_send![window, setContentMinSize: MIN];
            apply_transparent_titlebar(window);
            let (r, g, b) = ground;
            let ground: *mut AnyObject = msg_send![class!(NSColor),
                colorWithSRGBRed: r, green: g, blue: b, alpha: 1.0f64];
            let _: () = msg_send![window, setBackgroundColor: ground];
            let _: () = msg_send![window, center];
            // The first open centers 1280×840; later opens restore the
            // frame the user left.
            let _: bool = msg_send![window, setFrameAutosaveName: ns_string(AUTOSAVE)];

            let config: *mut AnyObject = msg_send![class!(WKWebViewConfiguration), new];
            inject_window_inset_script(config, "main", 78);
            let delegate: *mut AnyObject = msg_send![delegate_class(), new];
            if let Some(base) = super::chosen_base() {
                if is_agent_mode() {
                    let _: () = msg_send![window, setDelegate: delegate];
                }
                bridge::attach(config, delegate, &base);
            } else {
                // Quick keeps a hidden window. The standalone app has no
                // panel from which to summon it again.
                let _: () = msg_send![window, setDelegate: delegate];
                let _: () = msg_send![app(), setDelegate: delegate];
                bridge::attach(config, delegate, url);
            }
            if ephemeral() {
                let store: *mut AnyObject =
                    msg_send![class!(WKWebsiteDataStore), nonPersistentDataStore];
                let _: () = msg_send![config, setWebsiteDataStore: store];
            }
            let prefs: *mut AnyObject = msg_send![config, preferences];
            // Right-click → Inspect Element, as in Safari's develop menu.
            let _: () = msg_send![prefs, setValue: ns_bool(true), forKey: ns_string("developerExtrasEnabled")];
            let web: *mut AnyObject = msg_send![class!(WKWebView), alloc];
            let web: *mut AnyObject = msg_send![web, initWithFrame: frame, configuration: config];
            if web.is_null() {
                return Err("WebKit refused to make the Memex web view".into());
            }
            let _: () = msg_send![web, setAutoresizingMask: FILL];
            // Let the window ground show until the page paints its own, so
            // the load never flashes the wrong color.
            let _: () =
                msg_send![web, setValue: ns_bool(false), forKey: ns_string("drawsBackground")];
            if responds(web, sel!(setUnderPageBackgroundColor:)) {
                let _: () = msg_send![web, setUnderPageBackgroundColor: ground];
            }
            // macOS 13.3+ hides a web view from Safari's inspector unless
            // it opts in.
            if responds(web, sel!(setInspectable:)) {
                let _: () = msg_send![web, setInspectable: true];
            }
            if responds(web, sel!(setAllowsBackForwardNavigationGestures:)) {
                let _: () = msg_send![web, setAllowsBackForwardNavigationGestures: true];
            }
            // Set before the first load: the page may store a CryptoKey as
            // soon as it boots.
            let _: () = msg_send![web, setNavigationDelegate: delegate];
            let _: () = msg_send![window, setContentView: web];
            bridge::bind_web(web);
            load(web, url)?;
            Ok(Memex {
                window,
                web,
                _delegate: delegate,
            })
        }
    }

    unsafe fn front(window: *mut AnyObject) {
        unsafe {
            let app = app();
            let _: bool = msg_send![app, setActivationPolicy: REGULAR];
            let mini: bool = msg_send![window, isMiniaturized];
            if mini {
                let _: () = msg_send![window, deminiaturize: std::ptr::null_mut::<AnyObject>()];
            }
            let _: () = msg_send![window, makeKeyAndOrderFront: std::ptr::null_mut::<AnyObject>()];
            let _: () = msg_send![app, activateIgnoringOtherApps: true];
        }
    }

    /// Open the window at `url`, or bring it forward. An existing window
    /// goes to `url` only when `navigate` is set, so a bare "Open Full
    /// Memex" keeps whatever the user was doing there.
    pub fn show(
        url: &str,
        navigate: bool,
        title: &str,
        ground: (f64, f64, f64),
    ) -> Result<Shown, String> {
        MEMEX.with(|slot| {
            let mut slot = slot.borrow_mut();
            if let Some(m) = slot.as_ref() {
                unsafe {
                    if navigate {
                        load(m.web, url)?;
                        let _: () = msg_send![m.window, setTitle: ns_string(title)];
                    }
                    front(m.window);
                }
                return Ok(if navigate {
                    Shown::Navigated
                } else {
                    Shown::Raised
                });
            }
            let m = unsafe { make(url, title, ground)? };
            unsafe {
                install_menu(m._delegate);
                front(m.window);
            }
            *slot = Some(m);
            Ok(Shown::Opened)
        })
    }

    /// Hide the main Memex window without dropping its WebKit session.
    pub(super) fn hide_main_window() {
        MEMEX.with(|slot| {
            if let Some(m) = slot.borrow().as_ref() {
                unsafe {
                    let _: () = msg_send![m.window, orderOut: std::ptr::null_mut::<AnyObject>()];
                }
            }
        });
    }

    /// Bring an existing main Memex window forward and activate the app.
    pub(super) fn focus_main_window() {
        MEMEX.with(|slot| {
            if let Some(m) = slot.borrow().as_ref() {
                unsafe {
                    front(m.window);
                }
            }
        });
    }

    /// Update the main Memex `NSWindow` frame in AppKit screen points.
    pub(super) fn set_main_window_bounds(bounds: &crate::host_bridge::WindowBounds) {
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
        MEMEX.with(|slot| {
            if let Some(m) = slot.borrow().as_ref() {
                unsafe {
                    let _: () = msg_send![m.window, setFrame: frame, display: true];
                }
            }
        });
    }

    /// Whether the window is on screen (a minimized window counts as open).
    fn is_open() -> bool {
        MEMEX.with(|slot| {
            slot.borrow().as_ref().is_some_and(|m| unsafe {
                let visible: bool = msg_send![m.window, isVisible];
                let mini: bool = msg_send![m.window, isMiniaturized];
                visible || mini
            })
        })
    }

    /// Drop the Dock icon and menu bar once the window has closed. Quick
    /// calls this on a slow timer; it does nothing while the window is open
    /// or was never made.
    pub fn settle_activation() {
        let made = MEMEX.with(|slot| slot.borrow().is_some());
        if !made || is_open() {
            return;
        }
        unsafe {
            let app = app();
            let policy: isize = msg_send![app, activationPolicy];
            if policy != ACCESSORY {
                let _: bool = msg_send![app, setActivationPolicy: ACCESSORY];
            }
        }
    }

    unsafe fn menu_item(
        title: &str,
        action: objc2::runtime::Sel,
        key: &str,
        mods: usize,
    ) -> *mut AnyObject {
        unsafe {
            let item: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
            let item: *mut AnyObject = msg_send![item,
                initWithTitle: ns_string(title),
                action: action,
                keyEquivalent: ns_string(key)];
            if mods != 0 {
                let _: () = msg_send![item, setKeyEquivalentModifierMask: mods];
            }
            item
        }
    }

    unsafe fn separator() -> *mut AnyObject {
        unsafe { msg_send![class!(NSMenuItem), separatorItem] }
    }

    unsafe fn submenu(title: &str, items: &[*mut AnyObject]) -> (*mut AnyObject, *mut AnyObject) {
        unsafe {
            let menu: *mut AnyObject = msg_send![class!(NSMenu), alloc];
            let menu: *mut AnyObject = msg_send![menu, initWithTitle: ns_string(title)];
            for item in items {
                let _: () = msg_send![menu, addItem: *item];
            }
            let holder: *mut AnyObject = msg_send![class!(NSMenuItem), new];
            let _: () = msg_send![holder, setSubmenu: menu];
            (holder, menu)
        }
    }

    /// Editing actions target the responder chain so Copy and Paste reach the web view
    /// when the Memex window is key, while the Quick panel keeps answering
    /// its own keys first through GPUI's key equivalents.
    unsafe fn install_menu(delegate: *mut AnyObject) {
        // NSEventModifierFlags.
        const CMD: usize = 1 << 20;
        const SHIFT: usize = 1 << 17;
        const CTRL: usize = 1 << 18;
        unsafe {
            let (app_item, _) = submenu(
                "Memex",
                &[
                    menu_item("Hide Memex", sel!(hide:), "h", CMD),
                    separator(),
                    menu_item("Close Memex Window", sel!(performClose:), "w", CMD),
                ],
            );
            let (edit_item, _) = submenu(
                "Edit",
                &[
                    menu_item("Undo", sel!(undo:), "z", CMD),
                    menu_item("Redo", sel!(redo:), "z", CMD | SHIFT),
                    separator(),
                    menu_item("Cut", sel!(cut:), "x", CMD),
                    menu_item("Copy", sel!(copy:), "c", CMD),
                    menu_item("Paste", sel!(paste:), "v", CMD),
                    menu_item("Select All", sel!(selectAll:), "a", CMD),
                ],
            );
            let (view_item, _) = submenu(
                "View",
                &[
                    menu_item("Reload Page", sel!(reload:), "r", CMD),
                    menu_item("Back", sel!(goBack:), "[", CMD),
                    menu_item("Forward", sel!(goForward:), "]", CMD),
                    separator(),
                    menu_item(
                        "Enter Full Screen",
                        sel!(toggleFullScreen:),
                        "f",
                        CMD | CTRL,
                    ),
                ],
            );
            let (window_item, window_menu) = submenu(
                "Window",
                &[
                    menu_item("Minimize", sel!(performMiniaturize:), "m", CMD),
                    menu_item("Zoom", sel!(performZoom:), "", 0),
                    separator(),
                    menu_item("Close", sel!(performClose:), "w", CMD),
                ],
            );
            let bar: *mut AnyObject = msg_send![class!(NSMenu), alloc];
            let bar: *mut AnyObject = msg_send![bar, initWithTitle: ns_string("")];
            for item in [
                app_item,
                bridge::file_menu(delegate, CMD | SHIFT),
                edit_item,
                view_item,
                window_item,
            ] {
                let _: () = msg_send![bar, addItem: item];
            }
            let app = app();
            let _: () = msg_send![app, setMainMenu: bar];
            let _: () = msg_send![app, setWindowsMenu: window_menu];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn explicit_memex_url_wins_and_never_falls_back() {
        let s = source(
            "http://localhost:5173/",
            false,
            env(&[("NINA_QUICK_MEMEX_URL", "http://127.0.0.1:5199/")]),
        );
        assert_eq!(
            s,
            Source {
                base: "http://127.0.0.1:5199/".into(),
                fallback: None
            }
        );
    }

    #[test]
    fn implicit_local_base_falls_back_to_the_hosted_editor() {
        let s = source("http://localhost:5173/", false, env(&[]));
        assert_eq!(s.base, "http://localhost:5173/");
        assert_eq!(s.fallback.as_deref(), Some(HOSTED));
        let s = source(
            "http://localhost:5173/",
            false,
            env(&[("NINA_QUICK_MEMEX_FALLBACK", "https://nina.family/")]),
        );
        assert_eq!(s.fallback.as_deref(), Some("https://nina.family/"));
    }

    #[test]
    fn a_named_web_base_is_used_as_is() {
        let s = source("http://localhost:5199/", true, env(&[]));
        assert_eq!(s.fallback, None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn webcrypto_key_file_is_owner_only_and_stable() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!(
            "memex-key-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let first = mac::key_in(&dir).expect("make key");
        let second = mac::key_in(&dir).expect("read key");
        assert_eq!(first, second, "the same key across runs");
        assert_ne!(first, [0u8; 16]);
        let mode = std::fs::metadata(dir.join("memex-webcrypto.key"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::write(dir.join("memex-webcrypto.key"), b"short").unwrap();
        assert!(
            mac::key_in(&dir).is_err(),
            "a damaged key is refused, not replaced"
        );
        _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn carbon_modifier_masks_match_hitoolbox_bits() {
        let quick = quick_panel::HotkeyBinding::quick_default();
        assert_eq!(quick.key_code, quick_panel::KEYCODE_SPACE);
        assert_eq!(mac::hotkeys::carbon_modifiers(&quick), 1 << 11);

        let daily = quick_panel::HotkeyBinding::daily_default();
        assert_eq!(daily.key_code, quick_panel::KEYCODE_N);
        assert_eq!(mac::hotkeys::carbon_modifiers(&daily), 1 << 11);

        let combo = quick_panel::HotkeyBinding::parse("Ctrl+Option+Shift+Cmd+J").unwrap();
        assert_eq!(
            mac::hotkeys::carbon_modifiers(&combo),
            (1 << 8) | (1 << 9) | (1 << 11) | (1 << 12)
        );
    }

    #[test]
    fn page_urls_and_titles() {
        assert_eq!(
            url_for("http://localhost:5173/", None),
            "http://localhost:5173/"
        );
        assert_eq!(
            url_for("http://localhost:5173/", Some("  ")),
            "http://localhost:5173/"
        );
        assert_eq!(
            url_for("http://localhost:5173/", Some("quick-notes#2")),
            "http://localhost:5173/#/quick-notes"
        );
        assert_eq!(
            url_for("http://localhost:5173/", Some("https://x.test/a")),
            "https://x.test/a"
        );
        assert_eq!(title_for(None), "Memex");
        assert_eq!(title_for(Some("home")), "Memex — home");
        assert_eq!(title_for(Some("https://x.test/a")), "Memex");
    }

    #[test]
    fn titlebar_style_flags_and_ground_match_memex_canvas() {
        assert_ne!(
            MAIN_WINDOW_STYLE & NS_WINDOW_STYLE_FULL_SIZE_CONTENT_VIEW,
            0
        );
        assert_ne!(
            QUICK_PANEL_STYLE & NS_WINDOW_STYLE_FULL_SIZE_CONTENT_VIEW,
            0
        );
        // Utility panel keeps titled | closable | resizable | utilityWindow and omits nonactivatingPanel (1 << 7).
        assert_eq!(QUICK_PANEL_STYLE & (1 << 7), 0);
        assert_ne!(QUICK_PANEL_STYLE & (1 << 4), 0);
        assert_eq!(NS_WINDOW_TITLE_HIDDEN, 1);

        let dark = ground_for_dark_mode(true);
        assert!((dark.0 - 23.0 / 255.0).abs() < 1e-6);
        assert!((dark.1 - 7.0 / 255.0).abs() < 1e-6);
        assert!((dark.2 - 18.0 / 255.0).abs() < 1e-6);

        let light = ground_for_dark_mode(false);
        assert!((light.0 - 227.0 / 255.0).abs() < 1e-6);
        assert!((light.1 - 229.0 / 255.0).abs() < 1e-6);
        assert!((light.2 - 234.0 / 255.0).abs() < 1e-6);

        let script = window_inset_user_script("main", 78);
        assert!(script.contains("memexMacWindow"));
        assert!(script.contains("--memex-mac-titlebar-left"));
        assert!(script.contains("78px"));
    }

    #[test]
    fn edit_key_equivalents_map_standard_cocoa_selectors() {
        let cmd = NS_EVENT_MODIFIER_COMMAND;
        let cmd_shift = NS_EVENT_MODIFIER_COMMAND | NS_EVENT_MODIFIER_SHIFT;
        assert_eq!(
            edit_selector_for_key_equivalent("a", cmd),
            Some("selectAll:")
        );
        assert_eq!(
            edit_selector_for_key_equivalent("A", cmd),
            Some("selectAll:")
        );
        assert_eq!(edit_selector_for_key_equivalent("c", cmd), Some("copy:"));
        assert_eq!(edit_selector_for_key_equivalent("v", cmd), Some("paste:"));
        assert_eq!(edit_selector_for_key_equivalent("x", cmd), Some("cut:"));
        assert_eq!(edit_selector_for_key_equivalent("z", cmd), Some("undo:"));
        assert_eq!(
            edit_selector_for_key_equivalent("z", cmd_shift),
            Some("redo:")
        );
        assert_eq!(
            edit_selector_for_key_equivalent("Z", cmd_shift),
            Some("redo:")
        );
        // Non-edit or extra-modifier combos must pass through untouched.
        assert_eq!(edit_selector_for_key_equivalent("a", 0), None);
        assert_eq!(
            edit_selector_for_key_equivalent("a", NS_EVENT_MODIFIER_CONTROL),
            None
        );
        assert_eq!(
            edit_selector_for_key_equivalent("a", cmd | NS_EVENT_MODIFIER_OPTION),
            None
        );
        assert_eq!(edit_selector_for_key_equivalent("i", cmd_shift), None);
        // Device-dependent lower bits (e.g. numeric pad / caps lock) are masked off cleanly.
        assert_eq!(
            edit_selector_for_key_equivalent("a", cmd | 0x100),
            Some("selectAll:")
        );
    }
}
