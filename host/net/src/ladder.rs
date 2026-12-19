//! The repair ladder for one peer's WebRTC data channel.
//!
//! The browser tunnel (`webrtc.rs`) re-offers a channel whose ICE goes
//! `disconnected` or `failed`. Before this ladder every drop armed the
//! same fixed timer: 5 s for `disconnected` plus a 10 s negotiate guard.
//! A pair that fails again soon after each repair, such as a NAT binding
//! that expires or a keeper whose channel driver stalls, then cycled every
//! ~10 s. Each cycle moved iroh's path selection from custom to relay and
//! back, and each move cost QUIC path validation and loss recovery. Sync
//! stalled for seconds at a time, and nothing reported it.
//!
//! The ladder is sans-IO. The tunnel tells it when a channel attaches,
//! when ICE reports a drop, and when a channel is healthy. It answers
//! with the delay of the next re-offer, or with a hold. Rules:
//!
//! - A channel that drops less than [`STABLE_MS`] after its attach is a
//!   *flap*. One attach counts at most one flap, so `disconnected` then
//!   `failed` on the same channel is one flap.
//! - Each flap doubles the repair delay, capped at [`BACKOFF_CAP_MS`].
//! - [`FLAP_LIMIT`] flaps in a row hold the peer on the relay for
//!   [`HOLD_MS`]. No re-offer runs during a hold, and a refresh skips the
//!   JSEP dial. The relay path is steady, so sync keeps moving.
//! - A channel that stays up for [`STABLE_MS`] clears the flap count.
//! - A `closed` drop is deliberate. It arms nothing and counts nothing.
//!
//! Time is milliseconds from any monotonic-enough clock the caller picks.
//! The unit tests drive it with plain numbers.

/// A channel that lives this long has proved itself: its drop is not a
/// flap, and the flap count clears.
pub(crate) const STABLE_MS: u64 = 30_000;
/// Flaps in a row that hold the peer on the relay.
pub(crate) const FLAP_LIMIT: u32 = 3;
/// How long a hold keeps the peer on the relay.
pub(crate) const HOLD_MS: u64 = 120_000;
/// The longest delay between a drop and its re-offer.
pub(crate) const BACKOFF_CAP_MS: u64 = 60_000;

/// Why ICE left the connected state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IceDrop {
    /// May heal on its own. The repair waits a grace period.
    Disconnected,
    /// Dead. The channel is already evicted.
    Failed,
    /// This side closed it on purpose.
    Closed,
}

/// What the tunnel does after a drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Re-offer after this many milliseconds.
    Repair { after_ms: u64 },
    /// Do not re-offer before this time. The peer stays on the relay.
    Hold { until_ms: u64 },
    /// Nothing to repair.
    Nothing,
}

/// One peer's ladder state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ladder {
    /// When the current channel attached, `None` with no channel.
    attached_at: Option<u64>,
    /// The current attach already counted its flap.
    counted: bool,
    /// Short-lived channels in a row.
    flaps: u32,
    /// No re-offer before this time.
    hold_until: u64,
}

impl Ladder {
    /// A fresh channel attached at `now`.
    pub(crate) fn on_attach(&mut self, now: u64) {
        self.attached_at = Some(now);
        self.counted = false;
    }

    /// The channel is connected at `now`. Past [`STABLE_MS`] of life the
    /// flap count clears.
    pub(crate) fn on_healthy(&mut self, now: u64) {
        if let Some(at) = self.attached_at {
            if now.saturating_sub(at) >= STABLE_MS {
                self.flaps = 0;
            }
        }
    }

    /// ICE left the connected state at `now`. `base_ms` is the repair
    /// delay this kind of drop gets with no flaps.
    pub(crate) fn on_drop(&mut self, now: u64, why: IceDrop, base_ms: u64) -> Next {
        if why == IceDrop::Closed {
            self.attached_at = None;
            return Next::Nothing;
        }
        if !self.counted {
            self.counted = true;
            match self.attached_at {
                Some(at) if now.saturating_sub(at) < STABLE_MS => self.flaps += 1,
                Some(_) => self.flaps = 0,
                None => {}
            }
        }
        if self.flaps >= FLAP_LIMIT {
            self.flaps = 0;
            self.hold_until = now + HOLD_MS;
        }
        if now < self.hold_until {
            return Next::Hold {
                until_ms: self.hold_until,
            };
        }
        Next::Repair {
            after_ms: backoff(base_ms, self.flaps),
        }
    }

    /// May a re-offer or refresh dial JSEP at `now`?
    pub(crate) fn may_offer(&self, now: u64) -> bool {
        now >= self.hold_until
    }

    /// Short-lived channels in a row, for diagnostics.
    pub(crate) fn flaps(&self) -> u32 {
        self.flaps
    }
}

/// `base_ms` doubled once per flap, capped at [`BACKOFF_CAP_MS`].
pub(crate) fn backoff(base_ms: u64, flaps: u32) -> u64 {
    base_ms
        .saturating_mul(1u64 << flaps.min(16))
        .min(BACKOFF_CAP_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISC: u64 = 5_000;
    const FAIL: u64 = 400;

    // r[verify net.webrtc.repair-ladder]
    #[test]
    fn a_first_drop_repairs_at_the_base_delay() {
        let mut l = Ladder::default();
        l.on_attach(0);
        assert_eq!(
            l.on_drop(60_000, IceDrop::Disconnected, DISC),
            Next::Repair { after_ms: DISC }
        );
        assert_eq!(l.flaps(), 0, "a channel past STABLE_MS is no flap");
    }

    // r[verify net.webrtc.repair-ladder]
    #[test]
    fn short_lived_channels_back_off_then_hold_on_the_relay() {
        let mut l = Ladder::default();
        let mut now = 0;
        // The ~10 s flap: attach, drop 10 s later, repair, again.
        l.on_attach(now);
        now += 10_000;
        assert_eq!(
            l.on_drop(now, IceDrop::Disconnected, DISC),
            Next::Repair { after_ms: 2 * DISC }
        );
        l.on_attach(now + 2 * DISC);
        now += 2 * DISC + 10_000;
        assert_eq!(
            l.on_drop(now, IceDrop::Disconnected, DISC),
            Next::Repair { after_ms: 4 * DISC }
        );
        l.on_attach(now + 4 * DISC);
        now += 4 * DISC + 10_000;
        let held = l.on_drop(now, IceDrop::Disconnected, DISC);
        assert_eq!(
            held,
            Next::Hold {
                until_ms: now + HOLD_MS
            }
        );
        assert!(
            !l.may_offer(now + HOLD_MS - 1),
            "no JSEP dial during a hold"
        );
        assert!(l.may_offer(now + HOLD_MS));
    }

    // r[verify net.webrtc.repair-ladder]
    #[test]
    fn one_attach_counts_one_flap() {
        let mut l = Ladder::default();
        l.on_attach(0);
        assert_eq!(
            l.on_drop(1_000, IceDrop::Disconnected, DISC),
            Next::Repair { after_ms: 2 * DISC }
        );
        // The same channel goes on to `failed`: still one flap.
        assert_eq!(
            l.on_drop(6_000, IceDrop::Failed, FAIL),
            Next::Repair { after_ms: 2 * FAIL }
        );
        assert_eq!(l.flaps(), 1);
    }

    // r[verify net.webrtc.repair-ladder]
    #[test]
    fn a_stable_channel_clears_the_flap_count() {
        let mut l = Ladder::default();
        l.on_attach(0);
        l.on_drop(1_000, IceDrop::Failed, FAIL);
        l.on_attach(2_000);
        l.on_drop(3_000, IceDrop::Failed, FAIL);
        assert_eq!(l.flaps(), 2);
        l.on_attach(4_000);
        l.on_healthy(4_000 + STABLE_MS);
        assert_eq!(l.flaps(), 0);
        assert_eq!(
            l.on_drop(4_000 + STABLE_MS + 1, IceDrop::Failed, FAIL),
            Next::Repair { after_ms: FAIL }
        );
    }

    // r[verify net.webrtc.repair-ladder]
    #[test]
    fn a_deliberate_close_arms_nothing() {
        let mut l = Ladder::default();
        l.on_attach(0);
        assert_eq!(l.on_drop(100, IceDrop::Closed, FAIL), Next::Nothing);
        assert_eq!(l.flaps(), 0);
        assert!(l.may_offer(100));
    }

    // r[verify net.webrtc.repair-ladder]
    #[test]
    fn a_drop_during_a_hold_stays_held() {
        let mut l = Ladder::default();
        for i in 0..FLAP_LIMIT as u64 {
            l.on_attach(i * 1_000);
            l.on_drop(i * 1_000 + 500, IceDrop::Failed, FAIL);
        }
        assert!(!l.may_offer(3_000));
        // A peer-initiated repair attached a channel anyway, and it drops.
        l.on_attach(4_000);
        assert!(matches!(
            l.on_drop(4_500, IceDrop::Failed, FAIL),
            Next::Hold { .. }
        ));
    }

    // r[verify net.webrtc.repair-ladder]
    #[test]
    fn backoff_is_capped() {
        assert_eq!(backoff(DISC, 0), DISC);
        assert_eq!(backoff(DISC, 1), 2 * DISC);
        assert_eq!(backoff(DISC, 10), BACKOFF_CAP_MS);
        assert_eq!(backoff(DISC, u32::MAX), BACKOFF_CAP_MS);
    }
}
