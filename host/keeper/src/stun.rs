//! Minimal STUN Binding responder (RFC 5389). Browsers need one ICE
//! server to learn a server-reflexive candidate for WebRTC datachannel
//! links. No TURN and no auth: answer Binding requests with
//! XOR-MAPPED-ADDRESS, ignore everything else. Runs inside the keeper
//! so a deployment gets it with no extra service or port bookkeeping.

use std::net::SocketAddr;
use tokio::net::UdpSocket;

const COOKIE: u32 = 0x2112_a442;
const BINDING_REQUEST: u16 = 0x0001;
const BINDING_RESPONSE: u16 = 0x0101;
const XOR_MAPPED_ADDRESS: u16 = 0x0020;
pub const STUN_PORT: u16 = 3478;

/// Bind and serve until the task is dropped. A bind failure logs and
/// returns. STUN is additive (conns fall back to host candidates), it
/// must never take the keeper down with it.
pub async fn serve(port: u16) {
    let sock = match UdpSocket::bind(("0.0.0.0", port)).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("keeper: stun bind :{port} failed: {e} — continuing without it");
            return;
        }
    };
    eprintln!("keeper: stun listening on :{port}");
    let mut buf = [0u8; 1600];
    loop {
        let Ok((n, from)) = sock.recv_from(&mut buf).await else {
            return;
        };
        let Some(resp) = binding_response(&buf[..n], from) else {
            continue;
        };
        let _ = sock.send_to(&resp, from).await;
    }
}

/// Build a Binding Success for a well-formed Binding Request: the
/// requester learns its reflexive address via XOR-MAPPED-ADDRESS.
fn binding_response(req: &[u8], from: SocketAddr) -> Option<Vec<u8>> {
    if req.len() < 20
        || u16::from_be_bytes([req[0], req[1]]) != BINDING_REQUEST
        || u32::from_be_bytes([req[4], req[5], req[6], req[7]]) != COOKIE
    {
        return None;
    }
    // Header: type, length, cookie, 96-bit transaction id (echoed).
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&BINDING_RESPONSE.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // length, patched below
    out.extend_from_slice(&req[4..20]);

    let (family, port, xaddr): (u8, u16, Vec<u8>) = match from {
        SocketAddr::V4(v4) => (
            0x01,
            v4.port(),
            v4.ip()
                .octets()
                .iter()
                .zip(COOKIE.to_be_bytes())
                .map(|(a, b)| a ^ b)
                .collect(),
        ),
        // IPv4-mapped v6 peers get the v4 form so browsers accept it.
        SocketAddr::V6(v6) if v6.ip().to_ipv4_mapped().is_some() => {
            let v4 = v6.ip().to_ipv4_mapped()?;
            (
                0x01,
                v6.port(),
                v4.octets()
                    .iter()
                    .zip(COOKIE.to_be_bytes())
                    .map(|(a, b)| a ^ b)
                    .collect(),
            )
        }
        SocketAddr::V6(v6) => {
            // XOR the address against cookie ++ transaction id.
            let mut mask = COOKIE.to_be_bytes().to_vec();
            mask.extend_from_slice(&req[8..20]);
            (
                0x02,
                v6.port(),
                v6.ip()
                    .octets()
                    .iter()
                    .zip(mask)
                    .map(|(a, b)| a ^ b)
                    .collect(),
            )
        }
    };
    let xport = port ^ (COOKIE >> 16) as u16;

    out.extend_from_slice(&XOR_MAPPED_ADDRESS.to_be_bytes());
    out.extend_from_slice(&(xaddr.len() as u16 + 4).to_be_bytes());
    out.push(0);
    out.push(family);
    out.extend_from_slice(&xport.to_be_bytes());
    out.extend_from_slice(&xaddr);
    let len = (out.len() - 20) as u16;
    out[2..4].copy_from_slice(&len.to_be_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn req() -> Vec<u8> {
        let mut r = BINDING_REQUEST.to_be_bytes().to_vec();
        r.extend_from_slice(&0u16.to_be_bytes());
        r.extend_from_slice(&COOKIE.to_be_bytes());
        r.extend_from_slice(&[0xde; 12]);
        r
    }

    #[test]
    fn binding_v4() {
        let from = SocketAddr::new(Ipv4Addr::new(203, 0, 113, 7).into(), 50000);
        let resp = binding_response(&req(), from).unwrap();
        assert_eq!(&resp[0..2], &BINDING_RESPONSE.to_be_bytes());
        assert_eq!(&resp[4..20], &req()[4..20]); // cookie+txid echoed
        assert_eq!(u16::from_be_bytes([resp[20], resp[21]]), XOR_MAPPED_ADDRESS);
        assert_eq!(resp[25], 0x01); // family v4
        assert_eq!(
            u16::from_be_bytes([resp[26], resp[27]]),
            50000 ^ (COOKIE >> 16) as u16
        );
        let want: Vec<u8> = [203, 0, 113, 7]
            .iter()
            .zip(COOKIE.to_be_bytes())
            .map(|(a, b)| a ^ b)
            .collect();
        assert_eq!(&resp[28..32], &want[..]);
    }

    #[test]
    fn binding_rejects_garbage() {
        assert!(binding_response(&[], "1.2.3.4:5".parse().unwrap()).is_none());
        let mut bad = req();
        bad[0] = 0xff;
        assert!(binding_response(&bad, "1.2.3.4:5".parse().unwrap()).is_none());
        let mut bad_cookie = req();
        bad_cookie[7] ^= 0xff;
        assert!(binding_response(&bad_cookie, "1.2.3.4:5".parse().unwrap()).is_none());
    }

    #[test]
    fn binding_v6() {
        let from = SocketAddr::new(Ipv6Addr::LOCALHOST.into(), 60000);
        let resp = binding_response(&req(), from).unwrap();
        assert_eq!(resp[25], 0x02);
        assert_eq!(u16::from_be_bytes([resp[22], resp[23]]), 20); // v6 len
    }
}
