//! Logical URI parser for device-scoped SQLite repositories.
//!
//! Format: `sqlite://<device_or_@self_or_circle:name>/<mount_id>`
//!
//! Raw filesystem paths (leading `/`, `~`, `..`, extra slashes, query strings)
//! are rejected by construction: pages address logical mounts only.

use crate::SqliteRepoError;
use serde::{Deserialize, Serialize};
use std::fmt;

/// The target device or federation group named in a `sqlite://` URI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum SqliteTarget {
    /// `@self`: resolves to whichever local device opens the page.
    SelfDevice,
    /// `circle:<name>`: federated fan-out across devices in a circle advertising the mount.
    Circle(String),
    /// `<device_id_or_alias>`: one specific device (e.g. `macbook-m3` or an Ed25519 device id).
    Device(String),
}

/// A parsed logical `sqlite://<target>/<mount_id>` repository URI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqliteUri {
    pub target: SqliteTarget,
    pub mount_id: String,
}

/// Strict validation for logical mount identifiers: ASCII alphanumerics, `.`, `_`, `-`;
/// no path separators, no `..`, no leading `.`, max 64 bytes.
pub fn validate_mount_id(id: &str) -> Result<(), SqliteRepoError> {
    if id.is_empty() || id.len() > 64 {
        return Err(SqliteRepoError::InvalidUri(format!(
            "mount id {id:?} must be 1..=64 characters"
        )));
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(SqliteRepoError::InvalidUri(format!(
            "mount id {id:?} must start with an ASCII letter or digit"
        )));
    }
    if id.contains("..") {
        return Err(SqliteRepoError::InvalidUri(format!(
            "mount id {id:?} must not contain '..'"
        )));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(SqliteRepoError::InvalidUri(format!(
            "mount id {id:?} contains disallowed characters (raw paths are forbidden)"
        )));
    }
    Ok(())
}

fn validate_target_segment(seg: &str, what: &str, max_len: usize, allow_colon: bool) -> Result<(), SqliteRepoError> {
    if seg.is_empty() || seg.len() > max_len {
        return Err(SqliteRepoError::InvalidUri(format!(
            "{what} {seg:?} must be 1..={max_len} characters"
        )));
    }
    if seg.starts_with('.') || seg.contains("..") || seg.contains('~') {
        return Err(SqliteRepoError::InvalidUri(format!(
            "{what} {seg:?} looks like a filesystem path"
        )));
    }
    if !seg.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'.' | b'_' | b'-')
            || (allow_colon && b == b':')
    }) {
        return Err(SqliteRepoError::InvalidUri(format!(
            "{what} {seg:?} contains disallowed characters"
        )));
    }
    Ok(())
}

impl SqliteUri {
    /// Parse `sqlite://<target>/<mount_id>`.
    ///
    /// Rejects raw filesystem paths such as `sqlite:///etc/passwd`,
    /// `sqlite://~/foo.db`, `sqlite://@self/../../a.db`, or query strings.
    pub fn parse(raw: &str) -> Result<Self, SqliteRepoError> {
        let rest = raw.strip_prefix("sqlite://").ok_or_else(|| {
            SqliteRepoError::InvalidUri(format!("URI {raw:?} must start with 'sqlite://'"))
        })?;
        if rest.is_empty() || rest.starts_with('/') {
            return Err(SqliteRepoError::InvalidUri(format!(
                "URI {raw:?} must name a device target, never a raw filesystem path"
            )));
        }
        if rest.contains('?') || rest.contains('#') || rest.contains('\\') {
            return Err(SqliteRepoError::InvalidUri(format!(
                "URI {raw:?} must not contain query strings, fragments, or backslashes"
            )));
        }
        let mut parts = rest.split('/');
        let authority = parts.next().unwrap_or("");
        let mount_id = parts.next().ok_or_else(|| {
            SqliteRepoError::InvalidUri(format!(
                "URI {raw:?} must have the form sqlite://<target>/<mount_id>"
            ))
        })?;
        if parts.next().is_some() {
            return Err(SqliteRepoError::InvalidUri(format!(
                "URI {raw:?} has extra path segments; only sqlite://<target>/<mount_id> is allowed"
            )));
        }

        let target = if authority == "@self" {
            SqliteTarget::SelfDevice
        } else if let Some(circle) = authority.strip_prefix("circle:") {
            validate_target_segment(circle, "circle name", 64, false)?;
            SqliteTarget::Circle(circle.to_string())
        } else if authority.starts_with('@') {
            return Err(SqliteRepoError::InvalidUri(format!(
                "unknown target alias {authority:?}; only '@self' is defined"
            )));
        } else {
            validate_target_segment(authority, "device target", 128, true)?;
            SqliteTarget::Device(authority.to_string())
        };

        validate_mount_id(mount_id)?;

        Ok(Self {
            target,
            mount_id: mount_id.to_string(),
        })
    }

    /// True if this URI targets the local device (`@self` or matching `device_id` / alias).
    pub fn targets_local(&self, local_device_id: &str, local_alias: Option<&str>) -> bool {
        match &self.target {
            SqliteTarget::SelfDevice => true,
            SqliteTarget::Device(d) => {
                d == local_device_id || local_alias.is_some_and(|a| a == d)
            }
            SqliteTarget::Circle(_) => false,
        }
    }
}

impl fmt::Display for SqliteUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.target {
            SqliteTarget::SelfDevice => write!(f, "sqlite://@self/{}", self.mount_id),
            SqliteTarget::Circle(name) => write!(f, "sqlite://circle:{name}/{}", self.mount_id),
            SqliteTarget::Device(dev) => write!(f, "sqlite://{dev}/{}", self.mount_id),
        }
    }
}
