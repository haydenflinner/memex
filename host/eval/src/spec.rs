//! The interpreter's callable surface as a content hash, and the per-page
//! "used surface" snapshot a compat check diffs.
//!
//! `spec_id()` answers "which std/game/sim library build wrote this
//! page". A page stores `{spec, used}` in `meta.mimas_spec`: `used` is
//! the `key → {sig, line}` map of every builtin the page resolved, taken
//! when it last solved. On open under a different spec, `spec_diff`
//! compares those stored sigs against today's manifest. A page whose
//! used surface is untouched re-stamps silently; a page calling a moved
//! builtin gets a named diagnostic ("`game::qr` was `fn(grid) -> int`,
//! now `fn(grid, int) -> int`"), not a mysterious compile error.

use std::collections::{BTreeMap, HashMap};

use api::{ApiAdt, ApiEntry, ApiVariantFields, Library, NativeId};
use serde_json::{json, Map, Value};
use shared::{
    AdtId, Ty,
    units::{Dim, DimTree},
};
use solve::{Resolutions, ResolvedDeclKind};

use crate::symbols::{idents, with_library};

/// `Ty`'s `Display` leaks internal var markers (`?mimas<3>`); renumber
/// the slots per signature to `T`, `U`, `V`, …. Stable to hash and
/// readable in a diff. Same normalization `api_reference` applies.
pub(crate) fn normalize_generics(sig: &str) -> String {
    const LETTERS: &[&str] = &["T", "U", "V", "W"];
    let mut slots: Vec<String> = Vec::new();
    let mut out = String::with_capacity(sig.len());
    let mut rest = sig;
    while let Some(at) = rest.find("?mimas<") {
        out.push_str(&rest[..at]);
        rest = &rest[at + "?mimas<".len()..];
        // skip the A/T kind letter, take the digits, drop the `>`
        rest = &rest[1..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        rest = rest[digits.len()..].strip_prefix('>').unwrap_or(rest);
        let idx = match slots.iter().position(|d| *d == digits) {
            Some(i) => i,
            None => {
                slots.push(digits);
                slots.len() - 1
            }
        };
        out.push_str(
            &LETTERS
                .get(idx)
                .map_or_else(|| format!("T{idx}"), |s| s.to_string()),
        );
    }
    out.push_str(rest);
    out
}

fn show_ty(ty: &Option<Ty>) -> String {
    ty.as_ref().map(|t| format!(": {t}")).unwrap_or_default()
}

fn show_dim(d: &Option<Dim>) -> String {
    d.map(|d| format!(" @{:?}", d)).unwrap_or_default()
}

fn show_dim_tree(d: &Option<DimTree>) -> String {
    d.as_ref().map(|d| format!(" @{}", d.name())).unwrap_or_default()
}

fn params_sig(names: &[String], tys: &[Option<Ty>], dims: &[Option<DimTree>]) -> String {
    names
        .iter()
        .zip(tys)
        .zip(dims.iter().chain(std::iter::repeat(&None)))
        .map(|((n, t), d)| format!("{n}{}{}", show_ty(t), show_dim_tree(d)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `module::` prefix for keys. Empty for prelude entries, so the key
/// reads `f:qr`/`t:Vec2`, not `f:::qr`.
fn scope(module: &[String]) -> String {
    if module.is_empty() {
        String::new()
    } else {
        format!("{}::", module.join("::"))
    }
}

/// Canonical `key → sig` for one library entry. Keys embed kind and
/// module so `f:game::qr` and `f:draw::qr` never collide; sigs render
/// the whole callable contract (param names, types, dims, mutates).
fn entry_pair(entry: &ApiEntry<()>) -> (String, String) {
    match entry {
        ApiEntry::Function(f) => {
            let key = format!("f:{}{}", scope(&f.module), f.name);
            let mut sig = format!(
                "fn {}({})",
                f.name,
                params_sig(&f.param_names, &f.parameters, &f.param_dims)
            );
            if let Some(ret) = &f.return_ty {
                sig.push_str(&format!(" -> {ret}"));
            }
            sig.push_str(&show_dim_tree(&f.return_dim));
            (key, normalize_generics(&sig))
        }
        ApiEntry::Method(m) => {
            let key = format!("m:{}::{}", m.recv_ty, m.name);
            let mut sig = format!(
                "fn {}.{}({})",
                m.recv_ty,
                m.name,
                params_sig(&m.param_names, &m.parameters, &m.param_dims)
            );
            if let Some(ret) = &m.return_ty {
                sig.push_str(&format!(" -> {ret}"));
            }
            sig.push_str(&show_dim_tree(&m.return_dim));
            if m.mutates_recv {
                sig.push_str("  // mutates");
            }
            (key, normalize_generics(&sig))
        }
        ApiEntry::Constant(c) => {
            // assoc constants key by receiver; free ones by module
            let scope = c
                .recv_ty
                .as_ref()
                .map(|r| format!("{r}::"))
                .unwrap_or_else(|| scope(&c.module));
            let key = format!("c:{scope}{}", c.name);
            (
                key,
                normalize_generics(&format!("let {}: {} = {:?}", c.name, c.ty, c.value)),
            )
        }
    }
}

/// `key → sig` for an ADT. Kind, every variant with its fields, and the
/// `op_overloads` flag (infix ops on the type are part of its contract).
fn adt_pair(adt: &ApiAdt) -> (String, String) {
    let key = format!("t:{}{}", scope(&adt.module), adt.name);
    let kind = match adt.kind {
        api::ApiAdtKind::Enum => "enum",
        api::ApiAdtKind::Struct => "struct",
    };
    let vars = adt
        .variants
        .iter()
        .map(|v| match &v.fields {
            ApiVariantFields::Unit => v.name.clone(),
            ApiVariantFields::Tuple(tys) => {
                format!(
                    "{}({})",
                    v.name,
                    tys.iter()
                        .map(|t| format!("{t}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            ApiVariantFields::Named(fields) => format!(
                "{}{{{}}}",
                v.name,
                fields
                    .iter()
                    .map(|(n, t, d)| format!("{n}: {t}{}", show_dim(d)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
        .collect::<Vec<_>>()
        .join(" | ");
    let mut sig = format!("{kind} {} = {vars}", adt.name);
    if adt.op_overloads {
        sig.push_str("  // op-overloads");
    }
    (key, normalize_generics(&sig))
}

/// The whole callable surface: `key → sig`, sorted. Cheap enough to
/// build per call (hundreds of entries). Callers that diff stamp once
/// per page open.
fn manifest(lib: &Library<()>) -> BTreeMap<String, String> {
    // Seed the thread-local name table so `Ty`'s `Display` renders adt
    // names instead of `<adt>` placeholders (same dance api_reference does).
    for adt in lib.adts() {
        shared::name_adt(adt.adt_id.index(), &adt.name);
    }
    let mut m = BTreeMap::new();
    for (_id, entry) in lib.natives() {
        let (k, s) = entry_pair(entry);
        m.insert(k, s);
    }
    for adt in lib.adts() {
        let (k, s) = adt_pair(adt);
        m.insert(k, s);
    }
    m
}

/// blake3 over the sorted `key=sig` lines, moves iff the callable
/// contract moves. Doc text is deliberately excluded: a docstring edit
/// isn't a breaking change.
pub fn spec_id() -> String {
    let man = with_library(manifest);
    let text = man
        .iter()
        .map(|(k, s)| format!("{k}={s}"))
        .collect::<Vec<_>>()
        .join("\n");
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// `{key → {sig, line}}` for every builtin `source` resolves. Decls
/// with no source span are the library's, not the page's. `Err` when the
/// page doesn't solve (the compat check then works off the stored
/// snapshot, which is the whole point of storing it).
pub fn used_surface(source: &str) -> Result<String, String> {
    with_library(|lib| {
        let loaded = solve::load_files([("page", source)], lib);
        if !loaded.errors.is_empty() {
            return Err(format!(
                "{} error(s): {}",
                loaded.errors.len(),
                loaded
                    .errors
                    .iter()
                    .map(|e| format!("{e:?}"))
                    .collect::<Vec<_>>()
                    .join(" | ")
                    .chars()
                    .take(400)
                    .collect::<String>()
            ));
        }
        let man = manifest(lib);
        let natives: HashMap<NativeId, &ApiEntry<()>> = lib.natives().collect();
        let adts: HashMap<AdtId, &ApiAdt> = lib.adts().iter().map(|a| (a.adt_id, a)).collect();
        let res = Resolutions::from(loaded.solver);
        // Bare-name index over constants, the solver gives const decls no
        // NativeId, so a used `pi` finds its manifest key by leaf name.
        let const_keys: HashMap<&str, Vec<&String>> =
            man.keys()
                .filter(|k| k.starts_with("c:"))
                .fold(HashMap::new(), |mut m, k| {
                    m.entry(k.rsplit("::").next().unwrap()).or_default().push(k);
                    m
                });
        let mut out = Map::new();
        // Only the page's own ast: `load_files` appends the built-in source
        // and the library's Nina modules behind it, and their idents resolve
        // to natives too, with spans into *their* text, not the page's.
        for ast in loaded.asts.iter().filter(|a| a.name() == "page") {
            for (node, span) in idents(ast) {
                let Some(&dec_id) = res.node_decs.get(&node) else {
                    continue;
                };
                let dec = &res.decs[dec_id];
                if !dec.location.span.is_empty() {
                    continue; // page code, not a builtin
                }
                let pair = match &dec.kind {
                    ResolvedDeclKind::Item {
                        native: Some(nid), ..
                    } => natives.get(nid).map(|e| entry_pair(e)),
                    ResolvedDeclKind::Adt(id) => adts.get(id).map(|a| adt_pair(a)),
                    ResolvedDeclKind::Variant { parent, .. } => {
                        adts.get(parent).map(|a| adt_pair(a))
                    }
                    ResolvedDeclKind::Constant(_) => const_keys
                        .get(dec.name.as_str())
                        .and_then(|ks| {
                            // Unique leaf → adopt. Ambiguous → try the one
                            // whose sig carries this decl's ty; else skip,
                            // an unverifiable entry must not diff as "gone".
                            if ks.len() == 1 {
                                return Some(ks[0]);
                            }
                            let ty = dec.ty.display(&res);
                            ks.iter()
                                .copied()
                                .find(|k| man[*k].contains(&format!(": {ty} =")))
                        })
                        .map(|k| (k.clone(), man[k].clone())),
                    _ => None,
                };
                let Some((key, sig)) = pair else { continue };
                let line = source[..span.start.min(source.len())].matches('\n').count() + 1;
                out.insert(key, json!({ "sig": sig, "line": line }));
            }
        }
        Ok(Value::Object(out).to_string())
    })
}

/// Diff a stored used-surface against today's manifest:
/// `[{key, was, now|null, line}]`, `now: null` means the builtin is
/// gone entirely. Empty = the page's used surface survived the spec
/// move; the caller re-stamps `meta.mimas_spec` and says nothing.
pub fn spec_diff(used_json: &str) -> String {
    let man = with_library(manifest);
    let stored: Map<String, Value> = serde_json::from_str(used_json).unwrap_or_default();
    let diffs: Vec<Value> = stored
        .iter()
        .filter_map(|(key, v)| {
            let was = v.get("sig")?.as_str()?.to_string();
            let line = v.get("line").and_then(|l| l.as_u64()).unwrap_or(0);
            match man.get(key) {
                Some(cur) if *cur == was => None,
                Some(cur) => Some(json!({"key": key, "was": was, "now": cur, "line": line})),
                None => Some(json!({"key": key, "was": was, "now": null, "line": line})),
            }
        })
        .collect();
    Value::Array(diffs).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_id_is_stable_and_nonempty() {
        let a = spec_id();
        let b = spec_id();
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn used_surface_picks_up_natives_not_locals() {
        let src = "fn double(n: int) -> int { n * 2 }\nlet v = Vec2 { x = 1.0, y = 2.0 }.len()\nlet q = (1.5).floor()\nlet p = std::math::PI\n";
        let used: Map<String, Value> = serde_json::from_str(&used_surface(src).unwrap()).unwrap();
        assert!(used.keys().any(|k| k == "m:Vec2::len"), "{used:?}");
        assert!(
            used.keys().any(|k| k == "t:Vec2" || k.ends_with("::Vec2")),
            "{used:?}"
        );
        assert!(used.keys().any(|k| k.contains("floor")), "{used:?}");
        assert!(used.keys().any(|k| k == "c:std::math::PI"), "{used:?}");
        assert!(!used.keys().any(|k| k.contains("double")), "{used:?}");
    }

    #[test]
    fn spec_diff_reports_changed_and_gone() {
        let src = "let v = Vec2 { x = 1.0, y = 2.0 }.len()\n";
        let used: Map<String, Value> = serde_json::from_str(&used_surface(src).unwrap()).unwrap();
        // untouched → no diffs
        assert_eq!(spec_diff(&Value::Object(used.clone()).to_string()), "[]");
        // bogus sig → "changed"; unknown key → "gone"
        let mut forged = used.clone();
        let k = used.keys().next().unwrap().clone();
        forged.insert(k.clone(), json!({"sig": "fn bogus()", "line": 1}));
        forged.insert(
            "f:gone::missing".to_string(),
            json!({"sig": "fn missing()", "line": 7}),
        );
        let diffs: Vec<Value> =
            serde_json::from_str(&spec_diff(&Value::Object(forged).to_string())).unwrap();
        assert_eq!(diffs.len(), 2, "{diffs:?}");
        assert!(diffs.iter().any(|d| d["key"] == k && d["now"].is_string()));
        assert!(diffs
            .iter()
            .any(|d| d["key"] == "f:gone::missing" && d["now"].is_null()));
    }

    #[test]
    fn only_the_page_counts_and_multibyte_text_is_safe() {
        // The library's own Nina modules load behind the page and use
        // natives of their own (polars, tensors, music); their spans
        // index *their* text. Counted against a page with `§` and `—`
        // in its comments, one landed inside a char and panicked.
        let src = "// the playground — §3.4 add_shipping — one thing here is wrong. fix it until the checks turn green.\nuse \"dcic-kit\";\n\n/// add shipping costs to an order total\nfn add_shipping(order_amt: float) -> float {\n    if order_amt <= 10.0 {\n        order_amt + 4.0\n    } else {\n        order_amt + 8.0\n    }\n}\n\ncheck add_shipping(10.0) == 10.0 + 4.0\ncheck add_shipping(3.95) == 3.95 + 4.0\ncheck add_shipping(20.0) == 20.0 + 8.0\ncheck add_shipping(10.01) == 10.01 + 8.0\n\n\n// the playground — §3.4 Booleans — the chapter's code, as it is. change it and watch the checks.\nuse \"dcic-kit\";\nfn show_comparisons() -> [bool] {\n    [3.95 <= 10.0, 20.0 <= 10.0, 3.95 > 20.0]\n}\nlet q = (1.5).floor()\n";
        let out = used_surface(src).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        assert!(
            keys.iter()
                .all(|k| !k.contains("polars") && !k.contains("music") && !k.contains("Tensor")),
            "{keys:?}"
        );
        assert!(keys.iter().any(|k| k.contains("floor")), "{keys:?}");
        assert!(
            v.as_object()
                .unwrap()
                .values()
                .any(|e| e["line"].as_u64() == Some(24)),
            "{out}"
        );
    }

    #[test]
    fn unresolvable_source_is_err_not_empty() {
        assert!(used_surface("let = ").is_err());
    }
}
