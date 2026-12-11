//! The differential oracle: the Mimas reference (host/web/lessons/nh-kit.mimas)
//! and this crate must write the same archive, byte for byte, and each
//! must read the other's archive back.
//!
//! Runs the `mimas` CLI (see `mimas()` for which one). Without one the
//! test says so and passes, so a machine with no Mimas toolchain still
//! builds. `cargo test --release --test twin`.

use hutter::{Config, compress, decompress, flag};
use std::path::PathBuf;
use std::process::Command;

/// A short wiki-markup excerpt written for these tests (not taken from
/// Wikipedia), with an XML wrapper, links, a template, an entity, a
/// table and a repeated phrase for the match model.
pub const SAMPLE: &str = r#"<page>
    <title>Arithmetic coding</title>
    <revision>
      <text xml:space="preserve">'''Arithmetic coding''' is a form of [[entropy encoding]] used in [[lossless data compression]]. A string of symbols is coded as one number, a fraction ''q'' where 0.0 &lt;= ''q'' &lt; 1.0.
{{Infobox algorithm
| name = Arithmetic coding
| class = [[Entropy encoding]]
}}
== Binary coders ==
A binary coder codes one bit at a time. The model gives the probability of a 1, and the coder narrows the interval in proportion. A good model makes the interval shrink slowly, so the code is short.

{| class="wikitable"
! Model !! Bits per byte
|-
| order 0 || 4.6
|-
| order 2 || 3.1
|-
| mixed || 2.0
|}
A binary coder codes one bit at a time, and a good model makes the code short.
[[Category:Data compression]]
</text>
    </revision>
  </page>
"#;

/// `$MIMAS`, else the release CLI built from the repo's own `mimas/`
/// submodule (the one on PATH goes stale), else `mimas` on PATH.
fn mimas() -> Option<String> {
    let local = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../mimas/target/release/mimas");
    let bin = std::env::var("MIMAS").unwrap_or_else(|_| {
        if local.exists() { local.to_string_lossy().into_owned() } else { "mimas".into() }
    });
    Command::new(&bin).arg("--version").output().ok().filter(|o| o.status.success()).map(|_| bin)
}

fn kit() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../host/web/lessons/nh-kit.mimas");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn list(d: &[u8]) -> String {
    let v: Vec<String> = d.iter().map(|b| b.to_string()).collect();
    format!("[{}]", v.join(", "))
}

/// Run the Mimas twin on each case; return per case (its archive, and
/// whether its decoder read the Rust archive back to the input).
fn run_mimas(bin: &str, cases: &[(Vec<u8>, Config)]) -> Vec<(Vec<u8>, bool)> {
    let mut src = kit();
    src.push_str("\nlet cases: [([int], int, int, [int])] = [\n");
    for (d, cfg) in cases {
        let rust = compress(d, *cfg);
        src.push_str(&format!("    ({}, {}, {}, {}),\n", list(d), cfg.flags, cfg.tbits, list(&rust)));
    }
    src.push_str(
        "];\nfor c in cases {\n    let a = nh_compress(c.0, c.1, c.2);\n    print(f\"{a}\");\n    print(nh_decompress(c.3) == c.0);\n}\n",
    );
    // one dir per call: the tests run on threads of one process
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nh-twin-{}-{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("twin.mimas");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(bin).arg("run").arg(&file).output().expect("run mimas");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "mimas failed:\n{}\n{}", text, String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines.len(),
        cases.len() * 2,
        "mimas output ({}):\n{text}\n{}",
        file.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    lines
        .chunks(2)
        .map(|l| {
            let inner = l[0].trim().trim_start_matches('[').trim_end_matches(']');
            let bytes = inner.split(',').filter(|s| !s.trim().is_empty()).map(|s| s.trim().parse::<u8>().unwrap()).collect();
            (bytes, l[1].trim() == "true")
        })
        .collect()
}

fn check(cases: Vec<(Vec<u8>, Config)>) {
    let Some(bin) = mimas() else {
        eprintln!("twin: no mimas CLI (set $MIMAS); skipped");
        return;
    };
    let got = run_mimas(&bin, &cases);
    for ((d, cfg), (m, read_ok)) in cases.iter().zip(got) {
        let r = compress(d, *cfg);
        assert_eq!(decompress(&r).unwrap(), *d, "rust round trip, {}", cfg.describe());
        assert_eq!(decompress(&m).unwrap(), *d, "rust reads the mimas archive, {}", cfg.describe());
        assert!(read_ok, "mimas reads the rust archive, {} ({} bytes in)", cfg.describe(), d.len());
        if m != r {
            let at = m.iter().zip(&r).position(|(a, b)| a != b).unwrap_or(m.len().min(r.len()));
            panic!("archives differ at byte {at} of {}/{}, {}, {} bytes in", m.len(), r.len(), cfg.describe(), d.len());
        }
    }
}

fn enwik8(at: usize, n: usize) -> Option<Vec<u8>> {
    let d = std::fs::read("/Users/wow/data/hutter/enwik8").ok()?;
    Some(d[at..at + n].to_vec())
}

#[test]
fn twin_full_model() {
    let mut cases = vec![(SAMPLE.as_bytes().to_vec(), Config::new(flag::ALL, 12))];
    // edge cases: empty, one byte, a run, high bytes, pseudo-random bytes
    let mut lcg: u32 = 12345;
    let noise: Vec<u8> = (0..600)
        .map(|_| {
            lcg = lcg.wrapping_mul(1103515245).wrapping_add(12345);
            (lcg >> 16) as u8
        })
        .collect();
    for d in [vec![], vec![65u8], vec![0u8; 700], (128..=255u8).cycle().take(500).collect(), noise] {
        cases.push((d, Config::new(flag::ALL, 10)));
    }
    if let Some(d) = enwik8(0, 3000) {
        cases.push((d, Config::new(flag::ALL, 12)));
    }
    if let Some(d) = enwik8(50_000_000, 3000) {
        cases.push((d, Config::new(flag::ALL, 16)));
    }
    check(cases);
}

#[test]
fn twin_ablations() {
    let d = SAMPLE.as_bytes().to_vec();
    let cases =
        flag::NAMES.iter().map(|(f, _)| (d.clone(), Config::new(flag::ALL & !f, 11))).collect::<Vec<_>>();
    check(cases);
}

fn page() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../host/web/lessons/nh.memex");
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The lesson page pins the Rust archive of one sentence (`TWIN_RUST`)
/// and checks its own Mimas output against it. Keep that pin true.
#[test]
fn page_pin_is_the_rust_archive() {
    let src = page();
    let line = |name: &str| {
        src.lines().find(|l| l.starts_with(&format!("const {name} = "))).unwrap_or_else(|| panic!("no {name}")).to_string()
    };
    let input = line("TWIN_IN");
    let input = &input[input.find('"').unwrap() + 1..input.rfind('"').unwrap()];
    let pin = line("TWIN_RUST");
    let pin: Vec<u8> = pin[pin.find('[').unwrap() + 1..pin.rfind(']').unwrap()]
        .split(',')
        .map(|s| s.trim().parse().unwrap())
        .collect();
    assert_eq!(compress(input.as_bytes(), Config::new(flag::ALL, 10)), pin, "re-pin TWIN_RUST with `nh compress --tbits 10`");
}

/// The page's code cards, with its widgets' default values and the kit
/// spliced in, run in the Mimas CLI with every `check` passing.
#[test]
fn page_checks_pass_in_cli() {
    let Some(bin) = mimas() else {
        eprintln!("twin: no mimas CLI (set $MIMAS); skipped");
        return;
    };
    let lit = page();
    let (mut cells, mut lets) = (Vec::new(), Vec::new());
    let mut fence: Option<String> = None;
    let mut buf: Vec<&str> = Vec::new();
    for line in lit.lines() {
        let t = line.trim_end();
        match &fence {
            None if t.starts_with("```") && t.len() > 3 => {
                fence = Some(t[3..].to_string());
                buf.clear();
            }
            Some(f) if t == "```" => {
                if f == "mimas" {
                    cells.push(buf.join("\n"));
                } else if f == "widget" {
                    let (kind, val) = buf[1].split_once('=').unwrap();
                    let (kind, val) = (kind.split_whitespace().next().unwrap(), val.trim());
                    lets.push(if kind == "number" || kind == "check" {
                        format!("let {} = {val}", buf[0].trim())
                    } else {
                        format!("let {} = \"{val}\"", buf[0].trim())
                    });
                }
                fence = None;
            }
            Some(_) => buf.push(line),
            None => {}
        }
    }
    let code = format!("{}\n{}", lets.join("\n"), cells.join("\n\n"));
    let (uses, rest): (Vec<&str>, Vec<&str>) = code.lines().partition(|l| l.starts_with("use "));
    let uses: Vec<&str> = uses.into_iter().filter(|l| !l.contains("nh-kit")).collect();
    let src = format!("{}\n{}\n\n{}\nlet run_twin = nh_run(bytes, flags, tbits).archive == nh_compress(bytes, flags, tbits)\ncheck run_twin\n", uses.join("\n"), rest.join("\n"), kit());
    let dir = std::env::temp_dir().join(format!("nh-page-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("page.mimas");
    std::fs::write(&file, &src).unwrap();
    let out = Command::new(&bin).arg("run").arg(&file).output().expect("run mimas");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && !text.contains("failed") && !text.contains('✕'), "{}:\n{text}", file.display());
    let _ = std::fs::remove_dir_all(&dir);
}
