//! WebRTC data channels as an iroh custom transport. The only way two
//! browsers (which can't open UDP sockets) can take traffic off the
//! relay: JSEP offer/answer rides a second QUIC connection on
//! [`JSEP_ALPN`], then the SCTP data channel carries QUIC datagrams
//! directly. Mirrors the native `iroh-webrtc-transport` crate's shape
//! (same transport id, same signaling ALPN, a str0m peer can interop).
//!
//! A peer's [`CustomAddr`] data *is* its endpoint id. Self-certifying,
//! so after any connection both sides derive the remote's custom addr
//! from `remote_id()` alone; no address exchange needed in-band.

use std::collections::{HashMap, HashSet};
use std::io;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use futures_channel::oneshot;
use futures_util::FutureExt;
use iroh::endpoint::transports::{
    CustomEndpoint, CustomSender, CustomTransport, RecvInfo, Transmit,
};
use iroh_base::CustomAddr;
use n0_watcher::Watchable;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::ladder::{IceDrop, Ladder, Next};

/// Shared ALPN for JSEP signaling connections (matches the native crate).
pub(crate) const JSEP_ALPN: &[u8] = b"iroh-webrtc-transport/signal/0";
/// Custom transport id registered with iroh (matches the native crate).
pub(crate) const WEBRTC_TRANSPORT_ID: u64 = u64::from_le_bytes(*b"irohwebr");
const DC_LABEL: &str = "iroh";
/// ICE gather + channel-open guard. Host-candidate gathering is instant
/// on a LAN; the timeout only bites when no direct path exists at all.
const NEGOTIATE_TIMEOUT_MS: i32 = 10_000;
/// How long to let host candidates bake into the offer/answer SDP
/// before sending it. Everything gathering produces afterwards rides
/// the signaling stream as `{"type":"candidate"}` trickle lines, so
/// this window only seeds the SDP for receivers that never read the
/// trickle (older native peers). It is *not* the connect latency any
/// more: the first viable candidate pair opens the channel.
const INITIAL_GATHER_MS: i32 = 300;
/// Repair delay once ICE reports `failed`: near-immediate, the channel
/// is already evicted and iroh has moved traffic to the relay.
const FAILED_REPAIR_MS: i32 = 400;
/// Grace before repairing a `disconnected` ICE. `disconnected` often
/// recovers on its own; five seconds matches like-webrtc's restart
/// window — long enough for a flap to heal, short enough that a dead
/// path doesn't linger.
const DISCONNECTED_REPAIR_MS: i32 = 5_000;
/// Extra delay before the JSEP *answerer* side repairs. After a mutual
/// flap the original offerer wins the race and the answerer's timer
/// finds the channel restored; if the offerer can't repair (it closed
/// the channel deliberately, or its offer can't get through), the
/// answerer's slower timer still catches it. Without the role split
/// both sides would offer at once and the attach gen-guard would churn
/// two half-dead channels.
const ANSWERER_REPAIR_EXTRA_MS: i32 = 4_000;
/// Bytes a data channel may hold queued before `poll_send` drops the
/// next datagram. The channel carries QUIC packets unreliably, so a
/// drop is just loss. QUIC's congestion control backs off. Queueing
/// without a bound held seconds of packets in SCTP under a bulk
/// transfer (bufferbloat): every stream behind them stalled.
const MAX_BUFFERED: u32 = 256 * 1024;

/// The custom address this transport answers to: our endpoint id under
/// the WebRTC transport id.
pub(crate) fn custom_addr(id_bytes: &[u8]) -> CustomAddr {
    CustomAddr::from_parts(WEBRTC_TRANSPORT_ID, id_bytes)
}

/// One inbound datagram from a data channel, tagged with the peer's
/// [`CustomAddr`] so iroh learns the source path.
struct InboundPacket {
    src: CustomAddr,
    payload: Vec<u8>,
}

/// Shared state between the transport, its endpoint, and senders,
/// one tunnel per iroh endpoint, one channel per remote peer.
pub(crate) struct Tunnel {
    local: CustomAddr,
    /// STUN urls for every PeerConnection, an iroh relay serves STUN
    /// on :3478, so the room's own relay doubles as the ICE helper.
    /// Without any servers the browsers exchange only mDNS-obfuscated
    /// host candidates, and ICE fails across any pair that can't
    /// resolve each other's `*.local` names.
    ice_servers: Vec<String>,
    /// Open data channels keyed by the remote's custom-addr data.
    channels: Mutex<HashMap<Vec<u8>, Channel>>,
    /// Peers a JSEP offer is currently in flight for, `connect()`
    /// fires per attempt (join retries), so concurrent or redundant
    /// offers would attach duplicate channels over each other.
    pending: Mutex<HashSet<Vec<u8>>>,
    /// Attach generation, a replaced channel's `onclose` must not
    /// evict the channel that took its map slot.
    gen: std::sync::atomic::AtomicU64,
    /// Repair requests from ICE-state handlers, pumped by
    /// [`Tunnel::spawn_repair_pump`] into `offer_to(.., force)` re-offers.
    repair_tx: futures_channel::mpsc::UnboundedSender<RepairReq>,
    repair_rx: Mutex<Option<futures_channel::mpsc::UnboundedReceiver<RepairReq>>>,
    /// Selected ICE candidate-pair summaries, keyed like `channels`.
    /// Values are small JSON objects with candidate types and a coarse
    /// path kind — never the IP addresses themselves.
    direct_stats: Mutex<HashMap<Vec<u8>, String>>,
    /// Peers whose channel we closed deliberately. A `closed` ICE state
    /// is self-initiated, so it arms no repair — but a timer armed by an
    /// earlier `disconnected` could still fire after the close; the hold
    /// stops it re-offering a channel the owner just dropped. A fresh
    /// attach (own re-offer, or the peer's repair offer) clears it.
    repair_hold: Mutex<HashSet<Vec<u8>>>,
    /// Each peer's repair ladder (`ladder.rs`): flap counting, repair
    /// backoff, and the relay hold that stops a ~10 s flap cycle.
    // r[impl net.webrtc.repair-ladder]
    ladders: Mutex<HashMap<Vec<u8>, Ladder>>,
    in_tx: futures_channel::mpsc::UnboundedSender<InboundPacket>,
    in_rx: Mutex<futures_channel::mpsc::UnboundedReceiver<InboundPacket>>,
}

/// One repair request: re-offer to this peer on this addr. The addr is
/// the one the attach was negotiated under (the conn's live paths), so
/// the re-offer's JSEP dial doesn't pay a discovery lookup.
struct RepairReq {
    key: Vec<u8>,
    addr: iroh::EndpointAddr,
}

/// Which side of the JSEP exchange attached this channel. The repair
/// delays are role-split (see `ANSWERER_REPAIR_EXTRA_MS`) so a mutual
/// flap produces one re-offer, not glare.
#[derive(Clone, Copy)]
pub(crate) enum AttachRole {
    Offerer,
    Answerer,
}

impl AttachRole {
    fn repair_offset(self) -> i32 {
        match self {
            AttachRole::Offerer => 0,
            AttachRole::Answerer => ANSWERER_REPAIR_EXTRA_MS,
        }
    }
}

/// Is this pc's ICE in a state worth repairing over?
fn channel_unusable(pc: &web_sys::RtcPeerConnection) -> bool {
    matches!(
        pc.ice_connection_state(),
        web_sys::RtcIceConnectionState::Disconnected | web_sys::RtcIceConnectionState::Failed
    ) || matches!(
        pc.connection_state(),
        web_sys::RtcPeerConnectionState::Disconnected | web_sys::RtcPeerConnectionState::Failed
    )
}

fn repair_jitter() -> i32 {
    (js_sys::Math::random() * 300.0) as i32
}

impl std::fmt::Debug for Tunnel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tunnel")
            .field("local", &self.local)
            .field("channels", &self.channels.lock().map(|c| c.len()))
            .finish()
    }
}

/// A live channel: the data channel, its owning peer connection (held
/// so GC can't close the channel under the transport), this attach's
/// generation, and the closures keeping callbacks alive.
struct Channel {
    dc: web_sys::RtcDataChannel,
    _pc: web_sys::RtcPeerConnection,
    gen: u64,
    _onmsg: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _onclose: Closure<dyn FnMut()>,
    _onstate: Closure<dyn FnMut()>,
}

// The wasm endpoint actor is single-threaded; these JS handles never
// cross a thread, so the marker is honest here.
unsafe impl Send for Channel {}
unsafe impl Sync for Channel {}

impl Channel {
    /// Take every handler off the channel and its peer connection, then
    /// close both. A data channel still delivers messages it queued
    /// before `close()`, so a handler left in place runs after this
    /// `Channel` (and the closure it holds) is dropped, and wasm-bindgen
    /// throws "closure invoked recursively or after being dropped".
    // r[impl net.rtc.detach-before-drop]
    fn detach(&self) {
        self.dc.set_onmessage(None);
        self.dc.set_onclose(None);
        self._pc.set_oniceconnectionstatechange(None);
        self._pc.set_onconnectionstatechange(None);
        self.dc.close();
        self._pc.close();
    }
}

impl Tunnel {
    fn new(local: CustomAddr, ice_servers: Vec<String>) -> Arc<Self> {
        let (in_tx, in_rx) = futures_channel::mpsc::unbounded();
        let (repair_tx, repair_rx) = futures_channel::mpsc::unbounded();
        Arc::new(Self {
            local,
            ice_servers,
            channels: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashSet::new()),
            gen: std::sync::atomic::AtomicU64::new(0),
            repair_tx,
            repair_rx: Mutex::new(Some(repair_rx)),
            repair_hold: Mutex::new(HashSet::new()),
            ladders: Mutex::new(HashMap::new()),
            direct_stats: Mutex::new(HashMap::new()),
            in_tx,
            in_rx: Mutex::new(in_rx),
        })
    }

    /// Pump repair requests into `offer_to(.., force)` re-offers, one at
    /// a time so repairs can't race each other. Called once by the
    /// endpoint after bind, the tunnel exists before the `iroh::Endpoint`
    /// it needs for the JSEP dial. Runs on the same plumbing as
    /// `Conn::refreshDirect` — same claim, same generation guard.
    pub(crate) fn spawn_repair_pump(self: &Arc<Self>, ep: iroh::Endpoint) {
        let Some(mut rx) = self.repair_rx.lock().expect("repair_rx").take() else {
            return;
        };
        let tunnel = Arc::clone(self);
        wasm_bindgen_futures::spawn_local(async move {
            use futures_util::StreamExt;
            while let Some(req) = rx.next().await {
                // A hold armed after this request queued wins.
                if !tunnel.may_offer(&req.key) {
                    continue;
                }
                // Between arm and pump a repair may already have landed,
                // or the channel recovered: re-check before spending an
                // offer.
                let bad = {
                    let channels = tunnel.channels.lock().expect("channels");
                    match channels.get(&req.key) {
                        None => true,
                        Some(ch) => channel_unusable(&ch._pc),
                    }
                };
                if !bad {
                    continue;
                }
                dbg("repair: re-offering");
                offer_to(ep.clone(), tunnel.clone(), req.addr, true).await;
            }
        });
    }

    /// Arm a delayed re-offer for `key`. At fire time the request is
    /// dropped if the channel's slot is held by a newer attach, the pc
    /// recovered, or the close was deliberate (`repair_hold`).
    fn arm_repair(
        self: &Arc<Self>,
        key: Vec<u8>,
        gen: u64,
        delay_ms: i32,
        addr: iroh::EndpointAddr,
    ) {
        let tunnel = Arc::clone(self);
        wasm_bindgen_futures::spawn_local(async move {
            let _ = timeout(delay_ms).await;
            if tunnel
                .repair_hold
                .lock()
                .map(|h| h.contains(&key))
                .unwrap_or(true)
            {
                return;
            }
            let bad = {
                let channels = tunnel.channels.lock().expect("channels");
                match channels.get(&key) {
                    // Evicted already (a `failed` we evicted ourselves):
                    // nothing to recover, rebuild.
                    None => true,
                    // Same attach, still bad: re-offer replaces it.
                    Some(ch) => ch.gen == gen && channel_unusable(&ch._pc),
                }
            };
            if bad {
                let _ = tunnel.repair_tx.unbounded_send(RepairReq { key, addr });
            }
        });
    }

    /// Run `f` on `key`'s ladder, made on first use.
    fn with_ladder<T>(&self, key: &[u8], f: impl FnOnce(&mut Ladder) -> T) -> T {
        let mut ladders = self.ladders.lock().expect("ladders");
        f(ladders.entry(key.to_vec()).or_default())
    }

    /// May a re-offer or refresh dial JSEP to `key` now? False while the
    /// ladder holds the peer on the relay after repeated flaps.
    pub(crate) fn may_offer(&self, key: &[u8]) -> bool {
        let now = wall_ms();
        self.with_ladder(key, |l| l.may_offer(now))
    }

    /// Wire an open (or opening) data channel into the transport: inbound
    /// payloads queue for `poll_recv`, sends route through `poll_send`.
    /// `pc` is stored alongside so the peer connection outlives its
    /// signaling task, dropping it would close the channel. `role` and
    /// `repair_addr` feed the ICE-repair timers (a later re-offer dials
    /// the same addr, and the answerer's timer is delayed so a mutual
    /// flap doesn't glare).
    fn attach(
        self: &Arc<Self>,
        pc: web_sys::RtcPeerConnection,
        dc: web_sys::RtcDataChannel,
        remote: CustomAddr,
        role: AttachRole,
        repair_addr: iroh::EndpointAddr,
    ) {
        dc.set_binary_type(web_sys::RtcDataChannelType::Arraybuffer);
        let key = remote.data().to_vec();
        let gen = self.gen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let in_tx = self.in_tx.clone();
        let src = remote.clone();
        let onmsg = Closure::wrap(Box::new(move |ev: web_sys::MessageEvent| {
            let data = ev.data();
            let bytes = if let Ok(buf) = data.clone().dyn_into::<js_sys::ArrayBuffer>() {
                js_sys::Uint8Array::new(&buf).to_vec()
            } else if let Ok(arr) = data.dyn_into::<js_sys::Uint8Array>() {
                arr.to_vec()
            } else {
                return;
            };
            let _ = in_tx.unbounded_send(InboundPacket {
                src: src.clone(),
                payload: bytes,
            });
        }) as Box<dyn FnMut(_)>);
        dc.set_onmessage(Some(onmsg.as_ref().unchecked_ref()));

        // Evict this attach's channel (only if it still holds the map
        // slot, a renegotiated channel's events must not drop its
        // replacement) and say why.
        let evict = {
            let tunnel = Arc::clone(self);
            let gone = key.clone();
            move |why: &str| tunnel.evict_channel(&gone, Some(gen), why)
        };
        let on_close = evict.clone();
        let onclose = Closure::wrap(Box::new(move || on_close("closed")) as Box<dyn FnMut()>);
        dc.set_onclose(Some(onclose.as_ref().unchecked_ref()));
        // ICE state drives graduated repair (like-webrtc's restart
        // ladder):
        //  - `failed`/`closed`: evict at once. Left in place, the channel
        //    kept `is_valid_send_addr` true and swallowed every packet
        //    iroh sent down the dead path until SCTP gave up; gone, iroh
        //    falls back to the relay straight away. `failed` also arms a
        //    fast re-offer — the QUIC conn itself is untouched, traffic
        //    rides the relay while a fresh channel negotiates.
        //  - `closed` is always self-initiated (the remote sees
        //    `disconnected`→`failed`, never `closed`), so it arms no
        //    repair and holds back timers armed before the close.
        //  - `disconnected` may heal on its own: keep the channel, arm a
        //    grace-period timer. If ICE hasn't recovered by then, the
        //    re-offer replaces it.
        //  The repair delay comes from the peer's ladder (`ladder.rs`): a
        //  channel that keeps dying young backs off, and after
        //  `FLAP_LIMIT` such channels the peer holds on the relay.
        let pc_state = pc.clone();
        let repair = Arc::clone(self);
        let repair_key = key.clone();
        let onstate = Closure::wrap(Box::new(move || {
            use web_sys::{RtcIceConnectionState as Ice, RtcPeerConnectionState as Conn};
            let ice = pc_state.ice_connection_state();
            let conn = pc_state.connection_state();
            if matches!(ice, Ice::Failed | Ice::Closed)
                || matches!(conn, Conn::Failed | Conn::Closed)
            {
                evict(&format!("dropped: ice={ice:?} conn={conn:?}"));
            }
            let now = wall_ms();
            let (why, base) = if matches!(ice, Ice::Closed) || matches!(conn, Conn::Closed) {
                if let Ok(mut hold) = repair.repair_hold.lock() {
                    hold.insert(repair_key.clone());
                }
                (IceDrop::Closed, 0)
            } else if matches!(ice, Ice::Failed) || matches!(conn, Conn::Failed) {
                (IceDrop::Failed, FAILED_REPAIR_MS)
            } else if matches!(ice, Ice::Disconnected) || matches!(conn, Conn::Disconnected) {
                (IceDrop::Disconnected, DISCONNECTED_REPAIR_MS)
            } else {
                if matches!(ice, Ice::Connected | Ice::Completed) {
                    repair.with_ladder(&repair_key, |l| l.on_healthy(now));
                }
                return;
            };
            let base = u64::try_from(base).unwrap_or(0);
            match repair.with_ladder(&repair_key, |l| l.on_drop(now, why, base)) {
                Next::Repair { after_ms } => repair.arm_repair(
                    repair_key.clone(),
                    gen,
                    i32::try_from(after_ms).unwrap_or(i32::MAX)
                        + role.repair_offset()
                        + repair_jitter(),
                    repair_addr.clone(),
                ),
                Next::Hold { until_ms } => dbg(&format!(
                    "repair: channel flapped {}x, holding on the relay for {}ms",
                    crate::ladder::FLAP_LIMIT,
                    until_ms.saturating_sub(now)
                )),
                Next::Nothing => {}
            }
        }) as Box<dyn FnMut()>);
        pc.set_oniceconnectionstatechange(Some(onstate.as_ref().unchecked_ref()));
        pc.set_onconnectionstatechange(Some(onstate.as_ref().unchecked_ref()));

        // A fresh attach supersedes any deliberate-close hold and any
        // timers armed against an older attach's generation.
        if let Ok(mut hold) = self.repair_hold.lock() {
            hold.remove(&key);
        }
        let flaps = self.with_ladder(&key, |l| {
            l.on_attach(wall_ms());
            l.flaps()
        });
        if flaps > 0 {
            dbg(&format!("attach after {flaps} short-lived channel(s)"));
        }
        // Measure the selected ICE pair once SCTP is up. The summary is
        // coarse on purpose: candidate types and path class, never the
        // addresses. A re-attach replaces the previous measurement.
        {
            let tunnel = Arc::clone(self);
            let key = key.clone();
            let pc = pc.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let _ = timeout(700).await;
                if let Some(stats) = selected_pair_stats(&pc).await {
                    tunnel.set_direct_stats(&key, stats);
                }
            });
        }
        let old = self.channels.lock().expect("channels").insert(
            key,
            Channel {
                dc,
                _pc: pc,
                gen,
                _onmsg: onmsg,
                _onclose: onclose,
                _onstate: onstate,
            },
        );
        if let Some(old) = old {
            // A renegotiation replaced this peer's channel, kill the
            // stale PeerConnection explicitly or its ICE keeps running.
            old.detach();
            wasm_bindgen_futures::spawn_local(async move { drop(old) });
        }
    }

    /// Drop the channel to `key`: take it out of the map (when `gen` is
    /// given, only if that attach still owns the slot) and close it, so
    /// `is_valid_send_addr` goes false and iroh falls back to the
    /// conn's other paths. Logs the reason either way.
    pub(crate) fn evict_channel(self: &Arc<Self>, key: &[u8], gen: Option<u64>, why: &str) {
        let ch = {
            let mut channels = self.channels.lock().expect("channels");
            if let Some(gen) = gen {
                if channels.get(key).map(|c| c.gen) != Some(gen) {
                    return;
                }
            }
            channels.remove(key)
        };
        // Closed outside the lock: a close may fire more events.
        // The channel itself drops on a later task, this can run
        // inside one of its own callbacks, which must outlive the call.
        if let Some(ch) = ch {
            ch.detach();
            wasm_bindgen_futures::spawn_local(async move { drop(ch) });
        }
        if let Ok(mut m) = self.direct_stats.lock() {
            m.remove(key);
        }
        let short: String = key.iter().take(4).map(|b| format!("{b:02x}")).collect();
        dbg(&format!("channel to {short}… {why}"));
    }

    /// A live channel to this peer's custom-addr data?
    pub(crate) fn has_channel(&self, key: &[u8]) -> bool {
        self.channels
            .lock()
            .map(|c| c.contains_key(key))
            .unwrap_or(false)
    }

    /// The measured ICE pair for this peer's channel, JSON with no IP
    /// addresses. Empty until `getStats` has answered after attach.
    pub(crate) fn direct_stats(&self, key: &[u8]) -> String {
        self.direct_stats
            .lock()
            .ok()
            .and_then(|m| m.get(key).cloned())
            .unwrap_or_default()
    }

    fn set_direct_stats(&self, key: &[u8], stats: String) {
        if let Ok(mut m) = self.direct_stats.lock() {
            m.insert(key.to_vec(), stats);
        }
    }

    /// Claim a JSEP-offer slot for `remote`. `None` if a channel exists
    /// or another offer is already in flight (`force` skips the
    /// channel-exists check for a candidate-set refresh). The returned
    /// guard frees the slot on drop.
    fn claim_offer(self: &Arc<Self>, remote: &CustomAddr, force: bool) -> Option<OfferClaim> {
        let key = remote.data().to_vec();
        {
            let pending = self.pending.lock().expect("pending");
            if pending.contains(&key)
                || (!force && self.channels.lock().expect("channels").contains_key(&key))
            {
                return None;
            }
        }
        self.pending.lock().expect("pending").insert(key.clone());
        Some(OfferClaim {
            tunnel: Arc::clone(self),
            key,
        })
    }
}

/// Frees a JSEP-offer slot on drop.
struct OfferClaim {
    tunnel: Arc<Tunnel>,
    key: Vec<u8>,
}

impl Drop for OfferClaim {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.tunnel.pending.lock() {
            pending.remove(&self.key);
        }
    }
}

/// `CustomTransport` factory, `bind()` is called once per endpoint.
#[derive(Debug, Clone)]
pub(crate) struct RtcTransport {
    tunnel: Arc<Tunnel>,
}

impl RtcTransport {
    /// `id_bytes` is the endpoint's public key, the custom-addr data.
    pub(crate) fn new(id_bytes: &[u8], ice_servers: Vec<String>) -> (Self, Arc<Tunnel>) {
        let tunnel = Tunnel::new(custom_addr(id_bytes), ice_servers);
        (
            Self {
                tunnel: tunnel.clone(),
            },
            tunnel,
        )
    }
}

impl CustomTransport for RtcTransport {
    fn bind(&self) -> io::Result<Box<dyn CustomEndpoint>> {
        let watchable = Watchable::new(vec![self.tunnel.local.clone()]);
        Ok(Box::new(RtcEndpoint {
            tunnel: self.tunnel.clone(),
            watchable,
        }))
    }
}

#[derive(Debug)]
struct RtcEndpoint {
    tunnel: Arc<Tunnel>,
    watchable: Watchable<Vec<CustomAddr>>,
}

impl CustomEndpoint for RtcEndpoint {
    fn watch_local_addrs(&self) -> n0_watcher::Direct<Vec<CustomAddr>> {
        self.watchable.watch()
    }

    fn create_sender(&self) -> Arc<dyn CustomSender> {
        Arc::new(RtcSender {
            tunnel: self.tunnel.clone(),
        })
    }

    fn poll_recv(
        &mut self,
        cx: &mut Context,
        bufs: &mut [io::IoSliceMut<'_>],
        metas: &mut [noq_udp::RecvMeta],
        recv_infos: &mut [RecvInfo],
    ) -> Poll<io::Result<usize>> {
        let n = bufs.len();
        debug_assert_eq!(n, metas.len());
        debug_assert_eq!(n, recv_infos.len());
        if n == 0 {
            return Poll::Ready(Ok(0));
        }
        let mut rx = self
            .tunnel
            .in_rx
            .lock()
            .map_err(|_| io::Error::other("poisoned inbound lock"))?;
        match futures_util::ready!(futures_util::Stream::poll_next(
            std::pin::Pin::new(&mut *rx),
            cx
        )) {
            Some(packet) => {
                if bufs[0].len() < packet.payload.len() {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "webrtc inbound datagram larger than recv buffer",
                    )));
                }
                bufs[0][..packet.payload.len()].copy_from_slice(&packet.payload);
                metas[0].len = packet.payload.len();
                metas[0].stride = packet.payload.len();
                recv_infos[0] = RecvInfo::new(packet.src, Some(self.tunnel.local.clone()));
                Poll::Ready(Ok(1))
            }
            None => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "webrtc inbound queue closed",
            ))),
        }
    }

    fn max_transmit_segments(&self) -> NonZeroUsize {
        NonZeroUsize::MIN
    }
}

#[derive(Debug)]
struct RtcSender {
    tunnel: Arc<Tunnel>,
}

impl CustomSender for RtcSender {
    fn is_valid_send_addr(&self, addr: &CustomAddr) -> bool {
        addr.id() == WEBRTC_TRANSPORT_ID
            && self
                .tunnel
                .channels
                .lock()
                .map(|c| c.contains_key(addr.data()))
                .unwrap_or(false)
    }

    fn poll_send(
        &self,
        _cx: &mut Context,
        dst: &CustomAddr,
        _src: Option<&CustomAddr>,
        transmit: &Transmit<'_>,
    ) -> Poll<io::Result<()>> {
        let channels = self
            .tunnel
            .channels
            .lock()
            .map_err(|_| io::Error::other("poisoned channels lock"))?;
        let Some(ch) = channels.get(dst.data()) else {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "no data channel to that peer",
            )));
        };
        if ch.dc.ready_state() != web_sys::RtcDataChannelState::Open {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "data channel not open",
            )));
        }
        // Backpressure: past `MAX_BUFFERED` queued, drop this datagram
        // (loss to QUIC) rather than deepen the SCTP queue.
        if ch.dc.buffered_amount() > MAX_BUFFERED {
            return Poll::Ready(Ok(()));
        }
        // One SCTP message per QUIC segment, message boundary is the
        // datagram boundary (max_transmit_segments is 1 so contents is
        // normally a single packet).
        let seg = transmit
            .segment_size
            .unwrap_or(transmit.contents.len())
            .max(1);
        for chunk in transmit.contents.chunks(seg) {
            if ch.dc.send_with_u8_array(chunk).is_err() {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "data channel send failed",
                )));
            }
        }
        Poll::Ready(Ok(()))
    }
}

// ------------------------------------------------------------------
// JSEP signaling. Newline-JSON over an iroh QUIC stream (JSEP_ALPN).
// Non-trickle: the SDP we send is post-gathering, so ICE candidates are
// already embedded. One envelope each way.
// ------------------------------------------------------------------

async fn send_line(send: &mut iroh::endpoint::SendStream, line: &str) -> Result<(), JsValue> {
    use tokio::io::AsyncWriteExt;
    send.write_all(line.as_bytes())
        .await
        .map_err(|e| JsValue::from_str(&format!("signaling write: {e}")))?;
    send.write_all(b"\n")
        .await
        .map_err(|e| JsValue::from_str(&format!("signaling write: {e}")))?;
    send.flush()
        .await
        .map_err(|e| JsValue::from_str(&format!("signaling flush: {e}")))?;
    Ok(())
}

async fn recv_line(recv: &mut iroh::endpoint::RecvStream) -> Result<String, JsValue> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let n = recv
            .read(&mut byte)
            .await
            .map_err(|e| JsValue::from_str(&format!("signaling read: {e:?}")))?
            .ok_or_else(|| JsValue::from_str("signaling stream closed"))?;
        if n == 0 {
            continue;
        }
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
    }
    String::from_utf8(line).map_err(|e| JsValue::from_str(&format!("signaling utf8: {e}")))
}

/// A oneshot that resolves when `set_*` fires, or rejects on timeout.
fn event_oneshot() -> (oneshot::Sender<()>, oneshot::Receiver<()>) {
    oneshot::channel()
}

/// Resolve after `ms`. A plain `setTimeout` wrapped in a JsFuture.
fn timeout(ms: i32) -> JsFuture {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let win = web_sys::window().expect("window");
        win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .expect("setTimeout");
    });
    JsFuture::from(promise)
}

/// Pump the send half of a JSEP stream from a queue, one line at a
/// time. SDP and every trickled `icecandidate` share the queue, so
/// order is preserved on the (reliable, ordered) QUIC stream — no
/// ACK/dedup machinery needed. Dies on the first write error, which
/// happens when the far end finished and dropped its half; unsent
/// candidates then are moot — the pair is already established or dead.
fn spawn_line_writer(
    mut send: iroh::endpoint::SendStream,
) -> futures_channel::mpsc::UnboundedSender<String> {
    use futures_util::StreamExt;
    let (tx, mut rx) = futures_channel::mpsc::unbounded::<String>();
    wasm_bindgen_futures::spawn_local(async move {
        while let Some(line) = rx.next().await {
            if send_line(&mut send, &line).await.is_err() {
                break;
            }
        }
    });
    tx
}

/// Pump the recv half of a JSEP stream into a queue of parsed lines.
/// Owning the half in one task keeps `recv_line` out of `select!`
/// branches — a mid-line read torn by a cancelled select arm would
/// desync the stream (the torn bytes are lost, the next read starts
/// mid-candidate). Ends with one `Err` (EOF/failure) then `None`.
fn spawn_line_reader(
    mut recv: iroh::endpoint::RecvStream,
) -> futures_channel::mpsc::UnboundedReceiver<Result<String, JsValue>> {
    let (tx, rx) = futures_channel::mpsc::unbounded();
    wasm_bindgen_futures::spawn_local(async move {
        loop {
            match recv_line(&mut recv).await {
                Ok(line) => {
                    if tx.unbounded_send(Ok(line)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.unbounded_send(Err(e));
                    break;
                }
            }
        }
    });
    rx
}

/// A `lines.next()` that pends forever once `dead` — `futures_util::select!`
/// takes no `if` guard, so a dead read branch is disabled by a future
/// that never resolves.
fn next_line(
    lines: &mut futures_channel::mpsc::UnboundedReceiver<Result<String, JsValue>>,
    dead: bool,
) -> futures_util::future::Either<
    futures_util::future::Pending<Option<Result<String, JsValue>>>,
    futures_util::stream::Next<
        '_,
        futures_channel::mpsc::UnboundedReceiver<Result<String, JsValue>>,
    >,
> {
    if dead {
        futures_util::future::Either::Left(futures_util::future::pending())
    } else {
        futures_util::future::Either::Right(futures_util::StreamExt::next(lines))
    }
}

/// `{"type":"candidate", …}` line for one gathered ICE candidate.
fn candidate_json(c: &web_sys::RtcIceCandidate) -> String {
    serde_json::json!({
        "type": "candidate",
        "candidate": c.candidate(),
        "sdpMid": c.sdp_mid(),
        "sdpMLineIndex": c.sdp_m_line_index(),
    })
    .to_string()
}

/// Queue trickled candidates onto the signaling writer. Installed
/// before `set_local_description` so no `icecandidate` event is missed,
/// but events can fire *before* the SDP line is queued — the SDP must
/// be first on the wire (native receivers bail on a candidate-first
/// stream), so early events buffer until [`Trickle::arm`] flushes them
/// behind it. A null candidate (gathering done) sends nothing — peers
/// stop reading the stream once the channel opens anyway.
struct Trickle {
    armed: std::rc::Rc<std::cell::Cell<bool>>,
    pending: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

fn install_trickle(
    pc: &web_sys::RtcPeerConnection,
    sig_tx: futures_channel::mpsc::UnboundedSender<String>,
) -> Trickle {
    let armed = std::rc::Rc::new(std::cell::Cell::new(false));
    let pending = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let tx = sig_tx;
    let armed2 = armed.clone();
    let pending2 = pending.clone();
    let oncand = Closure::wrap(Box::new(move |ev: web_sys::RtcPeerConnectionIceEvent| {
        let Some(c) = ev.candidate() else { return };
        let line = candidate_json(&c);
        if armed2.get() {
            let _ = tx.unbounded_send(line);
        } else {
            pending2.borrow_mut().push(line);
        }
    }) as Box<dyn FnMut(_)>);
    pc.set_onicecandidate(Some(oncand.as_ref().unchecked_ref()));
    // The pc outlives this task (it's stored in the tunnel's Channel);
    // leak the handler like the ICE-state logger does.
    oncand.forget();
    Trickle { armed, pending }
}

impl Trickle {
    /// SDP is on the wire: flush everything gathered so far behind it
    /// and switch live events to direct sends.
    fn arm(&self, sig_tx: &futures_channel::mpsc::UnboundedSender<String>) {
        self.armed.set(true);
        for line in self.pending.borrow_mut().drain(..) {
            let _ = sig_tx.unbounded_send(line);
        }
    }
}

/// Apply one trickled `{"type":"candidate"}` line. Errors are logged
/// not fatal: a candidate the browser can't parse (e.g. an mDNS name
/// it didn't mint) just doesn't pair.
async fn apply_candidate(pc: &web_sys::RtcPeerConnection, v: &serde_json::Value) {
    let Some(cand) = v.get("candidate").and_then(|c| c.as_str()) else {
        return;
    };
    if cand.is_empty() {
        return;
    }
    let init = web_sys::RtcIceCandidateInit::new(cand);
    if let Some(mid) = v.get("sdpMid").and_then(|m| m.as_str()) {
        init.set_sdp_mid(Some(mid));
    }
    if let Some(idx) = v.get("sdpMLineIndex").and_then(|m| m.as_u64()) {
        init.set_sdp_m_line_index(Some(idx as u16));
    }
    if let Err(e) =
        JsFuture::from(pc.add_ice_candidate_with_opt_rtc_ice_candidate_init(Some(&init))).await
    {
        dbg(&format!("addIceCandidate: {e:?}"));
    }
}

/// The `type` field of a signaling line (`"offer"`, `"answer"`,
/// `"candidate"`), or the parsed JSON for field access.
fn parse_line(line: &str) -> Result<serde_json::Value, JsValue> {
    serde_json::from_str(line.trim())
        .map_err(|e| JsValue::from_str(&format!("signaling json: {e}")))
}

/// Brief post-`setLocal` settle: send the SDP once the first candidate
/// has baked in, after `INITIAL_GATHER_MS` at the latest. Everything
/// after that trickles; peers that can't read trickle still get the
/// seeded host candidates in-band.
async fn initial_gather(pc: &web_sys::RtcPeerConnection) {
    for _ in 0..INITIAL_GATHER_MS / 25 {
        if pc.ice_gathering_state() == web_sys::RtcIceGatheringState::Complete {
            return;
        }
        if pc
            .local_description()
            .is_some_and(|d| d.sdp().contains("a=candidate:"))
        {
            return;
        }
        let _ = timeout(25).await;
    }
}

/// Wait until the data channel's `onopen` fires (or it already is open).
async fn channel_open(dc: &web_sys::RtcDataChannel) -> Result<(), JsValue> {
    if dc.ready_state() == web_sys::RtcDataChannelState::Open {
        return Ok(());
    }
    let (tx, rx) = event_oneshot();
    let tx = std::cell::RefCell::new(Some(tx));
    let open = Closure::wrap(Box::new(move || {
        if let Some(tx) = tx.borrow_mut().take() {
            let _ = tx.send(());
        }
    }) as Box<dyn FnMut()>);
    dc.set_onopen(Some(open.as_ref().unchecked_ref()));
    let result = futures_util::select! {
        _ = rx.fuse() => Ok(()),
        _ = timeout(NEGOTIATE_TIMEOUT_MS).fuse() => {
            Err(JsValue::from_str("data channel never opened"))
        }
    };
    dc.set_onopen(None);
    drop(open);
    result
}

/// The PeerConnection for one JSEP leg, configured with the
/// endpoint's ICE servers. Built through `Reflect` rather than the
/// `RtcConfiguration` setters so the dictionary shape stays correct
/// across web-sys versions.
fn new_pc(servers: &[String]) -> Result<web_sys::RtcPeerConnection, JsValue> {
    let list = js_sys::Array::new();
    for url in servers {
        let srv = js_sys::Object::new();
        js_sys::Reflect::set(&srv, &JsValue::from_str("urls"), &JsValue::from_str(url))?;
        list.push(&srv);
    }
    let cfg = js_sys::Object::new();
    js_sys::Reflect::set(&cfg, &JsValue::from_str("iceServers"), &list)?;
    let cfg: web_sys::RtcConfiguration = cfg.unchecked_into();
    web_sys::RtcPeerConnection::new_with_configuration(&cfg)
        .map_err(|e| JsValue::from_str(&format!("RTCPeerConnection: {e:?}")))
}

fn sdp_json(kind: &str, sdp: &str) -> String {
    serde_json::json!({ "type": kind, "sdp": sdp }).to_string()
}

fn parse_sdp(line: &str, want: &str) -> Result<String, JsValue> {
    let v: serde_json::Value = serde_json::from_str(line.trim())
        .map_err(|e| JsValue::from_str(&format!("signaling json: {e}")))?;
    let kind = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    if kind != want {
        return Err(JsValue::from_str(&format!("expected {want}, got {kind}")));
    }
    v.get("sdp")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| JsValue::from_str("signaling: missing sdp"))
}

/// Offerer side: create the channel, offer, trickle candidates while
/// waiting for the answer and the channel, attach on open.
pub(crate) async fn jsep_offer(
    tunnel: Arc<Tunnel>,
    remote_id_bytes: &[u8],
    send: iroh::endpoint::SendStream,
    recv: iroh::endpoint::RecvStream,
    repair_addr: iroh::EndpointAddr,
) -> Result<(), JsValue> {
    let pc = new_pc(&tunnel.ice_servers)?;
    let pc_state = pc.clone();
    let onice = Closure::wrap(Box::new(move || {
        dbg(&format!(
            "offerer ice={:?} conn={:?}",
            pc_state.ice_connection_state(),
            pc_state.connection_state()
        ));
    }) as Box<dyn FnMut()>);
    pc.set_oniceconnectionstatechange(Some(onice.as_ref().unchecked_ref()));
    pc.set_onconnectionstatechange(Some(onice.as_ref().unchecked_ref()));
    onice.forget();
    let sig_tx = spawn_line_writer(send);
    let mut lines = spawn_line_reader(recv);
    let trickle = install_trickle(&pc, sig_tx.clone());
    // Unreliable + unordered: the channel carries QUIC datagrams, and
    // QUIC supplies its own reliability/ordering for streams. A
    // reliable-ordered channel retransmits under loss and stalls every
    // message behind the gap, head-of-line blocking that can make the
    // "direct" path worse than the relay.
    let dc_init = web_sys::RtcDataChannelInit::new();
    dc_init.set_ordered(false);
    dc_init.set_max_retransmits(0);
    let dc = pc.create_data_channel_with_data_channel_dict(DC_LABEL, &dc_init);
    let offer = JsFuture::from(pc.create_offer())
        .await
        .map_err(|e| JsValue::from_str(&format!("createOffer: {e:?}")))?;
    let offer: web_sys::RtcSessionDescriptionInit = offer.unchecked_into();
    JsFuture::from(pc.set_local_description(&offer))
        .await
        .map_err(|e| JsValue::from_str(&format!("setLocal(offer): {e:?}")))?;
    initial_gather(&pc).await;
    let sdp = pc
        .local_description()
        .map(|d| d.sdp())
        .ok_or_else(|| JsValue::from_str("no local sdp after gather"))?;
    // First line on the wire is always the SDP; candidates queue behind
    // it in order.
    sig_tx
        .unbounded_send(sdp_json("offer", &sdp))
        .map_err(|_| JsValue::from_str("signaling writer gone"))?;
    trickle.arm(&sig_tx);

    dbg("offer sent, awaiting answer");
    // Candidates arriving before the remote description is set would
    // reject in `addIceCandidate`; buffer them until `answer` lands.
    // On the wire they can only come after the answer (the answerer
    // sends it first), but a peer that trickles early stays legal.
    let mut answered = false;
    let mut buffered: Vec<serde_json::Value> = Vec::new();
    let mut lines_dead = false;
    let mut opened = false;
    let mut open = Box::pin(channel_open(&dc)).fuse();
    while !opened {
        futures_util::select! {
            r = open => {
                r?;
                opened = true;
            }
            l = next_line(&mut lines, lines_dead).fuse() => {
                match l {
                    Some(Ok(line)) => {
                        let v = parse_line(&line)?;
                        match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                            "answer" if !answered => {
                                let sdp = parse_sdp(&line, "answer")?;
                                let init = web_sys::RtcSessionDescriptionInit::new(
                                    web_sys::RtcSdpType::Answer,
                                );
                                init.set_sdp(&sdp);
                                JsFuture::from(pc.set_remote_description(&init))
                                    .await
                                    .map_err(|e| JsValue::from_str(
                                        &format!("setRemote(answer): {e:?}")))?;
                                answered = true;
                                dbg(&format!(
                                    "answer set; ice={:?} dc={:?}",
                                    pc.ice_connection_state(),
                                    dc.ready_state()
                                ));
                                for c in buffered.drain(..) {
                                    apply_candidate(&pc, &c).await;
                                }
                            }
                            "candidate" => {
                                if answered {
                                    apply_candidate(&pc, &v).await;
                                } else {
                                    buffered.push(v);
                                }
                            }
                            _ => {}
                        }
                    }
                    // EOF or read error: the peer stopped trickling,
                    // keep waiting for the channel itself.
                    _ => lines_dead = true,
                }
            }
        }
    }
    drop(open); // borrows dc, which attaches by value below
    tunnel.attach(pc, dc, custom_addr(remote_id_bytes), AttachRole::Offerer, repair_addr);
    Ok(())
}

/// Answerer side: take the offer, answer, capture the remote's channel
/// via ondatachannel, apply trickled candidates until it opens.
pub(crate) async fn jsep_answer(
    tunnel: Arc<Tunnel>,
    remote_id_bytes: &[u8],
    send: iroh::endpoint::SendStream,
    recv: iroh::endpoint::RecvStream,
    repair_addr: iroh::EndpointAddr,
) -> Result<(), JsValue> {
    dbg("answerer: pc created, awaiting offer");
    let pc = new_pc(&tunnel.ice_servers)?;
    let pc_state = pc.clone();
    let onice = Closure::wrap(Box::new(move || {
        dbg(&format!(
            "answerer ice={:?} conn={:?}",
            pc_state.ice_connection_state(),
            pc_state.connection_state()
        ));
    }) as Box<dyn FnMut()>);
    pc.set_oniceconnectionstatechange(Some(onice.as_ref().unchecked_ref()));
    pc.set_onconnectionstatechange(Some(onice.as_ref().unchecked_ref()));
    onice.forget();
    let sig_tx = spawn_line_writer(send);
    let mut lines = spawn_line_reader(recv);
    let trickle = install_trickle(&pc, sig_tx.clone());
    let (dc_tx, dc_rx) = oneshot::channel::<web_sys::RtcDataChannel>();
    let dc_tx = std::cell::RefCell::new(Some(dc_tx));
    let ondc = Closure::wrap(Box::new(move |ev: web_sys::RtcDataChannelEvent| {
        if let Some(tx) = dc_tx.borrow_mut().take() {
            let _ = tx.send(ev.channel());
        }
    }) as Box<dyn FnMut(_)>);
    pc.set_ondatachannel(Some(ondc.as_ref().unchecked_ref()));

    use futures_util::StreamExt;
    // Lines until the offer: normally the first one, but a trickle-first
    // peer's candidates are buffered for after `setRemote`.
    let mut buffered: Vec<serde_json::Value> = Vec::new();
    let offer_sdp = futures_util::select! {
        l = async {
            loop {
                let Some(l) = lines.next().await else {
                    return Err(JsValue::from_str("signaling closed before offer"));
                };
                let line = l?;
                let v = parse_line(&line)?;
                match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                    "offer" => return parse_sdp(&line, "offer"),
                    "candidate" => buffered.push(v),
                    _ => {}
                }
            }
        }.fuse() => l?,
        _ = timeout(NEGOTIATE_TIMEOUT_MS).fuse() => {
            pc.set_ondatachannel(None);
            drop(ondc);
            return Err(JsValue::from_str("no offer on jsep stream"));
        }
    };
    let init = web_sys::RtcSessionDescriptionInit::new(web_sys::RtcSdpType::Offer);
    init.set_sdp(&offer_sdp);
    JsFuture::from(pc.set_remote_description(&init))
        .await
        .map_err(|e| JsValue::from_str(&format!("setRemote(offer): {e:?}")))?;
    for c in buffered.drain(..) {
        apply_candidate(&pc, &c).await;
    }
    let answer = JsFuture::from(pc.create_answer())
        .await
        .map_err(|e| JsValue::from_str(&format!("createAnswer: {e:?}")))?;
    let answer: web_sys::RtcSessionDescriptionInit = answer.unchecked_into();
    JsFuture::from(pc.set_local_description(&answer))
        .await
        .map_err(|e| JsValue::from_str(&format!("setLocal(answer): {e:?}")))?;
    initial_gather(&pc).await;
    let sdp = pc
        .local_description()
        .map(|d| d.sdp())
        .ok_or_else(|| JsValue::from_str("no local sdp after gather"))?;
    sig_tx
        .unbounded_send(sdp_json("answer", &sdp))
        .map_err(|_| JsValue::from_str("signaling writer gone"))?;
    trickle.arm(&sig_tx);

    // Phase A: the channel exists only once ICE+SCTP are up; keep
    // applying the offerer's trickle while we wait.
    let mut lines_dead = false;
    let mut dc_rx = dc_rx.fuse();
    let mut dc_opt: Option<web_sys::RtcDataChannel> = None;
    while dc_opt.is_none() {
        futures_util::select! {
            d = dc_rx => {
                dc_opt = Some(d.map_err(|_| JsValue::from_str("ondatachannel dropped"))?);
            }
            l = next_line(&mut lines, lines_dead).fuse() => {
                match l {
                    Some(Ok(line)) => {
                        let v = parse_line(&line)?;
                        if v.get("type").and_then(|t| t.as_str()) == Some("candidate") {
                            apply_candidate(&pc, &v).await;
                        }
                    }
                    _ => lines_dead = true,
                }
            }
            _ = timeout(NEGOTIATE_TIMEOUT_MS).fuse() => {
                pc.set_ondatachannel(None);
                drop(ondc);
                return Err(JsValue::from_str("no datachannel in offer"));
            }
        }
    }
    let dc = dc_opt.expect("dc loop");
    pc.set_ondatachannel(None);
    drop(ondc);
    dbg(&format!(
        "answerer dc arrived; ice={:?} dc={:?}",
        pc.ice_connection_state(),
        dc.ready_state()
    ));
    // Phase B: channel open, still trickling.
    let mut opened = false;
    let mut open = Box::pin(channel_open(&dc)).fuse();
    while !opened {
        futures_util::select! {
            r = open => {
                r?;
                opened = true;
            }
            l = next_line(&mut lines, lines_dead).fuse() => {
                match l {
                    Some(Ok(line)) => {
                        let v = parse_line(&line)?;
                        if v.get("type").and_then(|t| t.as_str()) == Some("candidate") {
                            apply_candidate(&pc, &v).await;
                        }
                    }
                    _ => lines_dead = true,
                }
            }
        }
    }
    dbg("answerer attached");
    drop(open); // borrows dc, which attaches by value below
    tunnel.attach(pc, dc, custom_addr(remote_id_bytes), AttachRole::Answerer, repair_addr);
    Ok(())
}

#[wasm_bindgen(inline_js = r#"
export function rtc_stats_json(pc) {
    return pc.getStats().then((report) => {
        const rows = [];
        report.forEach((row, key) => rows.push({
            id: row.id ?? key,
            type: row.type,
            state: row.state,
            nominated: row.nominated,
            selectedCandidatePairId: row.selectedCandidatePairId,
            localCandidateId: row.localCandidateId,
            remoteCandidateId: row.remoteCandidateId,
            candidateType: row.candidateType,
            ip: row.ip,
            address: row.address,
            currentRoundTripTime: row.currentRoundTripTime,
        }));
        return JSON.stringify(rows);
    });
}
"#)]
extern "C" {
    fn rtc_stats_json(pc: &web_sys::RtcPeerConnection) -> js_sys::Promise;
}

/// Read the selected ICE candidate pair through WebRTC stats and return
/// a privacy-reduced JSON summary. Candidate *types* classify the direct
/// path (same host, LAN/host candidates, NAT hole-punch/srflx); raw IP
/// addresses stay inside the browser.
async fn selected_pair_stats(pc: &web_sys::RtcPeerConnection) -> Option<String> {
    let text = JsFuture::from(rtc_stats_json(pc)).await.ok()?.as_string()?;
    let rows: Vec<serde_json::Value> = serde_json::from_str(&text).ok()?;
    let by_id: HashMap<&str, &serde_json::Value> = rows
        .iter()
        .filter_map(|r| r.get("id").and_then(|id| id.as_str()).map(|id| (id, r)))
        .collect();
    let pair_id = rows
        .iter()
        .find(|r| r.get("type").and_then(|t| t.as_str()) == Some("transport"))
        .and_then(|r| r.get("selectedCandidatePairId"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let pair = pair_id
        .as_deref()
        .and_then(|id| by_id.get(id).copied())
        .or_else(|| {
            rows.iter()
                .filter(|r| {
                    r.get("type").and_then(|t| t.as_str()) == Some("candidate-pair")
                        && r.get("state").and_then(|t| t.as_str()) == Some("succeeded")
                })
                .find(|r| r.get("nominated").and_then(|t| t.as_bool()) == Some(true))
                .or_else(|| {
                    rows.iter().find(|r| {
                        r.get("type").and_then(|t| t.as_str()) == Some("candidate-pair")
                            && r.get("state").and_then(|t| t.as_str()) == Some("succeeded")
                    })
                })
        })?;
    let local = by_id
        .get(pair.get("localCandidateId")?.as_str()?)
        .copied()?;
    let remote = by_id
        .get(pair.get("remoteCandidateId")?.as_str()?)
        .copied()?;
    fn stat_type(r: &serde_json::Value) -> &str {
        r.get("candidateType")
            .and_then(|t| t.as_str())
            .unwrap_or("unknown")
    }
    fn stat_ip(r: &serde_json::Value) -> &str {
        r.get("ip")
            .or_else(|| r.get("address"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
    }
    let local_ty = stat_type(local);
    let remote_ty = stat_type(remote);
    let local_ip = stat_ip(local);
    let remote_ip = stat_ip(remote);
    let loopback = local_ip.starts_with("127.")
        || remote_ip.starts_with("127.")
        || local_ip == "::1"
        || remote_ip == "::1";
    let kind = if loopback {
        "same-host"
    } else if local_ty == "srflx" || remote_ty == "srflx" {
        // A server-reflexive candidate means at least one side crossed
        // a NAT mapping rather than using only interface addresses.
        "nat-holepunch"
    } else if local_ty == "host" && remote_ty == "host" {
        // WebRTC cannot tell a private LAN interface from a public one;
        // in practice browser host candidates are the LAN case here.
        "lan-or-public-host"
    } else {
        "other"
    };
    let rtt = pair
        .get("currentRoundTripTime")
        .and_then(|v| v.as_f64())
        .map(|s| (s * 1000.0 * 10.0).round() / 10.0);
    Some(
        serde_json::json!({
            "kind": kind,
            "local": local_ty,
            "remote": remote_ty,
            "rttMs": rtt,
        })
        .to_string(),
    )
}

pub(crate) fn dbg(msg: &str) {
    web_sys::console::log_1(&JsValue::from_str(&format!("[rtc] {msg}")));
}

/// Wall-clock milliseconds, for the repair ladder. `Date.now()` keeps
/// counting while a tab sleeps, which `performance.now()` may not.
fn wall_ms() -> u64 {
    let ms = js_sys::Date::now();
    if ms.is_finite() && ms > 0.0 {
        ms as u64
    } else {
        0
    }
}

/// `performance.now()` — milliseconds since page navigation, for the
/// channel-open latency the e2e reads out of `[rtc]` lines.
fn nav_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .unwrap_or(0.0)
}

/// Ensure a data channel exists to `addr`'s peer before its lit conn
/// dials: claim the offer slot and negotiate, or (if another `connect`
/// already has an offer in flight) wait for it to settle so the lit
/// dial can race the custom path instead of going relay-only. Bounded
/// overall; any failure just costs delay before the relay dial.
/// `force` re-offers over a live channel. A candidate-set refresh for
/// when the network changed under an established conn (fresh LAN join).
pub(crate) async fn offer_to(
    ep: iroh::Endpoint,
    tunnel: Arc<Tunnel>,
    addr: iroh::EndpointAddr,
    force: bool,
) {
    let remote = addr.id;
    let remote_addr = custom_addr(remote.as_bytes());
    let key = remote_addr.data().to_vec();
    let Some(_claim) = tunnel.claim_offer(&remote_addr, force) else {
        // Channel already up → nothing to do; or an offer is in flight,
        // wait for it so the lit dial can use (or rule out) the channel.
        dbg(&format!(
            "offer_to {remote}: channel up or pending, waiting"
        ));
        for _ in 0..400 {
            if tunnel.has_channel(&key)
                || !tunnel
                    .pending
                    .lock()
                    .map(|p| p.contains(&key))
                    .unwrap_or(true)
            {
                return;
            }
            let _ = timeout(30).await;
        }
        return;
    };
    dbg(&format!(
        "offer_to {remote} dialing jsep at +{:.0}ms",
        nav_ms()
    ));
    let attempt = async {
        let conn = ep
            .connect(addr.clone(), JSEP_ALPN)
            .await
            .map_err(|e| JsValue::from_str(&format!("jsep dial: {e}")))?;
        let (send, recv) = conn
            .open_bi()
            .await
            .map_err(|e| JsValue::from_str(&format!("jsep open_bi: {e}")))?;
        let r = jsep_offer(tunnel, remote.as_bytes(), send, recv, addr).await;
        // The signaling conn and the protocol conn share this endpoint
        // and can both be offered the fresh channel. Close signaling
        // before probing the channel for other conns, or its half-closed
        // path can win the shared custom-address route and blackhole the
        // protocol conn's first migrated packets.
        conn.close(0u32.into(), b"jsep done");
        r
    };
    match futures_util::select! {
        r = attempt.fuse() => r,
        _ = timeout(NEGOTIATE_TIMEOUT_MS * 2).fuse() => {
            Err(JsValue::from_str("jsep attempt timed out"))
        }
    } {
        Ok(()) => {
            dbg(&format!(
                "jsep offer ok {remote} — channel attached at +{:.0}ms",
                nav_ms()
            ));
            // The channel is live: probe the custom addr on existing
            // conns so a refresh migrates onto it mid-conn. No-op when
            // only the (about-to-close) JSEP conn exists.
            let mut addrs = std::collections::BTreeSet::new();
            addrs.insert(iroh::TransportAddr::Custom(remote_addr));
            let _ = timeout(100).await;
            ep.add_remote_addrs(remote, addrs).await;
        }
        Err(e) => dbg(&format!("jsep offer failed: {e:?}")),
    }
}
