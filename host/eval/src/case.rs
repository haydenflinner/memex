//! Word-casing `str` methods, `Case` strategies, and bundled `enum-kit`.
//!
//! Installed into every Nina runtime by [`crate::runtime::install`] so every
//! page gets `to_pascal`, `to_camel`, `to_dash`, `to_kebab`, `to_all_caps`,
//! `to_screaming_snake`, `enum Case`, and `pact EnumStr` automatically.
//! Pages that want the `enum_str!` derivation macro write `use "enum-kit";`,
//! which resolves via [`bundled_kit`] in every host when no local override
//! exists.

use heck::{ToKebabCase, ToLowerCamelCase, ToShoutySnakeCase, ToUpperCamelCase};
use lina::native;
use lina::vm::api::Api;

/// Shipped Mimas source for `enum Case`, `format_case`, and `pact EnumStr`.
pub const ENUM_STR_SRC: &str = include_str!("enum_str.lina");

/// Bundled `enum-kit` source (`use "enum-kit";`), also shipped as a lesson page.
pub const ENUM_KIT_SRC: &str = include_str!("../../web/lessons/enum-kit.lina");

/// Bundled `rec-kit` source (`use "rec-kit";`), also shipped as a lesson page.
pub const REC_KIT_SRC: &str = include_str!("../../web/lessons/rec-kit.lina");

/// Resolve a bundled Nina kit by lowercase include name when the caller's own
/// resolver does not override it.
pub fn bundled_kit(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "enum-kit" => Some(ENUM_KIT_SRC),
        "rec-kit" => Some(REC_KIT_SRC),
        _ => None,
    }
}

/// Install the casing `str` methods and the shipped `<enum_str>` source.
pub(crate) fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.add_method(to_pascal);
    api.add_method(to_camel);
    api.add_method(to_dash);
    api.add_method(to_kebab);
    api.add_method(to_all_caps);
    api.add_method(to_screaming_snake);
    api.library.add_source("<enum_str>", ENUM_STR_SRC);
}

#[native]
#[effects()]
/// Returns `s` in `PascalCase` (`"first_name".to_pascal() == "FirstName"`).
fn to_pascal(s: &str) -> String {
    s.to_upper_camel_case()
}

#[native]
#[effects()]
/// Returns `s` in `camelCase` (`"FirstName".to_camel() == "firstName"`).
fn to_camel(s: &str) -> String {
    s.to_lower_camel_case()
}

#[native]
#[effects()]
/// Returns `s` in `dash-case` (`"FirstName".to_dash() == "first-name"`).
fn to_dash(s: &str) -> String {
    s.to_kebab_case()
}

#[native]
#[effects()]
/// Alias for `to_dash` (`"FirstName".to_kebab() == "first-name"`).
fn to_kebab(s: &str) -> String {
    s.to_kebab_case()
}

#[native]
#[effects()]
/// Returns `s` in `ALL_CAPS` (`"FirstName".to_all_caps() == "FIRST_NAME"`).
fn to_all_caps(s: &str) -> String {
    s.to_shouty_snake_case()
}

#[native]
#[effects()]
/// Alias for `to_all_caps` (`"FirstName".to_screaming_snake() == "FIRST_NAME"`).
fn to_screaming_snake(s: &str) -> String {
    s.to_shouty_snake_case()
}

#[cfg(test)]
mod tests {
    use crate::{run_source, splice_includes};

    fn assert_all_checks(src: &str, min_checks: usize) {
        let report = run_source(src);
        assert!(
            report.compile_error.is_none(),
            "compile error: {:?}",
            report.compile_error
        );
        assert!(
            report.compile_warnings.is_empty(),
            "warnings: {:?}",
            report.compile_warnings
        );
        assert!(
            report.top_level_error.is_none(),
            "top-level error: {:?}",
            report.top_level_error
        );
        for r in &report.results {
            assert!(
                r.ok,
                "check failed on line {} ({}): {:?}",
                r.check.line, r.check.name, r.message
            );
        }
        assert!(
            report.results.len() >= min_checks,
            "expected at least {min_checks} checks, got {}",
            report.results.len()
        );
    }

    #[test]
    fn bundled_case_methods_and_pact_work_without_includes() {
        let src = r#"
check "first_name".to_pascal() == "FirstName"
check "FirstName".to_camel() == "firstName"
check "FirstName".to_dash() == "first-name"
check "FirstName".to_kebab() == "first-name"
check "FirstName".to_snake() == "first_name"
check "FirstName".to_all_caps() == "FIRST_NAME"
check "FirstName".to_screaming_snake() == "FIRST_NAME"

check Case::PascalCase.format("read_only_access") == "ReadOnlyAccess"
check Case::CamelCase.format("ReadOnlyAccess") == "readOnlyAccess"
check Case::DashCase.format("ReadOnlyAccess") == "read-only-access"
check Case::SnakeCase.format("ReadOnlyAccess") == "read_only_access"
check Case::AllCaps.format("ReadOnlyAccess") == "READ_ONLY_ACCESS"

check Case::DashCase.to_str() == "dash-case"
check Case::from_str("dash-case") == Case::DashCase
check Case::from_str("kebab-case") == Case::DashCase
check Case::from_str("ALL_CAPS") == Case::AllCaps
check Case::from_str("nope") == null
check Case::all().len() == 5
"#;
        assert_all_checks(src, 18);
    }

    #[test]
    fn enum_kit_resolves_and_runs_all_five_strategies() {
        assert_all_checks(super::ENUM_KIT_SRC, 30);
    }

    #[test]
    fn enum_kit_resolves_automatically_through_splice_includes() {
        let page = r#"
use "enum-kit";

enum AccessLevel { ReadOnly, WriteLocal, AdminAll }
enum_str!(AccessLevel, dash-case)

check AccessLevel::ReadOnly.to_str() == "read-only"
check AccessLevel::from_str("write-local") == AccessLevel::WriteLocal
check AccessLevel::from_str("read_only") == null
check AccessLevel::AdminAll.to_str_as(Case::AllCaps) == "ADMIN_ALL"
check AccessLevel::from_str_as("readOnly", Case::CamelCase) == AccessLevel::ReadOnly
check AccessLevel::is_valid("admin-all")
check !AccessLevel::is_valid("root")
"#;
        let spliced =
            splice_includes(page, |_| None).expect("enum-kit should resolve via fallback");
        assert_all_checks(&spliced, 8);
    }

    #[test]
    fn enum_str_rejects_payload_variants_at_compile_time() {
        let page = r#"
use "enum-kit";
enum WithPayload { Unit, Tagged(int) }
enum_str!(WithPayload, snake_case)
"#;
        let spliced =
            splice_includes(page, |_| None).expect("enum-kit should resolve via fallback");
        let report = run_source(&spliced);
        assert!(
            report.compile_error.is_some(),
            "expected payload enum to fail compilation under enum_str!"
        );
    }

    #[test]
    fn enum_str_law_catches_casing_collision() {
        let page = r#"
use "enum-kit";
enum Clash { HttpServer, HTTPServer }
enum_str!(Clash, snake_case)
"#;
        let spliced =
            splice_includes(page, |_| None).expect("enum-kit should resolve via fallback");
        let report = run_source(&spliced);
        assert!(
            report.compile_error.is_none(),
            "compile error: {:?}",
            report.compile_error
        );
        assert!(
            report.results.iter().any(|r| !r.ok),
            "expected EnumStr roundtrip law to fail on colliding variants"
        );
    }

    #[test]
    fn str_strip_and_split_once_helpers_and_macro_comprehensions_work() {
        let src = r###"
check "## hero".strip_prefix("## ") == "hero"
check "hero".strip_prefix("## ") == null
check "page.memex".strip_suffix(".memex") == "page"
check "page.memex".strip_suffix(".md") == null
check "key: a:b".split_once(": ") == ("key", "a:b")
check "nope".split_once(": ") == null
check "a::b::c".rsplit_once("::") == ("a::b", "c")
check "nope".rsplit_once("::") == null

macro doubled($xs:expr) { [v * 2 for v in $xs] }
macro labelled($xs:expr) { [f"{v}" for v in $xs] }
macro grid($xs:expr, $ys:expr) { [[x + y for y in $ys] for x in $xs] }
let v = 99
let x = 77
check doubled!([1, 2, 3]) == [2, 4, 6]
check labelled!([1, 2]) == ["1", "2"]
check grid!([10, 20], [1, 2]) == [[11, 12], [21, 22]]
check v + x == 176
"###;
        assert_all_checks(src, 12);
    }
}
