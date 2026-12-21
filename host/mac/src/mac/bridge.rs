use super::*;
use crate::host_bridge::HostBridge;
use crate::llm::{
    is_allowed_origin, is_frame_origin_allowed, memory_pressure, EventSink, LlmManager,
};
use crate::project::Project;
use serde_json::{json, Value};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::{io, path::PathBuf, ptr::null_mut};

thread_local! {
    static PROJECT: RefCell<Option<Project>> = const { RefCell::new(None) };
    static PENDING: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static ORIGIN: RefCell<String> = const { RefCell::new(String::new()) };
}

static LLM_MANAGER: OnceLock<Arc<LlmManager>> = OnceLock::new();
static HOST_BRIDGE: OnceLock<Arc<HostBridge>> = OnceLock::new();
static LLM_WEBVIEW: AtomicUsize = AtomicUsize::new(0);

fn host_bridge() -> Arc<HostBridge> {
    Arc::clone(HOST_BRIDGE.get_or_init(|| Arc::new(HostBridge::new())))
}

pub(super) fn shared_host_bridge() -> Arc<HostBridge> {
    host_bridge()
}

pub(super) fn ensure_agents_attached() -> crate::agents_sock::AttachStatus {
    host_bridge().agents().ensure_attached()
}

/// Mirror `window.*`, `panel.*`, and `window.apply_workspace` bridge actions
/// onto the live AppKit `NSWindow` and floating `NSPanel` instances.
fn sync_native_window_and_panels(request: &Value, reply: &Value) {
    if reply.get("ok").and_then(Value::as_bool) != Some(true) {
        return;
    }
    let op = match request.get("op").and_then(Value::as_str) {
        Some("cap.invoke") => request.get("cap").and_then(Value::as_str).unwrap_or(""),
        Some(other) => other,
        None => request.get("cap").and_then(Value::as_str).unwrap_or(""),
    };
    let base = ORIGIN
        .with(|o| o.borrow().clone())
        .trim_end_matches(":0")
        .to_string();
    let base = if base.is_empty() {
        crate::HOSTED.to_string()
    } else {
        base
    };
    match op {
        "window.show" => {
            let title = crate::title_for(None);
            let _ = super::show(&base, false, &title, super::system_ground());
        }
        "window.hide" => super::hide_main_window(),
        "window.focus" => super::focus_main_window(),
        "window.bounds" => {
            if let Some(bounds) = reply
                .get("bounds")
                .and_then(crate::host_bridge::WindowBounds::from_json)
            {
                let target = reply
                    .get("window_id")
                    .and_then(Value::as_str)
                    .or_else(|| request.get("target").and_then(Value::as_str));
                match target {
                    Some(crate::quick_panel::DAILY_PANEL_SLOT_ID) => {
                        panel::set_slot_bounds(crate::quick_panel::DAILY_PANEL_SLOT_ID, &bounds);
                    }
                    Some(crate::quick_panel::QUICK_PANEL_WINDOW_ID) => {
                        panel::set_slot_bounds(crate::quick_panel::QUICK_PANEL_WINDOW_ID, &bounds);
                    }
                    _ => super::set_main_window_bounds(&bounds),
                }
            }
        }
        "window.set_home" => {
            if let Some(home) = reply
                .get("home")
                .and_then(crate::host_bridge::WindowHome::from_json)
            {
                if let Some(ref bounds) = home.bounds {
                    let target = reply
                        .get("window_id")
                        .and_then(Value::as_str)
                        .or_else(|| request.get("target").and_then(Value::as_str));
                    if target == Some(crate::quick_panel::DAILY_PANEL_SLOT_ID) {
                        panel::set_slot_bounds(crate::quick_panel::DAILY_PANEL_SLOT_ID, bounds);
                    } else {
                        super::set_main_window_bounds(bounds);
                    }
                }
            }
        }
        "window.apply_workspace" => {
            if reply.get("dry_run").and_then(Value::as_bool) != Some(true) {
                if let Some(daily) = reply.get("daily_note").filter(|v| v.is_object()) {
                    if let Some(rect) = daily
                        .get("rect")
                        .and_then(crate::host_bridge::WindowBounds::from_json)
                    {
                        let pinned = daily.get("pinned").and_then(Value::as_bool).unwrap_or(true);
                        let page = daily
                            .get("page")
                            .and_then(Value::as_str)
                            .unwrap_or("parts/daily-note");
                        let home = crate::host_bridge::WindowHome {
                            page: page.to_string(),
                            x: 0.0,
                            y: 0.0,
                            zoom: 1.0,
                            mode: "sticky".to_string(),
                            bounds: Some(rect),
                        };
                        let url = crate::url::page_url(&base, &home.page);
                        let _ = panel::summon_daily(&url, &home, pinned, super::system_ground());
                    }
                }
            }
        }
        "panel.quick_summon" => {
            if let Some(home) = reply
                .get("home")
                .and_then(crate::host_bridge::WindowHome::from_json)
            {
                let url = crate::url::page_url(&base, &home.page);
                let _ = panel::summon_quick(&url, &home, super::system_ground());
            }
        }
        "panel.quick_hide" => panel::hide_quick(),
        "panel.quick_toggle" => {
            if reply.get("visible").and_then(Value::as_bool) == Some(true) {
                if let Some(home) = reply
                    .get("home")
                    .and_then(crate::host_bridge::WindowHome::from_json)
                {
                    let url = crate::url::page_url(&base, &home.page);
                    let _ = panel::summon_quick(&url, &home, super::system_ground());
                }
            } else {
                panel::hide_quick();
            }
        }
        "panel.daily_summon" => {
            if let Some(home) = reply
                .get("home")
                .and_then(crate::host_bridge::WindowHome::from_json)
            {
                let pinned = reply.get("pinned").and_then(Value::as_bool).unwrap_or(true);
                let url = crate::url::page_url(&base, &home.page);
                let _ = panel::summon_daily(&url, &home, pinned, super::system_ground());
            }
        }
        "panel.daily_hide" => panel::hide_daily(),
        "panel.daily_toggle" => {
            if reply.get("visible").and_then(Value::as_bool) == Some(true) {
                if let Some(home) = reply
                    .get("home")
                    .and_then(crate::host_bridge::WindowHome::from_json)
                {
                    let pinned = reply.get("pinned").and_then(Value::as_bool).unwrap_or(true);
                    let url = crate::url::page_url(&base, &home.page);
                    let _ = panel::summon_daily(&url, &home, pinned, super::system_ground());
                }
            } else {
                panel::hide_daily();
            }
        }
        "panel.daily_pin" => {
            let pinned = reply.get("pinned").and_then(Value::as_bool).unwrap_or(true);
            panel::set_slot_pinned(crate::quick_panel::DAILY_PANEL_SLOT_ID, pinned);
        }
        "panel.daily_open_full" => {
            if let Some(page) = reply
                .get("page")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|p| !p.is_empty())
            {
                let url = crate::url::page_url(&base, page);
                let title = crate::title_for(Some(page));
                let _ = super::show(&url, true, &title, super::system_ground());
            }
        }
        "panel.daily_hotkey" => {
            if let Some(shortcut) = reply.get("shortcut").and_then(Value::as_str) {
                if let Ok(binding) = crate::quick_panel::HotkeyBinding::parse(shortcut) {
                    if let Err(err) = hotkeys::update_daily_hotkey(&binding) {
                        eprintln!("memex-mac: {err}");
                    }
                }
            }
        }
        "panel.shaped_summon" => {
            if let Some(home) = reply
                .get("home")
                .and_then(crate::host_bridge::WindowHome::from_json)
            {
                let pinned = reply.get("pinned").and_then(Value::as_bool).unwrap_or(true);
                let shape = reply
                    .get("shape")
                    .map(crate::quick_panel::PanelShapeConfig::from_json)
                    .unwrap_or_else(|| {
                        crate::quick_panel::PanelShapeConfig::shaped_transparent(None)
                    });
                let url = crate::url::page_url(&base, &home.page);
                let _ = panel::summon_shaped(&url, &home, pinned, &shape, super::system_ground());
            }
        }
        "panel.shaped_hide" => panel::hide_shaped(),
        "panel.shaped_toggle" => {
            if reply.get("visible").and_then(Value::as_bool) == Some(true) {
                if let Some(home) = reply
                    .get("home")
                    .and_then(crate::host_bridge::WindowHome::from_json)
                {
                    let pinned = reply.get("pinned").and_then(Value::as_bool).unwrap_or(true);
                    let shape = reply
                        .get("shape")
                        .map(crate::quick_panel::PanelShapeConfig::from_json)
                        .unwrap_or_else(|| {
                            crate::quick_panel::PanelShapeConfig::shaped_transparent(None)
                        });
                    let url = crate::url::page_url(&base, &home.page);
                    let _ =
                        panel::summon_shaped(&url, &home, pinned, &shape, super::system_ground());
                }
            } else {
                panel::hide_shaped();
            }
        }
        "panel.shaped_config" => {
            let shape = reply
                .get("shape")
                .map(crate::quick_panel::PanelShapeConfig::from_json)
                .unwrap_or_else(|| crate::quick_panel::PanelShapeConfig::shaped_transparent(None));
            panel::set_slot_shape(
                crate::quick_panel::SHAPED_PANEL_SLOT_ID,
                &shape,
                super::system_ground(),
            );
        }
        _ => {}
    }
}

unsafe extern "C" {
    #[link_name = "_dispatch_main_q"]
    static DISPATCH_MAIN_QUEUE: u8;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

extern "C" fn emit_llm_on_main(ctx: *mut c_void) {
    let payload = unsafe { Box::from_raw(ctx.cast::<String>()) };
    let web_addr = LLM_WEBVIEW.load(Ordering::Acquire);
    if web_addr == 0 {
        return;
    }
    let web = web_addr as *mut AnyObject;
    let js = format!("window.__memexNativeLlmEvent?.({});", *payload);
    unsafe {
        let _: () = msg_send![
            web,
            evaluateJavaScript:ns_string(&js),
            completionHandler:null_mut::<c_void>()
        ];
    }
}

extern "C" fn emit_agents_on_main(ctx: *mut c_void) {
    let payload = unsafe { Box::from_raw(ctx.cast::<String>()) };
    let web_addr = LLM_WEBVIEW.load(Ordering::Acquire);
    if web_addr == 0 {
        return;
    }
    let web = web_addr as *mut AnyObject;
    let js = format!("window.__memexAgentEvent?.({});", *payload);
    unsafe {
        let _: () = msg_send![
            web,
            evaluateJavaScript:ns_string(&js),
            completionHandler:null_mut::<c_void>()
        ];
    }
}

#[allow(dead_code)]
pub(super) fn push_agent_event(event: Value) {
    let json_str = Box::new(event.to_string());
    let raw = Box::into_raw(json_str).cast::<c_void>();
    unsafe {
        let queue = (&DISPATCH_MAIN_QUEUE as *const u8).cast::<c_void>();
        dispatch_async_f(queue, raw, emit_agents_on_main);
    }
}

fn llm_event_sink() -> EventSink {
    Arc::new(|event: Value| {
        let json_str = Box::new(event.to_string());
        let raw = Box::into_raw(json_str).cast::<c_void>();
        unsafe {
            let queue = (&DISPATCH_MAIN_QUEUE as *const u8).cast::<c_void>();
            dispatch_async_f(queue, raw, emit_llm_on_main);
        }
    })
}

fn llm_manager() -> Arc<LlmManager> {
    Arc::clone(LLM_MANAGER.get_or_init(|| {
        let mgr = Arc::new(LlmManager::default());
        let mgr_evict = Arc::clone(&mgr);
        let sink = llm_event_sink();
        memory_pressure::install(move |level| {
            mgr_evict.handle_memory_pressure(level, Some(&sink));
        });
        mgr
    }))
}

pub(super) fn bind_web(web: *mut AnyObject) {
    LLM_WEBVIEW.store(web as usize, Ordering::Release);
    let _ = llm_manager();
}

pub fn select(path: PathBuf) {
    PENDING.with(|p| *p.borrow_mut() = Some(path));
}

// Use the same pending selection as the panel. The web editor polls it
// after boot and can veto a switch while it has unsaved edits.
fn document(path: String) -> bool {
    let path = PathBuf::from(path);
    if path.extension().is_none_or(|ext| ext != "memex") || !path.is_file() {
        return false;
    }
    select(path);
    let has_window = MEMEX.with(|slot| {
        if let Some(m) = slot.borrow().as_ref() {
            unsafe { front(m.window) };
            true
        } else {
            false
        }
    });
    if !has_window && super::is_agent_mode() {
        let base = super::agent_base_url();
        let _ = super::show(&base, false, "Memex", super::system_ground());
    }
    true
}

extern "C-unwind" fn open_file(
    _: &AnyObject,
    _: Sel,
    _: *mut AnyObject,
    file: *mut AnyObject,
) -> objc2::runtime::Bool {
    objc2::runtime::Bool::new(document(unsafe { string(file) }))
}

extern "C-unwind" fn open_documents(
    _: &AnyObject,
    selector: Sel,
    sender: *mut AnyObject,
    items: *mut AnyObject,
) {
    unsafe {
        let urls = selector == sel!(application:openURLs:);
        let count: usize = msg_send![items, count];
        // One window has one active document. Preserve Finder's order.
        let opened = (0..count).any(|index| {
            let item: *mut AnyObject = msg_send![items, objectAtIndex:index];
            let path = if urls {
                let local: bool = msg_send![item, isFileURL];
                if !local {
                    return false;
                }
                msg_send![item, path]
            } else {
                item
            };
            document(string(path))
        });
        if !urls {
            // NSApplicationDelegateReplySuccess / Failure
            let reply: usize = if opened { 0 } else { 2 };
            let _: () = msg_send![sender, replyToOpenOrPrint:reply];
        }
    }
}

unsafe fn string(obj: *mut AnyObject) -> String {
    if obj.is_null() {
        return String::new();
    }
    unsafe {
        let bytes: *const std::ffi::c_char = msg_send![obj, UTF8String];
        if bytes.is_null() {
            return String::new();
        }
        std::ffi::CStr::from_ptr(bytes)
            .to_string_lossy()
            .into_owned()
    }
}

unsafe fn recent(path: Option<&str>) -> Vec<String> {
    unsafe {
        let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
        let key = ns_string("MemexRecentProjects");
        let saved: *mut AnyObject = msg_send![defaults, stringForKey:key];
        let mut list: Vec<String> = serde_json::from_str(&string(saved)).unwrap_or_default();
        if let Some(path) = path {
            list.retain(|s| s != path);
            list.insert(0, path.to_string());
            list.truncate(8);
            let _: () =
                msg_send![defaults, setObject:ns_string(&json!(list).to_string()), forKey:key];
        }
        list
    }
}

extern "C-unwind" fn choose(_: &AnyObject, _: Sel, sender: *mut AnyObject) {
    unsafe {
        if !sender.is_null() {
            let path: *mut AnyObject = msg_send![sender, representedObject];
            if !path.is_null() {
                select(string(path).into());
                return;
            }
        }
        let picker: *mut AnyObject = msg_send![class!(NSOpenPanel), openPanel];
        let _: () = msg_send![picker, setCanChooseFiles:false];
        let _: () = msg_send![picker, setCanChooseDirectories:true];
        let _: () = msg_send![picker, setAllowsMultipleSelection:false];
        let _: () = msg_send![picker, setPrompt:ns_string("Open Project")];
        let response: isize = msg_send![picker, runModal];
        if response == 1 {
            let url: *mut AnyObject = msg_send![picker, URL];
            let path: *mut AnyObject = msg_send![url, path];
            select(string(path).into());
        }
    }
}

pub(super) unsafe fn file_menu(target: *mut AnyObject, mods: usize) -> *mut AnyObject {
    unsafe {
        let open = menu_item("Open Project…", sel!(openProject:), "o", mods);
        let _: () = msg_send![open, setTarget:target];
        let mut items = vec![open];
        for path in recent(None) {
            let item = menu_item(&path, sel!(openProject:), "", 0);
            let _: () = msg_send![item, setTarget:target];
            let _: () = msg_send![item, setRepresentedObject:ns_string(&path)];
            items.push(item);
        }
        submenu("File", &items).0
    }
}

// r[impl app.userevent.stream]
// Finder need not have opened a project. The caller supplies no paths.
fn user_event(req: &Value) -> io::Result<Value> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::fs::{self, DirBuilder, OpenOptions, Permissions};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

    let dir = std::env::home_dir()
        .ok_or_else(|| io::Error::other("Missing home directory"))?
        .join(".config/memex");
    let log = dir.join("user-event.jsonl");
    let mut event = req["event"].clone();
    if event.is_null() {
        if !log.exists() {
            return Ok(json!(""));
        }
        let mut file = fs::File::open(log)?;
        file.seek(SeekFrom::Start(req["offset"].as_u64().unwrap_or(0)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let end = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        return Ok(json!(String::from_utf8_lossy(&bytes[..end])));
    }
    let id = event["id"].as_str().unwrap_or_default();
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || !matches!(
            event["kind"].as_str(),
            Some("ask" | "ack" | "status" | "done" | "error")
        )
    {
        return Err(io::Error::other("Invalid user event"));
    }
    let private = |p: &PathBuf| {
        DirBuilder::new().recursive(true).mode(0o700).create(p)?;
        fs::set_permissions(p, Permissions::from_mode(0o700))
    };
    private(&dir)?;
    if let Some(url) = event["ink_snapshot"].as_str() {
        let bytes = url
            .strip_prefix("data:image/png;base64,")
            .and_then(|s| STANDARD.decode(s).ok())
            .filter(|b| b.starts_with(b"\x89PNG\r\n\x1a\n"))
            .ok_or_else(|| io::Error::other("Invalid ink PNG"))?;
        let ink = dir.join("user-event-ink");
        private(&ink)?;
        let path = ink.join(format!("{id}.png"));
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?
            .write_all(&bytes)?;
        event["ink_snapshot"] = json!(path);
    }
    let mut file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(log)?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    file.write_all(format!("{event}\n").as_bytes())?;
    Ok(json!(""))
}

fn handle(req: &Value, receiver: &AnyObject) -> io::Result<Value> {
    match req["op"].as_str() {
        Some("userEvent") => return user_event(req),
        Some("pick") => choose(receiver, sel!(openProject:), null_mut()),
        Some("cancel") => {
            PENDING.with(|p| p.take());
        }
        Some("close") => {
            PROJECT.with(|p| p.take());
        }
        Some("activate") => {
            let path = PENDING
                .with(|p| p.take())
                .ok_or_else(|| io::Error::other("Choose a folder"))?;
            let (next, root) = Project::open(&path)?;
            PROJECT.with(|p| *p.borrow_mut() = Some(next));
            unsafe {
                recent(root.to_str());
                install_menu(receiver as *const _ as *mut AnyObject);
            }
        }
        _ => {
            return PROJECT.with(|slot| {
                let mut slot = slot.borrow_mut();
                let mut answer = match slot.as_mut() {
                    Some(project) => project.request(req)?,
                    None if req["op"] == "poll" => json!({}),
                    _ => return Err(io::Error::other("Open a project first")),
                };
                if req["op"] == "poll" {
                    answer["pending"] = json!(PENDING.with(|p| p.borrow().is_some()));
                }
                Ok(answer)
            });
        }
    }
    Ok(Value::Null)
}

#[repr(C)]
struct Reply {
    isa: *const std::ffi::c_void,
    flags: i32,
    reserved: i32,
    invoke: unsafe extern "C" fn(*mut Reply, *mut AnyObject, *mut AnyObject),
}

// Reply to the originating frame's promise. A navigation cannot redirect
// a file read into the new document.
extern "C-unwind" fn receive(
    this: &AnyObject,
    _: Sel,
    _: *mut AnyObject,
    msg: *mut AnyObject,
    done: *mut std::ffi::c_void,
) {
    unsafe {
        let block = done.cast::<Reply>();
        let frame: *mut AnyObject = msg_send![msg, frameInfo];
        let main: bool = msg_send![frame, isMainFrame];
        let origin: *mut AnyObject = msg_send![frame, securityOrigin];
        let scheme = string(msg_send![origin, protocol]);
        let host = string(msg_send![origin, host]);
        let port: isize = msg_send![origin, port];
        let key = format!("{scheme}://{host}:{port}");
        let allowed =
            ORIGIN.with(|o| is_frame_origin_allowed(main, &scheme, &host, &o.borrow(), &key));
        if !allowed {
            ((*block).invoke)(
                block,
                null_mut(),
                ns_string("Unavailable outside the editor"),
            );
            return;
        }
        let body: *mut AnyObject = msg_send![msg, body];
        let valid: bool = msg_send![body, isKindOfClass:class!(NSString)];
        let request = if valid {
            serde_json::from_str(&string(body)).unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let name = string(msg_send![msg, name]);
        // r[impl host.native.llm-origin-gate]
        // r[impl host.window.origin-gate]
        let result = if name == "memexLlm" {
            llm_manager().handle(&request, llm_event_sink())
        } else if name == "memexHost" {
            let reply = host_bridge().handle(&request);
            if let Ok(ref data) = reply {
                sync_native_window_and_panels(&request, data);
            }
            reply
        } else {
            handle(&request, this)
        };
        match result {
            Ok(data) => ((*block).invoke)(block, ns_string(&data.to_string()), null_mut()),
            Err(e) => ((*block).invoke)(block, null_mut(), ns_string(&e.to_string())),
        }
    }
}

pub(super) unsafe fn methods(builder: &mut ClassBuilder) {
    unsafe {
        builder.add_method(
            sel!(application:openFile:),
            open_file as extern "C-unwind" fn(_, _, _, _) -> _,
        );
        for selector in [sel!(application:openURLs:), sel!(application:openFiles:)] {
            builder.add_method(selector, open_documents as extern "C-unwind" fn(_, _, _, _));
        }
        builder.add_method(sel!(openProject:), choose as extern "C-unwind" fn(_, _, _));
        builder.add_method(
            sel!(userContentController:didReceiveScriptMessage:replyHandler:),
            receive as extern "C-unwind" fn(_, _, _, _, _),
        );
    }
}

pub(super) unsafe fn attach(config: *mut AnyObject, delegate: *mut AnyObject, base: &str) {
    unsafe {
        let url: *mut AnyObject = msg_send![class!(NSURL), URLWithString:ns_string(base)];
        if url.is_null() {
            return;
        }
        let scheme = string(msg_send![url, scheme]);
        let host = string(msg_send![url, host]);
        if !is_allowed_origin(&scheme, &host) {
            return;
        }
        let number: *mut AnyObject = msg_send![url, port];
        let port: isize = if number.is_null() {
            0
        } else {
            msg_send![number, integerValue]
        };
        ORIGIN.with(|o| *o.borrow_mut() = format!("{scheme}://{host}:{port}"));
        let controller: *mut AnyObject = msg_send![config, userContentController];
        let world: *mut AnyObject = msg_send![class!(WKContentWorld), pageWorld];
        let _: () = msg_send![controller, addScriptMessageHandlerWithReply:delegate, contentWorld:world, name:ns_string("memexProject")];
        // r[impl host.native.llm-bridge]
        let _: () = msg_send![controller, addScriptMessageHandlerWithReply:delegate, contentWorld:world, name:ns_string("memexLlm")];
        // r[impl host.window.cap-manifest]
        let _: () = msg_send![controller, addScriptMessageHandlerWithReply:delegate, contentWorld:world, name:ns_string("memexHost")];
        let _ = llm_manager();
        // Attach to ~/.memex/agents.sock or detached-spawn memex-agentsd.
        // Closing Memex.app intentionally leaves memex-agentsd running.
        let bridge = host_bridge();
        let _ = bridge.agents().ensure_attached();
    }
}
