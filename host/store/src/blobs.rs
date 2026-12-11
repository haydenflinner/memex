//! Content-addressed blobs on disk. Loro never holds the bytes.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct BlobDir {
    root: PathBuf,
}

impl BlobDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `blobs/` next to a Loro sidecar file, if that directory exists.
    pub fn beside(doc: impl AsRef<Path>) -> Option<Self> {
        let dir = doc.as_ref().parent()?.join("blobs");
        dir.is_dir().then(|| Self::new(dir))
    }

    /// CLI blob dir: an explicit path, or [`beside`] the document.
    pub fn from_cli(doc: impl AsRef<Path>, explicit: Option<impl AsRef<Path>>) -> Option<Self> {
        match explicit {
            Some(p) => Some(Self::new(p.as_ref())),
            None => Self::beside(doc),
        }
    }

    /// `blobs/` next to `doc`, created on first put.
    pub fn beside_or_create(doc: impl AsRef<Path>) -> Self {
        let parent = doc
            .as_ref()
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        Self::new(parent.join("blobs"))
    }

    /// The parallel scoped-hash dir: `blobs/` → `blobs-scoped/`. Two
    /// folders, not a key prefix, a token-hash blob and a scoped-hash
    /// blob are different namespaces over the same digest, and keeping
    /// them in sibling dirs means either can be listed or wiped alone.
    pub fn scoped(&self) -> Self {
        let mut name = self.root.as_os_str().to_os_string();
        name.push("-scoped");
        Self::new(PathBuf::from(name))
    }

    /// The pinned-module dir: `blobs/` → `blobs-modules/`. A module
    /// blob holds the linked, name-preserved include text a
    /// `use "page@H"` line splices, a *derived* artifact (its address
    /// is the blake3 of the emitted source), not an addressable decl
    /// form, so it gets a third sibling rather than a prefix inside
    /// either canonical namespace. Call on the base `blobs` dir, like
    /// [`scoped`].
    pub fn modules(&self) -> Self {
        let mut name = self.root.as_os_str().to_os_string();
        name.push("-modules");
        Self::new(PathBuf::from(name))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn put(&self, bytes: &[u8]) -> std::io::Result<String> {
        let hash = blake3::hash(bytes).to_hex().to_string();
        self.put_at(&hash, bytes)?;
        Ok(hash)
    }

    /// Store `bytes` under `hash`. Refuses `hash` strings that aren't blob
    /// hashes and bytes that don't hash to it, a source blob dir can't
    /// poison this one by lying about which content a hash names.
    pub fn put_at(&self, hash: &str, bytes: &[u8]) -> std::io::Result<()> {
        let path = self.checked_path(hash)?;
        if blake3::hash(bytes).to_hex().as_str() != hash.to_ascii_lowercase() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("bytes do not hash to {}", crate::short_hash(hash)),
            ));
        }
        std::fs::create_dir_all(&self.root)?;
        // Content-addressed: a file of the right size already holds
        // these bytes. A wrong size is a torn write from an older build
        // (writes were not atomic), replace it instead of trusting it.
        match std::fs::metadata(&path) {
            Ok(m) if m.is_file() && m.len() == bytes.len() as u64 => Ok(()),
            _ => crate::write_atomic(&path, bytes),
        }
    }

    pub fn get(&self, hash: &str) -> std::io::Result<Vec<u8>> {
        std::fs::read(self.checked_path(hash)?)
    }

    pub fn get_text(&self, hash: &str) -> std::io::Result<String> {
        let bytes = self.get(hash)?;
        String::from_utf8(bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    pub fn drift(&self, hash: &str, source: &str) -> Option<&'static str> {
        match self.get(hash) {
            Ok(bytes) if source.as_bytes() != bytes.as_slice() => Some("page ≠ blob"),
            Err(_) => Some("missing blob"),
            Ok(_) => None,
        }
    }

    pub fn contains(&self, hash: &str) -> bool {
        self.checked_path(hash).is_ok_and(|p| p.exists())
    }

    /// Where `hash` would live on disk, or `None` if it isn't a blob hash.
    /// Hashes arrive in documents, so never join them unchecked.
    pub fn path(&self, hash: &str) -> Option<PathBuf> {
        self.checked_path(hash).ok()
    }

    /// Validated `root/hash` path, lowercased, blob filenames are canonical.
    fn checked_path(&self, hash: &str) -> std::io::Result<PathBuf> {
        if is_blob_hash(hash) {
            Ok(self.root.join(hash.to_ascii_lowercase()))
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("not a blob hash: {hash:?}"),
            ))
        }
    }

    /// Copy a file into the blob dir. If the filename is a hash, it must match
    /// the contents. Returns the content hash.
    pub fn import_file(&self, path: &Path) -> std::io::Result<String> {
        let bytes = std::fs::read(path)?;
        let hash = blake3::hash(&bytes).to_hex().to_string();
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            if is_blob_hash(name) && name != hash {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("filename {name} is not the blake3 of the bytes"),
                ));
            }
        }
        self.put_at(&hash, &bytes)?;
        Ok(hash)
    }

    /// Hashed filenames currently in the directory, sorted.
    pub fn list(&self) -> std::io::Result<Vec<String>> {
        let mut out = Vec::new();
        let entries = match std::fs::read_dir(&self.root) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e),
        };
        for e in entries {
            let name = e?.file_name();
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

    pub fn len(&self) -> std::io::Result<usize> {
        Ok(self.list()?.len())
    }

    pub fn is_empty(&self) -> std::io::Result<bool> {
        Ok(self.len()? == 0)
    }

    pub fn counts_overlay(&self) -> String {
        let n = self.len().unwrap_or(0);
        format!("blobs      {}\nempty      {}", n, n == 0)
    }

    /// Copy one hash from `src` if we do not already hold it.
    pub fn copy_hash_from(&self, src: &BlobDir, hash: &str) -> bool {
        if self.contains(hash) {
            return false;
        }
        let Ok(bytes) = src.get(hash) else {
            return false;
        };
        self.put_at(hash, &bytes).is_ok()
    }

    /// Copy hashed files from `src` that we do not already hold.
    pub fn copy_missing_from(&self, src: &BlobDir) -> usize {
        let Ok(listed) = src.list() else {
            return 0;
        };
        listed
            .iter()
            .filter(|hash| self.copy_hash_from(src, hash))
            .count()
    }
}

pub fn is_blob_hash(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_is_idempotent_and_addressed() {
        let dir = tempfile();
        let blobs = BlobDir::new(&dir);
        let h1 = blobs.put(b"fn square() {}").unwrap();
        let h2 = blobs.put(b"fn square() {}").unwrap();
        assert_eq!(h1, h2);
        assert_eq!(blobs.get(&h1).unwrap(), b"fn square() {}");
        assert_eq!(blobs.get_text(&h1).unwrap(), "fn square() {}");
        assert_eq!(blobs.drift(&h1, "fn square() {}"), None);
        assert_eq!(blobs.drift(&h1, "nope"), Some("page ≠ blob"));
        assert_eq!(blobs.drift("missing", ""), Some("missing blob"));
        let h3 = blobs.put(b"fn cube() {}").unwrap();
        assert_ne!(h1, h3);
        let file = dir.join("drop.mim");
        std::fs::write(&file, b"fn cube() {}").unwrap();
        let imported = blobs.import_file(&file).unwrap();
        assert_eq!(imported, blake3::hash(b"fn cube() {}").to_hex().to_string());
        let listed = blobs.list().unwrap();
        assert!(listed.contains(&h1), "{listed:?}");
        assert!(listed.contains(&h3), "{listed:?}");
        assert_eq!(blobs.len().unwrap(), listed.len());
        assert!(!blobs.is_empty().unwrap());
        assert!(
            blobs.counts_overlay().contains("empty      false"),
            "{}",
            blobs.counts_overlay()
        );
        let other_dir = tempfile();
        let other = BlobDir::new(&other_dir);
        assert_eq!(other.copy_missing_from(&blobs), 2);
        assert!(other.contains(&h1));
        assert!(other.contains(&h3));
        assert_eq!(other.copy_missing_from(&blobs), 0);
        assert!(!other.copy_hash_from(&blobs, &h1));
        std::fs::remove_dir_all(other_dir).ok();
        let lying = dir.join(&format!("{:0>64}", "ab"));
        std::fs::write(&lying, b"nope").unwrap();
        assert!(blobs.import_file(&lying).is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn is_blob_hash_is_64_hex() {
        assert!(!is_blob_hash("abc"));
        assert!(is_blob_hash(&"a".repeat(64)));
        assert!(!is_blob_hash(&"g".repeat(64)));
    }

    #[test]
    fn doc_supplied_hashes_cant_escape_the_dir() {
        let root = tempfile();
        let blobs = BlobDir::new(root.join("blobs"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("escape.txt"), b"outside").unwrap();
        // Lookups never reach outside `blobs/`, even when the file is there.
        assert!(blobs.path("../escape.txt").is_none());
        assert!(blobs.path("not-a-hash").is_none());
        assert!(!blobs.contains("../escape.txt"));
        assert!(blobs.get("../escape.txt").is_err());
        assert!(blobs.put_at("../escape.txt", b"outside").is_err());
        assert_eq!(std::fs::read(root.join("escape.txt")).unwrap(), b"outside");
        let hash = blobs.put(b"fn square() {}").unwrap();
        // Case-insensitive lookups land on the canonical lowercase file.
        assert!(blobs.contains(&hash.to_uppercase()));
        assert_eq!(blobs.get(&hash.to_uppercase()).unwrap(), b"fn square() {}");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn put_at_and_copies_verify_the_content() {
        let src_dir = tempfile();
        let dst_dir = tempfile();
        let src = BlobDir::new(&src_dir);
        let dst = BlobDir::new(&dst_dir);
        // A claimed hash that doesn't match the bytes is refused.
        let lie = "a".repeat(64);
        assert!(dst.put_at(&lie, b"not the a-hash").is_err());
        assert!(!dst.contains(&lie));
        // …including when the lie comes in through a copied blob dir.
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join(&lie), b"poison").unwrap();
        assert!(!dst.copy_hash_from(&src, &lie));
        assert_eq!(dst.copy_missing_from(&src), 0);
        assert!(!dst.contains(&lie));
        std::fs::remove_dir_all(src_dir).ok();
        std::fs::remove_dir_all(dst_dir).ok();
    }

    #[test]
    fn beside_finds_neighbor_blobs() {
        let root = tempfile();
        let blob_dir = root.join("blobs");
        std::fs::create_dir_all(&blob_dir).unwrap();
        let ns = root.join("namespace.loro");
        std::fs::write(&ns, b"x").unwrap();
        let beside = BlobDir::beside(&ns).unwrap();
        assert_eq!(beside.root(), blob_dir.as_path());
        let explicit = BlobDir::from_cli(&ns, Some(blob_dir.as_path())).unwrap();
        assert_eq!(explicit.root(), blob_dir.as_path());
        assert_eq!(
            BlobDir::from_cli(&ns, None::<&Path>).unwrap().root(),
            blob_dir.as_path()
        );
        assert_eq!(BlobDir::beside_or_create(&ns).root(), blob_dir.as_path());
        std::fs::remove_dir_all(&root).ok();
        let elsewhere = tempfile();
        std::fs::create_dir_all(&elsewhere).unwrap();
        let lonely = elsewhere.join("namespace.loro");
        std::fs::write(&lonely, b"x").unwrap();
        assert!(BlobDir::beside(&lonely).is_none());
        std::fs::remove_dir_all(elsewhere).ok();
    }

    #[test]
    fn put_replaces_a_torn_blob_and_leaves_no_temp_files() {
        let dir = tempfile();
        let blobs = BlobDir::new(&dir);
        let bytes = b"fn torn() { 1 + 2 }";
        let hash = blake3::hash(bytes).to_hex().to_string();
        std::fs::create_dir_all(&dir).unwrap();
        // An older build's interrupted fs::write: right name, short body.
        std::fs::write(dir.join(&hash), &bytes[..5]).unwrap();
        blobs.put_at(&hash, bytes).unwrap();
        assert_eq!(blobs.get(&hash).unwrap(), bytes);
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![hash.clone()], "temp file left behind");
        std::fs::remove_dir_all(dir).ok();
    }

    fn tempfile() -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("literate-blobs-{}", uuid::Uuid::new_v4()));
        p
    }
}
