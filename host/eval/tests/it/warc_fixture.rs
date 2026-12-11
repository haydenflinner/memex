//! docs/warc.md Stage 6. The fetch door closes. A page's sources come
//! back from a WARC stream alone (`Page::import_warc`, the inverse of
//! `export_warc`): the program reads its data card from the imported
//! record, the result is checked, and the same program runs under the
//! deterministic simulator, no fetch anywhere, so a run is a pure
//! function of the page and the seed.

use literate_eval::{run_source, run_source_pages};
use literate_page::Page;

/// `MIM_STR` from web/src/datakit.ts.
fn mim_str(s: &str) -> String {
    format!(
        "\"{}\"",
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    )
}

/// The data source web/src/datakit.ts `dataSource` generates for one
/// `data-url` card, `data(name)` parses the body through `from_json`.
fn data_source(name: &str, json: &str) -> String {
    format!(
        r#"use std::polars::*;

fn __card_data_text(name: str) -> str! {{
    if name == {n} {{
        return {j}
    }}
    raise f"no data card named '{{name}}'"
}}

fn __card_data(name: str) -> DataFrame! {{
    if name == {n} {{
        return std::polars::from_json(__card_data_text(name)!)
    }}
    std::polars::from_csv(__card_data_text(name)!)
}}

fn data(name: str) -> DataFrame! {{ __card_data(name)! }}
"#,
        n = mim_str(name),
        j = mim_str(json)
    )
}

const RADARS: &str = r#"[
  {"country": "Austria", "latitude": "47.1575", "longitude": "10.2131", "startyear": "2007"},
  {"country": "Austria", "latitude": "47.9693", "longitude": "13.2496", "startyear": "1999"},
  {"country": "Belgium", "latitude": "50.9054", "longitude": "4.3946", "startyear": "1994"},
  {"country": "Croatia", "latitude": "", "longitude": "", "startyear": ""}
]"#;

/// A WARC stream holding the radars record, as an earlier page exported it.
fn exported_warc() -> Vec<u8> {
    let mut a = Page::new().unwrap();
    let tok = a.put_blob(RADARS.as_bytes()).unwrap();
    let hash = tok.strip_prefix("blob:").unwrap().to_string();
    let head = format!(
        "WARC/1.1\r\nWARC-Type: resource\r\nWARC-Target-URI: https://raw.githubusercontent.com/enram/aloftdata.eu/main/_data/OPERA_RADARS_DB.json\r\n\
         WARC-Date: 2024-02-27T23:00:00Z\r\nWARC-Record-ID: <urn:uuid:00000000-0000-4000-8000-000000000001>\r\n\
         WARC-Payload-Digest: blake3:{hash}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        RADARS.len()
    );
    a.put_fetch_record(&hash, &head).unwrap();
    a.add_card(
        0.0,
        0.0,
        400.0,
        "data",
        &format!("radars\ndata-url warc:x@0+1\ndata {tok}\n"),
    )
    .unwrap();
    a.export_warc()
}

/// The radars source a page reads, rebuilt from WARC records alone.
fn imported_json() -> String {
    let mut b = Page::new().unwrap();
    let got = b.import_warc(&exported_warc()).unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].0.ends_with("OPERA_RADARS_DB.json"), "{got:?}");
    let receipt = b.fetch_record(&got[0].1).expect("receipt filed");
    assert!(receipt.contains("WARC-Nina-Source: import"), "{receipt}");
    String::from_utf8(b.blob(&got[0].1).unwrap()).unwrap()
}

const QUERY: &str = r#"
fn radars() -> DataFrame! {
    query {
        data("radars")!
        derive lat = cast_float(latitude)
        derive since = cast_int(startyear)
        filter is_not_null(lat)
    }
}

/// Radars with a position.
fn radar_count() -> int! {
    let lats: [float] = radars()!.pull("lat")!;
    lats.len()
}
"#;

#[test]
fn a_page_reads_its_sources_from_warc_records_alone() {
    let json = imported_json();
    assert_eq!(
        json, RADARS,
        "the record's payload is the source, byte for byte"
    );
    let src = format!(
        "{}{QUERY}\ncheck radar_count()! == 3\ncheck radars()!.col_names().contains(\"since\")\n",
        data_source("radars", &json)
    );
    let r = run_source(&src);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    assert!(!r.results.is_empty());
    for c in &r.results {
        assert!(c.ok, "{}: {}", c.message, c.ok);
    }
}

#[test]
fn the_same_page_runs_under_the_simulator_without_a_fetch() {
    let json = imported_json();
    // each node reads the page's own data and publishes the row count
    // under its id; nothing in the program can reach a network
    let node = format!(
        "use chan;\n{}{QUERY}\nlet l = chan::open(\"rows\");\nl.map(\"n\").set(f\"{{l.id()}}\", radar_count()!);\nwhile !game::quitting() {{ game::yield_frame(); }}\n",
        data_source("radars", &json)
    );
    // sim::states already exposes each node's merged chan doc as plain
    // data; assert the value each node read (radar_count == 3), not only
    // convergence / no-network.
    let page = r#"use sim;

fn rows_ok(st: { {int} }) -> bool {
    let n = st["n"] ?? dict::new();
    let vs = n.values();
    if vs.len() != 2 { return false }
    for v in vs {
        if v != 3 { return false }
    }
    true
}

fn run(seed: int) -> bool {
    let s = sim::new("radar-node", 2, seed);
    sim::policy(s, 2, 2, 0, 0, true);
    sim::settle(s, 300);
    let states = sim::states(s, "rows");
    let ok = sim::converged(s, "rows") && states.len() == 2 && rows_ok(states[0]) && rows_ok(states[1]);
    sim::free(s);
    ok
}

check sim::seeds(6, run) == true
"#;
    let r = run_source_pages(page, &[("radar-node", node.as_str())]);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    assert!(!r.results.is_empty());
    for c in &r.results {
        assert!(c.ok, "{}: {}", c.message, c.ok);
    }
}
