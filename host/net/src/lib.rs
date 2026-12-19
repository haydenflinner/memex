//! wasm-bindgen surface for iroh: browser endpoints, framed streams, datagrams.
//!
//! The crate is deliberately a dumb byte pipe. Every message protocol (page
//! version-vector handshake, incremental CRDT updates, cursor presence) lives
//! in `host/web/src/net.ts`. Streams carry u32-BE length-prefixed frames;
//! datagrams are unreliable/unordered and capped near the QUIC MTU.

use iroh::{
    endpoint::presets, endpoint::QuicTransportConfig, EndpointAddr, EndpointId, RelayMode,
    RelayConfig, RelayUrl, SecretKey, Signature, TransportAddr, Watcher,
};
use std::time::Duration;
use wasm_bindgen::prelude::*;

/// The `memex/mesh/0` service mesh from a tab.
mod mesh;
#[cfg(any(test, all(target_family = "wasm", target_os = "unknown")))]
mod ladder;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
mod webrtc;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
use std::sync::Arc;

const ALPN: &[u8] = b"lit/page-sync/1";
/// u32 length prefix. Comfortably above any one CRDT update frame.
const MAX_FRAME: u32 = 16 * 1024 * 1024;
/// Conn-level idle timeout. Negotiated min against the peer, so the
/// keeper sets the same value. 600s lives through two missed beats of the
/// keeper's 240s keep-alive, which is the only beat a lean client hears,
/// and through a backgrounded tab's once-a-minute timer throttle.
const CONN_MAX_IDLE: Duration = Duration::from_secs(600);
/// The conn-wide QUIC keep-alive. Longer than `CONN_MAX_IDLE`, so it never
/// fires: path keep-alives beat in the foreground (iroh's 5s), and a lean
/// endpoint relies on the keeper's beat (`Heartbeat`).
const CONN_KEEP_ALIVE: Duration = Duration::from_secs(3600);
/// How long a lean endpoint waits, with nothing from the relay, before
/// it pings the relay itself.
const LEAN_BEAT: Duration = Duration::from_secs(270);

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

// iroh joins "relay" to the base URL, dropping its query. Its WASM
// client appends auth_token to the final WebSocket upgrade URL.
fn relay_config(url: RelayUrl) -> RelayConfig {
    let mut config = RelayConfig::from(url);
    config.auth_token = config.url.query_pairs()
        .find(|(key, _)| key == "token")
        .map(|(_, value)| value.into_owned());
    config
}

// Pre-cutover tickets still advertise the app host. Keep peer identity
// and unrelated relays intact, including tickets for other instances.
fn migrate_ticket(addr: &mut EndpointAddr, home: &RelayUrl) {
    let mut old = false;
    addr.addrs.retain(|a| {
        let TransportAddr::Relay(url) = a else { return true };
        if !matches!(url.host_str(), Some("app.vannevar.tech" | "relay.vannevar.tech")) {
            return true;
        }
        // A custom origin can also serve the same instance. Match
        // its capability before substituting it for a ticket address.
        let retired = home.host_str() == Some("relay.vannevar.tech")
            || home.query_pairs().any(|(key, token)| {
                key == "token" && !token.is_empty()
                    && url.query_pairs().any(|(k, v)| k == key && v == token)
            });
        old |= retired;
        !retired
    });
    if old {
        addr.addrs.insert(TransportAddr::Relay(home.clone()));
    }
}

#[cfg(any(test, all(target_family = "wasm", target_os = "unknown")))]
fn stun_url(relay: &RelayUrl) -> Option<String> {
    let host = relay.host_str()?;
    let port = relay.query_pairs().find(|(name, _)| name == "stun_port")
        .and_then(|(_, port)| port.parse::<std::num::NonZeroU16>().ok())
        .map_or(3478, |port| port.get());
    Some(format!("stun:{host}:{port}"))
}

#[cfg(test)]
mod relay_tests {
    use super::*;

    #[test]
    fn upgrade_token_and_old_ticket() {
        let url: RelayUrl = "https://relay.vannevar.tech/?stun_port=3479&token=test".parse().unwrap();
        assert_eq!(relay_config(url.clone()).auth_token.as_deref(), Some("test"));
        assert_eq!(relay_config("http://localhost:3340/".parse().unwrap()).auth_token, None);
        let mut addr = EndpointAddr::new(SecretKey::from_bytes(&[7; 32]).public())
            .with_relay_url("https://app.vannevar.tech/".parse().unwrap());
        migrate_ticket(&mut addr, &url);
        assert_eq!(addr.addrs, [TransportAddr::Relay(url.clone())].into_iter().collect());
        migrate_ticket(&mut addr, &"https://nina.family/?token=other".parse().unwrap());
        assert_eq!(addr.addrs, [TransportAddr::Relay(url)].into_iter().collect());
        let custom = "https://custom.example/?token=test".parse().unwrap();
        migrate_ticket(&mut addr, &custom);
        assert_eq!(addr.addrs, [TransportAddr::Relay(custom)].into_iter().collect());
    }

    #[test]
    fn stun_uses_its_relay_host_and_configured_port() {
        for (relay, stun) in [
            ("https://nina.family/?token=example", "stun:nina.family:3478"),
            ("https://app.vannevar.tech/?token=example&stun_port=3479", "stun:app.vannevar.tech:3479"),
            ("http://[::1]:3340/?stun_port=0", "stun:[::1]:3478"),
        ] {
            assert_eq!(stun_url(&relay.parse().unwrap()).as_deref(), Some(stun));
        }
    }
}

/// A bound iroh endpoint. One per tab; peers address it by [`ticket`].
#[wasm_bindgen]
pub struct Endpoint {
    inner: iroh::Endpoint,
    home: Option<RelayUrl>,
    /// WebRTC-datachannel custom transport state (LAN direct paths).
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    rtc: Arc<webrtc::Tunnel>,
}

#[wasm_bindgen]
impl Endpoint {
    /// Bind an endpoint. `relay_url` empty → n0 production relays; otherwise a
    /// custom relay (e.g. `http://localhost:3340` from `iroh-relay --dev`).
    #[wasm_bindgen]
    pub async fn bind(relay_url: &str) -> Result<Endpoint, JsError> {
        Self::bind_keyed(relay_url, "").await
    }

    /// `bind` with a fixed identity: `secret_hex` is a 32-byte secret key
    /// as hex (from a previous [`secret_hex`]); empty → a fresh key. A
    /// stable key means a stable endpoint id, which peers can dial with
    /// no ticket at all (pkarr address lookup finds the current relay).
    /// This is how a room keeps one address across visits.
    #[wasm_bindgen(js_name = bindKeyed)]
    pub async fn bind_keyed(relay_url: &str, secret_hex: &str) -> Result<Endpoint, JsError> {
        // Always mint the secret ourselves so the endpoint id is known
        // before bind, it's this endpoint's WebRTC custom-addr data.
        let raw: [u8; 32] = if secret_hex.is_empty() {
            #[cfg(all(target_family = "wasm", target_os = "unknown"))]
            {
                let mut raw = [0u8; 32];
                getrandom::fill(&mut raw).map_err(js_err)?;
                raw
            }
            #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
            {
                return Err(JsError::new("keyless bind is wasm-only"));
            }
        } else {
            let raw = data_encoding::HEXLOWER_PERMISSIVE
                .decode(secret_hex.as_bytes())
                .map_err(js_err)?;
            raw.try_into()
                .map_err(|_| JsError::new("secret key must be 32 bytes"))?
        };
        let secret = SecretKey::from_bytes(&raw);
        let relay = (!relay_url.is_empty())
            .then(|| relay_url.parse::<RelayUrl>())
            .transpose()
            .map_err(js_err)?;

        let mut builder = iroh::Endpoint::builder(presets::N0)
            .secret_key(secret.clone())
            .transport_config(
                QuicTransportConfig::builder()
                    .max_idle_timeout(Some(CONN_MAX_IDLE.try_into().unwrap()))
                    .keep_alive_interval(CONN_KEEP_ALIVE)
                    .build(),
            );
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        let ice_servers = relay.iter().filter_map(stun_url).collect();
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        let (rtc_transport, rtc) =
            webrtc::RtcTransport::new(secret.public().as_bytes(), ice_servers);
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        {
            builder = builder
                .alpns(vec![ALPN.to_vec(), webrtc::JSEP_ALPN.to_vec()])
                .add_custom_transport(Arc::new(rtc_transport));
        }
        #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
        {
            builder = builder.alpns(vec![ALPN.to_vec()]);
        }
        if let Some(url) = relay.clone() {
            builder = builder.relay_mode(RelayMode::Custom([relay_config(url)].into_iter().collect()));
        }
        let inner = builder.bind().await.map_err(js_err)?;
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        rtc.spawn_repair_pump(inner.clone());
        Ok(Endpoint {
            inner,
            home: relay,
            #[cfg(all(target_family = "wasm", target_os = "unknown"))]
            rtc,
        })
    }

    /// Beat slowly while the page is hidden and no call is up, and at
    /// iroh's own pace otherwise. A lean endpoint sends no keep-alive of its
    /// own; the keeper's beat keeps its relay path alive.
    // r[impl net.heartbeat.lean]
    #[wasm_bindgen(js_name = setLean)]
    pub fn set_lean(&self, lean: bool) {
        self.inner.set_heartbeat(if lean {
            iroh::endpoint::Heartbeat::Lean(LEAN_BEAT)
        } else {
            iroh::endpoint::Heartbeat::Default
        });
    }

    /// Resolves once the endpoint has contacted its relay, call before
    /// `ticket()` so the ticket is actually dialable.
    #[wasm_bindgen]
    pub async fn online(&self) {
        self.inner.online().await;
    }

    /// Resolves once the endpoint has *lost* its last relay conn, the
    /// inverse probe: a host awaiting this learns the room went dark
    /// (visitors' dials route into a void) instead of looking live with
    /// zero peers. Re-awaits `online()` to watch for recovery.
    #[wasm_bindgen]
    pub async fn offline(&self) {
        let mut watcher = self.inner.home_relay_status();
        let mut value = watcher.get();
        loop {
            if !value.is_empty() && !value.iter().any(|s| s.is_connected()) {
                return;
            }
            match watcher.updated().await {
                Ok(v) => value = v,
                Err(_) => return,
            }
        }
    }

    /// Compact share/join ticket: postcard `EndpointAddr`, base64url.
    /// iroh's wasm `addr()` only ever carries the relay URL ("browsers
    /// have no direct addresses"), so the WebRTC custom addr (our id
    /// under the `irohwebr` transport) is folded in here.
    #[wasm_bindgen]
    pub fn ticket(&self) -> Result<String, JsError> {
        #[allow(unused_mut)]
        let mut addr = self.inner.addr();
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        addr.addrs
            .insert(iroh::TransportAddr::Custom(webrtc::custom_addr(
                self.inner.id().as_bytes(),
            )));
        let bytes = postcard::to_allocvec(&addr).map_err(js_err)?;
        Ok(data_encoding::BASE64URL_NOPAD.encode(&bytes))
    }

    /// Raw endpoint id as hex, stable peer identity.
    #[wasm_bindgen]
    pub fn id(&self) -> String {
        self.inner.id().to_string()
    }

    /// This endpoint's secret key as hex, persist it to rebind with the
    /// same id via [`bind_keyed`]. Never send it anywhere.
    #[wasm_bindgen(js_name = secretHex)]
    pub fn secret_hex(&self) -> String {
        data_encoding::HEXLOWER.encode(&self.inner.secret_key().to_bytes())
    }

    /// Sign `data` with the endpoint's ed25519 secret, app-level
    /// signatures (name claims) under the same key peers dial. The
    /// secret never leaves the endpoint.
    #[wasm_bindgen]
    pub fn sign(&self, data: &[u8]) -> Vec<u8> {
        self.inner.secret_key().sign(data).to_bytes().to_vec()
    }

    /// Connect to a peer by ticket, or by bare endpoint id (hex, as
    /// [`id`] prints it), the id form resolves the peer's current
    /// address through pkarr lookup.
    ///
    /// If the addr advertises our WebRTC custom transport, JSEP starts
    /// in parallel with the relay-first `lit/page-sync/1` dial. Direct
    /// is an upgrade, never a gate: slow ICE must not park first sync.
    ///
    /// Repeat dials to a peer this endpoint already completed a
    /// handshake with come back as 0-RTT conns: this resolves before
    /// the handshake does, streams opened on it ride the handshake as
    /// replayable early data, and [`Conn::settled`] reports whether
    /// the peer kept them. Send only the idempotent `hi` until then.
    /// The resumption tickets live in the endpoint's in-memory TLS
    /// session cache, a rebind (`bindKeyed` after `close`, a fresh
    /// page load) starts with an empty cache and a full handshake.
    #[wasm_bindgen]
    pub async fn connect(&self, ticket: &str) -> Result<Conn, JsError> {
        let mut addr: EndpointAddr = match ticket.parse::<EndpointId>() {
            Ok(id) => id.into(),
            Err(_) => {
                let bytes = data_encoding::BASE64URL_NOPAD
                    .decode(ticket.as_bytes())
                    .map_err(js_err)?;
                postcard::from_bytes(&bytes).map_err(js_err)?
            }
        };
        if let Some(home) = &self.home {
            migrate_ticket(&mut addr, home);
        }
        // Did the peer's addr advertise our WebRTC transport? The ticket
        // carries the `irohwebr` custom addr only when the remote runs it
        // (every browser, a keeper under `--webrtc`). It drives both the
        // connect-time offer and `directAdvertised`, which gates the
        // wire's refreshDirect, a peer that never advertised only ever
        // wastes a relayed JSEP dial.
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        let direct = addr.addrs.iter().any(|a| {
            matches!(a, iroh::TransportAddr::Custom(c) if c.id() == webrtc::WEBRTC_TRANSPORT_ID)
        });
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        if direct {
            let ep = self.inner.clone();
            let rtc = self.rtc.clone();
            let offer_addr = addr.clone();
            wasm_bindgen_futures::spawn_local(async move {
                webrtc::offer_to(ep, rtc, offer_addr, false).await;
            });
        }
        #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
        let direct = false;
        let remote = addr.id;
        let connecting = self
            .inner
            .connect_with_opts(addr, ALPN, Default::default())
            .await
            .map_err(js_err)?;
        let state = match connecting.into_0rtt() {
            Ok(zconn) => ConnState::Early(zconn),
            Err(connecting) => ConnState::Live(connecting.await.map_err(js_err)?),
        };
        Ok(self.make_conn(state, remote, direct))
    }

    /// Next inbound connection, or `null` once the endpoint closes.
    /// Intended to be awaited in a loop. JSEP-signaling connections are
    /// answered internally, only `lit/page-sync/1` conns surface here.
    #[wasm_bindgen]
    pub async fn accept(&self) -> Result<Option<Conn>, JsError> {
        loop {
            let Some(incoming) = self.inner.accept().await else {
                return Ok(None);
            };
            let Ok(accepting) = incoming.accept() else {
                continue;
            };
            #[cfg(all(target_family = "wasm", target_os = "unknown"))]
            let Some(accepting) = self.answer_jsep(accepting).await
            else {
                continue;
            };
            let Ok(conn) = accepting.await else {
                continue;
            };
            let remote = conn.remote_id();
            // Whoever dials a browser is a browser too (a keeper only
            // ever accepts), and every browser runs the transport:
            // treat inbound conns as direct-capable. The odd
            // non-WebRTC peer costs one failed JSEP offer, same as
            // always.
            return Ok(Some(self.make_conn(ConnState::Live(conn), remote, true)));
        }
    }

    fn make_conn(
        &self,
        state: ConnState,
        remote: iroh::EndpointId,
        #[cfg_attr(
            not(all(target_family = "wasm", target_os = "unknown")),
            allow(unused_variables)
        )]
        direct: bool,
    ) -> Conn {
        Conn {
            state: std::sync::Mutex::new(state),
            remote_hint: remote,
            #[cfg(all(target_family = "wasm", target_os = "unknown"))]
            ep: self.inner.clone(),
            #[cfg(all(target_family = "wasm", target_os = "unknown"))]
            rtc: self.rtc.clone(),
            #[cfg(all(target_family = "wasm", target_os = "unknown"))]
            direct,
        }
    }

    /// If `accepting` is a JSEP-signaling conn, hand it to the WebRTC
    /// answerer task and return `None`; otherwise hand it back so the
    /// caller completes the handshake for `lit/page-sync/1`.
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    async fn answer_jsep(
        &self,
        mut accepting: iroh::endpoint::Accepting,
    ) -> Option<iroh::endpoint::Accepting> {
        match accepting.alpn().await {
            Ok(alpn) if alpn == webrtc::JSEP_ALPN => {
                web_sys::console::log_1(&"[rtc] jsep conn inbound".into());
                let rtc = self.rtc.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let Ok(conn) = accepting.await else { return };
                    let remote = conn.remote_id();
                    // The repair offer redials on the paths this conn is
                    // already routed over — no discovery lookup.
                    let mut repair_addr = iroh::EndpointAddr::new(remote);
                    for p in conn.paths().iter() {
                        repair_addr.addrs.insert(p.remote_addr().clone());
                    }
                    if let Ok((send, recv)) = conn.accept_bi().await {
                        let _ = webrtc::jsep_answer(
                            rtc,
                            remote.as_bytes(),
                            send,
                            recv,
                            repair_addr,
                        )
                        .await;
                    }
                });
                None
            }
            _ => Some(accepting),
        }
    }

    /// Gracefully close the endpoint (and all its connections).
    #[wasm_bindgen]
    pub async fn close(&self) {
        self.inner.close().await;
    }
}

/// Verify `sig` on `data` under the endpoint id `pk` (as
/// [`Endpoint::id`] prints it). Checks an [`Endpoint::sign`] output
/// without holding the signer's key. `false` on any malformed input.
#[wasm_bindgen(js_name = verifySig)]
pub fn verify_sig(pk: &str, data: &[u8], sig: &[u8]) -> bool {
    let Ok(id) = pk.parse::<EndpointId>() else {
        return false;
    };
    let Ok(sig) = Signature::try_from(sig) else {
        return false;
    };
    id.verify(data, &sig).is_ok()
}

/// What the conn is doing underneath. Both states clone cheaply.
///
/// `Early` is an outgoing 0-RTT conn: streams and datagrams already
/// work, but the handshake is still in flight and anything sent on it
/// is replayable early data — only the idempotent `hi` may go out
/// before [`Conn::settled`] resolves. `settled` promotes it to `Live`
/// and reports whether the peer accepted the early data; on rejection
/// every stream opened so far is dead and must be reopened.
#[derive(Clone)]
enum ConnState {
    Early(iroh::endpoint::OutgoingZeroRttConnection),
    Live(iroh::endpoint::Connection),
}

impl ConnState {
    fn open_bi(&self) -> iroh::endpoint::OpenBi<'_> {
        match self {
            Self::Early(c) => c.open_bi(),
            Self::Live(c) => c.open_bi(),
        }
    }

    fn accept_bi(&self) -> iroh::endpoint::AcceptBi<'_> {
        match self {
            Self::Early(c) => c.accept_bi(),
            Self::Live(c) => c.accept_bi(),
        }
    }

    fn read_datagram(&self) -> iroh::endpoint::ReadDatagram<'_> {
        match self {
            Self::Early(c) => c.read_datagram(),
            Self::Live(c) => c.read_datagram(),
        }
    }

    fn send_datagram(
        &self,
        data: bytes::Bytes,
    ) -> Result<(), iroh::endpoint::SendDatagramError> {
        match self {
            Self::Early(c) => c.send_datagram(data),
            Self::Live(c) => c.send_datagram(data),
        }
    }

    async fn closed(&self) -> iroh::endpoint::ConnectionError {
        match self {
            Self::Early(c) => c.closed().await,
            Self::Live(c) => c.closed().await,
        }
    }

    fn close(&self, error_code: iroh::endpoint::VarInt, reason: &[u8]) {
        match self {
            Self::Early(c) => c.close(error_code, reason),
            Self::Live(c) => c.close(error_code, reason),
        }
    }

    /// The peer's cert id. On an early conn the certificate may not
    /// have landed yet; the dialed id stands in (it is what the cert
    /// will prove anyway).
    fn remote_id(&self, hint: iroh::EndpointId) -> iroh::EndpointId {
        match self {
            Self::Early(c) => c.remote_id().unwrap_or(hint),
            Self::Live(c) => c.remote_id(),
        }
    }
}

/// One QUIC connection to a peer endpoint.
#[wasm_bindgen]
pub struct Conn {
    state: std::sync::Mutex<ConnState>,
    /// Dialed endpoint id, the stand-in `remoteId` while a 0-RTT conn
    /// is still waiting on the peer's certificate.
    remote_hint: iroh::EndpointId,
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    ep: iroh::Endpoint,
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    rtc: Arc<webrtc::Tunnel>,
    /// The remote advertised our WebRTC transport (its dialed addr
    /// carried the `irohwebr` custom addr), or it dialed us, inbound
    /// conns come from browsers, which all run it. Gates the wire's
    /// `refreshDirect` so only direct-capable links get re-offers.
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    direct: bool,
}

impl Conn {
    fn conn(&self) -> ConnState {
        self.state.lock().unwrap().clone()
    }
}

#[wasm_bindgen]
impl Conn {
    /// Remote peer's endpoint id, hex.
    #[wasm_bindgen(js_name = remoteId)]
    pub fn remote_id(&self) -> String {
        self.conn().remote_id(self.remote_hint).to_string()
    }

    /// Resolves once the handshake completes: `true` if this conn's
    /// early data was accepted (or none was sent — a first dial always
    /// resolves `true`), `false` when the peer rejected it. On `false`
    /// every stream opened before now is dead: reopen the stream and
    /// resend whatever it carried. Rejects with the handshake error.
    /// After it resolves, all conn operations run on the live conn.
    #[wasm_bindgen]
    pub async fn settled(&self) -> Result<bool, JsError> {
        let ConnState::Early(zconn) = self.conn() else {
            return Ok(true);
        };
        let (conn, accepted) = match zconn.handshake_completed().await.map_err(js_err)? {
            iroh::endpoint::ZeroRttStatus::Accepted(conn) => (conn, true),
            iroh::endpoint::ZeroRttStatus::Rejected(conn) => (conn, false),
        };
        *self.state.lock().unwrap() = ConnState::Live(conn);
        Ok(accepted)
    }

    /// Path diagnostic: the selected path's transport plus all open
    /// paths, e.g. `"selected=custom:irohwebr_… open=[relay:…]"`.
    /// Proves whether a conn rides the relay or a direct (WebRTC/IP) path.
    #[wasm_bindgen(js_name = pathInfo)]
    pub fn path_info(&self) -> String {
        let ConnState::Live(conn) = self.conn() else {
            return "selected=handshaking open=[]".to_string();
        };
        let paths = conn.paths();
        let kind = |p: iroh::endpoint::Path| match p.remote_addr() {
            iroh::TransportAddr::Ip(a) => format!("ip:{a}"),
            iroh::TransportAddr::Relay(u) => format!("relay:{u}"),
            iroh::TransportAddr::Custom(c) => format!("custom:{c}"),
            _ => "?".to_string(),
        };
        let open: Vec<String> = paths.iter().map(kind).collect();
        let selected = paths
            .iter()
            .find(|p| p.is_selected())
            .map(kind)
            .unwrap_or_else(|| "none".into());
        format!("selected={selected} open=[{}]", open.join(","))
    }

    /// Whether the remote advertised our WebRTC transport (its dialed
    /// addr carried the `irohwebr` custom addr). The wire gates
    /// `refreshDirect` on this: a peer that never advertised, a keeper
    /// not run with `--webrtc`, a bare-id dial, only ever wastes a
    /// relayed JSEP handshake per offer. Inbound conns report `true`
    /// (browsers all run the transport).
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    #[wasm_bindgen(js_name = directAdvertised)]
    pub fn direct_advertised(&self) -> bool {
        self.direct
    }

    /// Coarse ICE measurement for this conn's direct WebRTC path:
    /// candidate types, path class and RTT, with IP addresses removed.
    /// Empty while the measurement is pending or when there is no channel.
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    #[wasm_bindgen(js_name = directStats)]
    pub fn direct_stats(&self) -> String {
        let remote = self.conn().remote_id(self.remote_hint);
        self.rtc.direct_stats(remote.as_bytes())
    }

    /// Test hook: drop this conn's data channel as a dead ICE pair
    /// would, without touching the QUIC conn. iroh's path selection
    /// falls straight back to the relay path; a `refreshDirect` can
    /// then rebuild the direct path from scratch.
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    #[wasm_bindgen(js_name = dropDirect)]
    pub fn drop_direct(&self) {
        let remote = self.conn().remote_id(self.remote_hint);
        self.rtc
            .evict_channel(remote.as_bytes(), None, "dropDirect");
    }

    /// Re-run JSEP against this conn's remote: a fresh `RTCPeerConnection`
    /// gathers the *current* candidate set, so a peer we've just come to
    /// share a LAN with can be reached directly. The renegotiated channel
    /// replaces the old one (or appears where none was); once packets
    /// flow, iroh opens the custom path on this conn mid-flight and path
    /// selection migrates to it, no reconnect. No-op outside browsers.
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    #[wasm_bindgen(js_name = refreshDirect)]
    pub async fn refresh_direct(&self) {
        let ConnState::Live(conn) = self.conn() else {
            // Still handshaking: no open paths to probe anyway.
            return;
        };
        let remote = conn.remote_id();
        if self.rtc.has_channel(remote.as_bytes()) {
            // A channel is already attached, a fresh PeerConnection
            // would only churn the map slot. What the conn might still
            // lack is the path itself (dropped, or never probed), so
            // re-offer the custom addr and let iroh open it.
            let mut addrs = std::collections::BTreeSet::new();
            addrs.insert(iroh::TransportAddr::Custom(webrtc::custom_addr(
                remote.as_bytes(),
            )));
            self.ep.add_remote_addrs(remote, addrs).await;
            webrtc::dbg(&format!("refreshDirect {remote}: channel up, re-probing"));
            return;
        }
        let mut addr = iroh::EndpointAddr::new(remote);
        let mut any = false;
        for p in conn.paths().iter() {
            addr.addrs.insert(p.remote_addr().clone());
            any = true;
        }
        if !any {
            webrtc::dbg(&format!("refreshDirect {remote}: no open paths"));
            return;
        }
        // A peer whose channels keep dying young holds on the relay for a
        // while (`ladder.rs`); a refresh must not restart the flap cycle.
        if !self.rtc.may_offer(remote.as_bytes()) {
            webrtc::dbg(&format!("refreshDirect {remote}: held on the relay"));
            return;
        }
        // The JSEP signaling conn dials these addrs, the known paths
        // (relay, or the existing channel) always have a route. The
        // custom addr is added so the signaling conn itself can ride
        // the channel.
        addr.addrs
            .insert(iroh::TransportAddr::Custom(webrtc::custom_addr(
                remote.as_bytes(),
            )));
        webrtc::offer_to(self.ep.clone(), self.rtc.clone(), addr, true).await;
    }

    /// Open a reliable bidirectional stream to the peer.
    #[wasm_bindgen(js_name = openStream)]
    pub async fn open_stream(&self) -> Result<Stream, JsError> {
        let (send, recv) = self.conn().open_bi().await.map_err(js_err)?;
        Ok(Stream {
            send: std::sync::Mutex::new(send),
            recv: std::sync::Mutex::new(recv),
        })
    }

    /// Accept the next stream the peer opens. Await in a loop.
    #[wasm_bindgen(js_name = acceptStream)]
    pub async fn accept_stream(&self) -> Result<Stream, JsError> {
        let (send, recv) = self.conn().accept_bi().await.map_err(js_err)?;
        Ok(Stream {
            send: std::sync::Mutex::new(send),
            recv: std::sync::Mutex::new(recv),
        })
    }

    /// Unreliable unordered datagram. Silent drop under congestion;
    /// keep payloads under ~1200 bytes.
    #[wasm_bindgen(js_name = sendDatagram)]
    pub fn send_datagram(&self, data: &[u8]) -> Result<(), JsError> {
        self.conn()
            .send_datagram(data.to_vec().into())
            .map_err(js_err)
    }

    /// Next datagram from the peer.
    #[wasm_bindgen(js_name = recvDatagram)]
    pub async fn recv_datagram(&self) -> Result<js_sys::Uint8Array, JsError> {
        let bytes = self.conn().read_datagram().await.map_err(js_err)?;
        Ok(js_sys::Uint8Array::from(bytes.as_ref()))
    }

    /// Resolves (err) when the connection closes.
    #[wasm_bindgen]
    pub async fn closed(&self) -> Result<(), JsError> {
        let reason = self.conn().closed().await;
        Err(js_err(reason))
    }

    #[wasm_bindgen]
    pub fn close(&self) {
        self.conn().close(0u32.into(), b"lit-bye");
    }
}

/// One reliable bidirectional stream, carrying length-prefixed frames.
/// Sending on a shared &self is safe. Serialization is mutexed.
#[wasm_bindgen]
pub struct Stream {
    send: std::sync::Mutex<iroh::endpoint::SendStream>,
    recv: std::sync::Mutex<iroh::endpoint::RecvStream>,
}

#[wasm_bindgen]
impl Stream {
    /// Send one frame: u32 BE length + payload.
    #[wasm_bindgen]
    pub async fn send(&self, data: &[u8]) -> Result<(), JsError> {
        let len = u32::try_from(data.len()).map_err(js_err)?;
        if len > MAX_FRAME {
            return Err(js_err(format_args!("frame too large: {len}")));
        }
        let mut send = self.send.lock().unwrap();
        send.write_all(&len.to_be_bytes()).await.map_err(js_err)?;
        send.write_all(data).await.map_err(js_err)
    }

    /// Receive the next frame, or `null` when the peer finished the stream.
    #[wasm_bindgen]
    pub async fn recv(&self) -> Result<Option<js_sys::Uint8Array>, JsError> {
        let mut recv = self.recv.lock().unwrap();
        let mut hdr = [0u8; 4];
        match read_exact_opt(&mut recv, &mut hdr).await? {
            false => return Ok(None),
            true => {}
        }
        let len = u32::from_be_bytes(hdr);
        if len > MAX_FRAME {
            return Err(js_err(format_args!("frame too large: {len}")));
        }
        let mut buf = vec![0u8; len as usize];
        read_exact(&mut recv, &mut buf).await?;
        Ok(Some(js_sys::Uint8Array::from(buf.as_slice())))
    }

    /// Signal EOF on the send half, the peer's `recv()` resolves `null`.
    #[wasm_bindgen]
    pub async fn finish(&self) -> Result<(), JsError> {
        let mut send = self.send.lock().unwrap();
        send.finish().map_err(js_err)?;
        send.stopped().await.map_err(js_err)?;
        Ok(())
    }
}

/// Read until `buf` is full; `Ok(false)` if the stream ended at a boundary.
async fn read_exact_opt(
    recv: &mut iroh::endpoint::RecvStream,
    buf: &mut [u8],
) -> Result<bool, JsError> {
    let mut n = 0;
    while n < buf.len() {
        match recv.read(&mut buf[n..]).await.map_err(js_err)? {
            None | Some(0) if n == 0 => return Ok(false),
            None | Some(0) => return Err(js_err("stream truncated mid-frame")),
            Some(m) => n += m,
        }
    }
    Ok(true)
}

async fn read_exact(recv: &mut iroh::endpoint::RecvStream, buf: &mut [u8]) -> Result<(), JsError> {
    match read_exact_opt(recv, buf).await? {
        true => Ok(()),
        false => Err(js_err("stream ended mid-frame")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_sig_roundtrips_endpoint_sigs() {
        let key = SecretKey::generate();
        let pk = key.public().to_string();
        let sig = key.sign(b"lit/name/1\0square\0abc123");
        assert!(verify_sig(
            &pk,
            b"lit/name/1\0square\0abc123",
            &sig.to_bytes()
        ));
        // Wrong message, wrong key, malformed inputs, all refuse.
        assert!(!verify_sig(
            &pk,
            b"lit/name/1\0other\0abc123",
            &sig.to_bytes()
        ));
        let other = SecretKey::generate();
        assert!(!verify_sig(
            &other.public().to_string(),
            b"lit/name/1\0square\0abc123",
            &sig.to_bytes()
        ));
        assert!(!verify_sig("not-a-key", b"x", &sig.to_bytes()));
        assert!(!verify_sig(&pk, b"x", &sig.to_bytes()[..10]));
    }
}
