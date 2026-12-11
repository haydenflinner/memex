//! The page-doc side of multiplayer `chan` load: every writer's tick
//! frame is one `chan_push` (a binary element in the outer doc's
//! `chan:<name>` list), and every client (twice per rendered frame,
//! once in `wasm::game_frame_at` and once in `pumpChanWire`) calls
//! `chan_frames(name)`, which reads the WHOLE list, clones every
//! binary, and FNV-hashes it against `chan_seen`.
//!
//! `cargo run -p literate-page --release --example chanlist [frames]`
//!
//! Measures, per number of frames F already in the list:
//!   * push cost (append one frame, both docs synced),
//!   * the full-scan dedup pass one client pays per rendered frame,
//!   * outer-doc growth: save() and export_state_only() bytes. The
//!     state-only export is what a fresh room subscriber downloads, so
//!     it prices late-join cost,
//!   * per-frame wire delta the host fans out (export_since).

use literate_page::Page;
use std::collections::HashSet;
use std::time::Instant;

/// FNV-1a. The same key `wasm::chan_frame_key` computes per frame.
fn key(frame: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in frame {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// A plausible `export(updates)` chan frame: header-ish + payload.
/// Real pong frames measure ~150–250 B (see simroom frame-size).
fn fake_frame(i: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(200);
    v.extend_from_slice(b"loro-upd-sim");
    v.extend_from_slice(&(i as u64).to_le_bytes());
    while v.len() < 200 {
        v.push((v.len() * 31 + i) as u8);
    }
    v
}

/// One pump: enumerate + clone + hash every frame in `name`'s list,
/// dedup against `seen`, what `game_frame_at` runs per channel per
/// rendered frame. Returns newly-seen count.
fn pump(page: &mut Page, name: &str, seen: &mut HashSet<u64>) -> (usize, std::time::Duration) {
    let t = Instant::now();
    let mut fresh = 0;
    for f in page.chan_frames(name) {
        if seen.insert(key(&f)) {
            fresh += 1;
        }
    }
    (fresh, t.elapsed())
}

fn main() {
    let total: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(36_000); // ~10 min of one 60 Hz writer
    let mut host = Page::new().unwrap();
    let mut sub = Page::bare();
    let mut sub_seen: HashSet<u64> = HashSet::new();
    let mut sub_vv = sub.vv_bytes();

    println!(
        "frames={total} (~{:.0} min of one 60 Hz writer)",
        total as f64 / 3600.0
    );
    println!(
        "{:>8} {:>10} {:>10} {:>12} {:>12} {:>12}",
        "frames", "push µs", "pump µs", "save KB", "stateOnly KB", "sub pump µs"
    );

    let mut mark = total / 12;
    if mark == 0 {
        mark = 1;
    }
    let mut push_acc = std::time::Duration::ZERO;
    let mut wire_bytes = 0usize;
    for i in 0..total {
        let f = fake_frame(i);
        let t = Instant::now();
        host.chan_push("pong", &f).unwrap();
        push_acc += t.elapsed();
        // The wire delta this push becomes on the host, and the
        // subscriber's matching import, every frame rides this path.
        let delta = host
            .export_since(Some(literate_page::Page::vv_from_bytes(&sub_vv).unwrap()))
            .unwrap();
        wire_bytes += delta.len();
        sub_vv = host.vv_bytes();
        sub.import_update(&delta).unwrap();
        if (i + 1) % mark == 0 || i + 1 == total {
            let (_, pump_d) = pump(&mut host, "pong", &mut HashSet::new());
            // Subscriber's pump: its own doc has the same list.
            let (_, sub_d) = pump(&mut sub, "pong", &mut sub_seen);
            let save_kb = host.save().len() / 1024;
            let so_kb = host.export_state_only().unwrap().len() / 1024;
            println!(
                "{:>8} {:>10.1} {:>10.1} {:>12} {:>12} {:>12.1}",
                i + 1,
                push_acc.as_secs_f64() * 1e6 / mark as f64,
                pump_d.as_secs_f64() * 1e6,
                save_kb,
                so_kb,
                sub_d.as_secs_f64() * 1e6,
            );
            push_acc = std::time::Duration::ZERO;
        }
    }

    // `chan_seen`/`chanWireSeen` bookkeeping at the end: entries held.
    let mut all = HashSet::new();
    for f in host.chan_frames("pong") {
        all.insert(key(&f));
    }
    println!("chan_seen entries after {total} frames: {}", all.len());
    println!(
        "wire: {} B/frame avg export_since delta (raw frame was 200 B; +33% b64 on top)",
        wire_bytes / total.max(1)
    );
    // Fresh-subscriber join: import the state-only export cold.
    let bytes = host.export_state_only().unwrap();
    let t = Instant::now();
    let mut joiner = Page::bare();
    joiner.import_update(&bytes).unwrap();
    println!(
        "joiner: state-only import of {} KB took {:.1} ms",
        bytes.len() / 1024,
        t.elapsed().as_secs_f64() * 1e3
    );
}
