//! The `--http` listener's pure half (main.rs `serve_http` drives it):
//! header lookup that can't panic on multibyte input (audit K-13, the
//! old fixed-offset slices did), constant-time token compare (K-9 /
//! K-13), and the `/__feedback` guard (K-10): a per-client rate limit
//! and a size-capped, rotating `feedback.jsonl`.

use std::collections::HashMap;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// Largest request the listener reads (headers + body). A Stripe event
/// or a feedback note is far smaller; a longer `Content-Length` is
/// refused before any body byte is read.
pub const MAX_REQUEST: usize = 64 * 1024;
/// How long one request may take to arrive in full. A slow sender
/// can't hold a task (and its buffer) open forever.
pub const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Feedback notes per client per window, and the window.
pub const FEEDBACK_PER_WINDOW: u32 = 10;
pub const FEEDBACK_WINDOW_MS: i64 = 10 * 60_000;
/// Notes from everyone per window. The bound a client rotating
/// addresses still hits.
pub const FEEDBACK_GLOBAL_PER_WINDOW: u32 = 300;
/// `feedback.jsonl` rotates to `feedback.jsonl.1` (replacing the old
/// one) past this size, so the two files hold at most twice it. The
/// disk `keeper.db` lives on can't fill from here.
pub const FEEDBACK_FILE_CAP: u64 = 8 << 20;

/// The value of header `name` in a raw header block (case-insensitive
/// name, trimmed value). Splits at the first `:` (never at a byte
/// offset) so a multibyte character anywhere can't panic.
pub fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// `Content-Length`, when present and numeric.
pub fn content_length(head: &str) -> Option<usize> {
    header(head, "content-length")?.parse().ok()
}

/// Constant-time equality for secrets (admin token, webhook HMAC): the
/// time taken depends only on the lengths, never on where the first
/// differing byte is.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The client a request counts against: the socket peer, or (only
/// when the peer is loopback (Caddy proxying)) the first
/// `X-Forwarded-For` hop Caddy wrote.
pub fn client_ip(peer: IpAddr, head: &str) -> IpAddr {
    if peer.is_loopback() {
        if let Some(ip) = header(head, "x-forwarded-for")
            .and_then(|v| v.split(',').next())
            .and_then(|v| v.trim().parse::<IpAddr>().ok())
        {
            return ip;
        }
    }
    peer
}

/// Why a feedback note was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum FeedbackRefusal {
    /// Too many notes from this client (or everyone) this window.
    Rate,
    /// Not a JSON value.
    Malformed,
    /// The append failed (disk).
    Io,
}

/// The `/__feedback` sink: rate windows plus the capped file.
pub struct Feedback {
    path: PathBuf,
    per_ip: HashMap<IpAddr, (i64, u32)>,
    global: (i64, u32),
}

impl Feedback {
    pub fn new(dir: &Path) -> Self {
        Feedback {
            path: dir.join("feedback.jsonl"),
            per_ip: HashMap::new(),
            global: (0, 0),
        }
    }

    /// Admit and append one note from `ip` at `now_ms`.
    pub fn post(&mut self, ip: IpAddr, body: &[u8], now_ms: i64) -> Result<(), FeedbackRefusal> {
        if serde_json::from_slice::<serde_json::Value>(body).is_err() {
            return Err(FeedbackRefusal::Malformed);
        }
        if now_ms - self.global.0 >= FEEDBACK_WINDOW_MS {
            self.global = (now_ms, 0);
        }
        if self.per_ip.len() > 4096 {
            self.per_ip
                .retain(|_, (t, _)| now_ms - *t < FEEDBACK_WINDOW_MS);
        }
        let w = self.per_ip.entry(ip).or_insert((now_ms, 0));
        if now_ms - w.0 >= FEEDBACK_WINDOW_MS {
            *w = (now_ms, 0);
        }
        if w.1 >= FEEDBACK_PER_WINDOW || self.global.1 >= FEEDBACK_GLOBAL_PER_WINDOW {
            return Err(FeedbackRefusal::Rate);
        }
        w.1 += 1;
        self.global.1 += 1;
        self.append(body).map_err(|e| {
            eprintln!("keeper: feedback write: {e}");
            FeedbackRefusal::Io
        })
    }

    fn append(&self, body: &[u8]) -> std::io::Result<()> {
        let size = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if size + body.len() as u64 + 1 > FEEDBACK_FILE_CAP {
            let mut old = self.path.clone().into_os_string();
            old.push(".1");
            std::fs::rename(&self.path, PathBuf::from(old))?;
        }
        let mut line = body.to_vec();
        line.push(b'\n');
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?
            .write_all(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_lookup_survives_multibyte() {
        // A name ending mid-way through a multibyte char at the old
        // fixed offsets (15, 14, 18) used to panic the task.
        let head = "POST /x HTTP/1.1\r\nContent-Lengt\u{e9}: 9\r\nx-admin-tok\u{e9}\u{e9}: a\r\n\
                    stripe-signatur\u{e9}\u{e9}: b\r\nContent-Length: 12";
        assert_eq!(content_length(head), Some(12));
        assert_eq!(header(head, "x-admin-token"), None);
        assert_eq!(header(head, "stripe-signature"), None);
        assert_eq!(
            header(
                "GET / HTTP/1.1\r\n\u{1F600}\u{1F600}\u{1F600}\u{1F600}",
                "content-length"
            ),
            None
        );
    }

    #[test]
    fn ct_eq_matches_eq() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }

    #[test]
    fn forwarded_for_only_from_loopback() {
        let head = "POST / HTTP/1.1\r\nX-Forwarded-For: 203.0.113.9, 10.0.0.1";
        let lo: IpAddr = "127.0.0.1".parse().unwrap();
        let far: IpAddr = "198.51.100.4".parse().unwrap();
        assert_eq!(
            client_ip(lo, head),
            "203.0.113.9".parse::<IpAddr>().unwrap()
        );
        assert_eq!(client_ip(far, head), far);
    }

    #[test]
    fn feedback_rate_limits_and_rotates() {
        let dir = std::env::temp_dir().join(format!("keeper-fb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut fb = Feedback::new(&dir);
        let a: IpAddr = "203.0.113.1".parse().unwrap();
        let b: IpAddr = "203.0.113.2".parse().unwrap();
        for _ in 0..FEEDBACK_PER_WINDOW {
            assert_eq!(fb.post(a, b"{\"n\":1}", 1_000), Ok(()));
        }
        assert_eq!(fb.post(a, b"{\"n\":1}", 1_000), Err(FeedbackRefusal::Rate));
        assert_eq!(
            fb.post(b, b"{\"n\":1}", 1_000),
            Ok(()),
            "another client still posts"
        );
        assert_eq!(
            fb.post(a, b"{\"n\":1}", 1_000 + FEEDBACK_WINDOW_MS),
            Ok(()),
            "window resets"
        );
        assert_eq!(
            fb.post(b, b"not json", 1_000),
            Err(FeedbackRefusal::Malformed)
        );
        // Rotation: a file at the cap moves aside; the new note starts fresh.
        let path = dir.join("feedback.jsonl");
        std::fs::write(&path, vec![b'x'; FEEDBACK_FILE_CAP as usize]).unwrap();
        assert_eq!(fb.post(b, b"{\"n\":2}", 2 * FEEDBACK_WINDOW_MS), Ok(()));
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"n\":2}\n");
        assert_eq!(
            std::fs::metadata(dir.join("feedback.jsonl.1"))
                .unwrap()
                .len(),
            FEEDBACK_FILE_CAP
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
