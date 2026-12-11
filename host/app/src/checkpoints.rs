//! Named document snapshots beside a page file, like git commits.
//!
//! The list stores CRDT frontier hashes. The compact document bytes and a
//! canvas thumbnail live next to the index so we can jump back even after
//! later edits.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub hash: String,
    pub at: u64,
    pub title: String,
    pub strokes: usize,
}

impl Entry {
    pub fn short_hash(&self) -> &str {
        self.hash.get(..10).unwrap_or(&self.hash)
    }

    pub fn when(&self) -> String {
        ago(self.at)
    }

    pub fn overlay_line(&self) -> String {
        format!(
            "{}  {}  {}  {} strokes",
            self.short_hash(),
            self.title,
            self.when(),
            self.strokes
        )
    }
}

#[cfg(feature = "gpui")]
pub struct Row {
    pub hash: String,
    pub title: String,
    pub when: String,
    pub short: String,
    pub thumb: Vec<u8>,
}

pub struct Store {
    dir: PathBuf,
    entries: Vec<Entry>,
}

impl Store {
    pub fn open(page_path: &Path) -> Self {
        let dir = dir_for(page_path);
        let entries = load_index(&dir.join("index.json"));
        Self { dir, entries }
    }

    pub fn list(&self) -> &[Entry] {
        &self.entries
    }

    pub fn add(
        &mut self,
        hash: String,
        title: String,
        strokes: usize,
        snapshot: &[u8],
        thumb: Option<&[u8]>,
    ) -> Result<Entry, String> {
        if self.entries.first().is_some_and(|e| e.hash == hash) {
            return Err("already at this checkpoint".into());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let stem = file_stem(&hash);
        std::fs::write(self.dir.join(format!("{stem}.loro")), snapshot)
            .map_err(|e| e.to_string())?;
        if let Some(png) = thumb {
            if !png.is_empty() {
                let _ = std::fs::write(self.dir.join(format!("{stem}.png")), png);
            }
        }
        let entry = Entry {
            hash,
            at: now_secs(),
            title,
            strokes,
        };
        self.entries.insert(0, entry.clone());
        self.save_index()?;
        Ok(entry)
    }

    pub fn snapshot(&self, hash: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.dir.join(format!("{}.loro", file_stem(hash))))
            .map_err(|e| format!("checkpoint {hash}: {e}"))
    }

    pub fn thumb(&self, hash: &str) -> Vec<u8> {
        std::fs::read(self.dir.join(format!("{}.png", file_stem(hash)))).unwrap_or_default()
    }

    #[cfg(feature = "gpui")]
    pub fn rows(&self) -> Vec<Row> {
        self.entries
            .iter()
            .map(|e| Row {
                hash: e.hash.clone(),
                title: e.title.clone(),
                when: e.when(),
                short: e.short_hash().to_string(),
                thumb: self.thumb(&e.hash),
            })
            .collect()
    }

    fn save_index(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(&self.entries).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join("index.json"), json).map_err(|e| e.to_string())
    }
}

fn dir_for(page_path: &Path) -> PathBuf {
    let parent = page_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = page_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("page");
    parent.join(format!("{stem}.checkpoints"))
}

fn file_stem(hash: &str) -> String {
    hash.replace('+', "_")
}

fn load_index(path: &Path) -> Vec<Entry> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn ago(at: u64) -> String {
    let n = now_secs().saturating_sub(at);
    if n < 60 {
        format!("{n}s ago")
    } else if n < 3600 {
        format!("{}m ago", n / 60)
    } else if n < 86400 {
        format!("{}h ago", n / 3600)
    } else {
        format!("{}d ago", n / 86400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_restore_round_trips() {
        let dir =
            std::env::temp_dir().join(format!("lit-cp-{}-{}", std::process::id(), now_secs()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("page.loro");
        let mut store = Store::open(&page);
        let entry = store
            .add(
                "abc123def456".into(),
                "square".into(),
                3,
                b"snap-bytes",
                Some(b"png"),
            )
            .unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.list()[0].hash, entry.hash);
        assert_eq!(store.snapshot("abc123def456").unwrap(), b"snap-bytes");
        assert_eq!(store.thumb("abc123def456"), b"png");
        let err = store
            .add(
                "abc123def456".into(),
                "square".into(),
                3,
                b"snap-bytes",
                None,
            )
            .unwrap_err();
        assert!(err.contains("already"), "{err}");
        let store2 = Store::open(&page);
        assert_eq!(store2.list().len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }
}
