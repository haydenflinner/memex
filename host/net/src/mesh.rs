//! The `memex/mesh/0` service mesh from a browser tab.
//!
//! A tab cannot open a TCP socket, so it has no loopback frontend. It
//! dials a mesh host on the mesh ALPN and opens flows as byte streams
//! that the page's own code reads and writes. A database client in
//! WASM, a terminal or the DB Explorer speaks its wire protocol over a
//! [`MeshFlow`].
//!
//! The frames and the name rules come from `prima-tunnel` built with no
//! `native` feature: [`Open`], [`Reply`] and [`route_host`]. The host
//! side is the same `mesh-host` that native dialers reach. When the
//! host's ticket advertises the WebRTC transport, the connection gets a
//! direct data-channel path, as `Endpoint::connect` does for page sync.
//!
//! UDP services stay native-only for now: a tab has no datagram socket
//! to forward from, and no page needs UDP yet.

use crate::{js_err, migrate_ticket, read_exact, read_exact_opt, Endpoint};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{EndpointAddr, EndpointId};
use prima_tunnel::route::route_host;
use prima_tunnel::wire::{Open, Proto, Reply, Status, ALPN as MESH_ALPN, MAX_REASON};
use wasm_bindgen::prelude::*;

/// Magic, status byte and the reason's length prefix.
const REPLY_HEAD: usize = 4 + 1 + 2;
/// The most a [`MeshFlow::read`] returns at once.
const MAX_READ: u32 = 64 * 1024;

/// A ticket is a bare endpoint id or the postcard-and-base64url form.
fn mesh_addr(ticket: &str) -> Result<EndpointAddr, JsError> {
    match ticket.trim().parse::<EndpointId>() {
        Ok(id) => Ok(id.into()),
        Err(_) => prima_tunnel::ticket::decode(ticket).map_err(js_err),
    }
}

/// Split a `.mesh` name into its peer and service. `default_peer` empty
/// means none, so `<service>.mesh` is refused.
// r[impl mesh.route.names]
#[wasm_bindgen(js_name = meshRoute)]
pub fn mesh_route(host: &str, default_peer: &str) -> Result<js_sys::Array, JsError> {
    let default_peer = (!default_peer.is_empty()).then_some(default_peer);
    let r = route_host(host, default_peer).map_err(js_err)?;
    let out = js_sys::Array::new();
    out.push(&JsValue::from_str(&r.peer));
    out.push(&JsValue::from_str(&r.service));
    Ok(out)
}

#[wasm_bindgen]
impl Endpoint {
    /// Dial a mesh host on `memex/mesh/0`. `keycard` rides every flow
    /// this connection opens. Empty asks by roster membership: the host
    /// then looks up this tab's endpoint id in its person rosters.
    // r[impl mesh.dial.browser]
    #[wasm_bindgen(js_name = meshConnect)]
    pub async fn mesh_connect(&self, ticket: &str, keycard: &str) -> Result<MeshConn, JsError> {
        let mut addr = mesh_addr(ticket)?;
        if let Some(home) = &self.home {
            migrate_ticket(&mut addr, home);
        }
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        if addr.addrs.iter().any(|a| {
            matches!(a, iroh::TransportAddr::Custom(c) if c.id() == crate::webrtc::WEBRTC_TRANSPORT_ID)
        }) {
            let ep = self.inner.clone();
            let rtc = self.rtc.clone();
            let offer_addr = addr.clone();
            wasm_bindgen_futures::spawn_local(async move {
                crate::webrtc::offer_to(ep, rtc, offer_addr, false).await;
            });
        }
        let conn = self.inner.connect(addr, MESH_ALPN).await.map_err(js_err)?;
        Ok(MeshConn {
            conn,
            keycard: keycard.to_string(),
        })
    }
}

/// One connection to a mesh host. Each flow is a stream on it.
#[wasm_bindgen]
pub struct MeshConn {
    conn: Connection,
    keycard: String,
}

#[wasm_bindgen]
impl MeshConn {
    /// The host's endpoint id, hex.
    #[wasm_bindgen(js_name = remoteId)]
    pub fn remote_id(&self) -> String {
        self.conn.remote_id().to_string()
    }

    /// Open a TCP flow to `service`. Rejects with the host's reason when
    /// the host refuses it: an unknown service, no access, or a full
    /// peer.
    #[wasm_bindgen(js_name = openTcp)]
    pub async fn open_tcp(&self, service: &str) -> Result<MeshFlow, JsError> {
        let open = Open {
            proto: Proto::Tcp,
            flow: 0,
            service: service.to_string(),
            keycard: self.keycard.clone(),
        };
        open.check().map_err(js_err)?;
        let (mut send, mut recv) = self.conn.open_bi().await.map_err(js_err)?;
        send.write_all(&open.encode()).await.map_err(js_err)?;
        let reply = read_reply(&mut recv).await?;
        if reply.status != Status::Ok {
            return Err(js_err(format_args!(
                "{service}: {:?}: {}",
                reply.status, reply.reason
            )));
        }
        Ok(MeshFlow {
            send: std::sync::Mutex::new(send),
            recv: std::sync::Mutex::new(recv),
        })
    }

    #[wasm_bindgen]
    pub fn close(&self) {
        self.conn.close(0u32.into(), b"mesh-bye");
    }
}

/// Read one `Reply` frame and nothing after it. The bytes after the
/// frame belong to the flow, so the read stops at the frame's end.
async fn read_reply(recv: &mut RecvStream) -> Result<Reply, JsError> {
    let mut frame = vec![0u8; REPLY_HEAD];
    read_exact(recv, &mut frame).await?;
    let len = u16::from_be_bytes([frame[5], frame[6]]) as usize;
    if len > MAX_REASON {
        return Err(js_err(format_args!(
            "mesh reply reason is {len} bytes, the limit is {MAX_REASON}"
        )));
    }
    frame.resize(REPLY_HEAD + len, 0);
    read_exact(recv, &mut frame[REPLY_HEAD..]).await?;
    let (reply, _) = Reply::decode(&frame).map_err(js_err)?;
    Ok(reply)
}

/// One TCP flow as raw bytes, with no framing: the service's own
/// protocol runs on it.
#[wasm_bindgen]
pub struct MeshFlow {
    send: std::sync::Mutex<SendStream>,
    recv: std::sync::Mutex<RecvStream>,
}

#[wasm_bindgen]
impl MeshFlow {
    /// Write all of `data` to the service.
    #[wasm_bindgen]
    pub async fn write(&self, data: &[u8]) -> Result<(), JsError> {
        let mut send = self.send.lock().unwrap();
        send.write_all(data).await.map_err(js_err)
    }

    /// The next bytes from the service, at most `max` (capped at 64
    /// KiB), or `null` when the service closed its side.
    #[wasm_bindgen]
    pub async fn read(&self, max: u32) -> Result<Option<js_sys::Uint8Array>, JsError> {
        let mut recv = self.recv.lock().unwrap();
        let mut buf = vec![0u8; max.clamp(1, MAX_READ) as usize];
        match recv.read(&mut buf).await.map_err(js_err)? {
            None => Ok(None),
            Some(n) => Ok(Some(js_sys::Uint8Array::from(&buf[..n]))),
        }
    }

    /// Close the write side. The service sees end of input.
    #[wasm_bindgen]
    pub fn finish(&self) -> Result<(), JsError> {
        self.send.lock().unwrap().finish().map_err(js_err)
    }

    /// Read exactly `n` bytes, or `null` if the service closed first at
    /// a clean boundary. For protocols with fixed-size headers.
    #[wasm_bindgen(js_name = readExact)]
    pub async fn read_exact_bytes(&self, n: u32) -> Result<Option<js_sys::Uint8Array>, JsError> {
        let mut recv = self.recv.lock().unwrap();
        let mut buf = vec![0u8; n.min(MAX_READ) as usize];
        if !read_exact_opt(&mut recv, &mut buf).await? {
            return Ok(None);
        }
        Ok(Some(js_sys::Uint8Array::from(buf.as_slice())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prima_tunnel::route::Route;

    #[test]
    fn mesh_tickets_take_an_id_or_an_address() {
        let id = iroh::SecretKey::from_bytes(&[7; 32]).public();
        let addr = EndpointAddr::new(id);
        assert_eq!(mesh_addr(&id.to_string()).ok(), Some(addr.clone()));
        let ticket = prima_tunnel::ticket::encode(&addr);
        assert_eq!(mesh_addr(&ticket).ok(), Some(addr));
    }

    // r[verify mesh.dial.browser]
    #[test]
    fn the_reply_head_matches_the_wire() {
        let frame = Reply::no(Status::Busy, "full").encode();
        assert_eq!(frame.len(), REPLY_HEAD + 4);
        assert_eq!(u16::from_be_bytes([frame[5], frame[6]]), 4);
        let (r, used) = Reply::decode(&frame).unwrap();
        assert_eq!((r.status, used), (Status::Busy, frame.len()));
    }

    #[test]
    fn the_browser_routes_mesh_names_like_the_native_dialer() {
        assert_eq!(
            route_host("postgres.laptop.mesh", None),
            Ok(Route {
                peer: "laptop".into(),
                service: "postgres".into(),
            })
        );
        assert!(route_host("example.com", Some("laptop")).is_err());
    }
}
