//! The carry set — `host/web/src/carry.ts` ported. A person's
//! bookshelf manifest lives as `carry.<field>` / `carry.<field>.<key>`
//! meta entries in one doc on the index roster, so devices merge the
//! shelf by plain CRDT import instead of a whole-blob overwrite.
//!
//! `Bookshelf` here keeps the fields the thin core needs; the wire
//! entries carry all of `SHELF_FIELDS` so writes from a real app merge
//! with ours losslessly.

use literate_page::Page;
use serde_json::{Map, Value};

pub const CARRY_PREFIX: &str = "carry.";

/// `SHELF_FIELDS` verbatim — a field not on this list never persists.
pub const SHELF_FIELDS: &[&str] = &[
    "order", "current", "names", "gone", "librarySpawn", "pub", "thumbs", "spot", "prop",
    "patchCur", "book", "bookVer", "livePos", "vizPins", "vizHidden", "atlasIds", "rosters",
    "social",
];

/// Record-shaped fields stored one entry per key.
fn is_record(f: &str) -> bool {
    matches!(
        f,
        "names" | "gone" | "pub" | "thumbs" | "spot" | "prop" | "patchCur" | "book" | "livePos"
            | "rosters" | "social"
    )
}

/// Whole-field shapes: `order`/`vizPins`/`vizHidden` are arrays,
/// `current`/`librarySpawn`/`atlasIds` objects or strings, everything
/// else a version number.
fn shape_ok(f: &str, v: &Value) -> bool {
    match f {
        "order" | "vizPins" | "vizHidden" => v.is_array(),
        "current" | "librarySpawn" => v.is_string(),
        "atlasIds" => v.is_object(),
        _ => v.is_number(),
    }
}

/// The manifest as data — the thin client's whole "what does the
/// user's desk hold" model.
#[derive(Debug, Clone, Default)]
pub struct Shelf {
    pub order: Vec<String>,
    pub current: String,
    /// local id → page name.
    pub names: Map<String, Value>,
    /// local id → page roster id.
    pub rosters: Map<String, Value>,
    /// Every other materialized field, verbatim JSON.
    pub rest: Map<String, Value>,
}

/// `materializeCarry`: fold `carry.*` meta entries into a shelf.
/// Record fields collect `carry.<f>.<k>` into a map; split at the
/// field prefix, never the last dot (keys may contain dots).
pub fn materialize(h: &Page) -> Shelf {
    let mut shelf = Shelf::default();
    for key in h.meta_keys() {
        let Some(rest) = key.strip_prefix(CARRY_PREFIX) else { continue };
        let dot = rest.find('.');
        let f = match dot {
            None => rest,
            Some(d) => &rest[..d],
        };
        if !SHELF_FIELDS.contains(&f) {
            continue;
        }
        let v: Value = match h.meta_get(&key).ok().flatten() {
            Some(raw) if !raw.is_empty() => match serde_json::from_str(&raw) {
                Ok(v) => v,
                Err(_) => continue,
            },
            _ => continue,
        };
        match (f, dot) {
            ("order", None) => {
                if v.is_array() {
                    shelf.order = v
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect();
                }
            }
            ("current", None) => {
                if let Some(s) = v.as_str() {
                    shelf.current = s.to_string();
                }
            }
            ("names", Some(d)) => {
                shelf.names.insert(rest[d + 1..].to_string(), v);
            }
            ("names", None) => {
                if let Some(rec) = v.as_object() {
                    for (k, x) in rec {
                        shelf.names.insert(k.clone(), x.clone());
                    }
                }
            }
            ("rosters", Some(d)) => {
                shelf.rosters.insert(rest[d + 1..].to_string(), v);
            }
            ("rosters", None) => {
                if let Some(rec) = v.as_object() {
                    for (k, x) in rec {
                        shelf.rosters.insert(k.clone(), x.clone());
                    }
                }
            }
            (_, Some(d)) => {
                let rec = shelf.rest.entry(f.to_string()).or_insert_with(|| Value::Object(Map::new()));
                if let Some(rec) = rec.as_object_mut() {
                    rec.insert(rest[d + 1..].to_string(), v);
                }
            }
            (_, None) => {
                if is_record(f) {
                    if let Some(rec) = v.as_object() {
                        let dst = shelf
                            .rest
                            .entry(f.to_string())
                            .or_insert_with(|| Value::Object(Map::new()));
                        if let Some(dst) = dst.as_object_mut() {
                            for (k, x) in rec {
                                dst.insert(k.clone(), x.clone());
                            }
                        }
                    }
                } else if shape_ok(f, &v) {
                    shelf.rest.insert(f.to_string(), v);
                }
            }
        }
    }
    shelf
}

/// `writeCarry`: diff `shelf`'s fields into the doc; absent entries
/// and dropped record keys write the empty string (cleared). Returns
/// true when the doc moved.
pub fn write(h: &mut Page, shelf: &Shelf) -> bool {
    let mut changed = false;
    let live: Vec<String> = h.meta_keys();
    let mut put = |key: &str, enc: &str| {
        let cur = h.meta_get(key).ok().flatten();
        if cur.as_deref() == Some(enc) || (cur.is_none() && enc.is_empty()) {
            return;
        }
        if h.meta_set(key, enc).is_ok() {
            changed = true;
        }
    };
    for f in SHELF_FIELDS {
        let pref = format!("{CARRY_PREFIX}{f}");
        if !is_record(f) {
            let v = match *f {
                "order" => Value::Array(shelf.order.iter().map(|s| json_str(s)).collect()),
                "current" => Value::String(shelf.current.clone()),
                _ => shelf.rest.get(*f).cloned().unwrap_or(Value::Null),
            };
            let enc = if v.is_null() { String::new() } else { v.to_string() };
            put(&pref, &enc);
            continue;
        }
        let rec = match *f {
            "names" => &shelf.names,
            "rosters" => &shelf.rosters,
            _ => match shelf.rest.get(*f).and_then(Value::as_object) {
                Some(m) => m,
                None => &Map::new(),
            },
        };
        for k in &live {
            if let Some(kk) = k.strip_prefix(&format!("{pref}.")) {
                if !rec.contains_key(kk) {
                    put(k, "");
                }
            }
        }
        for (k, v) in rec {
            put(&format!("{pref}.{k}"), &v.to_string());
        }
    }
    changed
}

fn json_str(s: &str) -> Value {
    Value::String(s.to_string())
}
