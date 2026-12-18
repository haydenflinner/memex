//! The `memex/mesh/0` wire form. Pure: no sockets, no clocks.
//!
//! One iroh connection carries many flows. Each flow starts on its own
//! bidirectional stream. The dialer writes one [`Open`] frame and the
//! host answers with one [`Reply`] frame.
//!
//! - A TCP flow then carries raw bytes in both directions on that
//!   stream. QUIC flow control gives each stream its own backpressure,
//!   so one slow flow does not stall the others.
//! - A UDP flow keeps its stream open as the flow's lifetime and its
//!   control channel. Its packets travel as QUIC datagrams, each with
//!   the flow id in front ([`encode_datagram`]). Closing the stream ends
//!   the flow.
//!
//! ```text
//! Open   = "MXM0" kind:u8 flow:u32be service:str16 keycard:str16
//! Reply  = "MXR0" status:u8 reason:str16
//! str16  = len:u16be bytes (UTF-8)
//! Dgram  = flow:u32be payload
//! ```

/// The ALPN of the service mesh.
pub const ALPN: &[u8] = b"memex/mesh/0";

const OPEN_MAGIC: &[u8; 4] = b"MXM0";
const REPLY_MAGIC: &[u8; 4] = b"MXR0";

/// Longest service name, in bytes. Names are DNS labels.
pub const MAX_SERVICE: usize = 63;
/// Longest keycard token, in bytes. A 64-block chain fits.
pub const MAX_KEYCARD: usize = 16 * 1024;
/// Longest refusal reason, in bytes.
pub const MAX_REASON: usize = 512;

/// What a flow carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Proto {
    Tcp,
    Udp,
}

impl Proto {
    fn byte(self) -> u8 {
        match self {
            Proto::Tcp => 1,
            Proto::Udp => 2,
        }
    }

    fn from_byte(b: u8) -> Option<Proto> {
        match b {
            1 => Some(Proto::Tcp),
            2 => Some(Proto::Udp),
            _ => None,
        }
    }

    pub fn parse(s: &str) -> Option<Proto> {
        match s {
            "tcp" => Some(Proto::Tcp),
            "udp" => Some(Proto::Udp),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
        }
    }
}

/// The frame that opens a flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub proto: Proto,
    /// The dialer's id for a UDP flow; 0 for TCP.
    pub flow: u32,
    pub service: String,
    /// A `vcap_1` keycard, or empty to ask by circle membership.
    pub keycard: String,
}

/// The host's answer to an [`Open`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    UnknownService,
    Forbidden,
    BadFrame,
    Unreachable,
    Busy,
}

impl Status {
    fn byte(self) -> u8 {
        match self {
            Status::Ok => 0,
            Status::UnknownService => 1,
            Status::Forbidden => 2,
            Status::BadFrame => 3,
            Status::Unreachable => 4,
            Status::Busy => 5,
        }
    }

    fn from_byte(b: u8) -> Option<Status> {
        Some(match b {
            0 => Status::Ok,
            1 => Status::UnknownService,
            2 => Status::Forbidden,
            3 => Status::BadFrame,
            4 => Status::Unreachable,
            5 => Status::Busy,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: Status,
    pub reason: String,
}

impl Reply {
    pub fn ok() -> Reply {
        Reply {
            status: Status::Ok,
            reason: String::new(),
        }
    }

    pub fn no(status: Status, reason: impl Into<String>) -> Reply {
        let mut reason = reason.into();
        if reason.len() > MAX_REASON {
            let mut cut = MAX_REASON;
            while !reason.is_char_boundary(cut) {
                cut -= 1;
            }
            reason.truncate(cut);
        }
        Reply { status, reason }
    }
}

/// A frame that does not decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    /// The buffer holds a prefix of a frame: read more.
    Short,
    Magic,
    Kind(u8),
    Status(u8),
    TooLong {
        field: &'static str,
        len: usize,
        max: usize,
    },
    Utf8(&'static str),
    Service(String),
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WireError::Short => f.write_str("frame is cut short"),
            WireError::Magic => f.write_str("not a memex/mesh/0 frame"),
            WireError::Kind(k) => write!(f, "unknown flow kind {k}"),
            WireError::Status(s) => write!(f, "unknown reply status {s}"),
            WireError::TooLong { field, len, max } => {
                write!(f, "{field} is {len} bytes, the limit is {max}")
            }
            WireError::Utf8(field) => write!(f, "{field} is not UTF-8"),
            WireError::Service(s) => write!(f, "bad service name {s:?}"),
        }
    }
}

impl std::error::Error for WireError {}

/// A service name is one DNS label: `a-z`, `0-9` and `-`, 1 to 63
/// bytes, no `-` at either end. `postgres.laptop.mesh` routes on it.
pub fn service_name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_SERVICE
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

struct Cursor<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        let end = self.at.checked_add(n).ok_or(WireError::Short)?;
        let s = self.buf.get(self.at..end).ok_or(WireError::Short)?;
        self.at = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, WireError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, WireError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn str16(&mut self, field: &'static str, max: usize) -> Result<String, WireError> {
        let len = self.u16()? as usize;
        if len > max {
            return Err(WireError::TooLong { field, len, max });
        }
        let raw = self.take(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| WireError::Utf8(field))
    }
}

impl Open {
    /// The bytes of the frame. Panics never; an over-long field is the
    /// caller's bug and [`Open::check`] reports it first.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + 1 + 4 + 4 + self.service.len() + self.keycard.len());
        out.extend_from_slice(OPEN_MAGIC);
        out.push(self.proto.byte());
        out.extend_from_slice(&self.flow.to_be_bytes());
        put_str(&mut out, &self.service);
        put_str(&mut out, &self.keycard);
        out
    }

    /// The limits a host enforces, checked before sending.
    pub fn check(&self) -> Result<(), WireError> {
        if !service_name_ok(&self.service) {
            return Err(WireError::Service(self.service.clone()));
        }
        if self.keycard.len() > MAX_KEYCARD {
            return Err(WireError::TooLong {
                field: "keycard",
                len: self.keycard.len(),
                max: MAX_KEYCARD,
            });
        }
        Ok(())
    }

    /// Decode one frame from the front of `buf`. Returns the frame and
    /// the bytes it used. [`WireError::Short`] means read more.
    // r[impl mesh.wire.frames]
    pub fn decode(buf: &[u8]) -> Result<(Open, usize), WireError> {
        let mut c = Cursor { buf, at: 0 };
        let magic = c.take(4)?;
        if magic != OPEN_MAGIC {
            return Err(WireError::Magic);
        }
        let kind = c.u8()?;
        let proto = Proto::from_byte(kind).ok_or(WireError::Kind(kind))?;
        let flow = c.u32()?;
        let service = c.str16("service", MAX_SERVICE)?;
        let keycard = c.str16("keycard", MAX_KEYCARD)?;
        let open = Open {
            proto,
            flow,
            service,
            keycard,
        };
        open.check()?;
        Ok((open, c.at))
    }
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + 1 + 2 + self.reason.len());
        out.extend_from_slice(REPLY_MAGIC);
        out.push(self.status.byte());
        put_str(&mut out, &self.reason);
        out
    }

    pub fn decode(buf: &[u8]) -> Result<(Reply, usize), WireError> {
        let mut c = Cursor { buf, at: 0 };
        if c.take(4)? != REPLY_MAGIC {
            return Err(WireError::Magic);
        }
        let s = c.u8()?;
        let status = Status::from_byte(s).ok_or(WireError::Status(s))?;
        let reason = c.str16("reason", MAX_REASON)?;
        Ok((Reply { status, reason }, c.at))
    }
}

/// A UDP payload on the wire: the flow id, then the bytes.
pub fn encode_datagram(flow: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&flow.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// Split a datagram into its flow id and payload.
pub fn decode_datagram(d: &[u8]) -> Option<(u32, &[u8])> {
    if d.len() < 4 {
        return None;
    }
    Some((u32::from_be_bytes([d[0], d[1], d[2], d[3]]), &d[4..]))
}

/// The largest payload a datagram of `max` bytes can carry.
pub fn datagram_room(max: usize) -> usize {
    max.saturating_sub(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Open {
        Open {
            proto: Proto::Tcp,
            flow: 0,
            service: "postgres".into(),
            keycard: "vcap_1.abc.def".into(),
        }
    }

    // r[verify mesh.wire.frames]
    #[test]
    fn open_round_trips_and_reports_its_length() {
        let o = sample();
        let mut bytes = o.encode();
        let n = bytes.len();
        bytes.extend_from_slice(b"payload after the frame");
        let (back, used) = Open::decode(&bytes).unwrap();
        assert_eq!(back, o);
        assert_eq!(used, n);
    }

    // r[verify mesh.wire.frames]
    #[test]
    fn every_prefix_is_short_not_wrong() {
        let bytes = sample().encode();
        for cut in 0..bytes.len() {
            assert_eq!(
                Open::decode(&bytes[..cut]),
                Err(WireError::Short),
                "cut at {cut}"
            );
        }
        let r = Reply::no(Status::Forbidden, "no").encode();
        for cut in 0..r.len() {
            assert_eq!(
                Reply::decode(&r[..cut]),
                Err(WireError::Short),
                "cut at {cut}"
            );
        }
    }

    // r[verify mesh.wire.frames]
    #[test]
    fn bad_frames_are_refused() {
        let mut b = sample().encode();
        b[0] = b'X';
        assert_eq!(Open::decode(&b), Err(WireError::Magic));
        let mut b = sample().encode();
        b[4] = 9;
        assert_eq!(Open::decode(&b), Err(WireError::Kind(9)));
        let bad = Open {
            service: "Has.Dots".into(),
            ..sample()
        };
        assert!(matches!(
            Open::decode(&bad.encode()),
            Err(WireError::Service(_))
        ));
        let long = Open {
            service: "a".repeat(64),
            ..sample()
        };
        assert!(matches!(
            Open::decode(&long.encode()),
            Err(WireError::TooLong {
                field: "service",
                ..
            })
        ));
        let big = Open {
            keycard: "k".repeat(MAX_KEYCARD + 1),
            ..sample()
        };
        assert!(big.check().is_err());
    }

    #[test]
    fn service_names_are_dns_labels() {
        let longest = "x".repeat(63);
        let too_long = "x".repeat(64);
        for ok in ["a", "postgres", "home-assistant", "db2", longest.as_str()] {
            assert!(service_name_ok(ok), "{ok}");
        }
        for bad in ["", "-a", "a-", "A", "a.b", "a_b", "a b", too_long.as_str()] {
            assert!(!service_name_ok(bad), "{bad}");
        }
    }

    #[test]
    fn replies_round_trip_and_truncate_long_reasons() {
        for s in [
            Status::Ok,
            Status::UnknownService,
            Status::Forbidden,
            Status::BadFrame,
            Status::Unreachable,
            Status::Busy,
        ] {
            let r = Reply::no(s, "why");
            assert_eq!(Reply::decode(&r.encode()).unwrap().0, r);
        }
        let long = Reply::no(Status::Forbidden, "é".repeat(400));
        assert!(long.reason.len() <= MAX_REASON);
        assert_eq!(Reply::decode(&long.encode()).unwrap().0, long);
    }

    // r[verify mesh.mux.datagram]
    #[test]
    fn datagrams_carry_their_flow() {
        let d = encode_datagram(7, b"hello");
        assert_eq!(decode_datagram(&d), Some((7, &b"hello"[..])));
        assert_eq!(decode_datagram(&[0, 0, 1]), None);
        assert_eq!(
            decode_datagram(&encode_datagram(u32::MAX, b"")),
            Some((u32::MAX, &b""[..]))
        );
        assert_eq!(datagram_room(1200), 1196);
        assert_eq!(datagram_room(2), 0);
    }
}
