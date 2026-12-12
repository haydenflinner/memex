//! `memex-df hash --uri U [--range A-B]` — BLAKE3 of a file or a byte
//! range, one thread, 64 hex digits and a newline.

use crate::{cli::Args, Fail, R};

pub fn cmd_hash(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let uri = args.req("uri")?;
    let path = uri_path(&uri)?;
    let (lo, hi) = match args.opt("range")? {
        None => (0u64, u64::MAX),
        Some(r) => {
            let (a, b) = r.split_once('-').ok_or_else(|| Fail::usage("--range wants A-B"))?;
            (a.parse().map_err(|_| Fail::usage("--range start is not a number"))?, b.parse().map_err(|_| Fail::usage("--range end is not a number"))?)
        }
    };
    let mut f = std::fs::File::open(&path).map_err(|e| Fail::query(format!("cannot open {path}: {e}")))?;
    let len = f.metadata()?.len().min(hi).saturating_sub(lo);
    use std::io::{Read, Seek, SeekFrom};
    f.seek(SeekFrom::Start(lo))?;
    let mut h = blake3::Hasher::new();
    let mut left = len;
    let mut buf = vec![0u8; 1 << 20];
    while left > 0 {
        let cap = (left as usize).min(buf.len());
        let n = f.read(&mut buf[..cap])?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        left -= n as u64;
    }
    println!("{}", h.finalize().to_hex());
    Ok(())
}

/// `file:///a/b` or a bare path → a filesystem path.
pub fn uri_path(uri: &str) -> R<String> {
    if let Some(p) = uri.strip_prefix("file://") {
        Ok(percent_decode(p))
    } else if uri.starts_with("/") || uri.starts_with("./") || uri.starts_with("../") || !uri.contains("://") {
        Ok(uri.to_string())
    } else {
        Err(Fail::usage(format!("uri {uri}: only file:// sources in this build")))
    }
}

pub fn uri_of(path: &std::path::Path) -> String {
    format!("file://{}", path.to_string_lossy())
}

fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let d = u8::from_str_radix(&s[i + 1..i + 3], 16);
            match d {
                Ok(v) => {
                    out.push(v);
                    i += 3;
                    continue;
                }
                Err(_) => {}
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
