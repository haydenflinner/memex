//! The flow handshake over any byte stream, and the splice after it.
//!
//! These functions take any `AsyncRead` and `AsyncWrite`, so the tests
//! drive them over in-memory pipes and the mesh drives them over iroh
//! streams. The reader caps each field before it allocates, so a dialer
//! cannot make the host buffer more than one maximal frame.

use crate::wire::{Open, Reply, Status, WireError, MAX_KEYCARD, MAX_REASON, MAX_SERVICE};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

#[derive(Debug)]
pub enum HandshakeError {
    Io(io::Error),
    Wire(WireError),
    /// The host answered, and not with `Ok`.
    Refused(Reply),
    /// The peer took too long to send its frame.
    Timeout,
}

impl std::fmt::Display for HandshakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HandshakeError::Io(e) => write!(f, "stream: {e}"),
            HandshakeError::Wire(e) => write!(f, "frame: {e}"),
            HandshakeError::Refused(r) => write!(f, "refused ({:?}): {}", r.status, r.reason),
            HandshakeError::Timeout => f.write_str("the peer did not open in time"),
        }
    }
}

impl std::error::Error for HandshakeError {}

impl From<io::Error> for HandshakeError {
    fn from(e: io::Error) -> Self {
        HandshakeError::Io(e)
    }
}

impl From<WireError> for HandshakeError {
    fn from(e: WireError) -> Self {
        HandshakeError::Wire(e)
    }
}

/// Read a length-prefixed field onto `buf`, refusing it before the read
/// when it is longer than `max`.
async fn read_str16<R: AsyncRead + Unpin>(
    r: &mut R,
    buf: &mut Vec<u8>,
    field: &'static str,
    max: usize,
) -> Result<(), HandshakeError> {
    let mut len = [0u8; 2];
    r.read_exact(&mut len).await?;
    let n = u16::from_be_bytes(len) as usize;
    if n > max {
        return Err(WireError::TooLong { field, len: n, max }.into());
    }
    buf.extend_from_slice(&len);
    let start = buf.len();
    buf.resize(start + n, 0);
    r.read_exact(&mut buf[start..]).await?;
    Ok(())
}

/// Read one [`Open`] frame.
// r[impl mesh.wire.frames]
pub async fn read_open<R: AsyncRead + Unpin>(r: &mut R) -> Result<Open, HandshakeError> {
    let mut buf = vec![0u8; 9];
    r.read_exact(&mut buf).await?;
    if &buf[..4] != b"MXM0" {
        return Err(WireError::Magic.into());
    }
    read_str16(r, &mut buf, "service", MAX_SERVICE).await?;
    read_str16(r, &mut buf, "keycard", MAX_KEYCARD).await?;
    Ok(Open::decode(&buf)?.0)
}

/// Read one [`Reply`] frame.
pub async fn read_reply<R: AsyncRead + Unpin>(r: &mut R) -> Result<Reply, HandshakeError> {
    let mut buf = vec![0u8; 5];
    r.read_exact(&mut buf).await?;
    read_str16(r, &mut buf, "reason", MAX_REASON).await?;
    Ok(Reply::decode(&buf)?.0)
}

/// Write one frame and flush it.
pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, bytes: &[u8]) -> io::Result<()> {
    w.write_all(bytes).await?;
    w.flush().await
}

/// The dialer's side: send `open`, wait for the answer. On `Ok` the
/// stream is ready for flow bytes.
pub async fn dial<R, W>(r: &mut R, w: &mut W, open: &Open) -> Result<(), HandshakeError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    open.check()?;
    write_frame(w, &open.encode()).await?;
    let reply = read_reply(r).await?;
    if reply.status == Status::Ok {
        Ok(())
    } else {
        Err(HandshakeError::Refused(reply))
    }
}

/// The host's side, up to its decision: read the frame within
/// `timeout`, then ask `decide`. A refusal is written here and
/// returned as [`HandshakeError::Refused`]. On `Ok` nothing is written
/// yet: the host first reaches the target, then sends `Reply::ok()` or
/// `Unreachable`.
pub async fn accept<R, W, T, F>(
    r: &mut R,
    w: &mut W,
    timeout: std::time::Duration,
    decide: F,
) -> Result<(Open, T), HandshakeError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(&Open) -> Result<T, Reply>,
{
    let open = match tokio::time::timeout(timeout, read_open(r)).await {
        Err(_) => return Err(HandshakeError::Timeout),
        Ok(Err(HandshakeError::Wire(e))) => {
            let reply = Reply::no(Status::BadFrame, e.to_string());
            let _ = write_frame(w, &reply.encode()).await;
            return Err(HandshakeError::Refused(reply));
        }
        Ok(Err(e)) => return Err(e),
        Ok(Ok(o)) => o,
    };
    match decide(&open) {
        Ok(t) => Ok((open, t)),
        Err(reply) => {
            write_frame(w, &reply.encode()).await?;
            Err(HandshakeError::Refused(reply))
        }
    }
}

/// Copy both ways until both sides finish. Each direction ends with a
/// shutdown of its writer (a FIN on TCP, `finish` on a QUIC stream), so
/// half-closed protocols work. The copy reads only as fast as the far
/// side drains, which is the backpressure. Returns the bytes `a → b`
/// and `b → a`.
// r[impl mesh.mux.backpressure]
pub async fn splice<A, B>(a: &mut A, b: &mut B) -> io::Result<(u64, u64)>
where
    A: AsyncRead + AsyncWrite + Unpin + ?Sized,
    B: AsyncRead + AsyncWrite + Unpin + ?Sized,
{
    tokio::io::copy_bidirectional(a, b).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Proto;
    use std::time::Duration;
    use tokio::io::{duplex, split};

    fn open(service: &str) -> Open {
        Open {
            proto: Proto::Tcp,
            flow: 0,
            service: service.into(),
            keycard: "vcap_1.x.y".into(),
        }
    }

    // r[verify mesh.wire.frames]
    #[tokio::test]
    async fn dial_and_accept_agree_over_a_pipe() {
        let (c, s) = duplex(64);
        let (mut cr, mut cw) = split(c);
        let (mut sr, mut sw) = split(s);
        let host = tokio::spawn(async move {
            let (o, n) = accept(
                &mut sr,
                &mut sw,
                Duration::from_secs(5),
                |o: &Open| -> Result<usize, Reply> { Ok(o.service.len()) },
            )
            .await
            .unwrap();
            write_frame(&mut sw, &Reply::ok().encode()).await.unwrap();
            let mut got = [0u8; 4];
            sr.read_exact(&mut got).await.unwrap();
            (o, n, got)
        });
        dial(&mut cr, &mut cw, &open("postgres")).await.unwrap();
        cw.write_all(b"ping").await.unwrap();
        let (o, n, got) = host.await.unwrap();
        assert_eq!(o, open("postgres"));
        assert_eq!(n, 8);
        assert_eq!(
            &got, b"ping",
            "flow bytes follow the reply on the same stream"
        );
    }

    // r[verify mesh.admit.service]
    #[tokio::test]
    async fn a_refusal_reaches_the_dialer() {
        let (c, s) = duplex(1024);
        let (mut cr, mut cw) = split(c);
        let (mut sr, mut sw) = split(s);
        let host = tokio::spawn(async move {
            accept(
                &mut sr,
                &mut sw,
                Duration::from_secs(5),
                |_: &Open| -> Result<(), Reply> {
                    Err(Reply::no(Status::Forbidden, "not on the roster"))
                },
            )
            .await
        });
        let e = dial(&mut cr, &mut cw, &open("postgres")).await.unwrap_err();
        match e {
            HandshakeError::Refused(r) => {
                assert_eq!(r.status, Status::Forbidden);
                assert_eq!(r.reason, "not on the roster");
            }
            other => panic!("expected a refusal, got {other}"),
        }
        assert!(matches!(
            host.await.unwrap(),
            Err(HandshakeError::Refused(_))
        ));
    }

    // r[verify mesh.wire.frames]
    #[tokio::test]
    async fn an_oversized_field_is_refused_before_it_is_read() {
        let (c, s) = duplex(1024);
        let (_cr, mut cw) = split(c);
        let (mut sr, mut sw) = split(s);
        // A header that claims a 60,000-byte service name, then nothing.
        let mut frame = b"MXM0\x01\0\0\0\0".to_vec();
        frame.extend_from_slice(&60_000u16.to_be_bytes());
        cw.write_all(&frame).await.unwrap();
        let r = accept(
            &mut sr,
            &mut sw,
            Duration::from_secs(5),
            |_: &Open| -> Result<(), Reply> { Ok(()) },
        )
        .await;
        assert!(matches!(
            r,
            Err(HandshakeError::Refused(Reply {
                status: Status::BadFrame,
                ..
            }))
        ));
    }

    #[tokio::test]
    async fn a_silent_dialer_times_out() {
        let (_c, s) = duplex(64);
        let (mut sr, mut sw) = split(s);
        let r = accept(
            &mut sr,
            &mut sw,
            Duration::from_millis(50),
            |_: &Open| -> Result<(), Reply> { Ok(()) },
        )
        .await;
        assert!(matches!(r, Err(HandshakeError::Timeout)));
    }

    // r[verify mesh.mux.backpressure]
    #[tokio::test]
    async fn splice_moves_a_megabyte_through_small_pipes_both_ways() {
        // client <-> [a | b] <-> service, each pipe 256 bytes deep.
        let (mut client, mut a) = duplex(256);
        let (mut b, mut service) = duplex(256);
        let mid = tokio::spawn(async move { splice(&mut a, &mut b).await.unwrap() });
        let up: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
        let down: Vec<u8> = up.iter().rev().copied().collect();
        let (up2, down2) = (up.clone(), down.clone());
        let svc = tokio::spawn(async move {
            let (mut r, mut w) = split(&mut service);
            let writer = async {
                w.write_all(&down2).await.unwrap();
                w.shutdown().await.unwrap();
            };
            let reader = async {
                let mut got = Vec::new();
                r.read_to_end(&mut got).await.unwrap();
                got
            };
            let ((), got) = tokio::join!(writer, reader);
            assert_eq!(got, up2);
        });
        let (mut r, mut w) = split(&mut client);
        let writer = async {
            w.write_all(&up).await.unwrap();
            w.shutdown().await.unwrap();
        };
        let reader = async {
            let mut got = Vec::new();
            r.read_to_end(&mut got).await.unwrap();
            got
        };
        let ((), got) = tokio::join!(writer, reader);
        assert_eq!(got, down);
        svc.await.unwrap();
        assert_eq!(mid.await.unwrap(), (1_000_000, 1_000_000));
    }
}
