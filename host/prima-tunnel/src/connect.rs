//! HTTP `CONNECT` (RFC 9110 §9.3.6), the request a browser or an HTTP
//! client sends to a proxy for a tunnel. Pure.
//!
//! The proxy reads the request head, routes its authority as a mesh
//! name and answers with one status line. After `200` the connection
//! carries raw bytes. Any other method gets `405`: this is a tunnel
//! proxy, not a forward proxy.

/// The longest request head the proxy reads.
pub const MAX_HEAD: usize = 8 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadError {
    TooLong,
    NotConnect(String),
    BadLine,
    BadAuthority(String),
}

impl HeadError {
    /// The response to send for this error.
    pub fn response(&self) -> &'static [u8] {
        match self {
            HeadError::NotConnect(_) => METHOD_NOT_ALLOWED,
            HeadError::TooLong => HEAD_TOO_LARGE,
            _ => BAD_REQUEST,
        }
    }
}

impl std::fmt::Display for HeadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HeadError::TooLong => write!(f, "request head is longer than {MAX_HEAD} bytes"),
            HeadError::NotConnect(m) => write!(f, "method {m} is not CONNECT"),
            HeadError::BadLine => f.write_str("request line is not METHOD AUTHORITY HTTP/1.x"),
            HeadError::BadAuthority(a) => write!(f, "authority {a:?} is not host:port"),
        }
    }
}

impl std::error::Error for HeadError {}

pub const ESTABLISHED: &[u8] = b"HTTP/1.1 200 Connection Established\r\n\r\n";
pub const BAD_REQUEST: &[u8] =
    b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
pub const FORBIDDEN: &[u8] =
    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
pub const NOT_FOUND: &[u8] =
    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
pub const METHOD_NOT_ALLOWED: &[u8] =
    b"HTTP/1.1 405 Method Not Allowed\r\nAllow: CONNECT\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
pub const HEAD_TOO_LARGE: &[u8] =
    b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
pub const BAD_GATEWAY: &[u8] =
    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
pub const UNAVAILABLE: &[u8] =
    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

fn head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

/// Parse a `host:port` authority. A bracketed IPv6 literal is not a
/// mesh name and is refused here.
pub fn parse_authority(a: &str) -> Result<Target, HeadError> {
    let bad = || HeadError::BadAuthority(a.to_string());
    let (host, port) = a.rsplit_once(':').ok_or_else(bad)?;
    if host.is_empty() || host.contains(['[', ']', ':', '/', '@']) {
        return Err(bad());
    }
    let port: u16 = port.parse().map_err(|_| bad())?;
    Ok(Target {
        host: host.to_string(),
        port,
    })
}

/// Parse the request head from the bytes read so far. `Ok(None)` means
/// read more. Bytes after the head belong to the tunnel.
// r[impl mesh.proxy.connect]
pub fn parse_head(buf: &[u8]) -> Result<Option<(Target, usize)>, HeadError> {
    let Some(end) = head_end(buf) else {
        return if buf.len() > MAX_HEAD {
            Err(HeadError::TooLong)
        } else {
            Ok(None)
        };
    };
    if end > MAX_HEAD {
        return Err(HeadError::TooLong);
    }
    let head = std::str::from_utf8(&buf[..end]).map_err(|_| HeadError::BadLine)?;
    let line = head.split("\r\n").next().unwrap_or("");
    let parts: Vec<&str> = line.split(' ').collect();
    let [method, authority, version] = parts.as_slice() else {
        return Err(HeadError::BadLine);
    };
    if !version.starts_with("HTTP/1.") {
        return Err(HeadError::BadLine);
    }
    if *method != "CONNECT" {
        return Err(HeadError::NotConnect(method.to_string()));
    }
    Ok(Some((parse_authority(authority)?, end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify mesh.proxy.connect]
    #[test]
    fn connect_heads_parse_at_every_cut() {
        let req = b"CONNECT postgres.laptop.mesh:5432 HTTP/1.1\r\nHost: postgres.laptop.mesh:5432\r\n\r\nEARLY";
        let head_len = req.len() - 5;
        for cut in 0..head_len {
            assert_eq!(parse_head(&req[..cut]), Ok(None), "cut at {cut}");
        }
        let (t, used) = parse_head(req).unwrap().unwrap();
        assert_eq!(
            t,
            Target {
                host: "postgres.laptop.mesh".into(),
                port: 5432
            }
        );
        assert_eq!(used, head_len, "bytes after the head are tunnel bytes");
    }

    // r[verify mesh.proxy.connect]
    #[test]
    fn other_requests_get_the_right_refusal() {
        let get = parse_head(b"GET http://x.mesh/ HTTP/1.1\r\n\r\n").unwrap_err();
        assert_eq!(get, HeadError::NotConnect("GET".into()));
        assert_eq!(get.response(), METHOD_NOT_ALLOWED);
        assert_eq!(
            parse_head(b"CONNECT x.mesh:80\r\n\r\n"),
            Err(HeadError::BadLine)
        );
        assert_eq!(
            parse_head(b"CONNECT x.mesh:80 SPDY/3\r\n\r\n"),
            Err(HeadError::BadLine)
        );
        assert!(matches!(
            parse_head(b"CONNECT x.mesh HTTP/1.1\r\n\r\n"),
            Err(HeadError::BadAuthority(_))
        ));
        assert!(matches!(
            parse_head(b"CONNECT [::1]:80 HTTP/1.1\r\n\r\n"),
            Err(HeadError::BadAuthority(_))
        ));
        assert!(matches!(
            parse_head(b"CONNECT x.mesh:99999 HTTP/1.1\r\n\r\n"),
            Err(HeadError::BadAuthority(_))
        ));
        let huge = vec![b'a'; MAX_HEAD + 1];
        assert_eq!(parse_head(&huge), Err(HeadError::TooLong));
        assert_eq!(HeadError::TooLong.response(), HEAD_TOO_LARGE);
        assert_eq!(HeadError::BadLine.response(), BAD_REQUEST);
    }
}
