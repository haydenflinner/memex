//! Global Carbon HIToolbox hotkey registration (`Option+Space` for Memex Quick
//! and `Option+N` for Floating Daily Note) plus read-only Accessibility TCC check.
//!
//! Uses only macOS built-in `Carbon` and `ApplicationServices` frameworks —
//! zero additional Cargo dependencies and zero TCC bypasses.

use super::*;
use crate::host_bridge::WindowHome;
use crate::quick_panel::{
    default_daily_home, default_quick_home, HotkeyBinding, DAILY_PANEL_SLOT_ID,
    QUICK_PANEL_WINDOW_ID,
};
use serde_json::{json, Value};
use std::ffi::c_void;
use std::ptr::null_mut;

#[link(name = "Carbon", kind = "framework")]
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        in_target: *mut c_void,
        in_handler: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
        in_num_types: usize,
        in_list: *const EventTypeSpec,
        in_user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        in_hot_key_code: u32,
        in_hot_key_modifiers: u32,
        in_hot_key_id: EventHotKeyID,
        in_target: *mut c_void,
        in_options: u32,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(in_hot_key: *mut c_void) -> i32;
    fn GetEventParameter(
        in_event: *mut c_void,
        in_name: u32,
        in_desired_type: u32,
        out_actual_type: *mut u32,
        in_buffer_size: usize,
        out_actual_size: *mut usize,
        out_data: *mut c_void,
    ) -> i32;
    fn AXIsProcessTrusted() -> u8;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const TYPE_EVENT_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");

const CARBON_CMD_KEY: u32 = 1 << 8;
const CARBON_SHIFT_KEY: u32 = 1 << 9;
const CARBON_OPTION_KEY: u32 = 1 << 11;
const CARBON_CONTROL_KEY: u32 = 1 << 12;

const HOTKEY_SIGNATURE: u32 = u32::from_be_bytes(*b"MMXH");
const HOTKEY_ID_QUICK: u32 = 1;
const HOTKEY_ID_DAILY: u32 = 2;

const NO_ERR: i32 = 0;
const EVENT_NOT_HANDLED_ERR: i32 = -9874;

/// Convert a [`HotkeyBinding`]'s modifier flags into Carbon HIToolbox modifier bits.
pub fn carbon_modifiers(binding: &HotkeyBinding) -> u32 {
    let mut mods = 0u32;
    if binding.cmd {
        mods |= CARBON_CMD_KEY;
    }
    if binding.shift {
        mods |= CARBON_SHIFT_KEY;
    }
    if binding.option {
        mods |= CARBON_OPTION_KEY;
    }
    if binding.ctrl {
        mods |= CARBON_CONTROL_KEY;
    }
    mods
}

/// Read-only macOS Accessibility TCC trust check (never prompts or bypasses TCC).
pub fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Registration status snapshot for startup verification and logging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyRegistrationReport {
    pub handler_status: i32,
    pub quick_status: i32,
    pub daily_status: i32,
    pub daily_label: String,
    pub accessibility_trusted: bool,
}

impl HotkeyRegistrationReport {
    pub fn all_ok(&self) -> bool {
        self.handler_status == NO_ERR && self.quick_status == NO_ERR && self.daily_status == NO_ERR
    }
}

struct HotkeyState {
    base_url: String,
    handler_ref: *mut c_void,
    quick_ref: *mut c_void,
    daily_ref: *mut c_void,
    daily_label: String,
}

impl Default for HotkeyState {
    fn default() -> Self {
        Self {
            base_url: crate::HOSTED.to_string(),
            handler_ref: null_mut(),
            quick_ref: null_mut(),
            daily_ref: null_mut(),
            daily_label: HotkeyBinding::daily_default().label,
        }
    }
}

thread_local! {
    static HOTKEYS: RefCell<HotkeyState> = RefCell::new(HotkeyState::default());
}

fn dispatch_quick_toggle(base_url: &str) {
    let visible = panel::is_slot_visible(QUICK_PANEL_WINDOW_ID);
    let bridge = bridge::shared_host_bridge();
    if visible {
        panel::hide_quick();
        let _ = bridge.handle(&json!({ "op": "panel.quick_hide" }));
        eprintln!("memex-mac: hotkey Option+Space -> hide Memex Quick");
        return;
    }
    let home = bridge
        .handle(&json!({ "op": "panel.quick_summon" }))
        .ok()
        .and_then(|reply| reply.get("home").and_then(WindowHome::from_json))
        .unwrap_or_else(default_quick_home);
    let url = crate::url::page_url(base_url, &home.page);
    if let Err(err) = panel::summon_quick(&url, &home, super::system_ground()) {
        eprintln!("memex-mac: failed to summon Memex Quick: {err}");
    } else {
        eprintln!("memex-mac: hotkey Option+Space -> summon Memex Quick");
    }
}

fn dispatch_daily_toggle(base_url: &str, label: &str) {
    let visible = panel::is_slot_visible(DAILY_PANEL_SLOT_ID);
    let bridge = bridge::shared_host_bridge();
    if visible {
        panel::hide_daily();
        let _ = bridge.handle(&json!({ "op": "panel.daily_hide" }));
        eprintln!("memex-mac: hotkey {label} -> hide Floating Daily Note");
        return;
    }
    let reply = bridge.handle(&json!({ "op": "panel.daily_summon" })).ok();
    let home = reply
        .as_ref()
        .and_then(|r| r.get("home").and_then(WindowHome::from_json))
        .unwrap_or_else(default_daily_home);
    let pinned = reply
        .as_ref()
        .and_then(|r| r.get("pinned").and_then(Value::as_bool))
        .unwrap_or(true);
    let url = crate::url::page_url(base_url, &home.page);
    if let Err(err) = panel::summon_daily(&url, &home, pinned, super::system_ground()) {
        eprintln!("memex-mac: failed to summon Floating Daily Note: {err}");
    } else {
        eprintln!("memex-mac: hotkey {label} -> summon Floating Daily Note");
    }
}

extern "C" fn hotkey_callback(
    _next_handler: *mut c_void,
    event: *mut c_void,
    _user_data: *mut c_void,
) -> i32 {
    let result = std::panic::catch_unwind(|| {
        let mut hk_id = EventHotKeyID::default();
        let status = unsafe {
            GetEventParameter(
                event,
                K_EVENT_PARAM_DIRECT_OBJECT,
                TYPE_EVENT_HOT_KEY_ID,
                null_mut(),
                std::mem::size_of::<EventHotKeyID>(),
                null_mut(),
                (&mut hk_id as *mut EventHotKeyID).cast::<c_void>(),
            )
        };
        if status != NO_ERR || hk_id.signature != HOTKEY_SIGNATURE {
            return EVENT_NOT_HANDLED_ERR;
        }
        let (base_url, daily_label) = HOTKEYS.with(|slot| {
            let st = slot.borrow();
            (st.base_url.clone(), st.daily_label.clone())
        });
        match hk_id.id {
            HOTKEY_ID_QUICK => {
                dispatch_quick_toggle(&base_url);
                NO_ERR
            }
            HOTKEY_ID_DAILY => {
                dispatch_daily_toggle(&base_url, &daily_label);
                NO_ERR
            }
            _ => EVENT_NOT_HANDLED_ERR,
        }
    });
    result.unwrap_or(EVENT_NOT_HANDLED_ERR)
}

/// Register the global `Option+Space` (Memex Quick) and `Option+N` (Floating Daily Note)
/// Carbon hotkeys on the AppKit main thread and log registration + Accessibility status.
pub fn register_default_hotkeys(base_url: &str) -> HotkeyRegistrationReport {
    let quick = HotkeyBinding::quick_default();
    let daily = HotkeyBinding::daily_default();

    HOTKEYS.with(|slot| {
        let mut st = slot.borrow_mut();
        st.base_url = base_url.to_string();

        let target = unsafe { GetApplicationEventTarget() };
        let handler_status = if st.handler_ref.is_null() {
            let spec = EventTypeSpec {
                event_class: K_EVENT_CLASS_KEYBOARD,
                event_kind: K_EVENT_HOT_KEY_PRESSED,
            };
            let mut href: *mut c_void = null_mut();
            let status = unsafe {
                InstallEventHandler(target, hotkey_callback, 1, &spec, null_mut(), &mut href)
            };
            if status == NO_ERR {
                st.handler_ref = href;
            } else {
                eprintln!("memex-mac: failed to install Carbon hotkey handler (status={status})");
            }
            status
        } else {
            NO_ERR
        };

        if !st.quick_ref.is_null() {
            unsafe {
                let _ = UnregisterEventHotKey(st.quick_ref);
            }
            st.quick_ref = null_mut();
        }
        let mut qref: *mut c_void = null_mut();
        let quick_status = unsafe {
            RegisterEventHotKey(
                quick.key_code,
                carbon_modifiers(&quick),
                EventHotKeyID {
                    signature: HOTKEY_SIGNATURE,
                    id: HOTKEY_ID_QUICK,
                },
                target,
                0,
                &mut qref,
            )
        };
        if quick_status == NO_ERR {
            st.quick_ref = qref;
            eprintln!(
                "memex-mac: registered hotkey {} (id={}, status=0) -> Memex Quick",
                quick.label, HOTKEY_ID_QUICK
            );
        } else {
            eprintln!(
                "memex-mac: failed to register hotkey {} (id={}, status={})",
                quick.label, HOTKEY_ID_QUICK, quick_status
            );
        }

        if !st.daily_ref.is_null() {
            unsafe {
                let _ = UnregisterEventHotKey(st.daily_ref);
            }
            st.daily_ref = null_mut();
        }
        let mut dref: *mut c_void = null_mut();
        let daily_status = unsafe {
            RegisterEventHotKey(
                daily.key_code,
                carbon_modifiers(&daily),
                EventHotKeyID {
                    signature: HOTKEY_SIGNATURE,
                    id: HOTKEY_ID_DAILY,
                },
                target,
                0,
                &mut dref,
            )
        };
        if daily_status == NO_ERR {
            st.daily_ref = dref;
            st.daily_label = daily.label.clone();
            eprintln!(
                "memex-mac: registered hotkey {} (id={}, status=0) -> Floating Daily Note",
                daily.label, HOTKEY_ID_DAILY
            );
        } else {
            eprintln!(
                "memex-mac: failed to register hotkey {} (id={}, status={})",
                daily.label, HOTKEY_ID_DAILY, daily_status
            );
        }

        let trusted = accessibility_trusted();
        if trusted {
            eprintln!("memex-mac: accessibility trusted=true");
        } else {
            eprintln!(
                "memex-mac: accessibility trusted=false (enable Memex.app in System Settings -> Privacy & Security -> Accessibility for window management and AXSelectedText)"
            );
        }

        HotkeyRegistrationReport {
            handler_status,
            quick_status,
            daily_status,
            daily_label: daily.label,
            accessibility_trusted: trusted,
        }
    })
}

/// Re-register the Floating Daily Note global hotkey after a bridge `panel.daily_hotkey` update.
pub fn update_daily_hotkey(binding: &HotkeyBinding) -> Result<(), String> {
    HOTKEYS.with(|slot| {
        let mut st = slot.borrow_mut();
        if st.handler_ref.is_null() {
            return Ok(());
        }
        let target = unsafe { GetApplicationEventTarget() };
        if !st.daily_ref.is_null() {
            unsafe {
                let _ = UnregisterEventHotKey(st.daily_ref);
            }
            st.daily_ref = null_mut();
        }
        let mut dref: *mut c_void = null_mut();
        let status = unsafe {
            RegisterEventHotKey(
                binding.key_code,
                carbon_modifiers(binding),
                EventHotKeyID {
                    signature: HOTKEY_SIGNATURE,
                    id: HOTKEY_ID_DAILY,
                },
                target,
                0,
                &mut dref,
            )
        };
        if status == NO_ERR {
            st.daily_ref = dref;
            st.daily_label = binding.label.clone();
            eprintln!(
                "memex-mac: registered hotkey {} (id={}, status=0) -> Floating Daily Note",
                binding.label, HOTKEY_ID_DAILY
            );
            Ok(())
        } else {
            Err(format!(
                "RegisterEventHotKey({}) failed with status {status}",
                binding.label
            ))
        }
    })
}
