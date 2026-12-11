//! seed — a Typst wasm plugin carrying the MIND container in its data
//! segment. `plugin("seed.wasm")` inside a prose cell returns a module:
//!
//! ```typst
//! #let seed = plugin("seed.wasm")
//! #str(seed.manifest())          // "MIND/3 · 16512B · intact"
//! #str(seed.chunk(bytes((0,))))  // stage 1's source, decoded on demand
//! ```
//!
//! Typst's minimal protocol: export `memory`; import the two `typst_env`
//! helpers; every exported fn takes one i32 *length* per byte-buffer arg
//! (the args themselves arrive via `write_args_to_buffer`) and returns
//! i32 (0 ok / 1 error), the payload itself routed through
//! `send_result_to_host`.

#[link(wasm_import_module = "typst_env")]
extern "C" {
    #[link_name = "wasm_minimal_protocol_send_result_to_host"]
    fn send_result(ptr: *const u8, len: usize);
    #[link_name = "wasm_minimal_protocol_write_args_to_buffer"]
    fn write_args(ptr: *mut u8);
}

/// The container: "MIND" + u8 count + (u32be len + bytes)*count.
static MIND: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mind.bin"));

fn send(bytes: &[u8]) -> i32 {
    unsafe { send_result(bytes.as_ptr(), bytes.len()) };
    0
}

fn fail(msg: &str) -> i32 {
    send(msg.as_bytes());
    1
}

/// Walk the chunk table; `i` indexes stages.
fn stage(i: usize) -> Option<&'static [u8]> {
    if MIND.len() < 5 || &MIND[..4] != b"MIND" {
        return None;
    }
    let count = MIND[4] as usize;
    let mut pos = 5;
    for s in 0..count {
        if pos + 4 > MIND.len() {
            return None;
        }
        let len = u32::from_be_bytes(MIND[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        if pos + len > MIND.len() {
            return None;
        }
        if s == i {
            return Some(&MIND[pos..pos + len]);
        }
        pos += len;
    }
    None
}

/// Stage-index arg → usize. Accepts a single byte (`bytes((i,))`), a
/// 4-byte LE int, or decimal text (`chunk("1")` — str casts to Bytes).
fn arg_index(len: usize) -> Result<usize, ()> {
    if len == 0 || len > 16 {
        return Err(());
    }
    let mut buf = [0u8; 16];
    unsafe { write_args(buf.as_mut_ptr()) };
    let arg = &buf[..len];
    if arg.iter().all(|b| b.is_ascii_digit()) {
        return std::str::from_utf8(arg)
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(());
    }
    if len >= 4 {
        return Ok(u32::from_le_bytes(arg[..4].try_into().unwrap()) as usize);
    }
    Ok(arg[0] as usize)
}

/// `manifest()` — one line proving the container survived intact.
#[no_mangle]
pub extern "C" fn manifest() -> i32 {
    let msg = format!("MIND/{} · {}B · intact", MIND[4], MIND.len());
    send(msg.as_bytes())
}

/// `count()` — the stage count as decimal text.
#[no_mangle]
pub extern "C" fn count() -> i32 {
    send(MIND[4].to_string().as_bytes())
}

/// `chunk(i)` — stage i's source bytes. Out of range errors rather than
/// handing back nonsense: a reader that misreads the table should see it.
#[no_mangle]
pub extern "C" fn chunk(len: i32) -> i32 {
    let i = match arg_index(len.max(0) as usize) {
        Ok(i) => i,
        Err(()) => return fail("chunk: index must be a byte, u32le, or decimal str"),
    };
    match stage(i) {
        Some(bytes) => send(bytes),
        None => fail("chunk: no such stage"),
    }
}
