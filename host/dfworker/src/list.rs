//! `memex-df list --spec S` — expand each table's file:// globs to a
//! listing: every file with size, mtime and the `col=value` segments its
//! path carries for the declared partition columns. Sorted by uri.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::{cli::Args, hash::uri_path, spec::Spec, Fail, R};

pub struct ListedFile {
    pub uri: String,
    pub path: PathBuf,
    pub size: u64,
    pub mtime_ms: i64,
    pub etag: String,
    pub partition: BTreeMap<String, String>,
}

pub fn cmd_list(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let spec_path = args.req("spec")?;
    let (spec, _bytes) = Spec::read(&spec_path)?;
    let tables = list_tables(&spec)?;
    println!("{}", listing_json(&tables));
    Ok(())
}

pub fn list_tables(spec: &Spec) -> R<Vec<(String, Vec<ListedFile>)>> {
    let mut tables = Vec::new();
    for t in &spec.tables {
        let mut files = Vec::new();
        for uri in &t.uris {
            for path in expand_glob(uri)? {
                let meta = std::fs::metadata(&path).map_err(|e| Fail::query(format!("{}: {e}", path.display())))?;
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let mut partition = BTreeMap::new();
                for col in &t.partition_cols {
                    for part in path.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>() {
                        if let Some(v) = part.strip_prefix(&format!("{col}=")) {
                            partition.insert(col.clone(), v.to_string());
                        }
                    }
                }
                files.push(ListedFile {
                    uri: format!("file://{}", path.to_string_lossy()),
                    path,
                    size: meta.len(),
                    mtime_ms,
                    etag: String::new(),
                    partition,
                });
            }
        }
        files.sort_by(|a, b| a.uri.cmp(&b.uri));
        files.dedup_by(|a, b| a.uri == b.uri);
        tables.push((t.name.clone(), files));
    }
    Ok(tables)
}

pub fn listing_json(tables: &[(String, Vec<ListedFile>)]) -> serde_json::Value {
    serde_json::json!({
        "tables": tables.iter().map(|(name, files)| serde_json::json!({
            "name": name,
            "files": files.iter().map(|f| serde_json::json!({
                "uri": f.uri,
                "size": f.size,
                "mtime_ms": f.mtime_ms,
                "etag": f.etag,
                "partition": f.partition,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// Expand one `file://` URI that may hold `*`, `?` and `**` wildcards.
pub fn expand_glob(uri: &str) -> R<Vec<PathBuf>> {
    let path = uri_path(uri)?;
    let mut out = Vec::new();
    let segs: Vec<&str> = path.split('/').collect();
    let has_wild = segs.iter().any(|s| s.contains('*') || s.contains('?'));
    if !has_wild {
        if Path::new(&path).exists() {
            out.push(PathBuf::from(&path));
        }
        return Ok(out);
    }
    // walk from the longest static prefix
    let mut idx = 0;
    let mut prefix = String::new();
    while idx < segs.len() && !segs[idx].contains('*') && !segs[idx].contains('?') {
        if idx > 0 {
            prefix.push('/');
        }
        prefix.push_str(segs[idx]);
        idx += 1;
    }
    let root = if prefix.is_empty() { PathBuf::from("/") } else { PathBuf::from(&prefix) };
    walk_glob(&root, &segs[idx..], &mut out);
    Ok(out)
}

fn seg_match(pat: &str, name: &str) -> bool {
    // glob within one path segment: `*` any run, `?` one char
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let mut dp = vec![vec![false; n.len() + 1]; p.len() + 1];
    dp[0][0] = true;
    for i in 1..=p.len() {
        if p[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=p.len() {
        for j in 1..=n.len() {
            dp[i][j] = match p[i - 1] {
                '*' => dp[i - 1][j] || dp[i][j - 1],
                '?' => dp[i - 1][j - 1],
                c => dp[i - 1][j - 1] && c == n[j - 1],
            };
        }
    }
    dp[p.len()][n.len()]
}

fn walk_glob(dir: &Path, segs: &[&str], out: &mut Vec<PathBuf>) {
    if segs.is_empty() {
        if dir.is_file() {
            out.push(dir.to_path_buf());
        }
        return;
    }
    if segs[0] == "**" {
        // `**` crosses zero or more directories
        walk_glob(dir, &segs[1..], out);
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut ds: Vec<_> = rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.path()).collect();
            ds.sort();
            for d in ds {
                walk_glob(&d, segs, out);
            }
        }
        return;
    }
    let pat = segs[0];
    let wild = pat.contains('*') || pat.contains('?');
    let last = segs.len() == 1;
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut names: Vec<_> = rd
            .flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if wild {
                    seg_match(pat, &name)
                } else {
                    name == pat
                }
            })
            .map(|e| e.path())
            .collect();
        names.sort();
        for p in names {
            if last {
                if p.is_file() {
                    out.push(p);
                }
            } else if p.is_dir() {
                walk_glob(&p, &segs[1..], out);
            }
        }
    }
}
