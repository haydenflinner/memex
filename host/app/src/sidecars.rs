//! Sidecar namespace doc + blob dir next to a page file.

use std::path::{Path, PathBuf};

use literate_page::{ItemPtr, Page};
use literate_store::{
    extract, missing_count, namespace_counts_overlay, namespace_disk_overlay, orphan_count,
    publish, publish_named, BlobDir, Identity, Item, Namespace, PageEntry, PublishReport,
    Workspace,
};

pub struct Sidecars {
    pub ns: Namespace,
    pub ns_path: PathBuf,
    pub blobs: BlobDir,
    pub workspace: Workspace,
    pub workspace_path: PathBuf,
    /// The user's key, signs every claim this workspace makes.
    pub identity: Identity,
}

impl Sidecars {
    pub fn open(page_path: &Path, page: &Page) -> Self {
        let dir = page_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let ns_path = dir.join("namespace.loro");
        let workspace_path = dir.join("workspace.loro");
        let blobs = BlobDir::new(dir.join("blobs"));

        let identity = Identity::load_or_create(&dir).unwrap_or_else(|_| Identity::generate());
        let mut ns = load_ns(&ns_path, identity.clone());
        let mut workspace = load_ws(&workspace_path);

        let id = page_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("page")
            .to_string();
        let name = page.name().unwrap_or_else(|_| id.clone());
        let file = page_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("page.loro")
            .to_string();
        let _ = workspace.upsert_page(&PageEntry { id, name, file });
        if let Ok(src) = page.source() {
            let _ = publish(&src, &mut ns, &blobs);
        }

        Self {
            ns,
            ns_path,
            blobs,
            workspace,
            workspace_path,
            identity,
        }
    }

    pub fn publish_source(&mut self, source: &str) -> Result<PublishReport, String> {
        publish(source, &mut self.ns, &self.blobs).map_err(|e| e.to_string())
    }

    pub fn publish_name(&mut self, source: &str, name: &str) -> Result<PublishReport, String> {
        publish_named(source, name, &mut self.ns, &self.blobs).map_err(|e| e.to_string())
    }

    /// Keep the first (or last, if `pick_last`) hash of every conflicted name.
    pub fn resolve_conflicts(&mut self, pick_last: bool) -> Result<usize, String> {
        self.ns.resolve_all(pick_last).map_err(|e| e.to_string())
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.ns
            .save_file(&self.ns_path)
            .map_err(|e| e.to_string())?;
        self.workspace
            .save_file(&self.workspace_path)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn missing_count(&self) -> usize {
        missing_count(&self.ns, &self.blobs).unwrap_or(0)
    }

    pub fn orphan_count(&self) -> usize {
        orphan_count(&self.ns, &self.blobs).unwrap_or(0)
    }

    pub fn blob_count(&self) -> usize {
        self.blobs.len().unwrap_or(0)
    }

    pub fn counts_overlay(&self, page: &Page) -> String {
        format!(
            "page\n{}\n\nworkspace\n{}\n\nnamespace\n{}\ndrifted    {}",
            page.counts_overlay(),
            self.workspace.counts_overlay(),
            namespace_counts_overlay(&self.ns, &self.blobs),
            self.drift_count(page)
        )
    }

    pub fn disk_overlay(&self) -> String {
        namespace_disk_overlay(&self.ns, &self.blobs).unwrap_or_else(|_| self.ns.overlay())
    }

    #[allow(dead_code)]
    pub fn blob_drift(&self, hash: &str, source: &str) -> Option<&'static str> {
        self.blobs.drift(hash, source)
    }

    pub fn item_drift(&self, ptr: &ItemPtr, extracted: &[Item]) -> Option<&'static str> {
        literate_store::hashed_drift(&ptr.name, &ptr.hash, extracted, &self.blobs)
    }

    pub fn drift_count(&self, page: &Page) -> usize {
        let Ok(src) = page.source() else {
            return 0;
        };
        let extracted = extract(&src);
        page.items()
            .unwrap_or_default()
            .iter()
            .filter(|ptr| self.item_drift(ptr, &extracted).is_some())
            .count()
    }

    /// Copy hashed bodies from a neighbor `blobs/` directory. Returns how many
    /// new files landed. Names can merge without bytes; this is the fetch.
    pub fn import_blobs_from(&self, beside: &Path) -> usize {
        let Some(src) = BlobDir::beside(beside) else {
            return 0;
        };
        self.blobs.copy_missing_from(&src)
    }
}

fn load_ns(path: &Path, id: Identity) -> Namespace {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| Namespace::load_with(&bytes, id.clone()).ok())
        .unwrap_or_else(|| Namespace::with_identity(id).expect("namespace"))
}

fn load_ws(path: &Path) -> Workspace {
    Workspace::load_file(path).unwrap_or_else(|_| Workspace::new().expect("workspace"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use literate_page::Page;

    #[test]
    fn import_blobs_copies_only_new_files() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let src_dir = std::env::temp_dir().join(format!("lit-blob-src-{stamp}"));
        let dst_dir = std::env::temp_dir().join(format!("lit-blob-dst-{stamp}"));
        std::fs::create_dir_all(src_dir.join("blobs")).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();
        let src_blobs = BlobDir::new(src_dir.join("blobs"));
        let hash = src_blobs.put(b"fn square() {}").unwrap();
        std::fs::write(src_dir.join("blobs").join("not-a-hash"), b"nope").unwrap();
        let mut page = Page::new().unwrap();
        let path = dst_dir.join("page.loro");
        let sc = Sidecars::open(&path, &page);
        // `open` seeds a blob per default-source item; the import adds one.
        let seeded = sc.blob_count();
        let n = sc.import_blobs_from(&src_dir.join("namespace.loro"));
        assert_eq!(n, 1);
        assert!(sc.blobs.contains(&hash));
        assert!(!sc.blobs.contains("not-a-hash"));
        assert_eq!(sc.import_blobs_from(&src_dir.join("namespace.loro")), 0);
        assert_eq!(sc.missing_count(), 0);
        assert_eq!(sc.orphan_count(), 1);
        assert_eq!(sc.blob_count(), seeded + 1);
        assert!(
            sc.counts_overlay(&page)
                .contains(&format!("blobs      {}", seeded + 1)),
            "{}",
            sc.counts_overlay(&page)
        );
        assert!(
            sc.counts_overlay(&page).contains("orphans    1"),
            "{}",
            sc.counts_overlay(&page)
        );
        assert!(sc.disk_overlay().contains("orphans"));
        assert_eq!(sc.blob_drift(&hash, "fn square() {}"), None);
        assert_eq!(sc.blob_drift(&hash, "nope"), Some("page ≠ blob"));
        assert_eq!(sc.blob_drift("missing", ""), Some("missing blob"));
        page.upsert_item(&ItemPtr::new("ghost", "deadbeef", 1))
            .unwrap();
        assert_eq!(sc.drift_count(&page), 1);
        assert!(
            sc.counts_overlay(&page).contains("drifted    1"),
            "{}",
            sc.counts_overlay(&page)
        );
        std::fs::remove_dir_all(src_dir).ok();
        std::fs::remove_dir_all(dst_dir).ok();
    }
}
