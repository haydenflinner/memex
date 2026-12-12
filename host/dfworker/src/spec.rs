//! QuerySpec v1 (`--spec`), `slices.json` (`--slices`, `--slice-file`) and
//! the fragment container (`frag-*.bin`) of `plan`/`exec`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::{Fail, R};

// ---- QuerySpec v1 ----------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct SpecCol {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecTable {
    pub name: String,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub uris: Vec<String>,
    #[serde(default)]
    pub schema: Vec<SpecCol>,
    #[serde(default)]
    pub partition_cols: Vec<String>,
    #[serde(default)]
    pub identity: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Spec {
    #[serde(default)]
    pub v: u32,
    pub name: String,
    pub sql: String,
    #[serde(default)]
    pub params: Vec<serde_json::Value>,
    #[serde(default)]
    pub as_of: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub tables: Vec<SpecTable>,
    #[serde(default)]
    pub opts: BTreeMap<String, String>,
}

impl Spec {
    pub fn read(path: &str) -> R<(Spec, Vec<u8>)> {
        let bytes = std::fs::read(path).map_err(|e| Fail::query(format!("cannot read spec {path}: {e}")))?;
        let spec: Spec = serde_json::from_slice(&bytes).map_err(|e| Fail::usage(format!("bad spec {path}: {e}")))?;
        if spec.v != 1 {
            return Err(Fail::usage(format!("spec {path}: v must be 1, got {}", spec.v)));
        }
        Ok((spec, bytes))
    }

    /// The query hash: sha256 of the spec file's bytes.
    pub fn hash_of(bytes: &[u8]) -> String {
        use sha2::Digest;
        hex(&sha2::Sha256::digest(bytes))
    }

    /// `$1`, `$2`, … are filled from `params` before the SQL is parsed.
    /// Numbers, booleans and null print bare; strings are quoted.
    pub fn bound_sql(&self) -> R<String> {
        let b = self.sql.as_bytes();
        let mut out = String::with_capacity(b.len() + 32);
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'$' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                let n: usize = self.sql[i + 1..j].parse().map_err(|_| Fail::usage("bad parameter index"))?;
                let v = self.params.get(n - 1).ok_or_else(|| Fail::usage(format!("spec has no param ${n}")))?;
                out.push_str(&sql_literal(v)?);
                i = j;
            } else {
                out.push(b[i] as char);
                i += 1;
            }
        }
        Ok(out)
    }

    pub fn opt_u64(&self, name: &str, default: u64) -> R<u64> {
        match self.opts.get(name) {
            None => Ok(default),
            Some(s) => s.parse().map_err(|_| Fail::usage(format!("spec opt {name}: not a number: {s}"))),
        }
    }
}

fn sql_literal(v: &serde_json::Value) -> R<String> {
    Ok(match v {
        serde_json::Value::Null => "null".into(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        other => return Err(Fail::usage(format!("param {other} is not a scalar"))),
    })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---- slices.json ------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FileRangeJson {
    Pair(u64, u64),
    Bounds { start: u64, end: u64 },
}

impl FileRangeJson {
    pub fn bounds(&self) -> (u64, u64) {
        match self {
            FileRangeJson::Pair(a, b) => (*a, *b),
            FileRangeJson::Bounds { start, end } => (*start, *end),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SliceFile {
    pub uri: String,
    #[serde(default)]
    pub range: Option<FileRangeJson>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub stat: String,
    #[serde(default)]
    pub partition: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Slice {
    pub id: String,
    #[serde(default)]
    pub files: Vec<SliceFile>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SliceTable {
    pub name: String,
    #[serde(default)]
    pub slices: Vec<Slice>,
}

#[derive(Debug, Deserialize)]
pub struct Slices {
    #[serde(default)]
    pub v: u32,
    #[serde(default)]
    pub tables: Vec<SliceTable>,
}

impl Slices {
    pub fn read(path: &str) -> R<Slices> {
        let bytes = std::fs::read(path).map_err(|e| Fail::query(format!("cannot read slices {path}: {e}")))?;
        let s: Slices = serde_json::from_slice(&bytes).map_err(|e| Fail::usage(format!("bad slices {path}: {e}")))?;
        if s.v != 1 {
            return Err(Fail::usage(format!("slices {path}: v must be 1, got {}", s.v)));
        }
        Ok(s)
    }

    pub fn table(&self, name: &str) -> Option<&SliceTable> {
        self.tables.iter().find(|t| t.name == name)
    }
}

// ---- the fragment container -------------------------------------------

pub const FRAG_MAGIC: &[u8; 4] = b"MDF1";

/// One serialized physical plan with holes for the file lists that only a
/// worker knows. `scan` is the index of the `DataSourceExec` in a
/// depth-first walk of the fragment's plan; `bind` names what fills it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hole {
    pub scan: usize,
    pub bind: String,
    #[serde(default)]
    pub table: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragHeader {
    pub abi: String,
    #[serde(default)]
    pub holes: Vec<Hole>,
}

/// `MDF1` | u32 LE header length | UTF-8 JSON header | plan protobuf.
pub fn write_fragment(header: &FragHeader, plan_bytes: &[u8]) -> R<Vec<u8>> {
    let h = serde_json::to_vec(header)?;
    let mut out = Vec::with_capacity(h.len() + plan_bytes.len() + 8);
    out.extend_from_slice(FRAG_MAGIC);
    out.extend_from_slice(&(h.len() as u32).to_le_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(plan_bytes);
    Ok(out)
}

pub fn read_fragment(path: &str) -> R<(FragHeader, Vec<u8>)> {
    let bytes = std::fs::read(path).map_err(|e| Fail::query(format!("cannot read fragment {path}: {e}")))?;
    if bytes.len() < 8 || &bytes[..4] != FRAG_MAGIC {
        return Err(Fail::usage(format!("fragment {path}: not an MDF1 file")));
    }
    let hlen = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if bytes.len() < 8 + hlen {
        return Err(Fail::usage(format!("fragment {path}: truncated header")));
    }
    let header: FragHeader = serde_json::from_slice(&bytes[8..8 + hlen]).map_err(|e| Fail::usage(format!("fragment {path}: bad header: {e}")))?;
    if header.abi != crate::cli::ABI {
        return Err(Fail::usage(format!("fragment {path}: abi {} does not match this build ({})", header.abi, crate::cli::ABI)));
    }
    Ok((header, bytes[8 + hlen..].to_vec()))
}
