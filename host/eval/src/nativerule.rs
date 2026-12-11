//! The native signature rule (H14), checked over every native the host
//! installs (`runtime::install`, the notebook set, which is the full
//! set). A host native a page calls should read the same way as its
//! neighbours:
//!
//! 1. **Position first.** A native with `x` and `y` takes them as one
//!    adjacent pair, `x` before `y`.
//! 2. **Trailing optionals.** No required parameter after an optional
//!    (`T?`) one.
//! 3. **Units on every coordinate.** In the drawing and page modules
//!    (`game`, `host`, `page`, `layout`), a parameter named `x`, `y`,
//!    `x2`, `y2`, `w` or `h` of type `float` declares its dimension
//!    (`PxRight`, `PxDown`, `Px`, …), so the checker refuses a plain
//!    number. Math types (`Vec2`, `Spline`, `float.atan2`) and physics
//!    modules keep plain numbers.
//! 4. **Colours through `ColorArg`.** A `fill`, `stroke`, `color` or
//!    `col` parameter is a `ColorArg` (any colour spelling), never a
//!    bare `str`.
//! 5. **No `set_` without its getter.** A `set_foo` native has a `foo`
//!    beside it in the same module.
//!
//! Today's violations sit in `nativerule_allow.txt`, one per line. The
//! test fails on a violation not in that list, and on a listed line that
//! no longer happens, so the list only shrinks.
// r[impl eval.native-rule]



/// One native's signature as the rule reads it.
pub struct NativeSig {
    /// `module::name`, or `Recv.name` for a method.
    pub path: String,
    pub module: String,
    pub name: String,
    /// (name, type as shown, declares a dimension)
    pub params: Vec<(String, String, bool)>,
}

/// Every installed native, functions and methods.
pub fn native_sigs() -> Vec<NativeSig> {
    let mut vm = lina::vm::Vm::new();
    let lib = vm.install_library(|api| {
        crate::runtime::install(api, crate::runtime::Runtime::Notebook);
    });
    for adt in lib.adts() {
        shared::name_adt(adt.adt_id.index(), &adt.name);
    }
    let show = |t: &Option<lina::Ty>| t.as_ref().map(|t| format!("{t}")).unwrap_or_default();
    let mut out = Vec::new();
    for (_id, entry) in lib.natives() {
        match entry {
            api::ApiEntry::Function(f) => {
                let module = f.module.join("::");
                out.push(NativeSig {
                    path: if module.is_empty() { f.name.clone() } else { format!("{module}::{}", f.name) },
                    module,
                    name: f.name.clone(),
                    params: f
                        .param_names
                        .iter()
                        .zip(&f.parameters)
                        .zip(&f.param_dims)
                        .map(|((n, t), d)| (n.clone(), show(t), d.is_some()))
                        .collect(),
                });
            }
            api::ApiEntry::Method(m) => {
                let recv = format!("{}", m.recv_ty);
                out.push(NativeSig {
                    path: format!("{recv}.{}", m.name),
                    module: recv,
                    name: m.name.clone(),
                    params: m
                        .param_names
                        .iter()
                        .zip(&m.parameters)
                        .zip(&m.param_dims)
                        .map(|((n, t), d)| (n.clone(), show(t), d.is_some()))
                        .collect(),
                });
            }
            api::ApiEntry::Constant(_) => {}
        }
    }
    out
}

/// The rule's violations over `sigs`, one line each:
/// `path: rule: detail`.
pub fn violations(sigs: &[NativeSig]) -> Vec<String> {
    let mut out = Vec::new();
    let names: std::collections::HashSet<(String, String)> =
        sigs.iter().map(|s| (s.module.clone(), s.name.clone())).collect();
    for s in sigs {
        let pos = |n: &str| s.params.iter().position(|p| p.0 == n);
        // 1. position first: `x`, `y` adjacent, in that order
        if let (Some(x), Some(y)) = (pos("x"), pos("y")) {
            if y != x + 1 {
                out.push(format!("{}: position: x and y are not an adjacent (x, y) pair", s.path));
            }
        }
        // 2. trailing optionals
        let mut seen_opt = None;
        for (n, t, _) in &s.params {
            if t.ends_with('?') {
                seen_opt.get_or_insert(n.clone());
            } else if let Some(o) = &seen_opt {
                out.push(format!("{}: optional: `{n}` is required after optional `{o}`", s.path));
                break;
            }
        }
        // 3. units on every coordinate, in the drawing and page modules
        let drawing = matches!(s.module.as_str(), "game" | "host" | "page" | "layout");
        for (n, t, dim) in s.params.iter().filter(|_| drawing) {
            if matches!(n.as_str(), "x" | "y" | "x2" | "y2" | "w" | "h") && t == "float" && !dim {
                out.push(format!("{}: units: `{n}` is a plain float", s.path));
            }
        }
        // 4. colours through ColorArg
        for (n, t, _) in &s.params {
            if matches!(n.as_str(), "fill" | "stroke" | "color" | "col") && t == "str" {
                out.push(format!("{}: color: `{n}` is a str, not a ColorArg", s.path));
            }
        }
        // 5. no setter without its getter
        if let Some(field) = s.name.strip_prefix("set_") {
            if !names.contains(&(s.module.clone(), field.to_string())) {
                out.push(format!("{}: setter: no `{field}` beside `set_{field}`", s.path));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALLOW: &str = include_str!("nativerule_allow.txt");

    /// The rule holds for every installed native, less the listed
    /// violations; the list holds no line that no longer happens.
    // r[verify eval.native-rule]
    #[test]
    fn natives_follow_the_signature_rule() {
        let got = violations(&native_sigs());
        let allow: std::collections::BTreeSet<&str> =
            ALLOW.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
        let new: Vec<&String> = got.iter().filter(|v| !allow.contains(v.as_str())).collect();
        let gone: Vec<&&str> = allow.iter().filter(|a| !got.iter().any(|g| g == *a)).collect();
        assert!(
            new.is_empty() && gone.is_empty(),
            "new violations (fix them, or add them to nativerule_allow.txt with a reason):\n{}\n\
             listed lines that no longer happen (delete them):\n{}",
            new.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"),
            gone.iter().map(|s| **s).collect::<Vec<_>>().join("\n"),
        );
    }

    #[test]
    fn the_rule_catches_each_kind() {
        let sig = |name: &str, params: &[(&str, &str, bool)]| NativeSig {
            path: format!("game::{name}"),
            module: "game".into(),
            name: name.into(),
            params: params.iter().map(|(n, t, d)| (n.to_string(), t.to_string(), *d)).collect(),
        };
        let v = violations(&[
            sig("a", &[("y", "float", true), ("x", "float", true)]),
            sig("b", &[("size", "float?", false), ("name", "str", false)]),
            sig("c", &[("x", "float", false)]),
            sig("d", &[("fill", "str", false)]),
            sig("set_e", &[]),
            sig("ok", &[("x", "float", true), ("y", "float", true), ("fill", "", false), ("n", "int?", false)]),
        ]);
        let rules: Vec<&str> = v.iter().map(|l| l.split(": ").nth(1).unwrap()).collect();
        assert_eq!(rules, ["position", "optional", "units", "color", "setter"], "{v:#?}");
    }
}
