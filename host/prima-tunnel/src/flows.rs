//! Flow bookkeeping and backpressure limits. Pure: callers pass the
//! clock in.
//!
//! - [`Limits`] caps what one peer may hold open at once. A host that is
//!   full answers `Busy` and opens nothing.
//! - [`FlowTable`] maps UDP sources to flow ids on the dialer side, and
//!   expires idle flows. UDP has no close, so idleness is the close.
//! - [`Load`] counts the open streams and flows of each peer.
//!
//! TCP backpressure needs no table: each flow is its own QUIC stream
//! with its own flow-control window, and the splice copies only as fast
//! as the slower side reads. UDP backpressure is a bounded queue per
//! flow that drops when full, the way a router drops.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;

/// What one peer may hold open on one host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Open TCP streams per peer.
    pub streams_per_peer: usize,
    /// Open UDP flows per peer.
    pub flows_per_peer: usize,
    /// Datagrams queued per UDP flow before new ones drop.
    pub queue_per_flow: usize,
    /// A UDP flow with no traffic for this long ends.
    pub flow_idle_ms: u64,
    /// The time a dialer has to send its `Open` frame.
    pub open_timeout_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            streams_per_peer: 256,
            flows_per_peer: 64,
            queue_per_flow: 128,
            flow_idle_ms: 120_000,
            open_timeout_ms: 10_000,
        }
    }
}

/// Open streams and flows by peer.
#[derive(Clone, Debug, Default)]
pub struct Load {
    streams: BTreeMap<String, usize>,
    flows: BTreeMap<String, usize>,
}

/// Which count a slot is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Stream,
    Flow,
}

impl Load {
    fn map(&mut self, slot: Slot) -> &mut BTreeMap<String, usize> {
        match slot {
            Slot::Stream => &mut self.streams,
            Slot::Flow => &mut self.flows,
        }
    }

    /// Take a slot for `peer` if it is under its limit.
    // r[impl mesh.mux.backpressure]
    pub fn take(&mut self, peer: &str, slot: Slot, limits: &Limits) -> bool {
        let cap = match slot {
            Slot::Stream => limits.streams_per_peer,
            Slot::Flow => limits.flows_per_peer,
        };
        let n = self.map(slot).entry(peer.to_string()).or_insert(0);
        if *n >= cap {
            return false;
        }
        *n += 1;
        true
    }

    /// Give a slot back.
    pub fn give(&mut self, peer: &str, slot: Slot) {
        let m = self.map(slot);
        if let Some(n) = m.get_mut(peer) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                m.remove(peer);
            }
        }
    }

    pub fn open(&self, peer: &str, slot: Slot) -> usize {
        let m = match slot {
            Slot::Stream => &self.streams,
            Slot::Flow => &self.flows,
        };
        m.get(peer).copied().unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
struct Flow {
    src: SocketAddr,
    last_ms: u64,
}

/// UDP sources to flow ids, for one forward or one SOCKS association.
#[derive(Clone, Debug)]
pub struct FlowTable {
    next: u32,
    by_src: HashMap<SocketAddr, u32>,
    by_id: BTreeMap<u32, Flow>,
    max: usize,
}

/// The table is full and no flow is idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

impl FlowTable {
    pub fn new(max: usize) -> FlowTable {
        FlowTable {
            next: 1,
            by_src: HashMap::new(),
            by_id: BTreeMap::new(),
            max,
        }
    }

    /// The flow for `src`, opening one if needed. The bool says whether
    /// the flow is new, so the caller opens its stream.
    // r[impl mesh.mux.datagram]
    pub fn flow_for(&mut self, src: SocketAddr, now_ms: u64) -> Result<(u32, bool), Full> {
        if let Some(&id) = self.by_src.get(&src) {
            if let Some(f) = self.by_id.get_mut(&id) {
                f.last_ms = now_ms;
            }
            return Ok((id, false));
        }
        if self.by_id.len() >= self.max {
            return Err(Full);
        }
        // Ids are never 0 and never reused while a flow holds one.
        let mut id = self.next;
        while id == 0 || self.by_id.contains_key(&id) {
            id = id.wrapping_add(1);
        }
        self.next = id.wrapping_add(1);
        self.by_src.insert(src, id);
        self.by_id.insert(
            id,
            Flow {
                src,
                last_ms: now_ms,
            },
        );
        Ok((id, true))
    }

    /// The source of a flow, for a reply datagram.
    pub fn source(&self, id: u32) -> Option<SocketAddr> {
        self.by_id.get(&id).map(|f| f.src)
    }

    /// Mark traffic on a flow.
    pub fn touch(&mut self, id: u32, now_ms: u64) {
        if let Some(f) = self.by_id.get_mut(&id) {
            f.last_ms = now_ms;
        }
    }

    /// End one flow.
    pub fn close(&mut self, id: u32) -> Option<SocketAddr> {
        let f = self.by_id.remove(&id)?;
        self.by_src.remove(&f.src);
        Some(f.src)
    }

    /// End every flow idle for `idle_ms` or longer. Returns their ids.
    pub fn expire(&mut self, now_ms: u64, idle_ms: u64) -> Vec<u32> {
        let old: Vec<u32> = self
            .by_id
            .iter()
            .filter(|(_, f)| now_ms.saturating_sub(f.last_ms) >= idle_ms)
            .map(|(id, _)| *id)
            .collect();
        for id in &old {
            self.close(*id);
        }
        old
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    // r[verify mesh.mux.backpressure]
    #[test]
    fn a_peer_cannot_hold_more_than_its_limit() {
        let limits = Limits {
            streams_per_peer: 2,
            flows_per_peer: 1,
            ..Limits::default()
        };
        let mut load = Load::default();
        assert!(load.take("p", Slot::Stream, &limits));
        assert!(load.take("p", Slot::Stream, &limits));
        assert!(
            !load.take("p", Slot::Stream, &limits),
            "the third stream is refused"
        );
        assert!(
            load.take("q", Slot::Stream, &limits),
            "another peer has its own count"
        );
        assert!(
            load.take("p", Slot::Flow, &limits),
            "flows count apart from streams"
        );
        assert!(!load.take("p", Slot::Flow, &limits));
        load.give("p", Slot::Stream);
        assert_eq!(load.open("p", Slot::Stream), 1);
        assert!(load.take("p", Slot::Stream, &limits));
        load.give("p", Slot::Flow);
        load.give("p", Slot::Flow);
        assert_eq!(
            load.open("p", Slot::Flow),
            0,
            "giving back too much does not go negative"
        );
    }

    // r[verify mesh.mux.datagram]
    #[test]
    fn sources_keep_one_flow_until_idle() {
        let mut t = FlowTable::new(2);
        let (f1, new1) = t.flow_for(a(1000), 0).unwrap();
        let (again, new_again) = t.flow_for(a(1000), 10).unwrap();
        assert!(new1 && !new_again);
        assert_eq!(f1, again);
        let (f2, _) = t.flow_for(a(1001), 20).unwrap();
        assert_ne!(f1, f2);
        assert_eq!(t.flow_for(a(1002), 30), Err(Full));
        assert_eq!(t.source(f2), Some(a(1001)));
        t.touch(f2, 500);
        assert_eq!(t.expire(200, 150), vec![f1], "only the idle flow ends");
        assert_eq!(t.len(), 1);
        assert!(t.flow_for(a(1002), 210).unwrap().1, "room again");
        assert_eq!(t.close(f2), Some(a(1001)));
        assert_eq!(t.source(f2), None);
    }

    // r[verify mesh.mux.datagram]
    #[test]
    fn flow_ids_skip_zero_and_ids_in_use() {
        let mut t = FlowTable::new(4);
        t.next = u32::MAX;
        let (x, _) = t.flow_for(a(1), 0).unwrap();
        let (y, _) = t.flow_for(a(2), 0).unwrap();
        assert_eq!(x, u32::MAX);
        assert_eq!(y, 1, "the id after u32::MAX is 1, never 0");
        t.next = 1;
        let (z, _) = t.flow_for(a(3), 0).unwrap();
        assert_eq!(z, 2, "an id in use is skipped");
        assert!(t.expire(0, 0).len() == 3 && t.is_empty());
    }
}
