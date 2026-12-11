//! Superlinear probe: sized programs run at geometric sizes under the
//! op counter, and the log-log slope of ops-vs-size is the measured
//! complexity class. Op counts are deterministic — same program, same
//! count — so a slope over 1 is a property of the program, not of the
//! machine that happened to time it.
//!
//! `cargo test -p literate-eval --test it --features op-count -- scaling:: --nocapture`
#![cfg(feature = "op-count")]

use literate_eval::{call_ops, splice_includes};
use std::path::Path;

/// Under this reads linear; a quadratic lands near 2.
const LINEAR_MAX: f64 = 1.35;
const QUADRATIC_MIN: f64 = 1.7;

fn splice(text: &str) -> String {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    splice_includes(text, |name| {
        ["evalworld", "games", "lessons"].iter().find_map(|dir| {
            std::fs::read_to_string(web.join(dir).join(format!("{name}.lina"))).ok()
        })
    })
    .unwrap()
}

#[derive(Clone, Copy)]
enum Want {
    Linear,
    Quadratic,
    /// Measured and reported, not gated — for cases whose class is
    /// itself the open question.
    Report,
}

struct Case {
    name: &'static str,
    /// `use` lines spliced before the bench fn.
    uses: &'static str,
    /// `__bench` body; `{n}` is substituted with the size.
    body: &'static str,
    sizes: &'static [usize],
    want: Want,
}

const BIG: &[usize] = &[128, 256, 512, 1024];
const SMALL: &[usize] = &[64, 128, 256];

/// The corpus, sized. `Linear` rows are regression guards — a bump
/// means someone reintroduced a scan. `Quadratic` rows are the
/// detector's positive controls: if they stop flagging, the probe is
/// broken, not the code.
const CASES: &[Case] = &[
    // ---- the take cursors: the fix keeps a full sweep ~linear
    Case {
        name: "pos_at_from sweep",
        uses: "use \"place-kit\";",
        body: "
            let way = [];
            for i in 0 .. {n} { way.push(Waypoint { at = i * 4, x = i.to_float(), y = 0.0 }); }
            let k = 0; let acc = 0.0;
            for i in 0 .. {n} * 4 {
                let (p, nk) = pos_at_from(way, i, k);
                k = nk; acc += p[0];
            }
            acc",
        sizes: BIG,
        want: Want::Linear,
    },
    Case {
        name: "carry_at_from sweep",
        uses: "use \"place-kit\";",
        body: "
            let carries = [];
            for i in 0 .. {n} {
                carries.push(Carry { a = i * 4, b = i * 4 + 2, from = \"\", from_x = 0.0,
                                     from_y = 0.0, to = \"\", to_x = 0.0, to_y = 0.0 });
            }
            let k = -1; let acc = 0;
            for i in 0 .. {n} * 4 {
                let (hit, ck) = carry_at_from(carries, i, k);
                k = ck; acc += hit.max(0);
            }
            acc",
        sizes: BIG,
        want: Want::Linear,
    },
    // ---- per-call scans stay linear in the input size
    Case {
        name: "take_lines build",
        uses: "use \"place-kit\";",
        body: "
            let tk = empty_take();
            tk.len = {n} * 4;
            for i in 0 .. {n} { tk.way.push(Waypoint { at = i * 4, x = 0.0, y = 0.0 }); }
            take_lines(tk).len()",
        sizes: BIG,
        want: Want::Linear,
    },
    // ---- stdlib shapes
    Case {
        name: "list push",
        uses: "",
        body: "
            let xs = [];
            for i in 0 .. {n} { xs.push(i); }
            xs.len()",
        sizes: BIG,
        want: Want::Linear,
    },
    Case {
        name: "text +=",
        uses: "",
        body: "
            let s = \"\";
            for i in 0 .. {n} { s += \"x\"; }
            s.len()",
        sizes: SMALL,
        want: Want::Report,
    },
    // ---- positive controls: the classic Shlemiel sweeps must flag
    Case {
        name: "pos_at sweep",
        uses: "use \"place-kit\";",
        body: "
            let way = [];
            for i in 0 .. {n} { way.push(Waypoint { at = i * 4, x = 0.0, y = 0.0 }); }
            let acc = 0.0;
            for i in 0 .. {n} * 4 { let p = pos_at(way, i); acc += p[0]; }
            acc",
        sizes: SMALL,
        want: Want::Quadratic,
    },
    Case {
        name: "carry_at sweep",
        uses: "use \"place-kit\";",
        body: "
            let carries = [];
            for i in 0 .. {n} {
                carries.push(Carry { a = i * 4, b = i * 4 + 2, from = \"\", from_x = 0.0,
                                     from_y = 0.0, to = \"\", to_x = 0.0, to_y = 0.0 });
            }
            let acc = 0;
            for i in 0 .. {n} * 4 { acc += carry_at(carries, i).max(0); }
            acc",
        sizes: SMALL,
        want: Want::Quadratic,
    },
    // `xs.contains(i)` is indexed, not a scan — it measured slope ~1
    // and made a dead control. A nested loop is quadratic in the
    // interpreter no matter what the stdlib does.
    Case {
        name: "nested sweep",
        uses: "",
        body: "
            let hits = 0;
            for i in 0 .. {n} { for j in 0 .. {n} { hits += 1; } }
            hits",
        sizes: SMALL,
        want: Want::Quadratic,
    },
];

fn slope(points: &[(f64, f64)]) -> f64 {
    let n = points.len() as f64;
    let (sx, sy, sxx, sxy) = points
        .iter()
        .fold((0.0, 0.0, 0.0, 0.0), |(sx, sy, sxx, sxy), &(x, y)| {
            (sx + x, sy + y, sxx + x * x, sxy + x * y)
        });
    (n * sxy - sx * sy) / (n * sxx - sx * sx)
}

/// Log-log least squares of the `(size, ops)` runs; `ops` is floored at
/// 1 so a free run can't take `ln(0)`.
fn measure(case: &Case) -> (f64, Vec<(usize, u64)>) {
    let mut runs = Vec::new();
    for &n in case.sizes {
        let body = case.body.replace("{n}", &n.to_string());
        let src = format!("{}\nfn __bench() {{\n{}\n}}\n", case.uses, body);
        let ops = call_ops(&splice(&src), "__bench")
            .unwrap_or_else(|e| panic!("{} failed at n={n}: {e}", case.name));
        runs.push((n, ops.max(1)));
    }
    let pts: Vec<(f64, f64)> = runs
        .iter()
        .map(|&(n, o)| ((n as f64).ln(), (o as f64).ln()))
        .collect();
    (slope(&pts), runs)
}

#[test]
fn corpus_stays_in_its_complexity_class() {
    let mut bad = Vec::new();
    for case in CASES {
        let (slope, runs) = measure(case);
        let ops: Vec<String> = runs
            .iter()
            .map(|(n, o)| format!("{n}:{o}"))
            .collect();
        let verdict = match case.want {
            Want::Linear if slope >= LINEAR_MAX => {
                bad.push(format!("{} slope {slope:.2}", case.name));
                "SUPERLINEAR"
            }
            Want::Quadratic if slope < QUADRATIC_MIN => {
                bad.push(format!(
                    "{} control slope {slope:.2} (detector dead?)",
                    case.name
                ));
                "CONTROL-MISS"
            }
            _ => "ok",
        };
        println!(
            "{:>22}  slope {:>5.2}  {:13} ops {}",
            case.name,
            slope,
            verdict,
            ops.join("  ")
        );
    }
    assert!(bad.is_empty(), "scaling violations:\n{}", bad.join("\n"));
}
