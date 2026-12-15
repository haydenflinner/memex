//! Write-through backing for the native BlobDir and Venti's SHA-256 records.
use literate_store::{is_blob_hash, BlobDir};
use object_store::{path::Path, ObjectStore, ObjectStoreExt, PutMode};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    sync::Arc,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid scope or block address")]
    Invalid,
    #[error("bitrot at {key}: expected {expected}, got {actual}")]
    Integrity {
        key: String,
        expected: String,
        actual: String,
    },
    #[error(transparent)]
    Local(#[from] io::Error),
    #[error(transparent)]
    Remote(#[from] object_store::Error),
}

#[derive(Clone, Copy)]
pub enum Format {
    Blob,
    Venti,
}

impl Format {
    fn digest(self, bytes: &[u8]) -> String {
        match self {
            Self::Blob => blake3::hash(bytes).to_string(),
            Self::Venti => format!("{:x}", Sha256::digest(bytes)),
        }
    }
}

// r[impl venti.s3]
pub struct Archive {
    remote: Arc<dyn ObjectStore>,
    prefix: Path,
    cache: BlobDir,
    format: Format,
}

impl Archive {
    pub fn new(
        remote: Arc<dyn ObjectStore>,
        root: &std::path::Path,
        scope: &str,
        format: Format,
    ) -> Result<Self, Error> {
        if !scope.split('/').all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        }) {
            return Err(Error::Invalid);
        }
        let algorithm = match format {
            Format::Blob => "blake3",
            Format::Venti => "sha256",
        };
        let prefix = Path::from(format!("{scope}/{algorithm}"));
        let cache = BlobDir::new(root.join(prefix.as_ref()));
        Ok(Self {
            remote,
            prefix,
            cache,
            format,
        })
    }

    fn key(&self, hash: &str) -> Result<Path, Error> {
        if !is_blob_hash(hash) {
            return Err(Error::Invalid);
        }
        Ok(self.prefix.clone().join(hash.to_ascii_lowercase()))
    }

    fn admit(&self, hash: &str, bytes: &[u8]) -> Result<(), Error> {
        match self.format {
            Format::Blob => self.cache.put_at(hash, bytes)?,
            Format::Venti => {
                fs::create_dir_all(self.cache.root())?;
                let mut tmp = tempfile::NamedTempFile::new_in(self.cache.root())?;
                tmp.write_all(bytes)?;
                tmp.persist(self.cache.path(hash).ok_or(Error::Invalid)?)
                    .map_err(|e| e.error)?;
            }
        }
        Ok(())
    }

    pub async fn put(&self, bytes: &[u8]) -> Result<String, Error> {
        let hash = self.format.digest(bytes);
        let key = self.key(&hash)?;
        match self.remote.head(&key).await {
            Ok(_) => (),
            Err(object_store::Error::NotFound { .. }) => {
                match self
                    .remote
                    .put_opts(&key, bytes.to_vec().into(), PutMode::Create.into())
                    .await
                {
                    Ok(_) | Err(object_store::Error::AlreadyExists { .. }) => (),
                    Err(e) => return Err(e.into()),
                }
            }
            Err(e) => return Err(e.into()),
        }
        if !self.cache.contains(&hash) {
            self.admit(&hash, bytes)?;
        }
        Ok(hash)
    }

    // r[impl venti.remote-integrity]
    pub async fn get(&self, hash: &str) -> Result<Vec<u8>, Error> {
        let key = self.key(hash)?;
        match self.cache.get(hash) {
            Ok(bytes) => return Ok(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        let bytes = self.remote.get(&key).await?.bytes().await?;
        let actual = self.format.digest(&bytes);
        if !actual.eq_ignore_ascii_case(hash) {
            return Err(Error::Integrity {
                key: key.to_string(),
                expected: hash.into(),
                actual,
            });
        }
        self.admit(hash, &bytes)?;
        Ok(bytes.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use object_store::memory::InMemory;

    // r[verify venti.s3] r[verify venti.remote-integrity]
    #[tokio::test]
    async fn scoped_cache_and_corruption() {
        let remote = Arc::new(InMemory::new());
        let dir = tempfile::tempdir().unwrap();
        for format in [Format::Blob, Format::Venti] {
            let open = |s| Archive::new(remote.clone(), dir.path(), s, format);
            assert!(open("../outside").is_err());
            let a = open("one/docs").unwrap();
            let hash = a.put(b"abc").await.unwrap();
            assert!(a.get("../bad").await.is_err());
            assert!(open("two/docs").unwrap().get(&hash).await.is_err());
            let key = a.key(&hash).unwrap();
            let version = remote.head(&key).await.unwrap().e_tag;
            assert_eq!(a.put(b"abc").await.unwrap(), hash);
            assert_eq!(remote.head(&key).await.unwrap().e_tag, version);
            fs::remove_file(a.cache.path(&hash).unwrap()).unwrap();
            assert_eq!(a.get(&hash).await.unwrap(), b"abc");
            remote.put(&key, "xyz".into()).await.unwrap();
            assert_eq!(a.get(&hash).await.unwrap(), b"abc");
            fs::remove_file(a.cache.path(&hash).unwrap()).unwrap();
            assert!(matches!(a.get(&hash).await, Err(Error::Integrity { .. })));
            assert!(!a.cache.contains(&hash));
        }
    }
}
