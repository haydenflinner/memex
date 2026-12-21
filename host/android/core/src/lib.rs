//! JNI entry points for `family.nina.app.Native` (host/android/app).
//!
//! The Java side has three jobs, and each maps to one call here:
//!
//! - `call(msg)` from the WebView's JavaScript interface starts an async
//!   bridge op.
//! - `callSync(msg)` runs a sync op and returns its answer.
//! - `next(ms)` blocks a Java pump thread until answers are ready, then
//!   returns them as one JSON array (null after `ms` with none). The pump
//!   posts each batch to the WebView.
//!
//! Rust never calls into the JVM, so no thread attaches and no global
//! reference is held. `init` must run once before the others.

use std::sync::OnceLock;
use std::time::Duration;

use jni::objects::{JClass, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use literate_bridge::{Bridge, Config};

pub mod p2p;
pub mod rendertree;

static BRIDGE: OnceLock<Bridge> = OnceLock::new();

#[no_mangle]
pub extern "system" fn Java_family_nina_app_Native_verifyGuardian(
    mut env: JNIEnv,
    _c: JClass,
    wire: JString,
    guardian: JString,
    request: JString,
    now: jni::sys::jlong,
) -> jni::sys::jboolean {
    let wire = text(&mut env, &wire);
    let guardian = text(&mut env, &guardian);
    let request = text(&mut env, &request);
    u8::from(literate_seal::guardian::authorizes(
        &wire, &guardian, &request, now as u64,
    ))
}

#[cfg(target_os = "android")]
mod alog {
    use std::ffi::CString;
    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(
            prio: i32,
            tag: *const std::ffi::c_char,
            text: *const std::ffi::c_char,
        ) -> i32;
    }
    pub fn info(msg: &str) {
        let (Ok(tag), Ok(text)) = (CString::new("nina"), CString::new(msg.replace('\0', " ")))
        else {
            return;
        };
        // 4 = ANDROID_LOG_INFO
        unsafe { __android_log_write(4, tag.as_ptr(), text.as_ptr()) };
    }
}
#[cfg(not(target_os = "android"))]
mod alog {
    pub fn info(msg: &str) {
        eprintln!("nina: {msg}");
    }
}

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn out(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s)
        .map(|j| j.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// `alias` is the loopback alias (`10.0.2.2` on the emulator), or empty.
#[no_mangle]
pub extern "system" fn Java_family_nina_app_Native_init(
    mut env: JNIEnv,
    _c: JClass,
    alias: JString,
) -> jstring {
    let alias = text(&mut env, &alias);
    let cfg = Config {
        loopback_alias: alias.parse().ok(),
    };
    let msg = match BRIDGE.get() {
        Some(_) => "bridge: already up".to_string(),
        None => match Bridge::new(cfg.clone()) {
            Ok(b) => {
                let _ = BRIDGE.set(b);
                format!("bridge: up, loopback alias {:?}", cfg.loopback_alias)
            }
            Err(e) => format!("bridge: runtime failed: {e}"),
        },
    };
    alog::info(&msg);
    out(&mut env, &msg)
}

#[no_mangle]
pub extern "system" fn Java_family_nina_app_Native_call(mut env: JNIEnv, _c: JClass, msg: JString) {
    let msg = text(&mut env, &msg);
    if let Some(b) = BRIDGE.get() {
        b.call(&msg);
    }
}

#[no_mangle]
pub extern "system" fn Java_family_nina_app_Native_callSync(
    mut env: JNIEnv,
    _c: JClass,
    msg: JString,
) -> jstring {
    let msg = text(&mut env, &msg);
    let r = match BRIDGE.get() {
        Some(b) => b.call_sync(&msg),
        None => r#"{"err":"bridge: not initialized"}"#.to_string(),
    };
    out(&mut env, &r)
}

#[no_mangle]
pub extern "system" fn Java_family_nina_app_Native_next(
    mut env: JNIEnv,
    _c: JClass,
    ms: jint,
) -> jstring {
    let Some(b) = BRIDGE.get() else {
        std::thread::sleep(Duration::from_millis(ms.max(0) as u64));
        return std::ptr::null_mut();
    };
    match b.next_batch(Duration::from_millis(ms.max(0) as u64)) {
        Some(s) => out(&mut env, &s),
        None => std::ptr::null_mut(),
    }
}

/// A line in logcat under the tag `nina`, for the Java side's own notes.
#[no_mangle]
pub extern "system" fn Java_family_nina_app_Native_log(mut env: JNIEnv, _c: JClass, msg: JString) {
    let msg = text(&mut env, &msg);
    alog::info(&msg);
}

// ── Generic IRenderTree@1 + FaceLocal JNI bridge ───────────────────────

// r[impl android.rendertree.jni-bridge]
/// Load a `.memex` page into a live `IRenderTree@1` session and return a
/// typed `BridgeResponse<RenderTreeSnapshot>` JSON envelope.
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_RenderTreeNative_nativeLoadPage(
    mut env: JNIEnv,
    _c: JClass,
    request_json: JString,
) -> jstring {
    let req = text(&mut env, &request_json);
    let resp = rendertree::handle_load_page_json(&req);
    out(&mut env, &resp)
}

/// Evaluate and return the current `IRenderTree@1` + `FaceLocal` snapshot for
/// `session_id` (optionally scoped to `viewer_id` when non-empty).
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_RenderTreeNative_nativeSnapshot(
    mut env: JNIEnv,
    _c: JClass,
    session_id: JString,
    viewer_id: JString,
) -> jstring {
    let sid = text(&mut env, &session_id);
    let vid = text(&mut env, &viewer_id);
    let viewer = if vid.trim().is_empty() {
        None
    } else {
        Some(vid.as_str())
    };
    let resp = rendertree::handle_snapshot_json(&sid, viewer);
    out(&mut env, &resp)
}

/// Dispatch one generic `ui::Face` event (`click`, `input`, `select`,
/// `checkbox`, `toggle`, `action`, `scroll`, `expand`) into Lina and return
/// the updated `RenderTreeSnapshot` envelope (`0` CRDT ops on local actions).
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_RenderTreeNative_nativeDispatchEvent(
    mut env: JNIEnv,
    _c: JClass,
    request_json: JString,
) -> jstring {
    let req = text(&mut env, &request_json);
    let resp = rendertree::handle_dispatch_event_json(&req);
    out(&mut env, &resp)
}

/// Apply viewer-local `FaceLocal` writes to a session without emitting any
/// shared CRDT page ops.
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_RenderTreeNative_nativeUpdateLocals(
    mut env: JNIEnv,
    _c: JClass,
    request_json: JString,
) -> jstring {
    let req = text(&mut env, &request_json);
    let resp = rendertree::handle_update_locals_json(&req);
    out(&mut env, &resp)
}

/// Close and free an active `IRenderTree@1` session.
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_RenderTreeNative_nativeCloseSession(
    mut env: JNIEnv,
    _c: JClass,
    session_id: JString,
) -> jstring {
    let sid = text(&mut env, &session_id);
    let resp = rendertree::handle_close_session_json(&sid);
    out(&mut env, &resp)
}

// ── Encrypted iroh QR pairing & P2P daemon transport JNI bridge ────────

// r[impl android.iroh.qr-pairing]
/// Cryptographically verify a `memex.pair.v1` QR pairing ticket and return a
/// typed `P2pResponse<VerifiedPairingTicket>` JSON envelope.
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_IrohP2pNative_nativeVerifyPairingTicket(
    mut env: JNIEnv,
    _c: JClass,
    raw_ticket: JString,
    now_ms: jni::sys::jlong,
) -> jstring {
    let raw = text(&mut env, &raw_ticket);
    let resp = p2p::handle_verify_ticket_json(&raw, now_ms.max(0) as u64);
    out(&mut env, &resp)
}

// r[impl android.iroh.p2p-transport]
/// Verify the QR pairing ticket and dial the daemon peer over native `iroh`.
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_IrohP2pNative_nativeConnectPeer(
    mut env: JNIEnv,
    _c: JClass,
    request_json: JString,
) -> jstring {
    let req = text(&mut env, &request_json);
    let resp = p2p::handle_connect_peer_json(BRIDGE.get(), &req);
    out(&mut env, &resp)
}

/// Send one framed HTTP-style daemon request over an active encrypted `iroh`
/// P2P session.
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_IrohP2pNative_nativeRequest(
    mut env: JNIEnv,
    _c: JClass,
    request_json: JString,
) -> jstring {
    let req = text(&mut env, &request_json);
    let resp = p2p::handle_peer_request_json(BRIDGE.get(), &req);
    out(&mut env, &resp)
}

/// Poll SSE frames over an active encrypted `iroh` P2P session.
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_IrohP2pNative_nativePollSse(
    mut env: JNIEnv,
    _c: JClass,
    request_json: JString,
) -> jstring {
    let req = text(&mut env, &request_json);
    let resp = p2p::handle_poll_sse_json(BRIDGE.get(), &req);
    out(&mut env, &resp)
}

/// Disconnect and free an active encrypted `iroh` P2P session.
#[no_mangle]
pub extern "system" fn Java_tech_vannevar_fullapp_IrohP2pNative_nativeDisconnect(
    mut env: JNIEnv,
    _c: JClass,
    session_id: JString,
) -> jstring {
    let sid = text(&mut env, &session_id);
    let resp = p2p::handle_disconnect_peer_json(BRIDGE.get(), &sid);
    out(&mut env, &resp)
}
