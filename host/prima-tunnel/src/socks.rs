//! SOCKS5 (RFC 1928), the parts a mesh proxy needs. Pure.
//!
//! The listener is on loopback, so it offers only "no authentication".
//! It takes CONNECT for TCP services and UDP ASSOCIATE for UDP services.
//! A request must name a host (address type 3): an IP address is not a
//! mesh name, and the proxy refuses it with "not allowed by ruleset".
//!
//! Each parser takes the bytes read so far. `Ok(None)` means read more.
//! `Ok(Some((value, used)))` gives the value and the bytes it took.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub const VERSION: u8 = 5;
pub const NO_AUTH: u8 = 0x00;
pub const NO_METHOD: u8 = 0xFF;

/// Reply codes.
pub mod rep {
    pub const SUCCEEDED: u8 = 0;
    pub const FAILURE: u8 = 1;
    pub const NOT_ALLOWED: u8 = 2;
    pub const NET_UNREACHABLE: u8 = 3;
    pub const HOST_UNREACHABLE: u8 = 4;
    pub const REFUSED: u8 = 5;
    pub const COMMAND: u8 = 7;
    pub const ADDRESS_TYPE: u8 = 8;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Connect,
    UdpAssociate,
}

/// A destination as the client gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dest {
    Ip(SocketAddr),
    Name(String, u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub command: Command,
    pub dest: Dest,
}

/// A malformed message, and the reply code to send for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocksError {
    pub rep: u8,
    pub why: &'static str,
}

fn fail<T>(rep: u8, why: &'static str) -> Result<T, SocksError> {
    Err(SocksError { rep, why })
}

impl std::fmt::Display for SocksError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "socks5: {} (reply {})", self.why, self.rep)
    }
}

impl std::error::Error for SocksError {}

/// Parse the greeting. Returns whether the client offers "no
/// authentication".
pub fn parse_greeting(buf: &[u8]) -> Result<Option<(bool, usize)>, SocksError> {
    if buf.len() < 2 {
        return Ok(None);
    }
    if buf[0] != VERSION {
        return fail(rep::FAILURE, "not SOCKS version 5");
    }
    let n = buf[1] as usize;
    if buf.len() < 2 + n {
        return Ok(None);
    }
    Ok(Some((buf[2..2 + n].contains(&NO_AUTH), 2 + n)))
}

/// The method choice the proxy sends after a greeting.
pub fn method_reply(no_auth_offered: bool) -> [u8; 2] {
    [VERSION, if no_auth_offered { NO_AUTH } else { NO_METHOD }]
}

/// Parse a destination: ATYP, address, port. Shared by requests and
/// UDP headers.
fn parse_dest(buf: &[u8]) -> Result<Option<(Dest, usize)>, SocksError> {
    let Some(&atyp) = buf.first() else {
        return Ok(None);
    };
    let (addr_len, skip) = match atyp {
        1 => (4, 1),
        4 => (16, 1),
        3 => match buf.get(1) {
            Some(&n) if n > 0 => (n as usize, 2),
            Some(_) => return fail(rep::FAILURE, "empty host name"),
            None => return Ok(None),
        },
        _ => return fail(rep::ADDRESS_TYPE, "unknown address type"),
    };
    let end = skip + addr_len + 2;
    if buf.len() < end {
        return Ok(None);
    }
    let a = &buf[skip..skip + addr_len];
    let port = u16::from_be_bytes([buf[end - 2], buf[end - 1]]);
    let dest = match atyp {
        1 => Dest::Ip(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(a[0], a[1], a[2], a[3])),
            port,
        )),
        4 => {
            let mut o = [0u8; 16];
            o.copy_from_slice(a);
            Dest::Ip(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(o)), port))
        }
        _ => {
            let name = std::str::from_utf8(a).map_err(|_| SocksError {
                rep: rep::FAILURE,
                why: "host name is not UTF-8",
            })?;
            Dest::Name(name.to_string(), port)
        }
    };
    Ok(Some((dest, end)))
}

/// Parse a request.
pub fn parse_request(buf: &[u8]) -> Result<Option<(Request, usize)>, SocksError> {
    if buf.len() < 4 {
        return Ok(None);
    }
    if buf[0] != VERSION {
        return fail(rep::FAILURE, "not SOCKS version 5");
    }
    let command = match buf[1] {
        1 => Command::Connect,
        3 => Command::UdpAssociate,
        _ => return fail(rep::COMMAND, "only CONNECT and UDP ASSOCIATE"),
    };
    if buf[2] != 0 {
        return fail(rep::FAILURE, "reserved byte is not zero");
    }
    Ok(parse_dest(&buf[3..])?.map(|(dest, n)| (Request { command, dest }, 3 + n)))
}

fn put_addr(out: &mut Vec<u8>, a: SocketAddr) {
    match a.ip() {
        IpAddr::V4(v4) => {
            out.push(1);
            out.extend_from_slice(&v4.octets());
        }
        IpAddr::V6(v6) => {
            out.push(4);
            out.extend_from_slice(&v6.octets());
        }
    }
    out.extend_from_slice(&a.port().to_be_bytes());
}

/// A request reply. `bound` is the proxy-side address; for UDP
/// ASSOCIATE it is where the client sends its datagrams.
pub fn reply(code: u8, bound: SocketAddr) -> Vec<u8> {
    let mut out = vec![VERSION, code, 0];
    put_addr(&mut out, bound);
    out
}

/// A UDP datagram between the client and the proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Udp<'a> {
    pub dest: Dest,
    pub payload: &'a [u8],
}

/// Parse a client datagram. Fragments are refused (FRAG must be 0), as
/// RFC 1928 lets a proxy do.
pub fn parse_udp(d: &[u8]) -> Result<Udp<'_>, SocksError> {
    if d.len() < 4 {
        return fail(rep::FAILURE, "short UDP header");
    }
    if d[0] != 0 || d[1] != 0 {
        return fail(rep::FAILURE, "reserved bytes are not zero");
    }
    if d[2] != 0 {
        return fail(rep::FAILURE, "fragments are not supported");
    }
    match parse_dest(&d[3..])? {
        Some((dest, n)) => Ok(Udp {
            dest,
            payload: &d[3 + n..],
        }),
        None => fail(rep::FAILURE, "short UDP header"),
    }
}

/// Wrap a payload from the service for the client. The source is the
/// name the client asked for, so its resolver matches the reply.
pub fn encode_udp(from: &Dest, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0, 0, 0];
    match from {
        Dest::Ip(a) => put_addr(&mut out, *a),
        Dest::Name(n, port) => {
            let n = &n.as_bytes()[..n.len().min(255)];
            out.push(3);
            out.push(n.len() as u8);
            out.extend_from_slice(n);
            out.extend_from_slice(&port.to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connect_name(name: &str, port: u16) -> Vec<u8> {
        let mut b = vec![5, 1, 0, 3, name.len() as u8];
        b.extend_from_slice(name.as_bytes());
        b.extend_from_slice(&port.to_be_bytes());
        b
    }

    // r[verify mesh.proxy.socks5]
    #[test]
    fn greeting_offers_no_auth_or_nothing() {
        assert_eq!(parse_greeting(&[5]), Ok(None));
        assert_eq!(parse_greeting(&[5, 2, 2]), Ok(None));
        assert_eq!(parse_greeting(&[5, 2, 2, 0]), Ok(Some((true, 4))));
        assert_eq!(parse_greeting(&[5, 1, 2]), Ok(Some((false, 3))));
        assert_eq!(method_reply(true), [5, 0]);
        assert_eq!(method_reply(false), [5, 0xFF]);
        assert!(parse_greeting(&[4, 1, 0]).is_err());
    }

    // r[verify mesh.proxy.socks5]
    #[test]
    fn requests_parse_names_and_addresses_at_every_cut() {
        let b = connect_name("postgres.laptop.mesh", 5432);
        for cut in 0..b.len() {
            assert_eq!(parse_request(&b[..cut]), Ok(None), "cut at {cut}");
        }
        let (req, used) = parse_request(&b).unwrap().unwrap();
        assert_eq!(used, b.len());
        assert_eq!(
            req,
            Request {
                command: Command::Connect,
                dest: Dest::Name("postgres.laptop.mesh".into(), 5432)
            }
        );
        let v4 = [5, 3, 0, 1, 10, 0, 0, 1, 0, 53];
        let (req, _) = parse_request(&v4).unwrap().unwrap();
        assert_eq!(req.command, Command::UdpAssociate);
        assert_eq!(req.dest, Dest::Ip("10.0.0.1:53".parse().unwrap()));
        let mut v6 = vec![5, 1, 0, 4];
        v6.extend_from_slice(&[0; 15]);
        v6.extend_from_slice(&[1, 0, 80]);
        assert_eq!(
            parse_request(&v6).unwrap().unwrap().0.dest,
            Dest::Ip("[::1]:80".parse().unwrap())
        );
    }

    // r[verify mesh.proxy.socks5]
    #[test]
    fn bad_requests_name_their_reply_code() {
        assert_eq!(
            parse_request(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0])
                .unwrap_err()
                .rep,
            rep::COMMAND
        );
        assert_eq!(
            parse_request(&[5, 1, 0, 9, 0]).unwrap_err().rep,
            rep::ADDRESS_TYPE
        );
        assert_eq!(parse_request(&[5, 1, 1, 1]).unwrap_err().rep, rep::FAILURE);
        assert_eq!(
            parse_request(&[5, 1, 0, 3, 0, 0, 80]).unwrap_err().rep,
            rep::FAILURE
        );
    }

    #[test]
    fn replies_carry_the_bound_address() {
        assert_eq!(
            reply(rep::SUCCEEDED, "127.0.0.1:1080".parse().unwrap()),
            vec![5, 0, 0, 1, 127, 0, 0, 1, 4, 56]
        );
        let r6 = reply(rep::NOT_ALLOWED, "[::1]:1".parse().unwrap());
        assert_eq!(r6.len(), 3 + 1 + 16 + 2);
        assert_eq!(r6[1], rep::NOT_ALLOWED);
        assert_eq!(r6[3], 4);
    }

    // r[verify mesh.proxy.socks5]
    #[test]
    fn udp_datagrams_round_trip() {
        let dest = Dest::Name("dns.nas.mesh".into(), 53);
        let d = encode_udp(&dest, b"query");
        let u = parse_udp(&d).unwrap();
        assert_eq!(u.dest, dest);
        assert_eq!(u.payload, b"query");
        let ip = Dest::Ip("127.0.0.1:9".parse().unwrap());
        assert_eq!(parse_udp(&encode_udp(&ip, b"")).unwrap().dest, ip);
        let mut frag = encode_udp(&dest, b"x");
        frag[2] = 1;
        assert!(parse_udp(&frag).is_err());
        assert!(parse_udp(&[0, 0, 0]).is_err());
        assert!(parse_udp(&[0, 0, 0, 3, 5, b'a']).is_err());
    }
}
