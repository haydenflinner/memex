//! nh command line: compress, decompress, bench, trace.

use hutter::{Config, compress, decompress, flag, trace};
use std::time::Instant;

const USAGE: &str = "usage:
  nh compress <in> <out> [--tbits T] [--off a,b]
  nh decompress <in> <out>
  nh bench <file> [--bytes N] [--tbits T] [--off a,b] [--no-verify] [--label L] [--results PATH]
  nh trace <file> [--bytes N] [--tbits T]      per-byte bits, tab separated

components for --off: o0 ord12 ord34 ord568 word markup match history counter gate sse";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("nh: {e}");
        std::process::exit(1);
    }
}

struct Opts {
    pos: Vec<String>,
    bytes: Option<usize>,
    tbits: u8,
    off: u16,
    verify: bool,
    label: String,
    results: String,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        pos: vec![],
        bytes: None,
        tbits: 22,
        off: 0,
        verify: true,
        label: String::new(),
        results: format!("{}/results.jsonl", env!("CARGO_MANIFEST_DIR")),
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut val = || -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or(format!("{a} needs a value"))
        };
        match a.as_str() {
            "--bytes" => o.bytes = Some(val()?.replace('_', "").parse().map_err(|e| format!("--bytes: {e}"))?),
            "--tbits" => o.tbits = val()?.parse().map_err(|e| format!("--tbits: {e}"))?,
            "--off" => {
                for name in val()?.split(',').filter(|s| !s.is_empty()) {
                    let f = flag::NAMES
                        .iter()
                        .find(|(_, n)| *n == name)
                        .ok_or(format!("unknown component {name}"))?;
                    o.off |= f.0;
                }
            }
            "--no-verify" => o.verify = false,
            "--label" => o.label = val()?,
            "--results" => o.results = val()?,
            _ if a.starts_with("--") => return Err(format!("unknown option {a}\n{USAGE}")),
            _ => o.pos.push(a.clone()),
        }
        i += 1;
    }
    if !(8..=30).contains(&o.tbits) {
        return Err("--tbits must be 8..30".into());
    }
    Ok(o)
}

fn read(path: &str, bytes: Option<usize>) -> Result<Vec<u8>, String> {
    let mut d = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if let Some(n) = bytes {
        d.truncate(n);
    }
    Ok(d)
}

fn run(args: &[String]) -> Result<(), String> {
    let cmd = args.first().ok_or(USAGE)?;
    let o = parse(&args[1..])?;
    let cfg = Config::new(flag::ALL & !o.off, o.tbits);
    match cmd.as_str() {
        "compress" => {
            let [i, out] = &o.pos[..] else { return Err(USAGE.into()) };
            let d = read(i, o.bytes)?;
            let a = compress(&d, cfg);
            std::fs::write(out, &a).map_err(|e| format!("{out}: {e}"))?;
            eprintln!("{} -> {} bytes, {:.4} bpb", d.len(), a.len(), a.len() as f64 * 8.0 / d.len().max(1) as f64);
        }
        "decompress" => {
            let [i, out] = &o.pos[..] else { return Err(USAGE.into()) };
            let a = read(i, None)?;
            let d = decompress(&a).map_err(|e| e.to_string())?;
            std::fs::write(out, &d).map_err(|e| format!("{out}: {e}"))?;
        }
        "trace" => {
            let [i] = &o.pos[..] else { return Err(USAGE.into()) };
            let d = read(i, o.bytes)?;
            for (k, (bits, p)) in trace(&d, cfg).iter().enumerate() {
                println!("{k}\t{}\t{bits:.4}\t{p:.6}", d[k]);
            }
        }
        "bench" => bench(&o, cfg)?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn bench(o: &Opts, cfg: Config) -> Result<(), String> {
    let [path] = &o.pos[..] else { return Err(USAGE.into()) };
    let d = read(path, o.bytes)?;
    let n = d.len();
    let t = Instant::now();
    let a = compress(&d, cfg);
    let tc = t.elapsed().as_secs_f64();
    let (td, ok) = if o.verify {
        let t = Instant::now();
        let back = decompress(&a).map_err(|e| e.to_string())?;
        (Some(t.elapsed().as_secs_f64()), Some(back == d))
    } else {
        (None, None)
    };
    let rss = peak_rss();
    let bpb = a.len() as f64 * 8.0 / n.max(1) as f64;
    let sha = std::process::Command::new("git")
        .args(["-C", env!("CARGO_MANIFEST_DIR"), "rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let file = std::path::Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let us = |s: f64| s * 1e6 / n.max(1) as f64;
    let opt = |v: Option<f64>| v.map(|x| format!("{x:.3}")).unwrap_or("null".into());
    let line = format!(
        "{{\"run\":\"nh-{now}\",\"kind\":\"nh\",\"git\":\"{sha}\",\"config\":\"{}\",\"flags\":{},\"tbits\":{},\"label\":\"{}\",\"file\":\"{file}\",\"slice\":{n},\"input\":{n},\"compressed\":{},\"bpb\":{bpb:.4},\"us_per_byte_c\":{:.3},\"us_per_byte_d\":{},\"peak_rss_mb\":{:.1},\"model_mb\":{:.1},\"roundtrip\":{}}}",
        cfg.describe(),
        cfg.flags,
        cfg.tbits,
        o.label.replace('"', "'"),
        a.len(),
        us(tc),
        opt(td.map(us)),
        rss as f64 / 1048576.0,
        cfg.model_bytes() as f64 / 1048576.0,
        ok.map(|b| b.to_string()).unwrap_or("null".into()),
    );
    println!("{line}");
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&o.results)
        .map_err(|e| format!("{}: {e}", o.results))?;
    writeln!(f, "{line}").map_err(|e| e.to_string())?;
    if ok == Some(false) {
        return Err("round trip FAILED".into());
    }
    Ok(())
}

/// Peak resident set size in bytes (getrusage; macOS reports bytes,
/// Linux kilobytes).
fn peak_rss() -> u64 {
    #[repr(C)]
    struct Timeval {
        s: i64,
        us: i64,
    }
    #[repr(C)]
    struct Rusage {
        utime: Timeval,
        stime: Timeval,
        maxrss: i64,
        rest: [i64; 13],
    }
    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut Rusage) -> i32;
    }
    let mut r: Rusage = unsafe { std::mem::zeroed() };
    unsafe { getrusage(0, &mut r) };
    if cfg!(target_os = "macos") { r.maxrss as u64 } else { r.maxrss as u64 * 1024 }
}
