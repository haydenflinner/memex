//! Opt-in OS folder sync edge backed by content-addressed [`BlobDir`] storage
//! and immutable BLAKE3 manifest snapshots.
//!
//! Each bound Circle/Channel maps an opted-in local OS directory to a
//! deterministic [`FolderManifest`]. File bytes live in [`BlobDir`] under
//! their BLAKE3 digest; manifest snapshots freeze under a sibling
//! `*-sf-snapshots/` directory with write-once semantics.
//!
//! Security invariants:
//! - Every relative path is normalized and validated against traversal (`..`,
//!   leading separators, drive prefixes, NUL bytes, backslashes).
//! - Symlinks escaping the canonicalized root (or any symlink on write) fail
//!   closed with [`SharedFolderError::SymlinkEscape`].
//! - Concurrent local vs remote edits never silently overwrite the local file;
//!   the remote version is written to a deterministic conflict copy path.
//! - Disk mutations refuse to run unless [`SyncBinding::enabled`] is `true`.

use crate::{is_blob_hash, write_atomic, BlobDir};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Prefix for internal sync metadata files skipped during directory scans.
pub const META_PREFIX: &str = ".memex-sf-";

/// Default manifest filename stored inside an opted-in sync root.
pub const MANIFEST_FILENAME: &str = ".memex-sf-manifest";

/// AES-256-GCM key length for optional E2EE envelope sealing.
pub const ENVELOPE_KEY_LEN: usize = 32;

/// AES-256-GCM nonce length prepended to sealed envelope bytes.
pub const ENVELOPE_NONCE_LEN: usize = 12;

/// AES-256-GCM authentication tag length.
pub const ENVELOPE_TAG_LEN: usize = 16;

/// Errors returned by shared channel folder scan, snapshot, and mirror helpers.
#[derive(Debug, thiserror::Error)]
pub enum SharedFolderError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid relative path: {0}")]
    InvalidPath(String),
    #[error("invalid scope identifier: {0}")]
    InvalidId(String),
    #[error("symlink escape refused: {0}")]
    SymlinkEscape(String),
    #[error("folder sync is not opted in for {0}")]
    NotOptedIn(String),
    #[error("content hash mismatch (expected {expected}, got {actual})")]
    HashMismatch { expected: String, actual: String },
    #[error("missing blob {hash} for {rel_path}")]
    MissingBlob { rel_path: String, hash: String },
    #[error("corrupt manifest or snapshot: {0}")]
    SnapshotCorrupt(String),
    #[error("envelope crypto error: {0}")]
    Crypto(String),
}

/// One tracked file or tombstone inside a shared Circle/Channel folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    /// Normalized forward-slash path relative to the sync root.
    pub rel_path: String,
    /// Lowercase 64-hex BLAKE3 digest of the file bytes (or last live bytes for tombstones).
    pub blake3_hash: String,
    /// File length in bytes (`0` if tombstone with no retained payload size).
    pub size_bytes: u64,
    /// Last-modified time as seconds since Unix epoch (excluded from snapshot score).
    pub mtime_unix_secs: u64,
    /// `true` when this entry records a deletion tombstone.
    pub deleted: bool,
    /// Monotonic logical revision for this path (starts at `1`).
    pub version: u64,
}

/// Deterministic, sorted manifest for one Circle/Channel shared folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderManifest {
    pub circle_id: String,
    pub channel_id: String,
    pub entries: BTreeMap<String, ManifestEntry>,
}

impl FolderManifest {
    pub fn new(circle_id: impl Into<String>, channel_id: impl Into<String>) -> Self {
        Self {
            circle_id: circle_id.into(),
            channel_id: channel_id.into(),
            entries: BTreeMap::new(),
        }
    }

    pub fn live_count(&self) -> usize {
        self.entries.values().filter(|e| !e.deleted).count()
    }

    pub fn tombstone_count(&self) -> usize {
        self.entries.values().filter(|e| e.deleted).count()
    }
}

/// Opt-in binding between a Circle/Channel and one local OS directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncBinding {
    pub circle_id: String,
    pub channel_id: String,
    pub root_dir: PathBuf,
    pub device_id: String,
    /// Must be explicitly `true` before any mirror operation writes or deletes files.
    pub enabled: bool,
}

impl SyncBinding {
    pub fn new(
        circle_id: impl Into<String>,
        channel_id: impl Into<String>,
        root_dir: impl Into<PathBuf>,
        device_id: impl Into<String>,
        enabled: bool,
    ) -> Result<Self, SharedFolderError> {
        let circle_id = circle_id.into();
        let channel_id = channel_id.into();
        let device_id = device_id.into();
        validate_scope_id(&circle_id)?;
        validate_scope_id(&channel_id)?;
        validate_scope_id(&device_id)?;
        Ok(Self {
            circle_id,
            channel_id,
            root_dir: root_dir.into(),
            device_id,
            enabled,
        })
    }
}

/// Deterministic action emitted by [`plan_reconcile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileOp {
    KeepLocal {
        rel_path: String,
        hash: String,
    },
    PullRemote {
        rel_path: String,
        hash: String,
        size_bytes: u64,
        version: u64,
    },
    PushLocal {
        rel_path: String,
        hash: String,
        size_bytes: u64,
        version: u64,
    },
    DeleteLocal {
        rel_path: String,
    },
    DeleteRemote {
        rel_path: String,
    },
    ConflictCopy {
        rel_path: String,
        conflict_rel_path: String,
        local_hash: String,
        remote_hash: String,
        remote_size_bytes: u64,
        remote_version: u64,
    },
}

/// Full output of reconciling local and remote manifests against an optional base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcilePlan {
    pub ops: Vec<ReconcileOp>,
    pub merged: FolderManifest,
    pub snapshot_hash: String,
}

impl ReconcilePlan {
    pub fn conflict_count(&self) -> usize {
        self.ops
            .iter()
            .filter(|op| matches!(op, ReconcileOp::ConflictCopy { .. }))
            .count()
    }
}

/// Summary returned after [`apply_mirror_plan`] finishes updating the OS root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorReport {
    pub pulled: usize,
    pub deleted_local: usize,
    pub conflict_copies: Vec<String>,
    pub pushed: usize,
    pub deleted_remote: usize,
    pub snapshot_hash: String,
}

/// Sibling snapshot directory beside a [`BlobDir`] root (`blobs/` -> `blobs-sf-snapshots/`).
pub fn snapshot_dir(blobs: &BlobDir) -> PathBuf {
    let mut name = blobs.root().as_os_str().to_os_string();
    name.push("-sf-snapshots");
    PathBuf::from(name)
}

/// Validate a Circle, Channel, or device identifier.
///
/// Allows only non-empty ASCII `[A-Za-z0-9._-]` without `..` segments.
pub fn validate_scope_id(id: &str) -> Result<(), SharedFolderError> {
    if id.is_empty() || id.len() > 128 || id == "." || id == ".." || id.contains("..") {
        return Err(SharedFolderError::InvalidId(id.to_string()));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(SharedFolderError::InvalidId(id.to_string()));
    }
    Ok(())
}

/// Validate and normalize a relative path inside a shared folder.
///
/// Rejects empty strings, NUL bytes, leading `/` or `\`, Windows drive prefixes
/// (`C:...`), backslashes, `.`, `..`, and empty segments (`a//b`).
pub fn validate_rel_path(rel: &str) -> Result<String, SharedFolderError> {
    if rel.is_empty() || rel.contains('\0') {
        return Err(SharedFolderError::InvalidPath(rel.to_string()));
    }
    if rel.starts_with('/') || rel.starts_with('\\') || rel.contains('\\') {
        return Err(SharedFolderError::InvalidPath(rel.to_string()));
    }
    let bytes = rel.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(SharedFolderError::InvalidPath(rel.to_string()));
    }
    let mut parts = Vec::new();
    for seg in rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(SharedFolderError::InvalidPath(rel.to_string()));
        }
        parts.push(seg);
    }
    let candidate = Path::new(rel);
    for comp in candidate.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(SharedFolderError::InvalidPath(rel.to_string()));
        }
    }
    Ok(parts.join("/"))
}

/// Resolve a validated relative path strictly inside `root`.
///
/// Refuses symlinks on any existing intermediate component or target when
/// `forbid_any_symlink` is `true`, and always refuses symlinks whose canonical
/// target escapes the canonicalized `root`.
pub fn resolve_under_root(
    root: &Path,
    rel: &str,
    forbid_any_symlink: bool,
) -> Result<PathBuf, SharedFolderError> {
    let norm = validate_rel_path(rel)?;
    let root_canon = std::fs::canonicalize(root)?;
    if !root_canon.is_dir() {
        return Err(SharedFolderError::InvalidPath(format!(
            "sync root is not a directory: {}",
            root.display()
        )));
    }
    let mut cur = root_canon.clone();
    for seg in norm.split('/') {
        cur.push(seg);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    if forbid_any_symlink {
                        return Err(SharedFolderError::SymlinkEscape(norm));
                    }
                    let target = std::fs::canonicalize(&cur)
                        .map_err(|_| SharedFolderError::SymlinkEscape(norm.clone()))?;
                    if !target.starts_with(&root_canon) {
                        return Err(SharedFolderError::SymlinkEscape(norm));
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(SharedFolderError::Io(e)),
        }
    }
    if !cur.starts_with(&root_canon) {
        return Err(SharedFolderError::InvalidPath(norm));
    }
    Ok(cur)
}

/// Format a deterministic conflict-copy relative path that preserves the
/// original directory and file extension while naming the remote device and
/// short content digest.
pub fn format_conflict_copy_path(
    rel_path: &str,
    device_id: &str,
    remote_hash: &str,
) -> Result<String, SharedFolderError> {
    let norm = validate_rel_path(rel_path)?;
    validate_scope_id(device_id)?;
    let short_hash = if remote_hash.is_empty() {
        "00000000".to_string()
    } else if remote_hash.len() >= 8 {
        remote_hash[..8].to_ascii_lowercase()
    } else {
        remote_hash.to_ascii_lowercase()
    };
    if !short_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(SharedFolderError::InvalidPath(format!(
            "invalid conflict hash prefix: {remote_hash}"
        )));
    }
    let suffix = format!(" (conflict-{device_id}-{short_hash})");
    let (dir, filename) = match norm.rsplit_once('/') {
        Some((d, f)) => (Some(d), f),
        None => (None, norm.as_str()),
    };
    let conflict_name = match filename.rsplit_once('.') {
        Some(("", _)) | None => format!("{filename}{suffix}"),
        Some((stem, ext)) => format!("{stem}{suffix}.{ext}"),
    };
    match dir {
        Some(d) => Ok(format!("{d}/{conflict_name}")),
        None => Ok(conflict_name),
    }
}

/// Compute the deterministic Venti-style BLAKE3 digest for a manifest.
///
/// Modification timestamps are intentionally excluded so identical files and
/// logical versions across devices converge on the exact same snapshot hash.
pub fn manifest_snapshot_hash(manifest: &FolderManifest) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"memex.shared-folder.v1\0");
    hasher.update(manifest.circle_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(manifest.channel_id.as_bytes());
    hasher.update(b"\0");
    for (key, entry) in &manifest.entries {
        hasher.update(key.as_bytes());
        hasher.update(b"\0");
        hasher.update(entry.blake3_hash.to_ascii_lowercase().as_bytes());
        hasher.update(b"\0");
        hasher.update(&entry.size_bytes.to_le_bytes());
        hasher.update(&[u8::from(entry.deleted)]);
        hasher.update(&entry.version.to_le_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

fn escape_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '\t' => out.push_str("%09"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            other => out.push(other),
        }
    }
    out
}

fn unescape_field(raw: &str) -> Result<String, SharedFolderError> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(SharedFolderError::SnapshotCorrupt(
                    "truncated percent escape".into(),
                ));
            }
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|e| SharedFolderError::SnapshotCorrupt(e.to_string()))
}

fn hex_nibble(b: u8) -> Result<u8, SharedFolderError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(SharedFolderError::SnapshotCorrupt(format!(
            "invalid hex byte in escape: {b}"
        ))),
    }
}

/// Serialize a [`FolderManifest`] into deterministic canonical TSV lines.
pub fn encode_manifest(manifest: &FolderManifest) -> String {
    let mut lines = Vec::with_capacity(manifest.entries.len() + 1);
    lines.push(format!(
        "SFMANIFEST\t1\t{}\t{}",
        escape_field(&manifest.circle_id),
        escape_field(&manifest.channel_id)
    ));
    for entry in manifest.entries.values() {
        lines.push(format!(
            "E\t{}\t{}\t{}\t{}\t{}\t{}",
            entry.blake3_hash.to_ascii_lowercase(),
            entry.size_bytes,
            entry.mtime_unix_secs,
            u8::from(entry.deleted),
            entry.version,
            escape_field(&entry.rel_path)
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// Parse a canonical TSV manifest emitted by [`encode_manifest`].
pub fn decode_manifest(text: &str) -> Result<FolderManifest, SharedFolderError> {
    let mut lines = text.lines();
    let header = lines
        .next()
        .ok_or_else(|| SharedFolderError::SnapshotCorrupt("missing manifest header".into()))?;
    let hparts: Vec<&str> = header.split('\t').collect();
    if hparts.len() != 4 || hparts[0] != "SFMANIFEST" || hparts[1] != "1" {
        return Err(SharedFolderError::SnapshotCorrupt(
            "invalid manifest header".into(),
        ));
    }
    let circle_id = unescape_field(hparts[2])?;
    let channel_id = unescape_field(hparts[3])?;
    validate_scope_id(&circle_id)?;
    validate_scope_id(&channel_id)?;

    let mut manifest = FolderManifest::new(circle_id, channel_id);
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() != 7 || parts[0] != "E" {
            return Err(SharedFolderError::SnapshotCorrupt(format!(
                "invalid manifest row: {line}"
            )));
        }
        let hash = parts[1].to_ascii_lowercase();
        if !is_blob_hash(&hash) {
            return Err(SharedFolderError::SnapshotCorrupt(format!(
                "invalid blob hash in manifest: {}",
                parts[1]
            )));
        }
        let size_bytes = parts[2]
            .parse::<u64>()
            .map_err(|e| SharedFolderError::SnapshotCorrupt(e.to_string()))?;
        let mtime_unix_secs = parts[3]
            .parse::<u64>()
            .map_err(|e| SharedFolderError::SnapshotCorrupt(e.to_string()))?;
        let deleted = match parts[4] {
            "0" => false,
            "1" => true,
            other => {
                return Err(SharedFolderError::SnapshotCorrupt(format!(
                    "invalid deleted flag: {other}"
                )))
            }
        };
        let version = parts[5]
            .parse::<u64>()
            .map_err(|e| SharedFolderError::SnapshotCorrupt(e.to_string()))?;
        let rel_path = validate_rel_path(&unescape_field(parts[6])?)?;
        manifest.entries.insert(
            rel_path.clone(),
            ManifestEntry {
                rel_path,
                blake3_hash: hash,
                size_bytes,
                mtime_unix_secs,
                deleted,
                version,
            },
        );
    }
    Ok(manifest)
}

/// Freeze `manifest` as an immutable snapshot under `snapshot_dir(blobs)`.
///
/// Write-once: if the exact snapshot digest already exists on disk, returns
/// its hash without rewriting.
pub fn write_snapshot(
    manifest: &FolderManifest,
    blobs: &BlobDir,
) -> Result<String, SharedFolderError> {
    let hash = manifest_snapshot_hash(manifest);
    let dir = snapshot_dir(blobs);
    let path = dir.join(&hash);
    if path.is_file() {
        return Ok(hash);
    }
    let encoded = encode_manifest(manifest);
    write_atomic(&path, encoded.as_bytes())?;
    Ok(hash)
}

/// Load a frozen manifest snapshot and verify its BLAKE3 snapshot digest.
pub fn load_snapshot(
    snapshot_hash: &str,
    blobs: &BlobDir,
) -> Result<FolderManifest, SharedFolderError> {
    if !is_blob_hash(snapshot_hash) {
        return Err(SharedFolderError::SnapshotCorrupt(format!(
            "invalid snapshot hash: {snapshot_hash}"
        )));
    }
    let expected = snapshot_hash.to_ascii_lowercase();
    let path = snapshot_dir(blobs).join(&expected);
    let text = std::fs::read_to_string(&path)?;
    let manifest = decode_manifest(&text)?;
    let actual = manifest_snapshot_hash(&manifest);
    if actual != expected {
        return Err(SharedFolderError::HashMismatch { expected, actual });
    }
    Ok(manifest)
}

/// List frozen snapshot digests sorted lexicographically.
pub fn list_snapshots(blobs: &BlobDir) -> Result<Vec<String>, SharedFolderError> {
    let dir = snapshot_dir(blobs);
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(SharedFolderError::Io(e)),
    };
    let mut out = Vec::new();
    for entry in entries {
        let name = entry?.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if is_blob_hash(name) {
            out.push(name.to_ascii_lowercase());
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Deterministically scan `root`, ingest file bytes into `blobs`, and build a
/// [`FolderManifest`].
///
/// Internal `.memex-sf-*` metadata entries are ignored. Any symlink whose
/// target is dangling or escapes `root` fails closed with
/// [`SharedFolderError::SymlinkEscape`]. Missing paths that appeared as live
/// entries in `prev` become deletion tombstones with incremented versions.
pub fn scan_root(
    root: &Path,
    blobs: &BlobDir,
    circle_id: &str,
    channel_id: &str,
    prev: Option<&FolderManifest>,
) -> Result<FolderManifest, SharedFolderError> {
    validate_scope_id(circle_id)?;
    validate_scope_id(channel_id)?;
    let root_canon = std::fs::canonicalize(root)?;
    if !root_canon.is_dir() {
        return Err(SharedFolderError::InvalidPath(format!(
            "sync root is not a directory: {}",
            root.display()
        )));
    }
    let mut manifest = FolderManifest::new(circle_id, channel_id);
    walk_dir_sorted(&root_canon, "", blobs, prev, &mut manifest)?;

    if let Some(previous) = prev {
        for (rel_path, old) in &previous.entries {
            if manifest.entries.contains_key(rel_path) {
                continue;
            }
            if old.deleted {
                manifest.entries.insert(rel_path.clone(), old.clone());
            } else {
                manifest.entries.insert(
                    rel_path.clone(),
                    ManifestEntry {
                        rel_path: rel_path.clone(),
                        blake3_hash: old.blake3_hash.clone(),
                        size_bytes: old.size_bytes,
                        mtime_unix_secs: old.mtime_unix_secs,
                        deleted: true,
                        version: old.version.saturating_add(1),
                    },
                );
            }
        }
    }
    Ok(manifest)
}

fn walk_dir_sorted(
    dir: &Path,
    prefix: &str,
    blobs: &BlobDir,
    prev: Option<&FolderManifest>,
    out: &mut FolderManifest,
) -> Result<(), SharedFolderError> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let fname = entry.file_name();
        let name = fname.to_str().ok_or_else(|| {
            SharedFolderError::InvalidPath(format!("non-UTF8 filename in {}", dir.display()))
        })?;
        if name.starts_with(META_PREFIX) {
            continue;
        }
        names.push(name.to_string());
    }
    names.sort();

    for name in names {
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let norm = validate_rel_path(&rel)?;
        let full = dir.join(&name);
        let sym_meta = std::fs::symlink_metadata(&full)?;
        if sym_meta.file_type().is_symlink() {
            // Refuse all symlinks (escaping, dangling, or internal) so scans stay
            // strictly confined, acyclic, and portable across devices.
            return Err(SharedFolderError::SymlinkEscape(norm));
        }
        if sym_meta.is_dir() {
            walk_dir_sorted(&full, &norm, blobs, prev, out)?;
        } else if sym_meta.is_file() {
            let bytes = std::fs::read(&full)?;
            let hash = blobs.put(&bytes)?;
            let size_bytes = bytes.len() as u64;
            let mtime_unix_secs = sym_meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let version = match prev.and_then(|p| p.entries.get(&norm)) {
                Some(old) if !old.deleted && old.blake3_hash == hash => old.version,
                Some(old) => old.version.saturating_add(1),
                None => 1,
            };
            out.entries.insert(
                norm.clone(),
                ManifestEntry {
                    rel_path: norm,
                    blake3_hash: hash,
                    size_bytes,
                    mtime_unix_secs,
                    deleted: false,
                    version,
                },
            );
        }
    }
    Ok(())
}

/// Reconcile `local` and `remote` manifests against an optional common `base`.
///
/// Concurrent edits to the same path never silently overwrite `local`; they
/// emit [`ReconcileOp::ConflictCopy`] with a deterministic suffix naming
/// `device_id` and the first 8 hex digits of the remote hash.
pub fn plan_reconcile(
    base: Option<&FolderManifest>,
    local: &FolderManifest,
    remote: &FolderManifest,
    device_id: &str,
) -> Result<ReconcilePlan, SharedFolderError> {
    validate_scope_id(&local.circle_id)?;
    validate_scope_id(&local.channel_id)?;
    validate_scope_id(device_id)?;
    if local.circle_id != remote.circle_id || local.channel_id != remote.channel_id {
        return Err(SharedFolderError::InvalidId(
            "mismatched circle_id or channel_id across manifests".into(),
        ));
    }

    let mut keys: BTreeSet<String> = BTreeSet::new();
    if let Some(b) = base {
        keys.extend(b.entries.keys().cloned());
    }
    keys.extend(local.entries.keys().cloned());
    keys.extend(remote.entries.keys().cloned());

    let mut ops = Vec::new();
    let mut merged = FolderManifest::new(local.circle_id.clone(), local.channel_id.clone());

    for rel_path in keys {
        validate_rel_path(&rel_path)?;
        let b_entry = base.and_then(|b| b.entries.get(&rel_path));
        let l_entry = local.entries.get(&rel_path);
        let r_entry = remote.entries.get(&rel_path);

        match (l_entry, r_entry) {
            (None, None) => continue,
            (Some(l), None) => {
                if !l.deleted {
                    // Without an explicit remote tombstone, keep local live files.
                    ops.push(ReconcileOp::PushLocal {
                        rel_path: rel_path.clone(),
                        hash: l.blake3_hash.clone(),
                        size_bytes: l.size_bytes,
                        version: l.version,
                    });
                }
                merged.entries.insert(rel_path, l.clone());
            }
            (None, Some(r)) => {
                if r.deleted {
                    merged.entries.insert(rel_path, r.clone());
                } else {
                    ops.push(ReconcileOp::PullRemote {
                        rel_path: rel_path.clone(),
                        hash: r.blake3_hash.clone(),
                        size_bytes: r.size_bytes,
                        version: r.version,
                    });
                    merged.entries.insert(rel_path, r.clone());
                }
            }
            (Some(l), Some(r)) => {
                if same_state(l, r) {
                    ops.push(ReconcileOp::KeepLocal {
                        rel_path: rel_path.clone(),
                        hash: l.blake3_hash.clone(),
                    });
                    let mut kept = l.clone();
                    kept.version = l.version.max(r.version);
                    merged.entries.insert(rel_path, kept);
                    continue;
                }
                let local_changed = !entry_matches(b_entry, l);
                let remote_changed = !entry_matches(b_entry, r);

                if local_changed && !remote_changed {
                    if l.deleted {
                        ops.push(ReconcileOp::DeleteRemote {
                            rel_path: rel_path.clone(),
                        });
                    } else {
                        ops.push(ReconcileOp::PushLocal {
                            rel_path: rel_path.clone(),
                            hash: l.blake3_hash.clone(),
                            size_bytes: l.size_bytes,
                            version: l.version,
                        });
                    }
                    merged.entries.insert(rel_path, l.clone());
                } else if !local_changed && remote_changed {
                    if r.deleted {
                        ops.push(ReconcileOp::DeleteLocal {
                            rel_path: rel_path.clone(),
                        });
                    } else {
                        ops.push(ReconcileOp::PullRemote {
                            rel_path: rel_path.clone(),
                            hash: r.blake3_hash.clone(),
                            size_bytes: r.size_bytes,
                            version: r.version,
                        });
                    }
                    merged.entries.insert(rel_path, r.clone());
                } else {
                    // Concurrent divergence on both sides.
                    match (l.deleted, r.deleted) {
                        (false, false) => {
                            let conflict_rel_path =
                                format_conflict_copy_path(&rel_path, device_id, &r.blake3_hash)?;
                            ops.push(ReconcileOp::ConflictCopy {
                                rel_path: rel_path.clone(),
                                conflict_rel_path: conflict_rel_path.clone(),
                                local_hash: l.blake3_hash.clone(),
                                remote_hash: r.blake3_hash.clone(),
                                remote_size_bytes: r.size_bytes,
                                remote_version: r.version,
                            });
                            merged.entries.insert(rel_path, l.clone());
                            merged.entries.insert(
                                conflict_rel_path.clone(),
                                ManifestEntry {
                                    rel_path: conflict_rel_path,
                                    blake3_hash: r.blake3_hash.clone(),
                                    size_bytes: r.size_bytes,
                                    mtime_unix_secs: r.mtime_unix_secs,
                                    deleted: false,
                                    version: r.version,
                                },
                            );
                        }
                        (false, true) => {
                            // Local edit vs remote delete: preserve the live local file.
                            ops.push(ReconcileOp::PushLocal {
                                rel_path: rel_path.clone(),
                                hash: l.blake3_hash.clone(),
                                size_bytes: l.size_bytes,
                                version: l.version.max(r.version) + 1,
                            });
                            let mut kept = l.clone();
                            kept.version = l.version.max(r.version) + 1;
                            merged.entries.insert(rel_path, kept);
                        }
                        (true, false) => {
                            // Local delete vs remote edit: preserve the live remote file.
                            ops.push(ReconcileOp::PullRemote {
                                rel_path: rel_path.clone(),
                                hash: r.blake3_hash.clone(),
                                size_bytes: r.size_bytes,
                                version: l.version.max(r.version) + 1,
                            });
                            let mut kept = r.clone();
                            kept.version = l.version.max(r.version) + 1;
                            merged.entries.insert(rel_path, kept);
                        }
                        (true, true) => {
                            let mut kept = l.clone();
                            kept.version = l.version.max(r.version);
                            merged.entries.insert(rel_path, kept);
                        }
                    }
                }
            }
        }
    }

    let snapshot_hash = manifest_snapshot_hash(&merged);
    Ok(ReconcilePlan {
        ops,
        merged,
        snapshot_hash,
    })
}

fn same_state(a: &ManifestEntry, b: &ManifestEntry) -> bool {
    a.deleted == b.deleted && a.blake3_hash.eq_ignore_ascii_case(&b.blake3_hash)
}

fn entry_matches(base: Option<&ManifestEntry>, cur: &ManifestEntry) -> bool {
    match base {
        Some(b) => same_state(b, cur),
        None => false,
    }
}

/// Apply a [`ReconcilePlan`] to an opted-in local OS root directory.
///
/// Refuses to mutate disk when `binding.enabled` is `false`. Re-validates
/// every path against `binding.root_dir`, rejects any symlink component,
/// verifies BLAKE3 hashes before writing, writes atomically, persists
/// `.memex-sf-manifest`, and freezes an immutable snapshot under
/// `snapshot_dir(blobs)`.
pub fn apply_mirror_plan(
    binding: &SyncBinding,
    plan: &ReconcilePlan,
    blobs: &BlobDir,
) -> Result<MirrorReport, SharedFolderError> {
    if !binding.enabled {
        return Err(SharedFolderError::NotOptedIn(format!(
            "{}/{}",
            binding.circle_id, binding.channel_id
        )));
    }
    if !binding.root_dir.exists() {
        std::fs::create_dir_all(&binding.root_dir)?;
    }
    let mut pulled = 0usize;
    let mut deleted_local = 0usize;
    let mut conflict_copies = Vec::new();
    let mut pushed = 0usize;
    let mut deleted_remote = 0usize;

    for op in &plan.ops {
        match op {
            ReconcileOp::KeepLocal { .. } => {}
            ReconcileOp::PushLocal { .. } => pushed += 1,
            ReconcileOp::DeleteRemote { .. } => deleted_remote += 1,
            ReconcileOp::PullRemote { rel_path, hash, .. } => {
                let bytes = fetch_verified_blob(blobs, rel_path, hash)?;
                let target = resolve_under_root(&binding.root_dir, rel_path, true)?;
                write_atomic(&target, &bytes)?;
                pulled += 1;
            }
            ReconcileOp::ConflictCopy {
                conflict_rel_path,
                remote_hash,
                ..
            } => {
                let bytes = fetch_verified_blob(blobs, conflict_rel_path, remote_hash)?;
                let target = resolve_under_root(&binding.root_dir, conflict_rel_path, true)?;
                write_atomic(&target, &bytes)?;
                conflict_copies.push(conflict_rel_path.clone());
            }
            ReconcileOp::DeleteLocal { rel_path } => {
                let target = resolve_under_root(&binding.root_dir, rel_path, true)?;
                if target.is_file() {
                    std::fs::remove_file(&target)?;
                    deleted_local += 1;
                }
            }
        }
    }

    let manifest_path = binding.root_dir.join(MANIFEST_FILENAME);
    write_atomic(&manifest_path, encode_manifest(&plan.merged).as_bytes())?;
    let snapshot_hash = write_snapshot(&plan.merged, blobs)?;

    Ok(MirrorReport {
        pulled,
        deleted_local,
        conflict_copies,
        pushed,
        deleted_remote,
        snapshot_hash,
    })
}

fn fetch_verified_blob(
    blobs: &BlobDir,
    rel_path: &str,
    expected_hash: &str,
) -> Result<Vec<u8>, SharedFolderError> {
    let expected = expected_hash.to_ascii_lowercase();
    if !blobs.contains(&expected) {
        return Err(SharedFolderError::MissingBlob {
            rel_path: rel_path.to_string(),
            hash: expected,
        });
    }
    let bytes = blobs.get(&expected)?;
    let actual = blake3::hash(&bytes).to_hex().to_string();
    if actual != expected {
        return Err(SharedFolderError::HashMismatch { expected, actual });
    }
    Ok(bytes)
}

/// Build the domain-separated AAD string for an encrypted shared-folder blob.
pub fn envelope_aad(
    circle_id: &str,
    channel_id: &str,
    rel_path: &str,
    blake3_hash: &str,
) -> String {
    format!("memex.sf.e2ee.v1\0{circle_id}\0{channel_id}\0{rel_path}\0{blake3_hash}")
}

/// Encrypt file or manifest bytes with AES-256-GCM bound to Circle/Channel AAD.
pub fn seal_envelope(
    key: &[u8; ENVELOPE_KEY_LEN],
    aad: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, SharedFolderError> {
    let mut nonce = [0u8; ENVELOPE_NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|e| SharedFolderError::Crypto(e.to_string()))?;
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| SharedFolderError::Crypto("invalid AES-256 key".into()))?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| SharedFolderError::Crypto("encryption failed".into()))?;
    let mut out = Vec::with_capacity(ENVELOPE_NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Decrypt bytes sealed with [`seal_envelope`], failing closed on AAD or tag mismatch.
pub fn open_envelope(
    key: &[u8; ENVELOPE_KEY_LEN],
    aad: &str,
    ciphertext: &[u8],
) -> Result<Vec<u8>, SharedFolderError> {
    if ciphertext.len() < ENVELOPE_NONCE_LEN + ENVELOPE_TAG_LEN {
        return Err(SharedFolderError::Crypto("ciphertext too short".into()));
    }
    let (nonce, body) = ciphertext.split_at(ENVELOPE_NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| SharedFolderError::Crypto("invalid AES-256 key".into()))?;
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: body,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| SharedFolderError::Crypto("decryption or auth tag failed".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lit-sf-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    // r[verify sync.shared-folder.path-safety]
    #[test]
    fn validate_rel_path_blocks_traversal_and_normalizes() {
        assert_eq!(validate_rel_path("notes.md").unwrap(), "notes.md");
        assert_eq!(
            validate_rel_path("design/wireframes/v1.png").unwrap(),
            "design/wireframes/v1.png"
        );
        for bad in [
            "",
            "/etc/passwd",
            "\\windows\\system32",
            "../secret.txt",
            "a/../../b",
            "a/./b",
            "a//b",
            "C:/temp/x",
            "foo\0bar",
            "foo\\bar",
            ".",
            "..",
        ] {
            assert!(
                matches!(
                    validate_rel_path(bad),
                    Err(SharedFolderError::InvalidPath(_))
                ),
                "expected InvalidPath for {bad:?}"
            );
        }
    }

    // r[verify sync.shared-folder.path-safety]
    #[test]
    fn validate_scope_id_rejects_slashes_and_dots() {
        assert!(validate_scope_id("circle-design_01.v2").is_ok());
        for bad in ["", ".", "..", "a..b", "a/b", "a\\b", "has space"] {
            assert!(matches!(
                validate_scope_id(bad),
                Err(SharedFolderError::InvalidId(_))
            ));
        }
    }

    // r[verify sync.shared-folder.path-safety]
    #[cfg(unix)]
    #[test]
    fn scan_and_resolve_refuse_escaping_symlink() {
        let root = temp_dir("sym-root");
        let outside = temp_dir("sym-out");
        let blobs_dir = temp_dir("sym-blobs");
        let blobs = BlobDir::new(&blobs_dir);

        let secret = outside.join("secret.txt");
        std::fs::write(&secret, b"do-not-read").unwrap();
        let link = root.join("escape.txt");
        std::os::unix::fs::symlink(&secret, &link).unwrap();

        let resolved = resolve_under_root(&root, "escape.txt", false);
        assert!(matches!(resolved, Err(SharedFolderError::SymlinkEscape(_))));

        let scanned = scan_root(&root, &blobs, "design", "assets", None);
        assert!(matches!(scanned, Err(SharedFolderError::SymlinkEscape(_))));

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
        let _ = std::fs::remove_dir_all(&blobs_dir);
    }

    // r[verify sync.shared-folder.manifest]
    #[test]
    fn scan_root_is_deterministic_and_tracks_tombstones() {
        let root = temp_dir("scan-root");
        let blobs_dir = temp_dir("scan-blobs");
        let blobs = BlobDir::new(&blobs_dir);

        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("b.txt"), b"beta").unwrap();
        std::fs::write(root.join("sub/a.txt"), b"alpha").unwrap();
        std::fs::write(root.join(MANIFEST_FILENAME), b"ignored").unwrap();

        let m1 = scan_root(&root, &blobs, "studio", "main", None).unwrap();
        assert_eq!(m1.live_count(), 2);
        assert_eq!(m1.tombstone_count(), 0);
        let keys: Vec<&String> = m1.entries.keys().collect();
        assert_eq!(keys, vec!["b.txt", "sub/a.txt"]);
        assert_eq!(m1.entries["b.txt"].version, 1);

        // Unchanged rescan keeps version and snapshot hash.
        let m2 = scan_root(&root, &blobs, "studio", "main", Some(&m1)).unwrap();
        assert_eq!(manifest_snapshot_hash(&m1), manifest_snapshot_hash(&m2));

        // Removing a file creates a tombstone and bumps its version.
        std::fs::remove_file(root.join("b.txt")).unwrap();
        let m3 = scan_root(&root, &blobs, "studio", "main", Some(&m2)).unwrap();
        assert_eq!(m3.live_count(), 1);
        assert_eq!(m3.tombstone_count(), 1);
        assert!(m3.entries["b.txt"].deleted);
        assert_eq!(m3.entries["b.txt"].version, 2);
        assert_ne!(manifest_snapshot_hash(&m2), manifest_snapshot_hash(&m3));

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&blobs_dir);
    }

    // r[verify sync.shared-folder.manifest]
    #[test]
    fn manifest_roundtrip_and_snapshot_verify_hash() {
        let blobs_dir = temp_dir("snap-blobs");
        let blobs = BlobDir::new(&blobs_dir);

        let mut m = FolderManifest::new("circle-1", "general");
        let h = blobs.put(b"hello world").unwrap();
        m.entries.insert(
            "docs/hello world.txt".into(),
            ManifestEntry {
                rel_path: "docs/hello world.txt".into(),
                blake3_hash: h.clone(),
                size_bytes: 11,
                mtime_unix_secs: 1_700_000_000,
                deleted: false,
                version: 3,
            },
        );
        m.entries.insert(
            "notes/café-draft.md".into(),
            ManifestEntry {
                rel_path: "notes/café-draft.md".into(),
                blake3_hash: h,
                size_bytes: 11,
                mtime_unix_secs: 1_700_000_001,
                deleted: false,
                version: 1,
            },
        );

        let encoded = encode_manifest(&m);
        let decoded = decode_manifest(&encoded).unwrap();
        assert_eq!(decoded, m);

        let snap = write_snapshot(&m, &blobs).unwrap();
        let loaded = load_snapshot(&snap, &blobs).unwrap();
        assert_eq!(loaded, m);
        assert_eq!(list_snapshots(&blobs).unwrap(), vec![snap.clone()]);

        // Write-once tampering fails integrity check on read.
        let snap_path = snapshot_dir(&blobs).join(&snap);
        let tampered = encoded.replace("\t3\t", "\t9\t");
        std::fs::write(&snap_path, tampered).unwrap();
        assert!(matches!(
            load_snapshot(&snap, &blobs),
            Err(SharedFolderError::HashMismatch { .. })
        ));

        let _ = std::fs::remove_dir_all(&blobs_dir);
    }

    // r[verify sync.shared-folder.conflict-copy]
    #[test]
    fn format_conflict_copy_preserves_extension_and_handles_dotfiles() {
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            format_conflict_copy_path("docs/report.v2.pdf", "laptop-a", hash).unwrap(),
            "docs/report.v2 (conflict-laptop-a-01234567).pdf"
        );
        assert_eq!(
            format_conflict_copy_path("README", "phone-b", hash).unwrap(),
            "README (conflict-phone-b-01234567)"
        );
        assert_eq!(
            format_conflict_copy_path(".env.example", "desk-1", hash).unwrap(),
            ".env (conflict-desk-1-01234567).example"
        );
        assert_eq!(
            format_conflict_copy_path(".gitignore", "desk-1", hash).unwrap(),
            ".gitignore (conflict-desk-1-01234567)"
        );
    }

    // r[verify sync.shared-folder.conflict-copy]
    // r[verify sync.shared-folder.opt-in]
    #[test]
    fn concurrent_edits_create_conflict_copy_and_opt_in_guards_disk() {
        let root_a = temp_dir("rec-a");
        let root_b = temp_dir("rec-b");
        let blobs_dir = temp_dir("rec-blobs");
        let blobs = BlobDir::new(&blobs_dir);

        // Initial shared base.
        std::fs::write(root_a.join("notes.txt"), b"v1").unwrap();
        let base = scan_root(&root_a, &blobs, "team", "files", None).unwrap();

        // Concurrent edits on local (A) and remote (B).
        std::fs::write(root_a.join("notes.txt"), b"local-v2").unwrap();
        std::fs::write(root_b.join("notes.txt"), b"remote-v2").unwrap();
        std::fs::write(root_b.join("added.txt"), b"remote-only").unwrap();

        let local = scan_root(&root_a, &blobs, "team", "files", Some(&base)).unwrap();
        let remote = scan_root(&root_b, &blobs, "team", "files", Some(&base)).unwrap();
        let remote_hash = remote.entries["notes.txt"].blake3_hash.clone();

        let plan = plan_reconcile(Some(&base), &local, &remote, "device-b").unwrap();
        assert_eq!(plan.conflict_count(), 1);

        let expected_conflict =
            format_conflict_copy_path("notes.txt", "device-b", &remote_hash).unwrap();

        // Opt-in disabled: refuses to write anything to disk.
        let disabled = SyncBinding::new("team", "files", &root_a, "device-a", false).unwrap();
        assert!(matches!(
            apply_mirror_plan(&disabled, &plan, &blobs),
            Err(SharedFolderError::NotOptedIn(_))
        ));
        assert!(!root_a.join(&expected_conflict).exists());

        // Opt-in enabled: keeps local file intact and writes remote conflict copy + added file.
        let enabled = SyncBinding::new("team", "files", &root_a, "device-a", true).unwrap();
        let report = apply_mirror_plan(&enabled, &plan, &blobs).unwrap();
        assert_eq!(report.pulled, 1);
        assert_eq!(report.conflict_copies, vec![expected_conflict.clone()]);
        assert_eq!(
            std::fs::read(root_a.join("notes.txt")).unwrap(),
            b"local-v2"
        );
        assert_eq!(
            std::fs::read(root_a.join(&expected_conflict)).unwrap(),
            b"remote-v2"
        );
        assert_eq!(
            std::fs::read(root_a.join("added.txt")).unwrap(),
            b"remote-only"
        );
        assert!(root_a.join(MANIFEST_FILENAME).is_file());
        assert!(load_snapshot(&report.snapshot_hash, &blobs).is_ok());

        let _ = std::fs::remove_dir_all(&root_a);
        let _ = std::fs::remove_dir_all(&root_b);
        let _ = std::fs::remove_dir_all(&blobs_dir);
    }

    // r[verify sync.shared-folder.opt-in]
    #[test]
    fn e2ee_envelope_roundtrip_binds_aad() {
        let key = [0x42u8; ENVELOPE_KEY_LEN];
        let aad = envelope_aad("team", "files", "notes.txt", &"a".repeat(64));
        let wrong_aad = envelope_aad("other", "files", "notes.txt", &"a".repeat(64));
        let sealed = seal_envelope(&key, &aad, b"secret bytes").unwrap();
        assert_ne!(&sealed, b"secret bytes");
        assert_eq!(open_envelope(&key, &aad, &sealed).unwrap(), b"secret bytes");
        assert!(matches!(
            open_envelope(&key, &wrong_aad, &sealed),
            Err(SharedFolderError::Crypto(_))
        ));
    }
}
