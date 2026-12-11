//! Local, unsynced logical mount registry (`~/.nina/mounts.toml`).
//!
//! Pages only ever name a logical `mount_id`. This registry maps each
//! `mount_id` to a single SQLite file (`path`) or a deterministic list of
//! glob-matched SQLite files (`glob`), together with a mandatory table
//! allowlist, row/byte/file/time bounds, symlink confinement, and audience setting.

use crate::uri::validate_mount_id;
use crate::SqliteRepoError;
use glob::{MatchOptions, Pattern};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_ROWS: usize = 50_000;
pub const HARD_MAX_ROWS: usize = 1_000_000;
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
pub const HARD_MAX_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const HARD_MAX_BYTES: usize = 8 * 1024 * 1024;
pub const DEFAULT_MAX_FILES: usize = 256;
pub const HARD_MAX_FILES: usize = 4_096;
const MAX_GLOB_DEPTH: usize = 64;

/// Who may query a mount.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// Only the local companion on this device (loopback HTTP bridge) or another
    /// active device on the owner's own person roster, with a self-issued capability.
    #[default]
    #[serde(rename = "self")]
    SelfOnly,
    /// The owner's own devices plus explicitly listed peer device IDs (`allowed_peers`),
    /// each presenting a valid scoped `sqlite:read` capability.
    Peers,
    /// May also be queried by any delegated page, bot, or peer holding a valid scoped
    /// `sqlite:read` capability.
    Delegated,
}

/// Authenticated identity of the transport caller requesting access to a mount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallerIdentity {
    /// Local companion authenticated through this device's loopback HTTP bridge
    /// (loopback Host + Origin denial + per-process bridge token gate).
    /// Always qualifies as `self`.
    LocalSelf,
    /// Remote peer authenticated at the transport layer (e.g. mutual-TLS iroh `remote_id`),
    /// carrying its verified lowercase hex Ed25519 device ID.
    RemotePeer(String),
}

impl CallerIdentity {
    /// Whether this transport caller qualifies as `self` (the owner's own device).
    ///
    /// - `LocalSelf` always qualifies as `self`.
    /// - `RemotePeer(id)` qualifies as `self` iff `id` is in `self_devices`
    ///   (this device plus active devices on the owner's person roster).
    pub fn is_self(&self, self_devices: &BTreeSet<String>) -> bool {
        match self {
            CallerIdentity::LocalSelf => true,
            CallerIdentity::RemotePeer(id) => self_devices.contains(&id.to_ascii_lowercase()),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMountsFile {
    #[serde(default)]
    mounts: BTreeMap<String, RawMountSpec>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMountSpec {
    path: Option<String>,
    glob: Option<Vec<String>>,
    #[serde(default)]
    root: Option<String>,
    tables: Vec<String>,
    #[serde(default)]
    max_rows: Option<usize>,
    #[serde(default)]
    max_bytes: Option<usize>,
    #[serde(default)]
    max_files: Option<usize>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    audience: Audience,
    #[serde(default)]
    allowed_peers: Vec<String>,
    #[serde(default)]
    anonymize_db_file: Option<bool>,
}

/// Backing storage specification of a validated mount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MountSource {
    SingleFile(PathBuf),
    GlobPatterns(Vec<String>),
}

/// One validated logical mount entry.
#[derive(Clone, Debug)]
pub struct MountEntry {
    pub id: String,
    pub source: MountSource,
    /// Optional explicit root directory confining glob/single-file resolution.
    /// For glob mounts without an explicit root, each pattern's static non-glob
    /// prefix directory serves as its confinement root.
    pub root: Option<PathBuf>,
    /// Declared table names in original order.
    pub tables: Vec<String>,
    /// Lowercased table allowlist checked by the SQLite authorizer.
    pub allowed_tables: BTreeSet<String>,
    pub max_rows: usize,
    pub max_bytes: usize,
    pub max_files: usize,
    pub timeout_ms: u64,
    pub audience: Audience,
    /// Explicitly permitted remote peer device IDs (lowercase) when `audience == Audience::Peers`.
    pub allowed_peers: BTreeSet<String>,
    /// When `true` (default for glob mounts), `_db_file` is an anonymized
    /// stable hash (`db:<12hex>`) so OS paths and usernames never leak.
    pub anonymize_db_file: bool,
}

/// One concrete SQLite file resolved from a mount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedDbFile {
    pub path: PathBuf,
    /// Value exposed in the virtual `_db_file` column on glob mounts.
    pub file_id: String,
}

/// Sanitized mount descriptor safe to expose over HTTP (`GET /__sqlite/mounts`)
/// and peer metadata queries. Never exposes raw OS filesystem paths.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountSummary {
    pub mount_id: String,
    pub kind: String,
    pub tables: Vec<String>,
    pub max_rows: usize,
    pub max_bytes: usize,
    pub max_files: usize,
    pub timeout_ms: u64,
    pub audience: Audience,
    pub matched_files: usize,
}

/// Validated registry of all logical mounts configured on this device.
#[derive(Clone, Debug, Default)]
pub struct MountRegistry {
    mounts: BTreeMap<String, MountEntry>,
}

/// Validate a SQL table name against `[a-zA-Z_][a-zA-Z0-9_]*` (1..=128 chars).
pub fn validate_table_name(name: &str) -> Result<(), SqliteRepoError> {
    if name.is_empty() || name.len() > 128 {
        return Err(SqliteRepoError::InvalidConfig(format!(
            "table name {name:?} must be 1..=128 characters"
        )));
    }
    let b = name.as_bytes();
    if !(b[0].is_ascii_alphabetic() || b[0] == b'_') {
        return Err(SqliteRepoError::InvalidConfig(format!(
            "table name {name:?} must start with an ASCII letter or '_'"
        )));
    }
    if !b
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_')
    {
        return Err(SqliteRepoError::InvalidConfig(format!(
            "table name {name:?} contains disallowed characters"
        )));
    }
    Ok(())
}

/// Expand a leading `~` or `~/` using `home`.
pub fn expand_tilde(raw: &str, home: Option<&Path>) -> Result<String, SqliteRepoError> {
    if raw == "~" || raw.starts_with("~/") {
        let h = home
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .ok_or_else(|| {
                SqliteRepoError::InvalidConfig(format!(
                    "cannot expand '~' in {raw:?}: HOME is not set"
                ))
            })?;
        let suffix = raw.strip_prefix("~/").unwrap_or("");
        let joined = if suffix.is_empty() { h } else { h.join(suffix) };
        return Ok(joined.to_string_lossy().into_owned());
    }
    Ok(raw.to_string())
}

fn anonymized_file_id(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let hash = blake3::hash(canonical.to_string_lossy().as_bytes());
    let hex = hash.to_hex();
    format!("db:{}", &hex[..12])
}

fn has_glob_meta(s: &str) -> bool {
    s.contains('*') || s.contains('?') || s.contains('[') || s.contains(']')
}

fn has_parent_dir_component(p: &Path) -> bool {
    p.components().any(|c| matches!(c, Component::ParentDir))
}

/// Split an expanded glob pattern into `(static_prefix_dir, relative_glob_pattern)`.
fn split_glob_prefix(pattern: &str) -> (PathBuf, String) {
    let path = Path::new(pattern);
    let mut prefix = PathBuf::new();
    let mut rest_parts: Vec<String> = Vec::new();
    let mut hit_glob = false;

    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy();
        if !hit_glob && !has_glob_meta(&s) {
            prefix.push(comp.as_os_str());
        } else {
            hit_glob = true;
            rest_parts.push(s.into_owned());
        }
    }

    if prefix.as_os_str().is_empty() {
        prefix.push(".");
    }
    (prefix, rest_parts.join("/"))
}

fn glob_rel_matches(pat: &Pattern, raw_rel_pat: &str, rel_path: &Path) -> bool {
    let opts = MatchOptions {
        case_sensitive: true,
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };
    if pat.matches_path_with(rel_path, opts) {
        return true;
    }
    if let Some(stripped) = raw_rel_pat.strip_prefix("**/") {
        if let Ok(sub) = Pattern::new(stripped) {
            if sub.matches_path_with(rel_path, opts) {
                return true;
            }
        }
    }
    false
}

impl MountEntry {
    pub fn is_glob(&self) -> bool {
        matches!(self.source, MountSource::GlobPatterns(_))
    }

    /// Enforce mount audience at admission for both local HTTP and remote iroh transports.
    ///
    /// - `Audience::SelfOnly`: permits only callers that qualify as `self` (`LocalSelf` or
    ///   a `RemotePeer` in `self_devices`) AND (when a verified token issuer is provided)
    ///   requires the token issuer to belong to `self_devices`.
    /// - `Audience::Peers`: permits `self` callers OR a `RemotePeer` explicitly listed in
    ///   `self.allowed_peers`.
    /// - `Audience::Delegated`: permits any authenticated transport caller (subject to capability).
    pub fn check_audience(
        &self,
        caller: &CallerIdentity,
        self_devices: &BTreeSet<String>,
        token_issuer: Option<&str>,
    ) -> Result<(), SqliteRepoError> {
        let caller_is_self = caller.is_self(self_devices);
        match self.audience {
            Audience::SelfOnly => {
                if !caller_is_self {
                    return Err(SqliteRepoError::CapabilityDenied(format!(
                        "mount {:?} has audience=self; remote caller is not an owner device",
                        self.id
                    )));
                }
                if let Some(iss) = token_issuer {
                    if !self_devices.contains(&iss.to_ascii_lowercase()) {
                        return Err(SqliteRepoError::CapabilityDenied(format!(
                            "mount {:?} has audience=self; token issuer is not an owner device",
                            self.id
                        )));
                    }
                }
                Ok(())
            }
            Audience::Peers => {
                if caller_is_self {
                    return Ok(());
                }
                if let CallerIdentity::RemotePeer(peer_id) = caller {
                    if self.allowed_peers.contains(&peer_id.to_ascii_lowercase()) {
                        return Ok(());
                    }
                }
                Err(SqliteRepoError::CapabilityDenied(format!(
                    "mount {:?} has audience=peers; caller is not in allowed_peers",
                    self.id
                )))
            }
            Audience::Delegated => Ok(()),
        }
    }

    /// Resolve all concrete database files backing this mount using its configured
    /// `max_files` and `timeout_ms` budgets.
    pub fn resolve_files(&self) -> Result<Vec<ResolvedDbFile>, SqliteRepoError> {
        let deadline = Instant::now() + Duration::from_millis(self.timeout_ms);
        self.resolve_files_with_budget(self.max_files, deadline)
    }

    /// Resolve concrete database files while charging enumeration against explicit
    /// file-count and wall-clock deadline budgets, rejecting symlinks and any path
    /// escaping the mount's confinement root.
    pub fn resolve_files_with_budget(
        &self,
        max_files: usize,
        deadline: Instant,
    ) -> Result<Vec<ResolvedDbFile>, SqliteRepoError> {
        let max_files = max_files.max(1).min(HARD_MAX_FILES);
        if Instant::now() >= deadline {
            return Err(SqliteRepoError::Timeout(format!(
                "mount {:?}: deadline exceeded before file resolution",
                self.id
            )));
        }

        let explicit_canon_root = match &self.root {
            Some(root) => match std::fs::canonicalize(root) {
                Ok(c) => {
                    if !c.is_dir() {
                        return Err(SqliteRepoError::InvalidConfig(format!(
                            "mount {:?}: root is not a directory",
                            self.id
                        )));
                    }
                    Some(c)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) => return Err(SqliteRepoError::Io(e)),
            },
            None => None,
        };

        match &self.source {
            MountSource::SingleFile(p) => {
                let meta = match std::fs::symlink_metadata(p) {
                    Ok(m) => m,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        return Err(SqliteRepoError::Io(std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            format!("mount {:?}: database file does not exist", self.id),
                        )));
                    }
                    Err(e) => return Err(SqliteRepoError::Io(e)),
                };
                if meta.file_type().is_symlink() {
                    return Err(SqliteRepoError::UnsafePermissions(format!(
                        "mount {:?}: database file must not be a symlink",
                        self.id
                    )));
                }
                if !meta.file_type().is_file() {
                    return Err(SqliteRepoError::Io(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("mount {:?}: database path is not a regular file", self.id),
                    )));
                }
                let canon_file = std::fs::canonicalize(p)?;
                if let Some(root) = &explicit_canon_root {
                    if !canon_file.starts_with(root) {
                        return Err(SqliteRepoError::UnsafePermissions(format!(
                            "mount {:?}: database file escapes configured root",
                            self.id
                        )));
                    }
                }
                let file_id = self.file_id_for(&canon_file);
                Ok(vec![ResolvedDbFile {
                    path: canon_file,
                    file_id,
                }])
            }
            MountSource::GlobPatterns(patterns) => {
                let mut seen = BTreeSet::new();
                let mut visited_entries: usize = 0;
                let max_entries = max_files.saturating_mul(32).max(4_096);

                for pat in patterns {
                    if Instant::now() >= deadline {
                        return Err(SqliteRepoError::Timeout(format!(
                            "mount {:?}: glob enumeration exceeded query deadline",
                            self.id
                        )));
                    }

                    let (static_prefix, rel_pat_str) = split_glob_prefix(pat);

                    // Exact file path in glob array (no wildcard characters).
                    if rel_pat_str.is_empty() {
                        let Ok(meta) = std::fs::symlink_metadata(&static_prefix) else {
                            continue;
                        };
                        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                            continue;
                        }
                        let Ok(canon_file) = std::fs::canonicalize(&static_prefix) else {
                            continue;
                        };
                        if let Some(root) = &explicit_canon_root {
                            if !canon_file.starts_with(root) {
                                continue;
                            }
                        }
                        seen.insert(canon_file);
                        if seen.len() > max_files {
                            return Err(SqliteRepoError::ByteBudgetExceeded(format!(
                                "mount {:?}: glob matched more than max_files ({max_files})",
                                self.id
                            )));
                        }
                        continue;
                    }

                    let compiled = Pattern::new(&rel_pat_str).map_err(|e| {
                        SqliteRepoError::InvalidConfig(format!(
                            "mount {:?}: invalid glob pattern: {e}",
                            self.id
                        ))
                    })?;

                    let canon_prefix = match std::fs::canonicalize(&static_prefix) {
                        Ok(c) if c.is_dir() => c,
                        Ok(_) => continue,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(e) => return Err(SqliteRepoError::Io(e)),
                    };

                    let confinement_root = match &explicit_canon_root {
                        Some(root) => {
                            if !canon_prefix.starts_with(root) {
                                return Err(SqliteRepoError::UnsafePermissions(format!(
                                    "mount {:?}: glob prefix escapes configured root",
                                    self.id
                                )));
                            }
                            root.clone()
                        }
                        None => canon_prefix.clone(),
                    };

                    let max_depth = if rel_pat_str.contains("**") {
                        MAX_GLOB_DEPTH
                    } else {
                        rel_pat_str.matches('/').count()
                    };

                    let mut stack: Vec<(PathBuf, PathBuf, usize)> =
                        vec![(canon_prefix, PathBuf::new(), 0)];

                    while let Some((dir_abs, dir_rel, depth)) = stack.pop() {
                        if Instant::now() >= deadline {
                            return Err(SqliteRepoError::Timeout(format!(
                                "mount {:?}: glob enumeration exceeded query deadline",
                                self.id
                            )));
                        }

                        let rd = match std::fs::read_dir(&dir_abs) {
                            Ok(r) => r,
                            Err(_) => continue,
                        };

                        let mut subdirs: Vec<(PathBuf, PathBuf, usize)> = Vec::new();
                        for entry_res in rd {
                            if Instant::now() >= deadline {
                                return Err(SqliteRepoError::Timeout(format!(
                                    "mount {:?}: glob enumeration exceeded query deadline",
                                    self.id
                                )));
                            }
                            visited_entries += 1;
                            if visited_entries > max_entries {
                                return Err(SqliteRepoError::ByteBudgetExceeded(format!(
                                    "mount {:?}: glob enumeration exceeded entry budget ({max_entries} entries)",
                                    self.id
                                )));
                            }

                            let Ok(entry) = entry_res else {
                                continue;
                            };
                            let Ok(ft) = entry.file_type() else {
                                continue;
                            };
                            // Strictly refuse to follow symlinks (files or directories).
                            if ft.is_symlink() {
                                continue;
                            }

                            let fname = entry.file_name();
                            let entry_abs = entry.path();
                            let entry_rel = if dir_rel.as_os_str().is_empty() {
                                PathBuf::from(&fname)
                            } else {
                                dir_rel.join(&fname)
                            };

                            if ft.is_dir() {
                                if depth < max_depth {
                                    subdirs.push((entry_abs, entry_rel, depth + 1));
                                }
                            } else if ft.is_file()
                                && glob_rel_matches(&compiled, &rel_pat_str, &entry_rel)
                            {
                                let Ok(canon_file) = std::fs::canonicalize(&entry_abs) else {
                                    continue;
                                };
                                // Defense-in-depth confinement check against canonical root.
                                if !canon_file.starts_with(&confinement_root) {
                                    continue;
                                }
                                seen.insert(canon_file);
                                if seen.len() > max_files {
                                    return Err(SqliteRepoError::ByteBudgetExceeded(format!(
                                        "mount {:?}: glob matched more than max_files ({max_files})",
                                        self.id
                                    )));
                                }
                            }
                        }

                        // Push subdirs in reverse lexical order so pop() visits deterministically.
                        subdirs.sort_by(|a, b| b.1.cmp(&a.1));
                        stack.extend(subdirs);
                    }
                }

                let out = seen
                    .into_iter()
                    .map(|path| {
                        let file_id = self.file_id_for(&path);
                        ResolvedDbFile { path, file_id }
                    })
                    .collect();
                Ok(out)
            }
        }
    }

    fn file_id_for(&self, path: &Path) -> String {
        if self.anonymize_db_file {
            anonymized_file_id(path)
        } else {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| anonymized_file_id(path))
        }
    }

    pub fn summary(&self) -> MountSummary {
        let matched_files = self.resolve_files().map(|v| v.len()).unwrap_or(0);
        MountSummary {
            mount_id: self.id.clone(),
            kind: if self.is_glob() {
                "glob".into()
            } else {
                "file".into()
            },
            tables: self.tables.clone(),
            max_rows: self.max_rows,
            max_bytes: self.max_bytes,
            max_files: self.max_files,
            timeout_ms: self.timeout_ms,
            audience: self.audience,
            matched_files,
        }
    }
}

impl MountRegistry {
    /// Default config path: `$NINA_MOUNTS_PATH` if set, otherwise `~/.nina/mounts.toml`.
    pub fn default_path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("NINA_MOUNTS_PATH") {
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".nina").join("mounts.toml"))
    }

    /// Load `mounts.toml` from disk, enforcing owner-only (`0600` or stricter)
    /// permissions and rejecting symlinks on Unix.
    pub fn load_from_path(path: &Path) -> Result<Self, SqliteRepoError> {
        verify_mounts_file_permissions(path)?;
        let content = std::fs::read_to_string(path)?;
        Self::from_toml_str(&content, None)
    }

    /// Load `mounts.toml` if it exists; return an empty registry if the file is absent.
    pub fn load_optional(path: &Path) -> Result<Self, SqliteRepoError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        Self::load_from_path(path)
    }

    /// Parse a `mounts.toml` string directly (supply `home` to override `HOME` in tests).
    pub fn from_toml_str(toml_str: &str, home: Option<&Path>) -> Result<Self, SqliteRepoError> {
        let raw: RawMountsFile = toml::from_str(toml_str)
            .map_err(|e| SqliteRepoError::InvalidConfig(format!("mounts.toml parse error: {e}")))?;

        let mut mounts = BTreeMap::new();
        for (id, spec) in raw.mounts {
            validate_mount_id(&id)?;
            if spec.tables.is_empty() {
                return Err(SqliteRepoError::InvalidConfig(format!(
                    "mount {id:?}: `tables` allowlist must be non-empty"
                )));
            }
            let mut allowed_tables = BTreeSet::new();
            for t in &spec.tables {
                validate_table_name(t)?;
                allowed_tables.insert(t.to_ascii_lowercase());
            }

            let root = match spec.root {
                Some(r) => {
                    let trimmed = r.trim();
                    if trimmed.is_empty() {
                        return Err(SqliteRepoError::InvalidConfig(format!(
                            "mount {id:?}: `root` must not be empty"
                        )));
                    }
                    let expanded = expand_tilde(trimmed, home)?;
                    let pb = PathBuf::from(expanded);
                    if has_parent_dir_component(&pb) {
                        return Err(SqliteRepoError::InvalidConfig(format!(
                            "mount {id:?}: `root` must not contain '..' components"
                        )));
                    }
                    Some(pb)
                }
                None => None,
            };

            let source = match (spec.path, spec.glob) {
                (Some(p), None) => {
                    if p.trim().is_empty() {
                        return Err(SqliteRepoError::InvalidConfig(format!(
                            "mount {id:?}: `path` must not be empty"
                        )));
                    }
                    let expanded = expand_tilde(p.trim(), home)?;
                    MountSource::SingleFile(PathBuf::from(expanded))
                }
                (None, Some(globs)) => {
                    if globs.is_empty() {
                        return Err(SqliteRepoError::InvalidConfig(format!(
                            "mount {id:?}: `glob` list must not be empty"
                        )));
                    }
                    let mut expanded_globs = Vec::with_capacity(globs.len());
                    for g in globs {
                        let trimmed = g.trim();
                        if trimmed.is_empty() {
                            return Err(SqliteRepoError::InvalidConfig(format!(
                                "mount {id:?}: empty glob entry"
                            )));
                        }
                        let expanded = expand_tilde(trimmed, home)?;
                        if has_parent_dir_component(Path::new(&expanded)) {
                            return Err(SqliteRepoError::InvalidConfig(format!(
                                "mount {id:?}: glob pattern must not contain '..' components"
                            )));
                        }
                        expanded_globs.push(expanded);
                    }
                    MountSource::GlobPatterns(expanded_globs)
                }
                (Some(_), Some(_)) => {
                    return Err(SqliteRepoError::InvalidConfig(format!(
                        "mount {id:?}: specify either `path` or `glob`, not both"
                    )));
                }
                (None, None) => {
                    return Err(SqliteRepoError::InvalidConfig(format!(
                        "mount {id:?}: must specify either `path` or `glob`"
                    )));
                }
            };

            let max_rows = match spec.max_rows {
                Some(0) => {
                    return Err(SqliteRepoError::InvalidConfig(format!(
                        "mount {id:?}: `max_rows` must be >= 1"
                    )));
                }
                Some(n) => n.min(HARD_MAX_ROWS),
                None => DEFAULT_MAX_ROWS,
            };

            let max_bytes = match spec.max_bytes {
                Some(0) => {
                    return Err(SqliteRepoError::InvalidConfig(format!(
                        "mount {id:?}: `max_bytes` must be >= 1"
                    )));
                }
                Some(n) => n.min(HARD_MAX_BYTES),
                None => DEFAULT_MAX_BYTES,
            };

            let max_files = match spec.max_files {
                Some(0) => {
                    return Err(SqliteRepoError::InvalidConfig(format!(
                        "mount {id:?}: `max_files` must be >= 1"
                    )));
                }
                Some(n) => n.min(HARD_MAX_FILES),
                None => DEFAULT_MAX_FILES,
            };

            let timeout_ms = match spec.timeout_ms {
                Some(0) => {
                    return Err(SqliteRepoError::InvalidConfig(format!(
                        "mount {id:?}: `timeout_ms` must be >= 1"
                    )));
                }
                Some(ms) => ms.min(HARD_MAX_TIMEOUT_MS),
                None => DEFAULT_TIMEOUT_MS,
            };

            let mut allowed_peers = BTreeSet::new();
            for peer in spec.allowed_peers {
                let p = peer.trim().to_ascii_lowercase();
                if p.is_empty() {
                    return Err(SqliteRepoError::InvalidConfig(format!(
                        "mount {id:?}: `allowed_peers` must not contain empty entries"
                    )));
                }
                allowed_peers.insert(p);
            }
            if spec.audience == Audience::Peers && allowed_peers.is_empty() {
                return Err(SqliteRepoError::InvalidConfig(format!(
                    "mount {id:?}: audience='peers' requires non-empty `allowed_peers`"
                )));
            }
            if spec.audience != Audience::Peers && !allowed_peers.is_empty() {
                return Err(SqliteRepoError::InvalidConfig(format!(
                    "mount {id:?}: `allowed_peers` is only valid when audience='peers'"
                )));
            }

            let entry = MountEntry {
                id: id.clone(),
                source,
                root,
                tables: spec.tables,
                allowed_tables,
                max_rows,
                max_bytes,
                max_files,
                timeout_ms,
                audience: spec.audience,
                allowed_peers,
                anonymize_db_file: spec.anonymize_db_file.unwrap_or(true),
            };
            mounts.insert(id, entry);
        }

        Ok(Self { mounts })
    }

    pub fn get(&self, mount_id: &str) -> Result<&MountEntry, SqliteRepoError> {
        validate_mount_id(mount_id)?;
        self.mounts
            .get(mount_id)
            .ok_or_else(|| SqliteRepoError::MountNotFound(mount_id.to_string()))
    }

    pub fn summaries(&self) -> Vec<MountSummary> {
        self.mounts.values().map(MountEntry::summary).collect()
    }

    /// Return summaries only for mounts whose audience admits `caller`.
    pub fn summaries_for(
        &self,
        caller: &CallerIdentity,
        self_devices: &BTreeSet<String>,
    ) -> Vec<MountSummary> {
        self.mounts
            .values()
            .filter(|m| m.check_audience(caller, self_devices, None).is_ok())
            .map(MountEntry::summary)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.mounts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.mounts.is_empty()
    }
}

/// Enforce that `mounts.toml` is a regular file with no group/other permissions (`0600` or stricter).
pub fn verify_mounts_file_permissions(path: &Path) -> Result<(), SqliteRepoError> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(SqliteRepoError::UnsafePermissions(format!(
            "{}: mounts.toml must be a regular file, not a symlink",
            path.display()
        )));
    }
    if !meta.file_type().is_file() {
        return Err(SqliteRepoError::UnsafePermissions(format!(
            "{}: mounts.toml must be a regular file",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(SqliteRepoError::UnsafePermissions(format!(
                "{}: mode {:04o} is too permissive; chmod 0600 required",
                path.display(),
                mode
            )));
        }
    }
    Ok(())
}
