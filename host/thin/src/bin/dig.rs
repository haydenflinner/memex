//! Offline sealed-log dig: load a thin-state.json, rebuild the keyring
//! from its roster ops, then open every held envelope and grep the
//! plaintext deltas for a needle. For "was X ever on the wire" hunts
//! where no replica materialized the frame.
//!
//! usage: dig <thin-state.json> <needle> [roster-prefix]

use literate_seal::unb64;
use literate_seal_wasm::keyring::Keyring;
use serde_json::Value;
use std::collections::BTreeMap;

fn main() -> Result<(), String> {
    let path = std::env::args().nth(1).ok_or("need state path")?;
    let needle = std::env::args().nth(2).unwrap_or_else(|| "C-007".into());
    let filter = std::env::args().nth(3);

    let st: Value = serde_json::from_slice(&std::fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let devsec = st["device_secret"].as_str().ok_or("no device_secret")?;
    let mut kr = Keyring::new(devsec).map_err(|e| e)?;
    if let Some(kc) = st["keycard"].as_str() {
        let _ = kr.set_keycard(kc);
    }
    if let Some(p) = st["person"].as_str() {
        kr.set_person(p);
    }

    // Replay roster ops, parking `need <id>` failures for later passes —
    // same dependency-order problem the thin has at boot.
    let rosters: BTreeMap<String, Vec<Value>> =
        serde_json::from_value(st["rosters"].clone()).unwrap_or_default();
    let mut pending: BTreeMap<String, Vec<Value>> = rosters;
    for _ in 0..8 {
        if pending.is_empty() {
            break;
        }
        let keys: Vec<String> = pending.keys().cloned().collect();
        for id in keys {
            let ops = pending.get(&id).cloned().unwrap_or_default();
            let js = Value::Array(ops.clone()).to_string();
            match kr.apply(&id, &js) {
                Ok(_) => {
                    pending.remove(&id);
                }
                Err(e) if e.starts_with("need ") => {}
                Err(_) => {
                    pending.remove(&id);
                }
            }
        }
    }
    eprintln!("dig: {} rosters still pending", pending.len());

    let logs: BTreeMap<String, Vec<String>> =
        serde_json::from_value(st["logs"].clone()).unwrap_or_default();
    let mut opened = 0usize;
    let mut hits = 0usize;
    for (roster, envs) in &logs {
        if let Some(f) = &filter {
            if !roster.starts_with(f.as_str()) {
                continue;
            }
        }
        for (i, b) in envs.iter().enumerate() {
            let Ok(env) = unb64(b) else { continue };
            match kr.open(roster, &env) {
                Ok(o) => {
                    opened += 1;
                    if let Some(pos) = find(&o.delta, needle.as_bytes()) {
                        hits += 1;
                        let lo = pos.saturating_sub(200);
                        let hi = (pos + 400).min(o.delta.len());
                        let ctx = String::from_utf8_lossy(&o.delta[lo..hi]);
                        println!(
                            "HIT roster={:.12} env={} person={:.12} device={:.12} admin={}\n  …{}…\n",
                            roster, i, o.person, o.device, o.admin, ctx
                        );
                    }
                }
                Err(e) => eprintln!("open fail {:.12} env={}: {}", roster, i, e),
            }
        }
    }
    eprintln!("dig: {} envs opened, {} hits for {:?}", opened, hits, needle);
    Ok(())
}

fn find(hay: &[u8], n: &[u8]) -> Option<usize> {
    hay.windows(n.len()).position(|w| w == n)
}
