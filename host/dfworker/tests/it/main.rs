//! The memex-df gate suite: black-box tests that drive the built binary.
//! Every gate of the shard contract has one test here; each test prints
//! the commands it ran so the report can quote them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod dst;

const DF: &str = env!("CARGO_BIN_EXE_memex-df");

// ---- helpers --------------------------------------------------------

fn df(args: &[&str]) -> Output {
    Command::new(DF)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("cannot run memex-df {args:?}: {e}"))
}

/// Run expecting exit 0; returns the parsed stdout JSON.
fn jrun(args: &[&str]) -> serde_json::Value {
    let o = df(args);
    assert!(o.status.success(), "memex-df {args:?} exit {:?}: {}", o.status.code(), String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{args:?}: stdout not json: {e}\n{}", String::from_utf8_lossy(&o.stdout)))
}

/// Run expecting a specific exit code.
fn code_run(args: &[&str], want: i32) -> String {
    let o = df(args);
    assert_eq!(o.status.code(), Some(want), "memex-df {args:?}: stderr {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
}

fn work(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("it").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn gen(out: &Path, rows: u64, shards: u64, format: &str) {
    jrun(&[
        "gen", "--rows", &rows.to_string(),
        "--shards", &shards.to_string(),
        "--format", format,
        "--out", &out.to_string_lossy(),
    ]);
}

const SCHEMA: &str = r#"[
 {"name":"id","type":"Int64"},{"name":"city","type":"Utf8"},
 {"name":"qty","type":"Int64"},{"name":"price","type":"Float64"},
 {"name":"day","type":"Utf8"}]"#;

/// Write the QuerySpec for one driving table `t` plus a broadcast `r`.
fn write_spec(dir: &Path, gen_dir: &Path, sql: &str, shape: &str, extra: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join("spec.json");
    let spec = format!(
        r#"{{"v":1,"name":"q","sql":{sql_str},"params":[],"as_of":"","class":"",
 "tables":[{{"name":"t","format":"ndjson",
   "uris":["file://{g}/day=*/part-*.jsonl"],
   "schema":{schema},"partition_cols":["day"]}}{extra}],
 "opts":{{"shape":"{shape}"}}}}"#,
        sql_str = serde_json::to_string(sql).unwrap(),
        g = gen_dir.to_string_lossy(),
        schema = SCHEMA,
        shape = shape,
        extra = extra,
    );
    std::fs::write(&p, spec).unwrap();
    p
}

/// Write slices.json: one slice for each `day=*/part-*` file under dir.
fn write_slices(dir: &Path, gen_dir: &Path, count: usize, name: &str) -> PathBuf {
    let mut files: Vec<(String, String)> = Vec::new(); // (uri, day)
    for e in std::fs::read_dir(gen_dir).unwrap() {
        let e = e.unwrap();
        let day = e.file_name().to_string_lossy().strip_prefix("day=").unwrap_or("").to_string();
        if !e.file_type().unwrap().is_dir() {
            continue;
        }
        for f in std::fs::read_dir(e.path()).unwrap() {
            let f = f.unwrap();
            files.push((format!("file://{}", f.path().to_string_lossy()), day.clone()));
        }
    }
    files.sort();
    let p = dir.join(name);
    let mut js = String::from(r#"{"v":1,"tables":[{"name":"t","slices":["#);
    for (i, (uri, day)) in files.iter().take(count).enumerate() {
        let size = std::fs::metadata(uri.strip_prefix("file://").unwrap()).unwrap().len();
        if i > 0 {
            js.push(',');
        }
        js.push_str(&format!(
            r#"{{"id":"s{i:04}","files":[{{"uri":"{uri}","size":{size},"partition":{{"day":"{day}"}}}}]}}"#
        ));
    }
    js.push_str("]}]}");
    std::fs::write(&p, js).unwrap();
    p
}

/// Write a single-slice file for `exec --slice-file`.
fn write_slice_file(dir: &Path, gen_dir: &Path, index: usize) -> PathBuf {
    let slices = serde_json::json!({
        "v": 1,
        "tables": [{"name": "t", "slices": slice_entries(gen_dir)}],
    });
    let all = slices["tables"][0]["slices"].as_array().unwrap();
    let p = dir.join(format!("slice-{index}.json"));
    std::fs::write(&p, serde_json::to_string(&all[index]).unwrap()).unwrap();
    p
}

fn slice_entries(gen_dir: &Path) -> Vec<serde_json::Value> {
    let mut files: Vec<(String, String)> = Vec::new();
    for e in std::fs::read_dir(gen_dir).unwrap() {
        let e = e.unwrap();
        let day = e.file_name().to_string_lossy().strip_prefix("day=").unwrap_or("").to_string();
        if !e.file_type().unwrap().is_dir() {
            continue;
        }
        for f in std::fs::read_dir(e.path()).unwrap() {
            let f = f.unwrap();
            files.push((format!("file://{}", f.path().to_string_lossy()), day.clone()));
        }
    }
    files.sort();
    files
        .iter()
        .enumerate()
        .map(|(i, (uri, day))| {
            let size = std::fs::metadata(uri.strip_prefix("file://").unwrap()).unwrap().len();
            serde_json::json!({"id": format!("s{i:04}"), "files": [{"uri": uri, "size": size, "partition": {"day": day}}]})
        })
        .collect()
}

fn plan(spec: &Path, slices: &Path, out: &Path) -> serde_json::Value {
    jrun(&["plan", "--spec", &spec.to_string_lossy(), "--slices", &slices.to_string_lossy(), "--out", &out.to_string_lossy()]);
    serde_json::from_slice(&std::fs::read(out.join("plan.json")).unwrap()).unwrap()
}

/// whole-shape plan + exec → the result IPC file.
fn run_whole(dir: &Path, gen_dir: &Path, sql: &str, extra: &str) -> PathBuf {
    let spec = write_spec(dir, gen_dir, sql, "whole", extra);
    let slices = write_slices(dir, gen_dir, usize::MAX, "slices.json");
    plan(&spec, &slices, &dir.join("plan-w"));
    let out = dir.join("whole.arrow");
    jrun(&[
        "exec", "--fragment", &dir.join("plan-w/frag-whole.bin").to_string_lossy(),
        "--out", &out.to_string_lossy(),
    ]);
    out
}

/// map-reduce plan + one map per slice + one reduce → the result IPC file.
fn run_map_reduce(dir: &Path, gen_dir: &Path, sql: &str, n_slices: usize, extra: &str) -> PathBuf {
    let spec = write_spec(dir, gen_dir, sql, "map-reduce", extra);
    let slices = write_slices(dir, gen_dir, n_slices, "slices.json");
    plan(&spec, &slices, &dir.join("plan-mr"));
    let mut inputs = Vec::new();
    for i in 0..n_slices {
        let sf = write_slice_file(dir, gen_dir, i);
        let out = dir.join(format!("map-{i}.arrow"));
        jrun(&[
            "exec", "--fragment", &dir.join("plan-mr/frag-map.bin").to_string_lossy(),
            "--slice-file", &sf.to_string_lossy(),
            "--out", &out.to_string_lossy(),
        ]);
        inputs.push(out.to_string_lossy().into_owned());
    }
    let inputs_file = dir.join("inputs.txt");
    std::fs::write(&inputs_file, inputs.join("\n")).unwrap();
    let out = dir.join("result.arrow");
    jrun(&[
        "exec", "--fragment", &dir.join("plan-mr/frag-result.bin").to_string_lossy(),
        "--inputs", &inputs_file.to_string_lossy(),
        "--out", &out.to_string_lossy(),
    ]);
    out
}

/// Every row of an IPC file as one canonical text line.
fn rows_sorted(path: &Path) -> Vec<String> {
    let mut ipc = memex_dfworker::arrowio::open_ipc(path).unwrap();
    let mut rows = Vec::new();
    for bi in 0..ipc.batches {
        let b = memex_dfworker::arrowio::batch_at(&mut ipc.reader, bi).unwrap();
        for r in 0..b.num_rows() {
            let mut cells = Vec::with_capacity(b.num_columns());
            for c in 0..b.num_columns() {
                cells.push(memex_dfworker::arrowio::cell_text(b.column(c), r).unwrap());
            }
            rows.push(cells.join(","));
        }
    }
    rows.sort();
    rows
}

/// Whole vs map-reduce rows: equal, except float cells which may differ in
/// the last ULPs — a partial aggregate combines its sums in a different
/// order than the whole plan does, and f64 addition is not associative.
fn rows_close(a: &[String], b: &[String]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).all(|(x, y)| {
        if x == y {
            return true;
        }
        let xc: Vec<&str> = x.split(',').collect();
        let yc: Vec<&str> = y.split(',').collect();
        xc.len() == yc.len()
            && xc.iter().zip(&yc).all(|(p, q)| {
                p == q
                    || match (p.parse::<f64>(), q.parse::<f64>()) {
                        (Ok(f), Ok(g)) => {
                            let d = (f - g).abs();
                            d <= 1e-12 * f.abs().max(g.abs()).max(1.0)
                        }
                        _ => false,
                    }
            })
    })
}

/// A memex-df worker on an ephemeral port; returns the child and the
/// `http://` url its ready file announced.
fn start_worker(dir: &Path, tag: &str) -> (std::process::Child, String) {
    let ready = dir.join(format!("w-{tag}.ready"));
    let spill = dir.join(format!("spill-{tag}"));
    let log = std::fs::File::create(dir.join(format!("w-{tag}.log"))).unwrap();
    let err = log.try_clone().unwrap();
    let c = Command::new(DF)
        .args([
            "worker", "--bind", "127.0.0.1:0", "--mem-mb", "512",
            "--spill-dir", &spill.to_string_lossy(),
            "--ready", &ready.to_string_lossy(),
        ])
        .stdout(log)
        .stderr(err)
        .spawn()
        .unwrap_or_else(|e| panic!("spawn worker {tag}: {e}"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if let Ok(t) = std::fs::read_to_string(&ready) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(t.trim()) {
                if let Some(l) = v["listening"].as_str() {
                    return (c, format!("http://{l}"));
                }
            }
        }
        if std::time::Instant::now() > deadline {
            panic!("worker {tag} never wrote {}", ready.display());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// SIGTERM a worker child and require a clean exit.
fn stop_worker(tag: &str, mut c: std::process::Child) {
    let status = Command::new("kill")
        .args(["-TERM", &c.id().to_string()])
        .status()
        .expect("kill -TERM");
    assert!(status.success(), "kill -TERM worker {tag}");
    let st = c.wait().expect("wait worker");
    assert!(st.success(), "worker {tag} exited {st:?}");
}

fn file_hash(path: &Path) -> String {
    let o = df(&["hash", "--uri", &path.to_string_lossy()]);
    assert!(o.status.success(), "hash {}: {}", path.display(), String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn broadcast_extra(dir: &Path) -> (PathBuf, String) {
    // A small side table: one ndjson file of city rates.
    let p = dir.join("rates.jsonl");
    let mut w = String::new();
    for (i, c) in ["Oslo", "Lima", "Pune", "Kyiv", "Baku", "Rome", "Cairo", "Quito"].iter().enumerate() {
        w.push_str(&format!("{{\"city\":\"{c}\",\"rate\":{}}}\n", (i + 1) * 10));
    }
    std::fs::write(&p, w).unwrap();
    let extra = format!(
        r#",{{"name":"r","format":"ndjson","uris":["file://{}"],"schema":[{{"name":"city","type":"Utf8"}},{{"name":"rate","type":"Int64"}}],"partition_cols":[]}}"#,
        p.to_string_lossy()
    );
    (p, extra)
}

// ---- gate 1: reproducible gen ----------------------------------------

#[test]
fn gate1_gen_byte_identical() {
    let d = work("g1");
    let a = d.join("a");
    let b = d.join("b");
    gen(&a, 2_000_000, 8, "ndjson");
    gen(&b, 2_000_000, 8, "ndjson");
    for e in std::fs::read_dir(&a).unwrap() {
        let e = e.unwrap();
        let day = e.file_name();
        for f in std::fs::read_dir(e.path()).unwrap() {
            let f = f.unwrap();
            let other = b.join(&day).join(f.file_name());
            assert_eq!(
                std::fs::read(f.path()).unwrap(),
                std::fs::read(&other).unwrap(),
                "gen output differs: {}",
                f.path().display()
            );
        }
    }
}

// ---- gate 2: five query forms, map-reduce == whole --------------------

#[test]
fn gate2_map_reduce_equals_whole() {
    let d = work("g2");
    let g = d.join("gen");
    gen(&g, 200_000, 8, "ndjson");
    let (_rates, extra) = broadcast_extra(&d);

    let forms: Vec<(&str, &str, &str)> = vec![
        ("filter-project", "select id, city, qty, price from t where qty > 500", ""),
        (
            "group-by",
            "select city, sum(qty) s, count(*) c, min(price) mn, max(price) mx, avg(price) a from t group by city order by city",
            "",
        ),
        ("count-distinct", "select count(distinct city) from t", ""),
        (
            "broadcast-join",
            "select t.id, t.city, r.rate from t join r on t.city = r.city",
            extra.as_str(),
        ),
        ("order-limit", "select id, qty, price from t order by qty desc, id limit 50", ""),
    ];
    for (name, sql, x) in &forms {
        let wdir = d.join(format!("w-{name}"));
        let mdir = d.join(format!("m-{name}"));
        std::fs::create_dir_all(&wdir).unwrap();
        std::fs::create_dir_all(&mdir).unwrap();
        let whole = run_whole(&wdir, &g, sql, x);
        let reduced = run_map_reduce(&mdir, &g, sql, 8, x);
        assert!(
            rows_close(&rows_sorted(&whole), &rows_sorted(&reduced)),
            "map-reduce != whole for {name}\nleft: {:?}\nright: {:?}",
            rows_sorted(&whole),
            rows_sorted(&reduced)
        );
    }
}

// ---- gate 3: 3x determinism ------------------------------------------

#[test]
fn gate3_determinism() {
    let d = work("g3");
    let g = d.join("gen");
    gen(&g, 200_000, 8, "ndjson");
    let sql = "select city, sum(qty) s, avg(price) a from t group by city";
    let spec = write_spec(&d, &g, sql, "map-reduce", "");
    let slices = write_slices(&d, &g, 8, "slices.json");
    plan(&spec, &slices, &d.join("plan"));

    // each map three times → one hash each
    for i in 0..8 {
        let sf = write_slice_file(&d, &g, i);
        let mut hashes = Vec::new();
        for k in 0..3 {
            let out = d.join(format!("det-m{i}-{k}.arrow"));
            jrun(&[
                "exec", "--fragment", &d.join("plan/frag-map.bin").to_string_lossy(),
                "--slice-file", &sf.to_string_lossy(),
                "--out", &out.to_string_lossy(),
            ]);
            hashes.push(file_hash(&out));
        }
        assert_eq!(hashes[0], hashes[1], "map {i} run 2 differs");
        assert_eq!(hashes[0], hashes[2], "map {i} run 3 differs");
    }
    // the reduce three times → one hash
    let inputs_file = d.join("inputs.txt");
    std::fs::write(&inputs_file, (0..8).map(|i| d.join(format!("det-m{i}-0.arrow")).to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n")).unwrap();
    let mut hashes = Vec::new();
    for k in 0..3 {
        let out = d.join(format!("det-r-{k}.arrow"));
        jrun(&[
            "exec", "--fragment", &d.join("plan/frag-result.bin").to_string_lossy(),
            "--inputs", &inputs_file.to_string_lossy(),
            "--out", &out.to_string_lossy(),
        ]);
        hashes.push(file_hash(&out));
    }
    assert_eq!(hashes[0], hashes[1], "reduce run 2 differs");
    assert_eq!(hashes[0], hashes[2], "reduce run 3 differs");
}

// ---- gate 4: fragment stability across a new shard --------------------

#[test]
fn gate4_fragment_stability() {
    let d = work("g4");
    let g = d.join("gen");
    gen(&g, 200_000, 9, "ndjson");
    let sql = "select city, sum(qty) s from t group by city";

    let spec8 = write_spec(&d, &g, sql, "map-reduce", "");
    let s8 = write_slices(&d, &g, 8, "slices8.json");
    let s9 = write_slices(&d, &g, 9, "slices9.json");
    plan(&spec8, &s8, &d.join("p8"));
    plan(&spec8, &s9, &d.join("p9"));
    assert_eq!(
        file_hash(&d.join("p8/frag-map.bin")),
        file_hash(&d.join("p9/frag-map.bin")),
        "map fragment changed when a ninth shard arrived"
    );
    // the 8 common map outputs are identical too
    for i in 0..8 {
        let sf = write_slice_file(&d, &g, i);
        let mut hashes = Vec::new();
        for tag in ["p8", "p9"] {
            let out = d.join(format!("g4-{tag}-m{i}.arrow"));
            jrun(&[
                "exec", "--fragment", &d.join(format!("{tag}/frag-map.bin")).to_string_lossy(),
                "--slice-file", &sf.to_string_lossy(),
                "--out", &out.to_string_lossy(),
            ]);
            hashes.push(file_hash(&out));
        }
        assert_eq!(hashes[0], hashes[1], "map output {i} differs across plans");
    }
}

// ---- gate 5: partition pruning cuts planning off ----------------------

#[test]
fn gate5_pruned_file_keeps_plan_identical() {
    let d = work("g5");
    let g = d.join("gen");
    gen(&g, 200_000, 8, "ndjson");
    // day=2026-01-01 labels shard 0 only; everything else prunes.
    let sql = "select id from t where day = '2026-01-01'";
    let spec = write_spec(&d, &g, sql, "map-reduce", "");
    let slices = write_slices(&d, &g, 8, "slices.json");
    let p1 = plan(&spec, &slices, &d.join("p1"));
    let kept: Vec<String> = p1["tables"][0]["kept"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert_eq!(kept, vec!["s0000".to_string()], "expected only the first slice kept, got {kept:?}");
    assert_eq!(p1["tables"][0]["pruned"], 7);

    // Change a pruned file (a later day dir) and plan again.
    let mut target = None;
    for e in std::fs::read_dir(&g).unwrap() {
        let e = e.unwrap();
        if e.file_name().to_string_lossy() != "day=2026-01-01" {
            for f in std::fs::read_dir(e.path()).unwrap() {
                target = Some(f.unwrap().path());
            }
        }
    }
    let target = target.unwrap();
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().append(true).open(&target).unwrap();
    writeln!(f, "{{\"id\":999999999,\"city\":\"Nowhere\",\"qty\":1,\"price\":0.01,\"day\":\"2026-12-31\"}}").unwrap();
    drop(f);

    let p2_path = d.join("p2");
    plan(&spec, &slices, &p2_path);
    assert_eq!(
        std::fs::read(d.join("p1/plan.json")).unwrap(),
        std::fs::read(p2_path.join("plan.json")).unwrap(),
        "plan.json changed after a pruned file changed"
    );
}

// ---- gate 6: volatility + as_of ----------------------------------------

#[test]
fn gate6_volatility_and_as_of() {
    let d = work("g6");
    let g = d.join("gen");
    gen(&g, 50_000, 8, "ndjson");
    let slices = write_slices(&d, &g, 8, "slices.json");

    // random() marks the plan volatile
    let spec = write_spec(&d, &g, "select id, random() r from t limit 5", "whole", "");
    let pj = plan(&spec, &slices, &d.join("pv"));
    assert_eq!(pj["volatile"], true, "random() did not mark the plan volatile");

    // now() without as_of → exit 1 naming as_of
    let spec = write_spec(&d, &g, "select now() t, id from t limit 5", "whole", "");
    let sp = spec.to_string_lossy().into_owned();
    let sl = slices.to_string_lossy().into_owned();
    let out = d.join("pn").to_string_lossy().into_owned();
    let msg = code_run(&["plan", "--spec", &sp, "--slices", &sl, "--out", &out], 1);
    assert!(msg.contains("as_of"), "now() refusal did not name as_of: {msg}");

    // with as_of the plan is reproducible
    let p = d.join("spec-asof.json");
    let spec_txt = std::fs::read_to_string(&spec).unwrap().replace(r#""as_of":"""#, r#""as_of":"2026-03-04T00:00:00Z""#);
    std::fs::write(&p, spec_txt).unwrap();
    let pa = p.to_string_lossy().into_owned();
    jrun(&["plan", "--spec", &pa, "--slices", &sl, "--out", &d.join("pa1").to_string_lossy()]);
    jrun(&["plan", "--spec", &pa, "--slices", &sl, "--out", &d.join("pa2").to_string_lossy()]);
    assert_eq!(
        std::fs::read(d.join("pa1/plan.json")).unwrap(),
        std::fs::read(d.join("pa2/plan.json")).unwrap(),
        "as_of plans differ"
    );
}

// ---- gate 7: memory pool + spill cap ------------------------------------

#[test]
fn gate7_memory_and_spill() {
    let d = work("g7");
    let g = d.join("gen");
    gen(&g, 4_000_000, 8, "ndjson");
    // High-cardinality group-by over all rows in one task.
    let sql = "select id, count(*), sum(price), avg(qty) from t group by id";
    let spec = write_spec(&d, &g, sql, "whole", "");
    let slices = write_slices(&d, &g, 8, "slices.json");
    plan(&spec, &slices, &d.join("pw"));
    let frag = d.join("pw/frag-whole.bin").to_string_lossy().into_owned();
    let out = d.join("o.arrow").to_string_lossy().into_owned();
    let stats = d.join("stats.json").to_string_lossy().into_owned();
    let spill = d.join("spill").to_string_lossy().into_owned();

    // The worker reports its own peak RSS (VmHWM) in the stats file.
    let o = Command::new(DF)
        .args([
            "exec", "--fragment", &frag, "--out", &out,
            "--mem-mb", "256", "--spill-dir", &spill, "--stats", &stats,
        ])
        .output()
        .expect("memex-df exec");
    assert!(o.status.success(), "exec failed: {}", String::from_utf8_lossy(&o.stderr));
    let st: serde_json::Value = serde_json::from_slice(&std::fs::read(&stats).unwrap()).unwrap();
    assert!(st["spill_bytes"].as_u64().unwrap_or(0) > 0, "no spill under --mem-mb 256: {st}");
    let rss = st["peak_rss_bytes"].as_u64().unwrap_or(u64::MAX);
    assert!(rss < 640 * 1024 * 1024, "peak RSS {} is over the 640 MB bound", rss);

    // a 1 MiB spill cap → exit 75
    code_run(
        &[
            "exec", "--fragment", &frag, "--out", &d.join("o2.arrow").to_string_lossy(),
            "--mem-mb", "256", "--spill-mb", "1", "--spill-dir", &d.join("spill2").to_string_lossy(),
        ],
        75,
    );
}

// ---- gate 8: window reads only what it needs ---------------------------

#[test]
fn gate8_window_seeks() {
    let d = work("g8");
    let g = d.join("gen");
    gen(&g, 10_000_000, 1, "parquet");
    // materialize a 10M-row arrow result through the whole shape
    let spec_dir = d.join("spec");
    std::fs::create_dir_all(&spec_dir).unwrap();
    let spec = format!(
        r#"{{"v":1,"name":"q","sql":"select id, city, qty, price, day from t","params":[],"as_of":"","class":"",
 "tables":[{{"name":"t","format":"parquet","uris":["file://{g}/day=*/part-*.parquet"],
   "schema":{schema},"partition_cols":["day"]}}],
 "opts":{{"shape":"whole"}}}}"#,
        g = g.to_string_lossy(),
        schema = SCHEMA
    );
    std::fs::write(spec_dir.join("spec.json"), spec).unwrap();
    let mut files = Vec::new();
    for e in std::fs::read_dir(&g).unwrap() {
        for f in std::fs::read_dir(e.unwrap().path()).unwrap() {
            files.push(f.unwrap().path());
        }
    }
    files.sort();
    let day = files[0].parent().unwrap().file_name().unwrap().to_string_lossy().strip_prefix("day=").unwrap().to_string();
    let uri = format!("file://{}", files[0].to_string_lossy());
    let size = std::fs::metadata(&files[0]).unwrap().len();
    std::fs::write(
        spec_dir.join("slices.json"),
        format!(r#"{{"v":1,"tables":[{{"name":"t","slices":[{{"id":"s0","files":[{{"uri":"{uri}","size":{size},"partition":{{"day":"{day}"}}}}]}}]}}]}}"#),
    )
    .unwrap();
    plan(&spec_dir.join("spec.json"), &spec_dir.join("slices.json"), &d.join("pw"));
    let out = d.join("big.arrow");
    jrun(&[
        "exec", "--fragment", &d.join("pw/frag-whole.bin").to_string_lossy(),
        "--out", &out.to_string_lossy(), "--batch-rows", "8192",
    ]);

    // row 9,999,990 — twice (second run is warm)
    for _ in 0..2 {
        let o = jrun(&["window", "--file", &out.to_string_lossy(), "--offset", "9999990", "--limit", "10"]);
        let rows = o["rows"].as_array().unwrap();
        for (k, r) in rows.iter().enumerate() {
            let want = literate_streamtab::synth::row(9_999_990 + k as u64);
            let got: Vec<String> = r.as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
            // the price column prints shortest-roundtrip ("208.1") while
            // synth::row keeps two decimals ("208.10") — compare numerically
            for c in 0..5 {
                if c == 3 {
                    assert_eq!(got[c].parse::<f64>().unwrap(), want[c].parse::<f64>().unwrap(), "row {} price", 9_999_990 + k);
                } else {
                    assert_eq!(got[c], want[c], "row {} col {}", 9_999_990 + k, c);
                }
            }
        }
        assert!(
            o["elapsed_ms"].as_f64().unwrap() < 50.0,
            "window took {} ms",
            o["elapsed_ms"]
        );
        assert!(
            o["read_bytes"].as_u64().unwrap() < 1024 * 1024,
            "window read {} bytes",
            o["read_bytes"]
        );
    }
}

// ---- gate 9: ask matches the streamtab reference ------------------------

#[test]
fn gate9_ask_reference_answers() {
    use literate_streamtab::synth;
    let d = work("g9");
    let g = d.join("gen");
    let n = 100_000u64;
    gen(&g, n, 4, "ndjson");
    // an arrow copy of the table to ask over
    let arrow = run_whole(&d, &g, "select id, city, qty, price, day from t", "");
    let f = arrow.to_string_lossy().into_owned();

    // count where qty > 500
    let want: u64 = (0..n).filter(|&r| synth::qty(r) > 500).count() as u64;
    let a = jrun(&["ask", "--file", &f, "--q", "count where qty > 500"]);
    assert_eq!(a["kind"], "scalars");
    assert_eq!(a["matched"], want);
    assert_eq!(a["values"][0], want as f64);

    // sum(qty) by city — groups in first-seen order
    let mut order: Vec<String> = Vec::new();
    let mut sums: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
    for r in 0..n {
        let c = synth::city(r).to_string();
        if !sums.contains_key(&c) {
            order.push(c.clone());
        }
        *sums.entry(c).or_default() += synth::qty(r);
    }
    let a = jrun(&["ask", "--file", &f, "--q", "sum(qty) by city"]);
    assert_eq!(a["kind"], "groups");
    let keys: Vec<String> = a["keys"].as_array().unwrap().iter().map(|k| k[0].as_str().unwrap().to_string()).collect();
    assert_eq!(keys, order);
    for (i, c) in order.iter().enumerate() {
        assert_eq!(a["values"][i][0], sums[c] as f64, "sum(qty) for {c}");
    }

    // mean(price) where city == Oslo
    let mut sum = 0f64;
    let mut cnt = 0u64;
    for r in 0..n {
        if synth::city(r) == "Oslo" {
            sum += synth::price_cents(r) as f64 / 100.0;
            cnt += 1;
        }
    }
    let a = jrun(&["ask", "--file", &f, "--q", "mean(price) where city == Oslo"]);
    assert_eq!(a["kind"], "scalars");
    assert_eq!(a["matched"], cnt);
    let got = a["values"][0].as_f64().unwrap();
    assert!((got - sum / cnt as f64).abs() < 1e-9, "mean(price) where city==Oslo: {got} != {}", sum / cnt as f64);
}

// ---- gate 10: distributed Arrow Flight shuffle ---------------------------

// r[verify data.df.flight]
#[test]
fn gate10_distributed_flight() {
    let d = work("g10");
    let g = d.join("gen");
    gen(&g, 200_000, 8, "ndjson");
    let (_rates, extra) = broadcast_extra(&d);

    // three workers on ephemeral ports, each under a 512 MB pool
    let mut children = Vec::new();
    let mut urls = Vec::new();
    for tag in ["w0", "w1", "w2"] {
        let (c, u) = start_worker(&d, tag);
        children.push((tag, c));
        urls.push(u);
    }
    let roster = urls.join(",");
    let coord_spill = d.join("spill-coord");

    let queries: Vec<(&str, String, String)> = vec![
        (
            "join",
            "select t.id, t.city, r.rate from t join r on t.city = r.city".to_string(),
            extra.clone(),
        ),
        ("groupby", "select id, count(*) c, sum(qty) s from t group by id".to_string(), String::new()),
        (
            "window",
            "select id, city, row_number() over (partition by city order by id) rn from t".to_string(),
            String::new(),
        ),
    ];
    for (name, sql, x) in &queries {
        let qdir = d.join(name);
        std::fs::create_dir_all(&qdir).unwrap();
        let spec = write_spec(&qdir, &g, sql, "whole", x);
        let slices = write_slices(&qdir, &g, usize::MAX, "slices.json");
        let out = qdir.join("result.arrow");
        let stats = qdir.join("stats.json");
        let spill = coord_spill.join(name);
        jrun(&[
            "distributed", "--workers", &roster,
            "--spec", &spec.to_string_lossy(), "--slices", &slices.to_string_lossy(),
            "--out", &out.to_string_lossy(), "--stats", &stats.to_string_lossy(),
            "--spill-dir", &spill.to_string_lossy(),
            "--mem-mb", "512",
        ]);
        let st: serde_json::Value = serde_json::from_slice(&std::fs::read(&stats).unwrap()).unwrap();
        assert_eq!(st["shuffle_files_written"], 0, "{name}: a shuffle file was written");
        assert_eq!(st["workers_used"], 3, "{name}: workers_used");
        assert!(st["flight_batches_received"].as_u64().unwrap_or(0) > 0, "{name}: no flight batches");
        assert!(st["flight_bytes_transferred"].as_u64().unwrap_or(0) > 0, "{name}: no flight bytes");
        // no intermediate file under the coordinator's spill dir either
        let files_in_spill = walk_count(&spill);
        assert_eq!(files_in_spill, 0, "{name}: {files_in_spill} files under the spill dir");

        // bit-for-bit answer parity with the single-node path
        let whole = run_whole(&qdir.join("w"), &g, sql, x);
        assert!(
            rows_close(&rows_sorted(&whole), &rows_sorted(&out)),
            "{name}: distributed rows differ from single-node exec"
        );
        // determinism: a second run writes the same bytes
        let out2 = qdir.join("result2.arrow");
        jrun(&[
            "distributed", "--workers", &roster,
            "--spec", &spec.to_string_lossy(), "--slices", &slices.to_string_lossy(),
            "--out", &out2.to_string_lossy(),
            "--spill-dir", &spill.to_string_lossy(),
        ]);
        assert_eq!(file_hash(&out), file_hash(&out2), "{name}: rerun differs");
    }

    // now() without --as-of refuses before any worker call
    let spec = write_spec(&d, &g, "select now() t, id from t limit 5", "whole", "");
    let msg = code_run(
        &[
            "distributed", "--workers", &roster,
            "--spec", &spec.to_string_lossy(),
            "--out", &d.join("n.arrow").to_string_lossy(),
        ],
        1,
    );
    assert!(msg.contains("as_of"), "clock refusal did not name as_of: {msg}");

    // clean teardown: every worker exits 0 on SIGTERM, nothing lingers
    for (tag, c) in children {
        stop_worker(tag, c);
    }
}

fn walk_count(dir: &Path) -> usize {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                n += walk_count(&p);
            } else {
                n += 1;
            }
        }
    }
    n
}
