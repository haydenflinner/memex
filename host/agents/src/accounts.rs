//! Isolated `0700` folder-per-account layout and `0600` file-backed secrets.
//!
//! Layout: `~/.memex/agent-accounts/<provider>/<id>/`
//! - No mandatory macOS Keychain popups.
//! - Zero hardcoded Apple Developer Team IDs.
//! - Preserves exact `antigravity` file-store marker verification so no added
//!   account ever silently falls back to the default Keychain sign-in.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::protocol::{AccountRef, HarnessKind};

pub const ACCOUNT_MARKER: &str = ".memex-account";
pub const SECRET_FILE: &str = "secret.key";
pub const AGY_FILE_STORE_ENV: &str = "ANTIGRAVITY_FILE_STORE";
pub const AGY_FILE_STORE_LOG_LINE: &str = "Using file-based token storage";
pub const AGY_KEY_ENV_VARS: [&str; 2] = ["GEMINI_API_KEY", "GOOGLE_GEMINI_BASE_URL"];

#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    #[error("invalid account id or provider: {0}")]
    InvalidName(String),
    #[error("account folder missing marker {ACCOUNT_MARKER}: {0}")]
    UntrustedFolder(PathBuf),
    #[error("io error: {0}")]
    Io(#[from] io::Error),
    #[error("antigravity did not confirm file-based token storage")]
    WrongStore,
}

#[derive(Debug, Clone)]
pub struct AccountStore {
    root: PathBuf,
}

impl AccountStore {
    /// Open or create the account root (`~/.memex/agent-accounts` by default).
    pub fn open(root: PathBuf) -> Result<Self, AccountError> {
        ensure_private_dir(&root)?;
        Ok(Self { root })
    }

    /// Default `~/.memex/agent-accounts` path derived from `HOME`.
    pub fn default_root() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".memex")
            .join("agent-accounts")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve and validate an isolated `0700` account folder.
    pub fn account_dir(&self, provider: &str, id: &str) -> Result<PathBuf, AccountError> {
        validate_segment(provider)?;
        validate_segment(id)?;
        Ok(self.root.join(provider).join(id))
    }

    /// Ensure an isolated `0700` folder exists and write the ownership marker.
    pub fn ensure_account(&self, provider: &str, id: &str) -> Result<PathBuf, AccountError> {
        let provider_dir = self.root.join(provider);
        validate_segment(provider)?;
        validate_segment(id)?;
        ensure_private_dir(&provider_dir)?;
        let dir = provider_dir.join(id);
        ensure_private_dir(&dir)?;
        let marker = dir.join(ACCOUNT_MARKER);
        if !marker.exists() {
            write_private_file(
                &marker,
                format!("provider={provider}\nid={id}\n").as_bytes(),
            )?;
        }
        Ok(dir)
    }

    /// Verify that an account directory carries Memex's ownership marker.
    pub fn verify_account_dir(&self, provider: &str, id: &str) -> Result<PathBuf, AccountError> {
        let dir = self.account_dir(provider, id)?;
        if !dir.join(ACCOUNT_MARKER).is_file() {
            return Err(AccountError::UntrustedFolder(dir));
        }
        Ok(dir)
    }

    /// Store a secret in a `0600` file inside the isolated account directory.
    /// Zero macOS Keychain prompts or hardcoded Team ID checks.
    pub fn write_secret(&self, provider: &str, id: &str, secret: &str) -> Result<(), AccountError> {
        let dir = self.ensure_account(provider, id)?;
        write_private_file(&dir.join(SECRET_FILE), secret.trim().as_bytes())?;
        Ok(())
    }

    /// Read a `0600` file-backed secret if present.
    pub fn read_secret(&self, provider: &str, id: &str) -> Result<Option<String>, AccountError> {
        let path = self.account_dir(provider, id)?.join(SECRET_FILE);
        match fs::read_to_string(&path) {
            Ok(raw) => {
                let s = raw.trim().to_owned();
                if s.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(s))
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(AccountError::Io(e)),
        }
    }

    /// Delete a stored secret file if present.
    pub fn delete_secret(&self, provider: &str, id: &str) -> Result<(), AccountError> {
        let path = self.account_dir(provider, id)?.join(SECRET_FILE);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(AccountError::Io(e)),
        }
    }

    /// Discover all marker-verified accounts under the root.
    pub fn list_accounts(&self) -> Result<Vec<AccountRef>, AccountError> {
        let mut out = Vec::new();
        let providers = match fs::read_dir(&self.root) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(AccountError::Io(e)),
        };
        for p_entry in providers.flatten() {
            let p_path = p_entry.path();
            if !p_path.is_dir() {
                continue;
            }
            let Some(provider) = p_path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(harness) = provider_to_harness(provider) else {
                continue;
            };
            if let Ok(ids) = fs::read_dir(&p_path) {
                for i_entry in ids.flatten() {
                    let i_path = i_entry.path();
                    if !i_path.join(ACCOUNT_MARKER).is_file() {
                        continue;
                    }
                    let Some(id) = i_path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    out.push(AccountRef {
                        id: id.to_owned(),
                        harness: harness.clone(),
                        label: format!("{} · {id}", harness.display_name()),
                        org_id: None,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// Build isolated process environment overrides for a named account.
    /// For Antigravity, sets `ANTIGRAVITY_FILE_STORE=1` and strips
    /// `GEMINI_API_KEY` / `GOOGLE_GEMINI_BASE_URL` to prevent cross-billing.
    pub fn env_for_account(
        &self,
        harness: &HarnessKind,
        account_id: &str,
    ) -> Result<(BTreeMap<String, String>, Vec<&'static str>), AccountError> {
        let dir = self.ensure_account(harness.slug(), account_id)?;
        let mut set = BTreeMap::new();
        let mut remove = Vec::new();
        match harness {
            HarnessKind::Claude => {
                set.insert(
                    "CLAUDE_CONFIG_DIR".into(),
                    dir.to_string_lossy().into_owned(),
                );
            }
            HarnessKind::Codex => {
                set.insert("CODEX_HOME".into(), dir.to_string_lossy().into_owned());
            }
            HarnessKind::Antigravity => {
                set.insert(AGY_FILE_STORE_ENV.into(), "1".into());
                set.insert("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "1".into());
                remove.extend_from_slice(&AGY_KEY_ENV_VARS);
            }
            HarnessKind::DevinLocal | HarnessKind::DevinCloud => {
                set.insert(
                    "MEMEX_DEVIN_ACCOUNT_DIR".into(),
                    dir.to_string_lossy().into_owned(),
                );
                // Never inject cog_ or WINDSURF_API_KEY into child shells.
                remove.push("WINDSURF_API_KEY");
            }
            HarnessKind::Acp { .. } => {
                set.insert(
                    "MEMEX_ACP_ACCOUNT_DIR".into(),
                    dir.to_string_lossy().into_owned(),
                );
            }
        }
        Ok((set, remove))
    }
}

/// Confirm Antigravity's log contains the exact file-based storage line.
pub fn verify_antigravity_log(log_text: &str) -> Result<(), AccountError> {
    if log_text.contains(AGY_FILE_STORE_LOG_LINE) {
        Ok(())
    } else {
        Err(AccountError::WrongStore)
    }
}

fn provider_to_harness(provider: &str) -> Option<HarnessKind> {
    match provider {
        "claude" => Some(HarnessKind::Claude),
        "codex" => Some(HarnessKind::Codex),
        "antigravity" => Some(HarnessKind::Antigravity),
        "devin" => Some(HarnessKind::DevinLocal),
        _ => None,
    }
}

fn validate_segment(seg: &str) -> Result<(), AccountError> {
    let ok = !seg.is_empty()
        && seg.len() <= 64
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !seg.contains("..");
    if ok {
        Ok(())
    } else {
        Err(AccountError::InvalidName(seg.to_owned()))
    }
}

pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(bytes)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> (AccountStore, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("memex-agents-acc-{name}-{}", uuid::Uuid::new_v4()));
        let store = AccountStore::open(dir.clone()).expect("open");
        (store, dir)
    }

    #[test]
    fn isolated_folder_and_secret_round_trip() {
        let (store, dir) = temp_store("roundtrip");
        let fake_secret = format!("{}{}", "cog_", "fixture_secret");
        store
            .write_secret("devin", "local-1", &fake_secret)
            .expect("write");
        let got = store.read_secret("devin", "local-1").expect("read");
        assert_eq!(got.as_deref(), Some(fake_secret.as_str()));
        let acc_dir = store
            .verify_account_dir("devin", "local-1")
            .expect("verify");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dmode = fs::metadata(&acc_dir).expect("meta").permissions().mode() & 0o777;
            let fmode = fs::metadata(acc_dir.join(SECRET_FILE))
                .expect("fmeta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dmode, 0o700);
            assert_eq!(fmode, 0o600);
        }
        store.delete_secret("devin", "local-1").expect("del");
        assert_eq!(store.read_secret("devin", "local-1").expect("after"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn antigravity_env_strips_api_keys_and_checks_log() {
        let (store, dir) = temp_store("agy");
        let (set, remove) = store
            .env_for_account(&HarnessKind::Antigravity, "agy-2")
            .expect("env");
        assert_eq!(set.get(AGY_FILE_STORE_ENV).map(String::as_str), Some("1"));
        assert!(remove.contains(&"GEMINI_API_KEY"));
        assert!(remove.contains(&"GOOGLE_GEMINI_BASE_URL"));
        assert!(verify_antigravity_log("boot ok\nUsing file-based token storage\n").is_ok());
        assert!(matches!(
            verify_antigravity_log("Using macOS keychain"),
            Err(AccountError::WrongStore)
        ));
        let _ = fs::remove_dir_all(&dir);
    }
}
