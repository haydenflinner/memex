//! Live Nina `.memex` repository architecture map generator (`nina-map export-lit`).
//!
//! Emits a self-contained, STE80-clean `.memex` page backed by real SQLite graph and vector-space
//! data, live `#m.*` Typst bindings, Mimas `check` assertions, and five live `Img` vector diagrams
//! (including a 2D PCA semantic+structural repository constellation).

use crate::analyze::build_refactor_manifest;
use crate::map::{run_map, run_stats};
use crate::vectors::{load_clusters, load_constellation_points};
use rusqlite::Connection;
use std::fmt::Write;
use std::fs;
use std::path::Path;

fn csv_safe(s: &str) -> String {
    s.replace(',', ";")
        .replace('\n', " ")
        .replace('\r', "")
        .replace('"', "'")
}

pub fn render_code_map_lit(conn: &Connection, db_path: &Path) -> Result<String, String> {
    let map = run_map(conn, None)?;
    let stats = run_stats(conn, db_path)?;
    let clusters = load_clusters(conn);
    let points = load_constellation_points(conn, 36);
    let manifest = build_refactor_manifest(conn)?;

    let mut out = String::with_capacity(24_576);

    writeln!(
        out,
        r#"#align(center)[
  #text(size: 20pt, weight: "bold")[Nina Code Knowledge Graph]
  #v(2pt)
  #text(size: 13pt)[Live repository map, 2D vector constellation, boundaries, hubs, and spec coverage]
]
#v(2pt)
#rect(width: 100%, height: 1.2pt, fill: luma(60))

This page reads live metrics from the SQLite code knowledge graph (`host/code-graph`, binary `nina-map`). Run `nina-map export-lit --out host/web/lessons/code-map.memex` to refresh every data table, check, and diagram below from the indexed repository.

The index holds *#m.total_files_txt files* (*#m.corpus_files_txt* quarantined corpus files), *#m.total_loc_k_txt k lines of code*, and *#m.total_symbols_txt symbols*. It maps *#m.total_edges_txt graph edges*, *#m.vector_files_txt file vectors* (*#m.vector_dim_txt dims*), and *#m.spec_rules_txt spec rules* across *#m.sub_count subsystems*. Direct markers cover *#m.spec_impl_pct_txt%* (`r[impl]`) and *#m.spec_verify_pct_txt%* (`r[verify]`). Transitive `spec_refines` coverage reaches *#m.spec_eff_impl_pct_txt%* (`r[impl]`) and *#m.spec_eff_verify_pct_txt%* (`r[verify]`).

== 1 Repository summary"#
    )
    .unwrap();

    // Table 1: repo_summary
    writeln!(out, "\n```data").unwrap();
    writeln!(out, "repo_summary").unwrap();
    writeln!(out, "metric,value").unwrap();
    writeln!(out, "files,{}", stats.files).unwrap();
    writeln!(out, "corpus_files,{}", stats.corpus_files).unwrap();
    writeln!(out, "corpus_loc,{}", stats.corpus_loc).unwrap();
    writeln!(out, "loc,{}", stats.loc).unwrap();
    writeln!(out, "symbols,{}", stats.symbols).unwrap();
    writeln!(out, "edges,{}", stats.edges).unwrap();
    writeln!(out, "vector_files,{}", stats.vector_files).unwrap();
    writeln!(out, "vector_dim,{}", stats.vector_dim).unwrap();
    writeln!(out, "spec_rules,{}", stats.spec_rules).unwrap();
    writeln!(out, "spec_impl_covered,{}", stats.spec_impl_covered).unwrap();
    writeln!(out, "spec_verify_covered,{}", stats.spec_verify_covered).unwrap();
    writeln!(out, "spec_eff_impl_covered,{}", stats.spec_effective_impl_covered).unwrap();
    writeln!(out, "spec_eff_verify_covered,{}", stats.spec_effective_verify_covered).unwrap();
    writeln!(out, "subsystems,{}", map.subsystems.len()).unwrap();
    writeln!(out, "```").unwrap();

    // Table 2: subsystems (top 18 by LOC)
    writeln!(out, "\n== 2 Subsystem architecture\n").unwrap();
    writeln!(
        out,
        "Each row groups tracked files by subsystem and counts symbols, lines of code, and cross-subsystem edges.\n"
    )
    .unwrap();
    writeln!(out, "```data").unwrap();
    writeln!(out, "subsystems").unwrap();
    writeln!(out, "subsystem,primary_lang,files,loc,symbols,in_edges,out_edges,spec_impls,spec_verifies").unwrap();
    for s in map.subsystems.iter().take(18) {
        writeln!(
            out,
            "{},{},{},{},{},{},{},{},{}",
            csv_safe(&s.subsystem),
            csv_safe(&s.primary_lang),
            s.files,
            s.loc,
            s.symbols,
            s.in_edges,
            s.out_edges,
            s.spec_impls,
            s.spec_verifies
        )
        .unwrap();
    }
    if map.subsystems.is_empty() {
        writeln!(out, "root,other,0,0,0,0,0,0,0").unwrap();
    }
    writeln!(out, "```").unwrap();

    // Table 3: cross_boundaries
    writeln!(out, "\n== 3 Cross-language boundaries\n").unwrap();
    writeln!(
        out,
        "Edges connect Rust crates, WASM bindings, Mimas sources, `tsgen` outputs, TypeScript and Svelte modules, and Typst spec rules.\n"
    )
    .unwrap();
    writeln!(out, "```data").unwrap();
    writeln!(out, "cross_boundaries").unwrap();
    writeln!(out, "boundary,edge_kind,count,source_langs,target_langs").unwrap();
    for b in &map.boundaries {
        writeln!(
            out,
            "{},{},{},{},{}",
            csv_safe(&b.boundary),
            csv_safe(&b.edge_kind),
            b.count,
            csv_safe(&b.source_langs),
            csv_safe(&b.target_langs)
        )
        .unwrap();
    }
    if map.boundaries.is_empty() {
        writeln!(out, "Internal Imports,imports,0,any,any").unwrap();
    }
    writeln!(out, "```").unwrap();

    // Table 4: top_hubs (top 14 highest blast-radius non-corpus files)
    writeln!(out, "\n== 4 Top blast-radius hubs\n").unwrap();
    writeln!(
        out,
        "Files with high incoming edge counts sit at the center of dependency graphs. Edits to these files propagate farthest across the repository.\n"
    )
    .unwrap();
    writeln!(out, "```data").unwrap();
    writeln!(out, "top_hubs").unwrap();
    writeln!(out, "file_path,lang,subsystem,in_degree,out_degree,loc").unwrap();
    for h in map.top_hubs.iter().take(14) {
        writeln!(
            out,
            "{},{},{},{},{},{}",
            csv_safe(&h.file_path),
            csv_safe(&h.lang),
            csv_safe(&h.subsystem),
            h.in_degree,
            h.out_degree,
            h.loc
        )
        .unwrap();
    }
    if map.top_hubs.is_empty() {
        writeln!(out, "none,other,root,0,0,0").unwrap();
    }
    writeln!(out, "```").unwrap();

    // Table 5: vector_clusters (K-means clusters in 192-dim hybrid space)
    writeln!(out, "\n== 5 Vector-space clusters and 2D constellation\n").unwrap();
    writeln!(
        out,
        "Every file sits in a 320-dimension vector space (256 lexical IDF dimensions plus 64 graph-neighborhood dimensions). Centered PCA projects those vectors onto 2D canvas coordinates.\n"
    )
    .unwrap();
    writeln!(out, "```data").unwrap();
    writeln!(out, "vector_clusters").unwrap();
    writeln!(out, "cluster_id,label,dominant_subsystem,primary_lang,files,loc,cx,cy").unwrap();
    for c in clusters.iter().take(12) {
        writeln!(
            out,
            "{},{},{},{},{},{},{:.3},{:.3}",
            c.cluster_id,
            csv_safe(&c.label),
            csv_safe(&c.dominant_subsystem),
            csv_safe(&c.primary_lang),
            c.files,
            c.loc,
            c.cx,
            c.cy
        )
        .unwrap();
    }
    if clusters.is_empty() {
        writeln!(out, "0,root (other),root,other,0,0,0.000,0.000").unwrap();
    }
    writeln!(out, "```").unwrap();

    // Table 6: constellation_points (top 36 hubs in 2D PCA coordinates)
    writeln!(out, "\n```data").unwrap();
    writeln!(out, "constellation_points").unwrap();
    writeln!(out, "label,lang,subsystem,in_degree,x,y,cluster_id").unwrap();
    for p in &points {
        let short = p.path.rsplit('/').next().unwrap_or(&p.path);
        writeln!(
            out,
            "{},{},{},{},{:.3},{:.3},{}",
            csv_safe(short),
            csv_safe(&p.lang),
            csv_safe(&p.subsystem),
            p.in_degree,
            p.x,
            p.y,
            p.cluster_id
        )
        .unwrap();
    }
    if points.is_empty() {
        writeln!(out, "root,other,root,0,0.000,0.000,0").unwrap();
    }
    writeln!(out, "```").unwrap();

    // Table 7: refactor_manifest (post-merge Part B simplification tracker)
    writeln!(out, "\n== 6 Post-merge simplification manifest\n").unwrap();
    writeln!(
        out,
        "Vector and structural scans track repeated stubs, tiny TypeScript shims, and quarantined corpus size as concrete cleanup targets.\n"
    )
    .unwrap();
    writeln!(out, "```data").unwrap();
    writeln!(out, "refactor_manifest").unwrap();
    writeln!(out, "item,kind,count,notes").unwrap();
    writeln!(
        out,
        "web/src tiny shims,ts_shim,{},re-export wrappers <= 10 LOC",
        manifest.ts_shim_files
    )
    .unwrap();
    writeln!(
        out,
        "web/src generated files,tsgen,{},ejected .gen.* artifacts",
        manifest.tsgen_files
    )
    .unwrap();
    writeln!(
        out,
        "py1000 quarantined corpus,corpus,{},{} LOC isolated in web/py1000",
        manifest.corpus_files, manifest.corpus_loc
    )
    .unwrap();
    for stub in manifest.repeated_extern_stubs.iter().take(6) {
        writeln!(
            out,
            "extern {} {},stub,{},repeated across web/memex",
            csv_safe(&stub.kind),
            csv_safe(&stub.name),
            stub.file_count
        )
        .unwrap();
    }
    writeln!(out, "```").unwrap();

    // Table 8: spec_chapters (direct + transitive)
    writeln!(out, "\n== 7 Specification coverage by chapter\n").unwrap();
    writeln!(
        out,
        "Each chapter tracks `#r(...)` rules against direct `r[impl]` and `r[verify]` links and transitive `spec_refines` coverage.\n"
    )
    .unwrap();
    writeln!(out, "```data").unwrap();
    writeln!(out, "spec_chapters").unwrap();
    writeln!(out, "chapter,rules,impl_covered,verify_covered,eff_impl,eff_verify,impl_sites,verify_sites").unwrap();
    for c in map.spec_chapters.iter().take(18) {
        writeln!(
            out,
            "{},{},{},{},{},{},{},{}",
            csv_safe(&c.chapter),
            c.rules,
            c.impl_covered,
            c.verify_covered,
            c.effective_impl_covered,
            c.effective_verify_covered,
            c.impl_sites,
            c.verify_sites
        )
        .unwrap();
    }
    if map.spec_chapters.is_empty() {
        writeln!(out, "none,0,0,0,0,0,0,0").unwrap();
    }
    writeln!(out, "```").unwrap();

    // Live Mimas computation + checks + 5 vector diagrams (including 2D PCA constellation)
    out.push_str(
        r##"
```lina
struct MetricRow {
    metric: str,
    value: int,
}

struct SubRow {
    subsystem: str,
    primary_lang: str,
    files: int,
    loc: int,
    symbols: int,
    in_edges: int,
    out_edges: int,
    spec_impls: int,
    spec_verifies: int,
}

struct BoundaryRow {
    boundary: str,
    edge_kind: str,
    count: int,
    source_langs: str,
    target_langs: str,
}

struct HubRow {
    file_path: str,
    lang: str,
    subsystem: str,
    in_degree: int,
    out_degree: int,
    loc: int,
}

struct ClusterRow {
    cluster_id: int,
    label: str,
    dominant_subsystem: str,
    primary_lang: str,
    files: int,
    loc: int,
    cx: float,
    cy: float,
}

struct PointRow {
    label: str,
    lang: str,
    subsystem: str,
    in_degree: int,
    x: float,
    y: float,
    cluster_id: int,
}

struct ManifestRow {
    item: str,
    kind: str,
    count: int,
    notes: str,
}

struct SpecRow {
    chapter: str,
    rules: int,
    impl_covered: int,
    verify_covered: int,
    eff_impl: int,
    eff_verify: int,
    impl_sites: int,
    verify_sites: int,
}

let summary_rows: [MetricRow] = data("repo_summary")!.rows()!
let subs: [SubRow] = data("subsystems")!.rows()!
let boundaries: [BoundaryRow] = data("cross_boundaries")!.rows()!
let hubs: [HubRow] = data("top_hubs")!.rows()!
let clusters: [ClusterRow] = data("vector_clusters")!.rows()!
let points: [PointRow] = data("constellation_points")!.rows()!
let manifest: [ManifestRow] = data("refactor_manifest")!.rows()!
let chapters: [SpecRow] = data("spec_chapters")!.rows()!

fn metric_val(rows: [MetricRow], key: str) -> int {
    for r in rows { if r.metric == key { return r.value; } }
    0
}

let total_files = metric_val(summary_rows, "files")
let corpus_files = metric_val(summary_rows, "corpus_files")
let total_loc = metric_val(summary_rows, "loc")
let total_symbols = metric_val(summary_rows, "symbols")
let total_edges = metric_val(summary_rows, "edges")
let vector_files = metric_val(summary_rows, "vector_files")
let vector_dim = metric_val(summary_rows, "vector_dim")
let spec_rules = metric_val(summary_rows, "spec_rules")
let spec_impl_cov = metric_val(summary_rows, "spec_impl_covered")
let spec_verify_cov = metric_val(summary_rows, "spec_verify_covered")
let spec_eff_impl_cov = metric_val(summary_rows, "spec_eff_impl_covered")
let spec_eff_verify_cov = metric_val(summary_rows, "spec_eff_verify_covered")
let sub_count = metric_val(summary_rows, "subsystems")

let spec_impl_pct = if spec_rules > 0 { spec_impl_cov.to_float() * 100.0 / spec_rules.to_float() } else { 0.0 }
let spec_verify_pct = if spec_rules > 0 { spec_verify_cov.to_float() * 100.0 / spec_rules.to_float() } else { 0.0 }
let spec_eff_impl_pct = if spec_rules > 0 { spec_eff_impl_cov.to_float() * 100.0 / spec_rules.to_float() } else { 0.0 }
let spec_eff_verify_pct = if spec_rules > 0 { spec_eff_verify_cov.to_float() * 100.0 / spec_rules.to_float() } else { 0.0 }

let total_files_txt = f"{total_files}"
let corpus_files_txt = f"{corpus_files}"
let total_loc_k_txt = (total_loc.to_float() / 1000.0).format(1)
let total_symbols_txt = f"{total_symbols}"
let total_edges_txt = f"{total_edges}"
let vector_files_txt = f"{vector_files}"
let vector_dim_txt = f"{vector_dim}"
let spec_rules_txt = f"{spec_rules}"
let spec_impl_pct_txt = spec_impl_pct.format(1)
let spec_verify_pct_txt = spec_verify_pct.format(1)
let spec_eff_impl_pct_txt = spec_eff_impl_pct.format(1)
let spec_eff_verify_pct_txt = spec_eff_verify_pct.format(1)

let tsgen_edges = 0
for b in boundaries {
    if b.edge_kind == "tsgen" { tsgen_edges += b.count }
}

let top_hub_name = if hubs.len() > 0 { hubs[0].file_path } else { "none" }
let top_hub_in = if hubs.len() > 0 { hubs[0].in_degree } else { 0 }

check total_files > 0
check total_loc > 0
check total_symbols > 0
check vector_files > 0
check subs.len() >= 1
check boundaries.len() >= 1
check hubs.len() >= 1
check clusters.len() >= 1
check points.len() >= 1
check manifest.len() >= 3
check spec_eff_impl_pct >= spec_impl_pct
check spec_eff_verify_pct >= spec_verify_pct

// ── Live Vector Diagrams ────────────────────────────────────────────

fn fx(v: float) -> px↔ { v * 1.0px }
fn fy(v: float) -> px↕ { v * 1.0px }
fn fp(v: float) -> px { v * 1.0px }

fn lang_color(lang: str) -> str {
    if lang == "rust" { "#f97316" }
    else if lang == "lina" || lang == "memex" || lang == "mimas" || lang == "lit" { "#34d399" }
    else if lang == "ts" || lang == "tsx" { "#38bdf8" }
    else if lang == "svelte" { "#fb7185" }
    else if lang == "js" { "#fbbf24" }
    else if lang == "typst" { "#c084fc" }
    else { "#94a3b8" }
}

fn live_vector_constellation() -> [Img] {
    let w = 680.0
    let h = 360.0
    let kids: [Img] = []
    kids.push(Img::Rect { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), fill = "#0b1020", stroke = "#334155", stroke_w = fp(1.0) })
    kids.push(Img::Text { x = fx(16.0), y = fy(22.0), text = f"2D PCA Vector Constellation  ({vector_files} files x {vector_dim}d -> {clusters.len()} clusters)", size = fp(11.5), fill = "#38bdf8" })

    // Plot area frame + center crosshair
    let px0 = 24.0
    let py0 = 36.0
    let pw = 456.0
    let ph = 304.0
    kids.push(Img::Rect { x = fx(px0), y = fy(py0), w = fx(pw), h = fy(ph), fill = "#0f172a", stroke = "#1e293b", stroke_w = fp(1.0) })
    kids.push(Img::Line { x = fx(px0 + pw * 0.5), y = fy(py0), x2 = fx(px0 + pw * 0.5), y2 = fy(py0 + ph), stroke = "#1e293b", stroke_w = fp(1.0) })
    kids.push(Img::Line { x = fx(px0), y = fy(py0 + ph * 0.5), x2 = fx(px0 + pw), y2 = fy(py0 + ph * 0.5), stroke = "#1e293b", stroke_w = fp(1.0) })

    // Cluster halos at centroids
    for i in 0 .. clusters.len() {
        let c = clusters[i]
        let sx = px0 + 28.0 + ((c.cx + 1.0) * 0.5).clamp(0.0, 1.0) * (pw - 56.0)
        let sy = py0 + 24.0 + ((1.0 - (c.cy + 1.0) * 0.5)).clamp(0.0, 1.0) * (ph - 48.0)
        let r = (14.0 + (c.files.to_float() / 60.0)).clamp(14.0, 36.0)
        let col = lang_color(c.primary_lang)
        kids.push(Img::Ellipse { x = fx(sx - r), y = fy(sy - r), w = fx(r * 2.0), h = fy(r * 2.0), fill = "", stroke = col, stroke_w = fp(1.0) })
    }

    // Hub nodes positioned by their 2D PCA vector coordinates
    for i in 0 .. points.len() {
        let pt = points[i]
        let sx = px0 + 24.0 + ((pt.x + 1.0) * 0.5).clamp(0.0, 1.0) * (pw - 48.0)
        let sy = py0 + 20.0 + ((1.0 - (pt.y + 1.0) * 0.5)).clamp(0.0, 1.0) * (ph - 40.0)
        let rad = if pt.in_degree >= 120 { 6.5 } else if pt.in_degree >= 40 { 4.8 } else { 3.2 }
        let col = lang_color(pt.lang)
        kids.push(Img::Ellipse { x = fx(sx - rad), y = fy(sy - rad), w = fx(rad * 2.0), h = fy(rad * 2.0), fill = col, stroke = "#0b1020", stroke_w = fp(0.8) })
        if i < 10 {
            kids.push(Img::Text { x = fx(sx + rad + 3.0), y = fy(sy + 3.0), text = pt.label, size = fp(8.0), fill = "#e2e8f0" })
        }
    }

    // Right sidebar: top vector clusters legend
    kids.push(Img::Text { x = fx(494.0), y = fy(48.0), text = "Vector Clusters", size = fp(10.0), fill = "#f8fafc" })
    let shown_cl = if clusters.len() < 11 { clusters.len() } else { 11 }
    for i in 0 .. shown_cl {
        let c = clusters[i]
        let ly = 64.0 + i.to_float() * 24.0
        let col = lang_color(c.primary_lang)
        kids.push(Img::Rect { x = fx(494.0), y = fy(ly - 7.0), w = fx(8.0), h = fy(8.0), fill = col, stroke = "", stroke_w = fp(0.0) })
        kids.push(Img::Text { x = fx(508.0), y = fy(ly), text = f"{c.dominant_subsystem} ({c.files}f)", size = fp(8.8), fill = "#cbd5e1" })
    }
    [Img::View { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), children = kids }]
}

fn live_subsystem_bars() -> [Img] {
    let w = 680.0
    let shown_max = if subs.len() < 14 { subs.len() } else { 14 }
    let h = 48.0 + shown_max.to_float() * 22.0
    let kids: [Img] = []
    kids.push(Img::Rect { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), fill = "#0b1020", stroke = "#334155", stroke_w = fp(1.0) })
    kids.push(Img::Text { x = fx(16.0), y = fy(22.0), text = f"Subsystems by LOC  ({total_files} files, {total_loc_k_txt}k LOC, {total_symbols} symbols)", size = fp(11.5), fill = "#f8fafc" })

    let max_loc = 1.0
    for i in 0 .. shown_max {
        if subs[i].loc.to_float() > max_loc { max_loc = subs[i].loc.to_float() }
    }

    for i in 0 .. shown_max {
        let s = subs[i]
        let y = 36.0 + i.to_float() * 22.0
        let col = lang_color(s.primary_lang)
        let bw = ((s.loc.to_float() / max_loc).clamp(0.015, 1.0)) * 290.0
        kids.push(Img::Text { x = fx(16.0), y = fy(y + 13.0), text = s.subsystem, size = fp(9.5), fill = "#e2e8f0" })
        kids.push(Img::Rect { x = fx(162.0), y = fy(y + 2.0), w = fx(292.0), h = fy(14.0), fill = "#0f172a", stroke = "#1e293b", stroke_w = fp(1.0) })
        kids.push(Img::Rect { x = fx(163.0), y = fy(y + 3.0), w = fx(bw), h = fy(12.0), fill = col, stroke = "", stroke_w = fp(0.0) })
        let kl = (s.loc.to_float() / 1000.0).format(1)
        kids.push(Img::Text { x = fx(464.0), y = fy(y + 13.0), text = f"{kl}k ({s.files}f / {s.symbols}s)", size = fp(9.0), fill = "#cbd5e1" })
        kids.push(Img::Text { x = fx(616.0), y = fy(y + 13.0), text = s.primary_lang, size = fp(9.0), fill = col })
    }
    [Img::View { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), children = kids }]
}

fn live_boundary_diagram() -> [Img] {
    let w = 680.0
    let shown_max = if boundaries.len() < 9 { boundaries.len() } else { 9 }
    let h = 112.0 + shown_max.to_float() * 22.0
    let kids: [Img] = []
    kids.push(Img::Rect { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), fill = "#0b1020", stroke = "#334155", stroke_w = fp(1.0) })
    kids.push(Img::Text { x = fx(16.0), y = fy(22.0), text = f"Cross-Language Architecture Flow  (tsgen links: {tsgen_edges}, total edges: {total_edges})", size = fp(11.5), fill = "#38bdf8" })

    let labels = ["Rust Kernel", "WASM Binding", "Mimas / .memex", "tsgen -> TS/Svelte", "Spec tracey"]
    let colors = ["#f97316", "#fbbf24", "#34d399", "#38bdf8", "#c084fc"]
    for i in 0 .. 5 {
        let x = 16.0 + i.to_float() * 132.0
        kids.push(Img::Rect { x = fx(x), y = fy(36.0), w = fx(118.0), h = fy(32.0), fill = "#0f172a", stroke = colors[i], stroke_w = fp(1.5) })
        kids.push(Img::Text { x = fx(x + 8.0), y = fy(56.0), text = labels[i], size = fp(9.5), fill = colors[i] })
        if i < 4 {
            kids.push(Img::Text { x = fx(x + 121.0), y = fy(56.0), text = ">", size = fp(11.0), fill = "#64748b" })
        }
    }

    let max_cnt = 1.0
    for i in 0 .. shown_max {
        if boundaries[i].count.to_float() > max_cnt { max_cnt = boundaries[i].count.to_float() }
    }

    for i in 0 .. shown_max {
        let b = boundaries[i]
        let y = 84.0 + i.to_float() * 22.0
        let bw = ((b.count.to_float() / max_cnt).clamp(0.015, 1.0)) * 230.0
        kids.push(Img::Text { x = fx(16.0), y = fy(y + 13.0), text = b.boundary, size = fp(9.5), fill = "#e2e8f0" })
        kids.push(Img::Rect { x = fx(248.0), y = fy(y + 2.0), w = fx(232.0), h = fy(14.0), fill = "#0f172a", stroke = "#1e293b", stroke_w = fp(1.0) })
        kids.push(Img::Rect { x = fx(249.0), y = fy(y + 3.0), w = fx(bw), h = fy(12.0), fill = "#38bdf8", stroke = "", stroke_w = fp(0.0) })
        kids.push(Img::Text { x = fx(490.0), y = fy(y + 13.0), text = f"{b.count} ({b.edge_kind})", size = fp(9.0), fill = "#cbd5e1" })
    }
    [Img::View { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), children = kids }]
}

fn live_hub_bars() -> [Img] {
    let w = 680.0
    let shown_max = if hubs.len() < 12 { hubs.len() } else { 12 }
    let h = 48.0 + shown_max.to_float() * 22.0
    let kids: [Img] = []
    kids.push(Img::Rect { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), fill = "#0b1020", stroke = "#334155", stroke_w = fp(1.0) })
    kids.push(Img::Text { x = fx(16.0), y = fy(22.0), text = f"Top Blast-Radius Hub Files  (highest in-degree: {top_hub_in})", size = fp(11.5), fill = "#fbbf24" })

    let max_in = 1.0
    for i in 0 .. shown_max {
        if hubs[i].in_degree.to_float() > max_in { max_in = hubs[i].in_degree.to_float() }
    }

    for i in 0 .. shown_max {
        let hb = hubs[i]
        let y = 36.0 + i.to_float() * 22.0
        let col = lang_color(hb.lang)
        let bw = ((hb.in_degree.to_float() / max_in).clamp(0.02, 1.0)) * 220.0
        kids.push(Img::Text { x = fx(16.0), y = fy(y + 13.0), text = hb.file_path, size = fp(8.8), fill = "#e2e8f0" })
        kids.push(Img::Rect { x = fx(312.0), y = fy(y + 2.0), w = fx(222.0), h = fy(14.0), fill = "#0f172a", stroke = "#1e293b", stroke_w = fp(1.0) })
        kids.push(Img::Rect { x = fx(313.0), y = fy(y + 3.0), w = fx(bw), h = fy(12.0), fill = col, stroke = "", stroke_w = fp(0.0) })
        kids.push(Img::Text { x = fx(542.0), y = fy(y + 13.0), text = f"in:{hb.in_degree} out:{hb.out_degree}", size = fp(9.0), fill = "#cbd5e1" })
    }
    [Img::View { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), children = kids }]
}

fn live_spec_heatmap() -> [Img] {
    let w = 680.0
    let shown_max = if chapters.len() < 14 { chapters.len() } else { 14 }
    let h = 48.0 + shown_max.to_float() * 22.0
    let kids: [Img] = []
    kids.push(Img::Rect { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), fill = "#0b1020", stroke = "#334155", stroke_w = fp(1.0) })
    kids.push(Img::Text { x = fx(16.0), y = fy(22.0), text = f"Spec Coverage Heatmap  ({spec_rules} rules, eff impl {spec_eff_impl_pct_txt}%, eff verify {spec_eff_verify_pct_txt}%)", size = fp(11.5), fill = "#c084fc" })

    for i in 0 .. shown_max {
        let c = chapters[i]
        let y = 36.0 + i.to_float() * 22.0
        let imp_ratio = if c.rules > 0 { (c.eff_impl.to_float() / c.rules.to_float()).clamp(0.0, 1.0) } else { 0.0 }
        let ver_ratio = if c.rules > 0 { (c.eff_verify.to_float() / c.rules.to_float()).clamp(0.0, 1.0) } else { 0.0 }
        kids.push(Img::Text { x = fx(16.0), y = fy(y + 13.0), text = f"{c.chapter} ({c.rules})", size = fp(9.5), fill = "#e2e8f0" })
        kids.push(Img::Rect { x = fx(186.0), y = fy(y + 2.0), w = fx(160.0), h = fy(14.0), fill = "#0f172a", stroke = "#1e293b", stroke_w = fp(1.0) })
        kids.push(Img::Rect { x = fx(187.0), y = fy(y + 3.0), w = fx(imp_ratio * 158.0), h = fy(12.0), fill = "#34d399", stroke = "", stroke_w = fp(0.0) })
        kids.push(Img::Rect { x = fx(362.0), y = fy(y + 2.0), w = fx(160.0), h = fy(14.0), fill = "#0f172a", stroke = "#1e293b", stroke_w = fp(1.0) })
        kids.push(Img::Rect { x = fx(363.0), y = fy(y + 3.0), w = fx(ver_ratio * 158.0), h = fy(12.0), fill = "#c084fc", stroke = "", stroke_w = fp(0.0) })
        kids.push(Img::Text { x = fx(534.0), y = fy(y + 13.0), text = f"I:{c.eff_impl}/{c.rules} V:{c.eff_verify}/{c.rules}", size = fp(9.0), fill = "#cbd5e1" })
    }
    [Img::View { x = fx(0.0), y = fy(0.0), w = fx(w), h = fy(h), children = kids }]
}
```

The highest blast-radius hub in this index is `#m.top_hub_name` with *#m.top_hub_in* incoming graph edges. Agents query the same SQLite database through `nina-map` or through six MCP tools: `memex_code_search`, `memex_code_affected`, `memex_code_map`, `memex_code_dupes`, `memex_code_drift`, and `memex_code_suggest_spec`.
"##,
    );

    Ok(out)
}

pub fn export_code_map_lit(
    conn: &Connection,
    db_path: &Path,
    out_path: &Path,
) -> Result<usize, String> {
    let rendered = render_code_map_lit(conn, db_path)?;
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create parent dir {}: {e}", parent.display()))?;
    }
    fs::write(out_path, rendered.as_bytes())
        .map_err(|e| format!("write {}: {e}", out_path.display()))?;
    Ok(rendered.len())
}
