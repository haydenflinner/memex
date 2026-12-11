//! Local-file attachment support for Nina Quick.
//!
//! Everything in this module is local-only until a caller proves user
//! confirmation with a `FileConsent`. Scanning Downloads is a filesystem
//! stat; it never touches the bridge, the thin, or the network.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const DOWNLOAD_SUGGESTION_WINDOW: Duration = Duration::from_secs(120);
pub const MAX_ATTACHMENT_BYTES: u64 = 16 * 1024 * 1024;

/// Proof that file bytes, a name, or metadata may leave this machine.
/// Outside this module the only constructor is `consent_for`, so a caller
/// must name the disclosure class. Explicit attachment is permitted after
/// the user-confirmed capture action; a preemptive remote use exists only
/// when the zero-leak default has been deliberately changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileConsent(());

/// The two ways file facts could leave the machine. Explicit attachment
/// is always permitted after the user's capture action; a preemptive
/// remote use exists only when quick config enables `trusted-remote`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileDisclosure {
    ExplicitAttachment,
    // The gate exists before the first preemptive feature that needs it;
    // the test constructs it so the zero-leak failure mode stays pinned.
    #[allow(dead_code)]
    PreemptiveRemote,
}

pub fn consent_for(disclosure: FileDisclosure, remote_file_trust: bool) -> Option<FileConsent> {
    match disclosure {
        FileDisclosure::ExplicitAttachment => Some(FileConsent::explicit()),
        FileDisclosure::PreemptiveRemote => FileConsent::trusted_remote(remote_file_trust),
    }
}

impl FileConsent {
    fn explicit() -> Self {
        Self(())
    }

    fn trusted_remote(remote_file_trust: bool) -> Option<Self> {
        remote_file_trust.then_some(Self(()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingFile {
    pub path: PathBuf,
    pub name: String,
    pub mime: String,
    pub bytes: u64,
}

impl PendingFile {
    pub fn from_path(path: PathBuf) -> Result<Self, String> {
        let meta = std::fs::metadata(&path).map_err(|e| format!("read file metadata: {e}"))?;
        if !meta.is_file() {
            return Err("choose a file, not a folder".into());
        }
        if meta.len() == 0 {
            return Err("the file is empty".into());
        }
        if meta.len() > MAX_ATTACHMENT_BYTES {
            return Err(format!(
                "the file is {}; Nina Quick attachments are capped at {} for now",
                display_size(meta.len()),
                display_size(MAX_ATTACHMENT_BYTES)
            ));
        }
        let raw_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("attachment");
        Ok(Self {
            mime: mime_for_path(&path).into(),
            name: card_safe_name(raw_name),
            bytes: meta.len(),
            path,
        })
    }
}

fn card_safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "attachment".into()
    } else {
        clean.into()
    }
}

pub fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "heic" => "image/heic",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

pub fn display_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// `file` card text, in the browser's `medium.file-card` wire format:
/// first line the filename, then `file <mime> <blob-token>`.
pub fn file_card_text(file: &PendingFile, token: &str, _consent: FileConsent) -> String {
    format!("{}\nfile {} {}\n", file.name, file.mime, token)
}

fn stamp_of(meta: &std::fs::Metadata) -> Option<SystemTime> {
    meta.created().ok().or_else(|| meta.modified().ok())
}

fn within_window(stamp: SystemTime, now: SystemTime, window: Duration) -> bool {
    stamp <= now && now.duration_since(stamp).is_ok_and(|age| age <= window)
}

/// The newest regular, non-hidden file in `dir` created inside `window`.
/// This is deliberately a local filesystem scan. It returns only enough
/// information to draw the local chip; nothing here is transmitted.
pub fn recent_download(dir: &Path, now: SystemTime, window: Duration) -> Option<PendingFile> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name();
        if name.to_str().is_some_and(|s| s.starts_with('.')) {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() || !kind.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Some(stamp) = stamp_of(&meta) else {
            continue;
        };
        if !within_window(stamp, now, window) {
            continue;
        }
        if best.as_ref().is_none_or(|(old, _)| stamp > *old) {
            best = Some((stamp, entry.path()));
        }
    }
    best.and_then(|(_, path)| PendingFile::from_path(path).ok())
}

pub fn downloads_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join("Downloads"))
        .filter(|path| path.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    #[test]
    fn file_card_matches_nina_file_format() {
        let file = PendingFile {
            path: PathBuf::from("/tmp/report.pdf"),
            name: "report.pdf".into(),
            mime: "application/pdf".to_string(),
            bytes: 42,
        };
        assert_eq!(
            file_card_text(&file, "blob:abc123", FileConsent::explicit()),
            "report.pdf\nfile application/pdf blob:abc123\n"
        );
    }

    #[test]
    fn newline_in_file_name_cannot_break_the_payload_line() {
        let file = PendingFile {
            path: PathBuf::from("/tmp/x"),
            name: card_safe_name("one\ntwo.pdf"),
            mime: "application/pdf".to_string(),
            bytes: 1,
        };
        let text = file_card_text(&file, "blob:abc123", FileConsent::explicit());
        assert_eq!(text.lines().count(), 2);
        assert_eq!(text.lines().next(), Some("one two.pdf"));
    }

    #[test]
    fn preemptive_file_disclosure_requires_remote_trust() {
        assert_eq!(consent_for(FileDisclosure::PreemptiveRemote, false), None);
        assert_eq!(
            consent_for(FileDisclosure::PreemptiveRemote, true),
            Some(FileConsent::explicit())
        );
        assert_eq!(
            consent_for(FileDisclosure::ExplicitAttachment, false),
            Some(FileConsent::explicit())
        );
    }

    #[test]
    fn recent_window_rejects_future_and_old_stamps() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        assert!(within_window(
            now - Duration::from_secs(119),
            now,
            Duration::from_secs(120)
        ));
        assert!(!within_window(
            now - Duration::from_secs(121),
            now,
            Duration::from_secs(120)
        ));
        assert!(!within_window(
            now + Duration::from_secs(1),
            now,
            Duration::from_secs(120)
        ));
    }

    #[test]
    fn scan_picks_the_newest_plain_file_and_hides_hidden_files() {
        let root = std::env::temp_dir().join(format!("nina-quick-scan-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("first.txt"), b"one").unwrap();
        std::thread::sleep(Duration::from_millis(15));
        std::fs::write(root.join("second.txt"), b"two").unwrap();
        std::fs::write(root.join(".hidden.txt"), b"hidden").unwrap();
        std::fs::create_dir_all(root.join("folder")).unwrap();
        let hit = recent_download(&root, SystemTime::now(), Duration::from_secs(120)).unwrap();
        assert_eq!(hit.name, "second.txt");
        assert_eq!(hit.mime, "text/plain");
        assert_eq!(hit.bytes, 3);
        assert!(recent_download(&root, SystemTime::now(), Duration::ZERO).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
