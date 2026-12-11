//! Content-addressed cache runtime semantics.
// r[verify page.cache]
// r[verify page.cache.key]
// r[verify page.cache.absent]
// r[verify page.cache.exact]

use literate_eval::run_source;

#[test]
fn cache_put_get_is_exactly_keyed() {
    let report = run_source(r#"let k = cache::key("probe.v1", "{\"x\":1}")
check cache::get(k) == null
check (cache::put(k, "{\"answer\":\"exact\"}") absolve |_e| { false })
check cache::get(k)! == "{\"answer\":\"exact\"}"
"#);
    assert!(report.ok(), "{}", report.summary());
}

#[test]
fn json_float_parse_is_bit_exact() {
    let report = run_source(r#"use std::parse;
check parse::from_json("-0.42999935150146484")!.float_or(0.0) == -0.42999935150146484
"#);
    assert!(report.ok(), "{}", report.summary());
}
