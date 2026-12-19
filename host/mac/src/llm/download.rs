//! Opt-in model storage and resumable download manager.
//!
//! Stores downloaded weights under `~/Library/Application Support/Memex/models/<id>/`
//! with mode `0700`, verifies SHA-256 digests with a pure-Rust FIPS 180-4
//! implementation (zero new Cargo deps), and commits verified files atomically.

use crate::llm::catalog::{CatalogEntry, find_entry};
use serde_json::{Value, json};
use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

/// Validate a catalog model identifier so callers can never traverse directories.
pub fn is_valid_model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Default root directory: `~/Library/Application Support/Memex/models`.
pub fn default_models_root() -> io::Result<PathBuf> {
    let home = std::env::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Missing home directory"))?;
    Ok(home.join("Library/Application Support/Memex/models"))
}

/// Create (if needed) and enforce `0700` permissions on a private directory.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        DirBuilder::new().recursive(true).mode(0o700).create(path)?;
        fs::set_permissions(path, Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)?;
    }
    Ok(())
}

/// Return the private directory for one model ID under `root`.
pub fn model_dir(root: &Path, id: &str) -> io::Result<PathBuf> {
    if !is_valid_model_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid model id: {id}"),
        ));
    }
    Ok(root.join(id))
}

/// Path to the verified final model file inside `<root>/<id>/`.
pub fn model_file_path(root: &Path, entry: &CatalogEntry) -> io::Result<PathBuf> {
    if entry.filename.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("model {} has no local artifact filename", entry.id),
        ));
    }
    Ok(model_dir(root, entry.id)?.join(entry.filename))
}

/// Path to the resumable partial download file.
pub fn partial_file_path(root: &Path, entry: &CatalogEntry) -> io::Result<PathBuf> {
    Ok(model_dir(root, entry.id)?.join(format!("{}.part", entry.filename)))
}

/// Path to the local verification manifest.
pub fn manifest_path(root: &Path, id: &str) -> io::Result<PathBuf> {
    Ok(model_dir(root, id)?.join("manifest.json"))
}

/// Pure-Rust FIPS 180-4 SHA-256 hasher (avoids adding new crates).
pub struct Sha256 {
    state: [u32; 8],
    bit_len: u64,
    buf: [u8; 64],
    buf_len: usize,
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            bit_len: 0,
            buf: [0u8; 64],
            buf_len: 0,
        }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.bit_len = self.bit_len.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                Self::compress(&mut self.state, &self.buf);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().expect("slice len 64");
            Self::compress(&mut self.state, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            Self::compress(&mut self.state, &self.buf);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&self.bit_len.to_be_bytes());
        Self::compress(&mut self.state, &self.buf);
        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    pub fn finalize_hex(self) -> String {
        let bytes = self.finalize();
        let mut hex = String::with_capacity(64);
        for b in bytes {
            hex.push_str(&format!("{b:02x}"));
        }
        hex
    }
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

pub fn sha256_bytes(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

/// Verify a file's SHA-256 digest against an expected lowercase/uppercase hex string.
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> io::Result<String> {
    let got = sha256_file(path)?;
    let want = expected_hex.trim().to_ascii_lowercase();
    if !want.is_empty() && got != want {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "SHA-256 mismatch for {}: expected {want}, got {got}",
                path.display()
            ),
        ));
    }
    Ok(got)
}

/// Atomically verify a partial download, move it into place, and write `manifest.json`.
pub fn commit_download(
    root: &Path,
    entry: &CatalogEntry,
    part_path: &Path,
    expected_sha256: Option<&str>,
) -> io::Result<Value> {
    let dir = model_dir(root, entry.id)?;
    ensure_private_dir(&dir)?;
    let expected = expected_sha256.unwrap_or(entry.sha256);
    let actual_sha = verify_file_sha256(part_path, expected)?;
    let bytes = fs::metadata(part_path)?.len();
    let final_path = model_file_path(root, entry)?;
    fs::rename(part_path, &final_path)?;
    #[cfg(unix)]
    let _ = fs::set_permissions(&final_path, Permissions::from_mode(0o600));

    let manifest = json!({
        "id": entry.id,
        "filename": entry.filename,
        "bytes": bytes,
        "sha256": actual_sha,
    });
    let tmp_manifest = dir.join("manifest.json.tmp");
    let mut f = File::create(&tmp_manifest)?;
    f.write_all(manifest.to_string().as_bytes())?;
    f.sync_all()?;
    fs::rename(tmp_manifest, manifest_path(root, entry.id)?)?;
    Ok(manifest)
}

/// Check whether a model is installed on disk and read its byte size.
pub fn installed_bytes(root: &Path, entry: &CatalogEntry) -> Option<u64> {
    if entry.filename.is_empty() {
        return None;
    }
    let path = model_file_path(root, entry).ok()?;
    let meta = fs::metadata(path).ok()?;
    meta.is_file().then_some(meta.len())
}

/// Read the saved local manifest JSON if present.
pub fn read_manifest(root: &Path, id: &str) -> Option<Value> {
    let path = manifest_path(root, id).ok()?;
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Delete a downloaded model directory cleanly.
pub fn delete_model(root: &Path, id: &str) -> io::Result<bool> {
    let _entry = find_entry(id).ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, format!("unknown model id: {id}"))
    })?;
    let dir = model_dir(root, id)?;
    if !dir.exists() {
        return Ok(false);
    }
    fs::remove_dir_all(&dir)?;
    Ok(true)
}

/// Resumable HTTPS download via system `/usr/bin/curl -C -` followed by
/// SHA-256 verification and atomic commit. Avoids heavy TLS crates in Cargo.
pub fn download_model(
    root: &Path,
    entry: &CatalogEntry,
    expected_sha256: Option<&str>,
    on_progress: impl FnMut(u64, u64),
) -> io::Result<Value> {
    let url = entry.download_url.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("model {} is remote and has no download URL", entry.id),
        )
    })?;
    download_model_from_url(root, entry, url, expected_sha256, on_progress)
}

/// Inner resumable download helper shared by production `download_model` and loopback tests.
pub(crate) fn download_model_from_url(
    root: &Path,
    entry: &CatalogEntry,
    url: &str,
    expected_sha256: Option<&str>,
    mut on_progress: impl FnMut(u64, u64),
) -> io::Result<Value> {
    ensure_private_dir(root)?;
    let dir = model_dir(root, entry.id)?;
    ensure_private_dir(&dir)?;
    let part = partial_file_path(root, entry)?;

    let mut child = Command::new("/usr/bin/curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "-C",
            "-",
        ])
        .arg("-o")
        .arg(&part)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    loop {
        if let Some(meta) = fs::metadata(&part).ok() {
            on_progress(meta.len(), entry.approx_bytes);
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                let mut err_buf = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    let _ = stderr.read_to_string(&mut err_buf);
                }
                return Err(io::Error::other(format!(
                    "download failed ({status}): {}",
                    err_buf.trim()
                )));
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }

    let manifest = commit_download(root, entry, &part, expected_sha256)?;
    let final_bytes = manifest["bytes"].as_u64().unwrap_or(entry.approx_bytes);
    on_progress(final_bytes, final_bytes);
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::catalog::GEMMA_4_E2B_ID;

    fn temp_root(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memex-llm-dl-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ))
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn commit_verifies_sha256_sets_private_mode_and_deletes_cleanly() {
        let root = temp_root("commit");
        let entry = find_entry(GEMMA_4_E2B_ID).unwrap();
        let dir = model_dir(&root, entry.id).unwrap();
        ensure_private_dir(&dir).unwrap();
        #[cfg(unix)]
        {
            let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }

        let part = partial_file_path(&root, entry).unwrap();
        let payload = b"memex-test-weights-payload";
        fs::write(&part, payload).unwrap();
        let digest = sha256_bytes(payload);

        // Wrong digest must be rejected and leave `.part` untouched.
        assert!(commit_download(&root, entry, &part, Some("0000")).is_err());
        assert!(part.exists());

        // Matching digest atomically moves the file and writes manifest.json.
        let manifest = commit_download(&root, entry, &part, Some(&digest)).unwrap();
        assert_eq!(manifest["sha256"], digest);
        assert_eq!(manifest["bytes"], payload.len() as u64);
        assert!(!part.exists());
        assert_eq!(installed_bytes(&root, entry), Some(payload.len() as u64));
        assert_eq!(read_manifest(&root, entry.id).unwrap()["sha256"], digest);

        assert!(delete_model(&root, entry.id).unwrap());
        assert_eq!(installed_bytes(&root, entry), None);
        assert!(!delete_model(&root, entry.id).unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn model_id_rejects_traversal() {
        assert!(!is_valid_model_id(""));
        assert!(!is_valid_model_id("../etc/passwd"));
        assert!(!is_valid_model_id("a/b"));
        assert!(is_valid_model_id("gemma-4-e2b"));
        assert!(is_valid_model_id("muse-glimmer-30b-q4"));

        let root = temp_root("traversal");
        assert!(model_dir(&root, "../etc/passwd").is_err());
        assert!(delete_model(&root, "../etc/passwd").is_err());
        assert!(delete_model(&root, "a/b").is_err());
    }

    #[test]
    fn resumable_curl_download_verifies_sha256_commits_atomically_and_enforces_0700() {
        use std::io::BufRead;
        use std::net::TcpListener;

        let payload = b"0123456789abcdef-memex-resumable-tiny-blob-payload-end!";
        let split_at = 20usize;
        let expected_sha = sha256_bytes(payload);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload_copy = payload.to_vec();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut range_start = 0usize;
            let mut saw_range = false;
            loop {
                let mut line = String::new();
                let n = reader.read_line(&mut line).unwrap();
                if n == 0 || line == "\r\n" || line == "\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("range: bytes=") {
                    if let Some(start_s) = rest.trim().split('-').next() {
                        range_start = start_s.parse().unwrap_or(0);
                        saw_range = true;
                    }
                }
            }
            let slice = &payload_copy[range_start..];
            let total = payload_copy.len();
            let resp = if saw_range && range_start > 0 {
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    range_start,
                    total - 1,
                    total,
                    slice.len()
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    slice.len()
                )
            };
            stream.write_all(resp.as_bytes()).unwrap();
            stream.write_all(slice).unwrap();
            stream.flush().unwrap();
            (saw_range, range_start)
        });

        let root = temp_root("curl-resume");
        let entry = find_entry(GEMMA_4_E2B_ID).unwrap();
        let dir = model_dir(&root, entry.id).unwrap();
        ensure_private_dir(&dir).unwrap();
        let part = partial_file_path(&root, entry).unwrap();
        fs::write(&part, &payload[..split_at]).unwrap();

        let url = format!("http://127.0.0.1:{port}/tiny.bin");
        let mut progress_calls = 0usize;
        let manifest =
            download_model_from_url(&root, entry, &url, Some(&expected_sha), |done, _| {
                if done > 0 {
                    progress_calls += 1;
                }
            })
            .unwrap();

        let (saw_range, range_start) = server.join().unwrap();
        assert!(saw_range, "curl -C - must send HTTP Range header");
        assert_eq!(range_start, split_at);
        assert!(progress_calls >= 1);
        assert_eq!(manifest["sha256"], expected_sha);
        assert_eq!(manifest["bytes"], payload.len() as u64);
        assert!(!part.exists());

        let final_path = model_file_path(&root, entry).unwrap();
        assert_eq!(fs::read(&final_path).unwrap(), payload);
        #[cfg(unix)]
        {
            let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            let file_mode = fs::metadata(&final_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        assert!(delete_model(&root, entry.id).unwrap());
        let _ = fs::remove_dir_all(&root);
    }
}
