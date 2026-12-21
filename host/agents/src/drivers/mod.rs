//! Harness driver registry and dispatch (`memex.agents.v1`).
//!
//! Phase 1A covers all 4 required local harnesses plus generic ACP:
//! - Claude Code (`stream-json` control protocol)
//! - Codex (`app-server` JSON-RPC)
//! - Antigravity (`agy acp` with file-store log guard and env stripping)
//! - Devin Local (`devin acp`; Cloud WebSocket deferred to a later slice)
//! - Generic `HarnessKind::Acp { command }`

pub mod acp;
pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod devin;

use std::path::{Component, Path, PathBuf};

use crate::driver::{Backend, DriverError, SpawnContext};
use crate::guard::redact_secrets;
use crate::protocol::{AttachmentRef, HarnessKind, PromptPayload};

const MAX_ATTACHMENT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_INLINE_TEXT_ATTACHMENT_BYTES: usize = 64 * 1024;

/// A validated attachment resolved from Memex's CAS directory or an allowlisted workspace path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAttachment {
    pub name: String,
    pub mime: String,
    pub byte_len: u64,
    pub blob_hash: Option<String>,
    pub resolved_path: Option<PathBuf>,
    pub bytes: Option<Vec<u8>>,
}

/// Candidate Memex CAS blob directories (`MEMEX_CAS_DIR`, `~/.memex/blobs`, `~/.memex/cas`).
pub fn cas_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(env_dir) = std::env::var("MEMEX_CAS_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            dirs.push(PathBuf::from(trimmed));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let base = PathBuf::from(home).join(".memex");
        dirs.push(base.join("blobs"));
        dirs.push(base.join("cas"));
    }
    dirs
}

/// Normalize and validate a CAS hash (`blob:<hex>` or `<hex>`), rejecting traversal characters.
pub fn normalize_blob_hash(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix("blob:").unwrap_or(trimmed);
    if hex.len() < 16 || hex.len() > 128 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(hex.to_ascii_lowercase())
}

/// Resolve a CAS blob hash strictly within `cas_dirs`, refusing symlinks that escape the root.
pub fn resolve_cas_blob_in_dirs(hash: &str, cas_dirs: &[PathBuf]) -> Option<(PathBuf, Vec<u8>)> {
    let clean = normalize_blob_hash(hash)?;
    let prefix = &clean[..2];
    for dir in cas_dirs {
        let Ok(canon_root) = std::fs::canonicalize(dir) else {
            continue;
        };
        let candidates = [dir.join(&clean), dir.join(prefix).join(&clean)];
        for cand in candidates {
            let Ok(canon_file) = std::fs::canonicalize(&cand) else {
                continue;
            };
            if !canon_file.starts_with(&canon_root) || !canon_file.is_file() {
                continue;
            }
            if let Ok(meta) = std::fs::metadata(&canon_file) {
                if meta.len() as usize <= MAX_ATTACHMENT_BYTES {
                    if let Ok(bytes) = std::fs::read(&canon_file) {
                        return Some((canon_file, bytes));
                    }
                }
            }
        }
    }
    None
}

/// Resolve a local path strictly inside `allowed_roots`, rejecting `..` segments and escaping symlinks.
pub fn resolve_allowlisted_path(
    raw: &str,
    cwd: &Path,
    allowed_roots: &[PathBuf],
) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let stripped = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    let raw_path = Path::new(stripped);
    if raw_path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return None;
    }
    let candidate = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else {
        cwd.join(raw_path)
    };
    let canon_target = std::fs::canonicalize(&candidate).ok()?;
    if !canon_target.is_file() {
        return None;
    }
    for root in allowed_roots {
        if let Ok(canon_root) = std::fs::canonicalize(root) {
            if canon_target.starts_with(&canon_root) {
                return Some(canon_target);
            }
        }
    }
    None
}

/// Resolve all attachments, allowlisted paths, and context pages from `payload` for a driver.
pub fn prepare_driver_prompt(
    cwd: &str,
    payload: &PromptPayload,
    extra_cas_dirs: &[PathBuf],
) -> (String, Vec<ResolvedAttachment>, Vec<PathBuf>) {
    let cwd_path = if cwd.trim().is_empty() {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        PathBuf::from(cwd)
    };
    let mut cas_dirs = extra_cas_dirs.to_vec();
    cas_dirs.extend(cas_search_dirs());

    let mut allowed_roots = vec![cwd_path.clone()];
    allowed_roots.extend(cas_dirs.iter().cloned());

    let mut resolved_paths = Vec::new();
    let mut context_lines = Vec::new();

    for page in &payload.context_pages {
        let clean = redact_secrets(page.trim());
        if !clean.is_empty() {
            context_lines.push(format!("[context-page: {clean}]"));
        }
    }

    for p in &payload.paths {
        if let Some(canon) = resolve_allowlisted_path(p, &cwd_path, &allowed_roots) {
            context_lines.push(format!("[path: {}]", canon.display()));
            resolved_paths.push(canon);
        }
    }

    let mut resolved_attachments = Vec::new();
    for att in &payload.attachments {
        let resolved = resolve_one_attachment(att, &cwd_path, &allowed_roots, &cas_dirs);
        let target_desc = if let Some(ref p) = resolved.resolved_path {
            p.display().to_string()
        } else if let Some(ref h) = resolved.blob_hash {
            format!("blob:{h}")
        } else {
            "unlocated".to_owned()
        };
        let label_name = if resolved.name.is_empty() {
            "attachment".to_owned()
        } else {
            resolved.name.clone()
        };
        let label_mime = if resolved.mime.is_empty() {
            "application/octet-stream".to_owned()
        } else {
            resolved.mime.clone()
        };
        context_lines.push(format!(
            "[attachment: {} ({}, {}, {} bytes)]",
            redact_secrets(&label_name),
            redact_secrets(&label_mime),
            redact_secrets(&target_desc),
            resolved.byte_len
        ));
        resolved_attachments.push(resolved);
    }

    let base_text = redact_secrets(&payload.text);
    let full_text = if context_lines.is_empty() {
        base_text
    } else if base_text.is_empty() {
        context_lines.join("\n")
    } else {
        format!("{base_text}\n\n{}", context_lines.join("\n"))
    };

    (full_text, resolved_attachments, resolved_paths)
}

fn resolve_one_attachment(
    att: &AttachmentRef,
    cwd: &Path,
    allowed_roots: &[PathBuf],
    cas_dirs: &[PathBuf],
) -> ResolvedAttachment {
    let clean_hash = att.blob_hash.as_deref().and_then(normalize_blob_hash);
    if let Some(ref h) = clean_hash {
        if let Some((path, bytes)) = resolve_cas_blob_in_dirs(h, cas_dirs) {
            let byte_len = if att.byte_len > 0 {
                att.byte_len
            } else {
                bytes.len() as u64
            };
            return ResolvedAttachment {
                name: att.name.clone(),
                mime: att.mime.clone(),
                byte_len,
                blob_hash: Some(h.clone()),
                resolved_path: Some(path),
                bytes: Some(bytes),
            };
        }
    }
    if let Some(ref lp) = att.local_path {
        if let Some(canon) = resolve_allowlisted_path(lp, cwd, allowed_roots) {
            let bytes = std::fs::metadata(&canon)
                .ok()
                .filter(|m| (m.len() as usize) <= MAX_ATTACHMENT_BYTES)
                .and_then(|_| std::fs::read(&canon).ok());
            let byte_len = bytes
                .as_ref()
                .map(|b| b.len() as u64)
                .unwrap_or(att.byte_len);
            return ResolvedAttachment {
                name: att.name.clone(),
                mime: att.mime.clone(),
                byte_len,
                blob_hash: clean_hash,
                resolved_path: Some(canon),
                bytes,
            };
        }
    }
    ResolvedAttachment {
        name: att.name.clone(),
        mime: att.mime.clone(),
        byte_len: att.byte_len,
        blob_hash: clean_hash,
        resolved_path: None,
        bytes: None,
    }
}

/// Instantiate and spawn the backend driver matching `ctx.spec.harness`.
pub fn spawn_driver(ctx: SpawnContext) -> Result<Box<dyn Backend>, DriverError> {
    match ctx.spec.harness.clone() {
        HarnessKind::Claude => Ok(Box::new(claude::ClaudeDriver::spawn(ctx)?)),
        HarnessKind::Codex => Ok(Box::new(codex::CodexDriver::spawn(ctx)?)),
        HarnessKind::Antigravity => Ok(Box::new(antigravity::AntigravityDriver::spawn(ctx)?)),
        HarnessKind::DevinLocal => Ok(Box::new(devin::DevinLocalDriver::spawn(ctx)?)),
        HarnessKind::DevinCloud => Err(DriverError::Unsupported(
            "Devin Cloud WebSocket transport is deferred to a later phase; use devin_local".into(),
        )),
        HarnessKind::Acp { command } => {
            Ok(Box::new(acp::AcpDriver::spawn_with_command(ctx, &command)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_cas_blobs_and_rejects_path_traversal() {
        let root = std::env::temp_dir().join(format!("memex-drv-att-{}", uuid::Uuid::new_v4()));
        let work = root.join("work");
        let cas = root.join("cas");
        let outside = root.join("secret.txt");
        std::fs::create_dir_all(&work).expect("work");
        std::fs::create_dir_all(&cas).expect("cas");
        std::fs::write(&outside, b"top-secret").expect("outside");
        let note = work.join("note.md");
        std::fs::write(&note, b"hello workspace").expect("note");

        let fake_hash = "0123456789abcdef0123456789abcdef";
        std::fs::write(cas.join(fake_hash), b"png-bytes").expect("cas blob");

        let payload = PromptPayload {
            message_id: "m1".into(),
            text: "Inspect these".into(),
            paths: vec!["note.md".into(), "../secret.txt".into()],
            context_pages: vec!["daily/2026-12-21".into()],
            attachments: vec![
                AttachmentRef {
                    blob_hash: Some(format!("blob:{fake_hash}")),
                    local_path: None,
                    mime: "image/png".into(),
                    name: "shot.png".into(),
                    byte_len: 9,
                },
                AttachmentRef {
                    blob_hash: None,
                    local_path: Some("../secret.txt".into()),
                    mime: "text/plain".into(),
                    name: "escape.txt".into(),
                    byte_len: 10,
                },
            ],
            from_agent: None,
        };

        let (text, atts, paths) =
            prepare_driver_prompt(work.to_str().expect("utf8"), &payload, &[cas]);
        assert!(text.contains("[context-page: daily/2026-12-21]"));
        assert_eq!(paths.len(), 1);
        assert!(paths[0].ends_with("note.md"));
        assert_eq!(atts.len(), 2);
        assert_eq!(atts[0].bytes.as_deref(), Some(&b"png-bytes"[..]));
        assert!(atts[0].resolved_path.is_some());
        assert!(atts[1].resolved_path.is_none());
        assert!(atts[1].bytes.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }
}
