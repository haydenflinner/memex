//! Predictive lockstep. GGPO-style rollback on top of [`Game`].
//!
//! Each peer runs one `Rollback` of the same program and exchanges
//! per-frame inputs ({t:'ginput'} over live links, hub.ts). `advance` never waits
//! on the wire: a missing remote input is *predicted*, that player's
//! last confirmed surface repeats (edges never do). When the real
//! frame lands late, `confirm` restores the snapshot taken at that
//! frame and resims forward with the same merge `advance` ran, now
//! with truth, so both peers' histories carry identical `sig`s once
//! every frame is confirmed.
//!
//! Determinism is the contract: the merged [`Input`] each peer feeds
//! for frame f is a pure function of the per-player frames. Top-level
//! fields mirror `players[0]` (not "whoever's local"), `pads`/`host`
//! stay empty, and every `local` flag reads false. Self-identity is
//! out-of-band state: `Rollback` pins `game::player()` to the host's
//! rank in the sorted author set, and that's the handle a lockstep
//! game should use (`players[i].local` can't be shared state, it
//! differs per observer). Programs reading `input().host` or `pads`
//! opt out of lockstep by doing so, those fields can't be unified.
//!
//! `sig_at` is the divergence detector: peers exchange (frame, sig)
//! and matching sigs at a frame prove the runs identical. A late
//! confirm past `horizon` can't rewind. Hosts bound prediction with
//! a small input delay the way GGPO does.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::game::{Ev, Game, GameSnap, Input, PlayerIn};
use crate::DrawPrim;

/// One player's input for one frame. The wire atom. `surf` is the
/// held-state surface (what repeats under prediction); `evs` are that
/// player's edge events for the frame (they never repeat).
#[derive(Debug, Clone, Default)]
pub struct PlayerFrame {
    pub surf: PlayerIn,
    pub evs: Vec<Ev>,
}

/// The `{t:'ginput'}` wire atom — `{"f": frame, "held", "mouseX",
/// "mouseY", "mouseDown", "touches", "events": […]}` — one author's
/// surface+edges for one frame.
pub fn player_frame_from_json(v: &serde_json::Value) -> (u64, PlayerFrame) {
    (
        v["f"].as_u64().unwrap_or(0),
        PlayerFrame {
            surf: crate::game::player_in_from_json(v, 0),
            evs: crate::game::evs_from_json(v),
        },
    )
}

/// `player_frame_from_json`'s inverse, `f` is the frame it was fed.
pub fn player_frame_to_json(f: u64, pf: &PlayerFrame) -> serde_json::Value {
    let mut v = crate::game::player_in_to_json(&pf.surf);
    v["f"] = serde_json::json!(f);
    v["events"] = pf.evs.iter().map(crate::game::ev_to_json).collect();
    v
}

/// Rewrite an event's `player` to its author's rank. The wire's
/// `player` field is the sender's local index; the merged feed's
/// canonical form keys events to the shared author set.
fn canon_evs(evs: &mut [Ev], rank: usize) {
    for e in evs {
        match e {
            Ev::KeyDown { player, .. }
            | Ev::KeyUp { player, .. }
            | Ev::MouseMove { player, .. }
            | Ev::MouseDown { player, .. }
            | Ev::MouseUp { player, .. }
            | Ev::Wheel { player, .. }
            | Ev::JsNote { player, .. }
            | Ev::Midi { player, .. } => *player = rank as i64,
        }
    }
}

/// A recorded frame: the pre-feed snapshot plus exactly what was fed,
/// per player, so a resim rebuilds the same `Input` with confirmed
/// entries swapped in.
struct HistEntry {
    frame: u64,
    /// The pre-feed state, a resim restores here first, then each
    /// later frame's snap is retaken as the new feed path produces it.
    snap: GameSnap,
    /// `players[p]`, the surface used for author p (confirmed,
    /// predicted-copy, or neutral when nothing had landed).
    players: Vec<PlayerIn>,
    /// `pevs[p]`, the edge events author p contributed.
    pevs: Vec<Vec<Ev>>,
    dt: f64,
    /// Bitmask of authors whose frame was predicted.
    predicted: u64,
}

/// A `Game` wrapped in the predict/confirm protocol. Same program on
/// every peer, fed identical merged inputs once all frames confirm.
pub struct Rollback {
    /// The next frame `advance` produces, remote frames key off it.
    frame: u64,
    /// Our rank in the sorted author set.
    me: usize,
    n_players: usize,
    /// Pre-feed history, oldest first, contiguous `frame` values.
    history: VecDeque<HistEntry>,
    /// Remote frames that arrived before `advance` needed them.
    future: BTreeMap<(usize, u64), PlayerFrame>,
    /// Each remote author's newest confirmed frame, the prediction
    /// source (repeats its surface, contributes no events).
    last: HashMap<usize, (u64, PlayerFrame)>,
    /// How far back a confirm can still rewind, the ring depth.
    horizon: usize,
    /// Input delay: our input fed at frame `f` applies at `f + delay`,
    /// so a peer `delay` frames away never has to predict us. Frames
    /// before `delay` are neutral for every player, on every peer.
    delay: u64,
    /// Our inputs waiting out the delay, oldest first.
    pending: VecDeque<PlayerFrame>,
    /// The first frame that left the history still predicted, no
    /// confirm can reach it now, so nothing from it on is confirmed.
    lost: Option<u64>,
}

impl Rollback {
    /// A session controller for author `me` of `n_players`, borrows
    /// the [`Game`] per call so the host keeps owning its sessions.
    /// `horizon` is the max frames a late confirm can still rewind.
    /// `delay` frames pass between taking our input and applying it.
    pub fn new(me: usize, n_players: usize, horizon: usize, delay: u64) -> Self {
        Self {
            frame: 0,
            me,
            n_players,
            history: VecDeque::new(),
            future: BTreeMap::new(),
            last: HashMap::new(),
            horizon,
            delay,
            pending: VecDeque::new(),
            lost: None,
        }
    }

    /// The input delay in frames, the input passed to `advance` now is
    /// for frame `frame() + delay()`.
    pub fn delay(&self) -> u64 {
        self.delay
    }

    /// The newest frame every player's real input has reached: all
    /// frames up to it ran on truth, so their sigs are final. None
    /// before the first such frame.
    pub fn confirmed(&self) -> Option<u64> {
        let first_predicted = self
            .history
            .iter()
            .find(|h| h.predicted != 0)
            .map(|h| h.frame);
        let end = match (self.lost, first_predicted) {
            (Some(l), _) => l,
            (None, Some(p)) => p,
            (None, None) => self.frame,
        };
        end.checked_sub(1)
    }

    /// The frame `advance` produces next.
    pub fn frame(&self) -> u64 {
        self.frame
    }
    pub fn me(&self) -> usize {
        self.me
    }
    pub fn player_count(&self) -> usize {
        self.n_players
    }

    /// The merged `Input` for a frame: a pure function of the
    /// per-player surfaces so every peer feeds identical bytes,
    /// top-level fields mirror `players[0]`, `local` flags are false
    /// (self-identity lives on `game::player()`), and host/pads can't
    /// leak per-peer state into the shared sim.
    fn merged_input(players: &[PlayerIn], dt: f64) -> Input {
        let mut players = players.to_vec();
        for p in &mut players {
            p.local = false;
        }
        let mut input = Input {
            dt,
            players,
            ..Default::default()
        };
        if let Some(p0) = input.players.first() {
            input.held = p0.held.clone();
            input.mouse_x = p0.mouse_x;
            input.mouse_y = p0.mouse_y;
            input.mouse_down = p0.mouse_down;
            input.touches = p0.touches.clone();
        }
        input
    }

    /// Step one frame: confirmed remote surfaces slot in at their
    /// rank; a player whose frame hasn't landed predicts as a repeat
    /// of its newest confirmed surface (or neutral if none yet) and
    /// contributes no events. Snapshots first — that's what a late
    /// `confirm` restores. Returns the frame's prims for the host.
    pub fn advance(
        &mut self,
        game: &mut Game,
        local: PlayerFrame,
        dt: f64,
    ) -> Result<Vec<DrawPrim>, String> {
        game.set_player_idx(self.me as i64);
        let n = self.n_players;
        // Our input waits out the delay; until the first one is due,
        // every player is neutral (no one sends frames before `delay`).
        self.pending.push_back(local);
        let warmup = self.frame < self.delay;
        let mut local = if self.pending.len() as u64 > self.delay {
            self.pending.pop_front().expect("longer than delay")
        } else {
            PlayerFrame::default()
        };
        canon_evs(&mut local.evs, self.me);
        let mut players = vec![PlayerIn::default(); n];
        let mut pevs: Vec<Vec<Ev>> = vec![Vec::new(); n];
        let mut predicted = 0u64;
        players[self.me] = local.surf;
        pevs[self.me] = local.evs;
        for p in 0..n {
            if p == self.me || warmup {
                continue;
            }
            if let Some(cf) = self.future.remove(&(p, self.frame)) {
                self.note_last(p, self.frame, &cf);
                players[p] = cf.surf;
                pevs[p] = cf.evs;
            } else {
                predicted |= 1 << p;
                if let Some((_, last)) = self.last.get(&p) {
                    players[p] = last.surf.clone();
                }
            }
        }
        let snap = game.snapshot()?;
        self.history.push_back(HistEntry {
            frame: self.frame,
            snap,
            players: players.clone(),
            pevs: pevs.clone(),
            dt,
            predicted,
        });
        // Merged events concat in author-rank order, every peer's
        // frame builds the same list.
        let prims = game.feed_and_frame(Self::merged_input(&players, dt), pevs.concat())?;
        self.frame += 1;
        while self
            .history
            .front()
            .is_some_and(|h| h.frame + self.horizon as u64 <= self.frame)
        {
            let h = self.history.pop_front().expect("front checked");
            if h.predicted != 0 && self.lost.is_none() {
                self.lost = Some(h.frame);
            }
        }
        Ok(prims)
    }

    /// Track `pf` as the prediction source when it's the newest
    /// confirmed frame we hold for `player`.
    fn note_last(&mut self, player: usize, frame: u64, pf: &PlayerFrame) {
        let e = self.last.entry(player).or_insert((frame, pf.clone()));
        if frame > e.0 {
            *e = (frame, pf.clone());
        }
    }

    /// A remote author's frame landed. Stashes it if it's for a frame
    /// we haven't run; if it rewrites a *predicted* frame, restores
    /// that frame's snapshot and resims forward, returns `true` when
    /// a rewind happened (the host may want to re-present). Frames at
    /// or beyond the horizon drop: the rewind window is gone.
    pub fn confirm(
        &mut self,
        game: &mut Game,
        player: usize,
        frame: u64,
        pf: PlayerFrame,
    ) -> Result<bool, String> {
        if player == self.me || player >= self.n_players {
            return Ok(false); // our own frames / out-of-set authors never confirm
        }
        let mut pf = pf;
        canon_evs(&mut pf.evs, player);
        if frame >= self.frame {
            self.future.insert((player, frame), pf);
            return Ok(false);
        }
        let front = self.history.front().map(|h| h.frame).unwrap_or(self.frame);
        if frame < front {
            return Ok(false); // past the horizon, can't rewind
        }
        let pos = (frame - front) as usize;
        let h = &mut self.history[pos];
        if h.predicted & (1 << player) == 0 {
            return Ok(false); // was already confirmed, nothing rewrote
        }
        h.players[player] = pf.surf.clone();
        h.pevs[player] = pf.evs.clone();
        h.predicted &= !(1 << player);
        self.note_last(player, frame, &pf);

        // Resim frame..current: the first snap is still the true
        // pre-feed state (the real input hadn't arrived, but the snap
        // precedes the feed entirely); every later snap was on the
        // predicted path and gets retaken.
        game.restore(&self.history[pos].snap)?;
        for f in frame..self.frame {
            let e = &mut self.history[pos + (f - frame) as usize];
            // Peers' frames for f that confirmed since the first pass
            // slot in too, one resim picks up every late arrival.
            // (`last` updates inline: `e` already borrows history.)
            for p in 0..self.n_players {
                if p == self.me {
                    continue;
                }
                if let Some(cf) = self.future.remove(&(p, f)) {
                    let le = self.last.entry(p).or_insert((f, cf.clone()));
                    if f > le.0 {
                        *le = (f, cf.clone());
                    }
                    e.players[p] = cf.surf;
                    e.pevs[p] = cf.evs;
                    e.predicted &= !(1 << p);
                }
            }
            let snap = game.snapshot()?;
            let (players, pevs, dt) = (e.players.clone(), e.pevs.clone(), e.dt);
            e.snap = snap;
            game.feed_and_frame(Self::merged_input(&players, dt), pevs.concat())?;
        }
        Ok(true)
    }

    /// State hash at `frame`, peers exchange these; equal sigs mean
    /// identical sims. None for a frame outside the history window.
    pub fn sig_at(&self, f: u64) -> Option<u64> {
        self.history
            .iter()
            .find(|h| h.frame == f)
            .map(|h| h.snap.sig())
    }

    /// Whether author `p`'s frame `f` was fed on a prediction, the
    /// desync badge a host could surface.
    pub fn predicted_at(&self, p: usize, f: u64) -> bool {
        self.history
            .iter()
            .find(|h| h.frame == f)
            .is_some_and(|h| h.predicted & (1 << p) != 0)
    }

    /// Frames currently restorable.
    pub fn history_depth(&self) -> usize {
        self.history.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameEnv, Key};

    /// Both peers accumulate every player's held-count and event
    /// count into the world, the same input set must fold to the
    /// same state on both.
    fn game() -> Game {
        let src = r##"
use game;
fn init() -> int { 0 }
fn tick(w: int, inp: Input, evs: [Ev]) -> int {
    let s = w;
    let i = 0;
    while i < inp.players.len() {
        s = s + inp.players[i].held.len() * (i + 1);
        i = i + 1;
    }
    s + evs.len()
}
fn draw(w: int) {}
"##;
        let mut g = Game::compile(src).unwrap();
        g.set_env(GameEnv {
            seed: Some(7),
            ..Default::default()
        });
        g
    }

    fn pf(held: &[&str]) -> PlayerFrame {
        PlayerFrame {
            surf: PlayerIn {
                held: held.iter().map(|s| Key::from_dom(s)).collect(),
                ..Default::default()
            },
            evs: vec![],
        }
    }

    /// A's frames reach B three frames late; B's reach A on time.
    /// Every advance is prediction until the wire catches up, and
    /// once it has, both histories carry identical sigs.
    #[test]
    fn late_inputs_rollback_and_converge() {
        let (mut ga, mut gb) = (game(), game());
        let mut a = Rollback::new(0, 2, 8, 0);
        let mut b = Rollback::new(1, 2, 8, 0);
        let mut in_flight: Vec<(u64, PlayerFrame)> = vec![];
        let mut rolled = false;
        for f in 0..10u64 {
            let fa = pf(if f % 2 == 0 { &["w"] } else { &[] });
            let fb = pf(if f % 3 == 0 { &["x", "y"] } else { &["x"] });
            a.advance(&mut ga, fa.clone(), 0.016).unwrap();
            b.advance(&mut gb, fb.clone(), 0.016).unwrap();
            // B's frame reaches A immediately; A's queue for B.
            a.confirm(&mut ga, 1, f, fb).unwrap();
            in_flight.push((f, fa));
            if in_flight.len() > 3 {
                let (df, dfa) = in_flight.remove(0);
                rolled |= b.confirm(&mut gb, 0, df, dfa).unwrap();
            }
        }
        // Still on the wire: B predicted A's latest frames.
        assert!(b.predicted_at(0, 9));
        assert!(!b.predicted_at(0, 6));
        for (df, dfa) in in_flight.drain(..) {
            rolled |= b.confirm(&mut gb, 0, df, dfa).unwrap();
        }
        assert!(rolled, "at least one late confirm must have resimmed");
        // B rewrote predictions with truth, its sig at every frame
        // in the shared window matches A's (A always had B's truth).
        for f in 3..10u64 {
            assert_eq!(a.sig_at(f), b.sig_at(f), "frame {f} diverged");
        }
        assert!(!b.predicted_at(0, 9));
    }

    /// A confirm for a frame beyond the horizon is a drop, not a panic.
    #[test]
    fn horizon_drops_old_confirms() {
        let mut ga = game();
        let mut a = Rollback::new(0, 2, 2, 0);
        for f in 0..6u64 {
            a.advance(&mut ga, pf(&[]), 0.016).unwrap();
            a.confirm(&mut ga, 1, f, pf(&[])).unwrap();
        }
        // Frame 0 is past the 2-frame horizon, dropped, no resim.
        assert!(!a.confirm(&mut ga, 1, 0, pf(&["late"])).unwrap());
        assert!(a.history_depth() <= 3);
    }

    /// The merged feed marks every surface remote (`local` never
    /// crosses the wire) and legacy top-level fields mirror
    /// `players[0]`, not our own rank.
    #[test]
    fn merged_feed_is_canonical() {
        let mut ga = game();
        let mut a = Rollback::new(1, 2, 4, 0);
        a.advance(&mut ga, pf(&["z"]), 0.016).unwrap();
        assert!(!a.confirm(&mut ga, 1, 0, pf(&["x"])).unwrap()); // p1 is ours, ignored
        a.confirm(&mut ga, 0, 0, pf(&["x"])).unwrap(); // p0's first frame lands
        let inp = ga.fed_input();
        assert_eq!(inp.players.len(), 2);
        assert!(inp.players.iter().all(|p| !p.local));
        assert_eq!(inp.players[1].held, vec![Key::Z]); // our surface at our rank
        assert_eq!(inp.held, vec![Key::X]); // top-level mirrors players[0]
    }

    /// `game::player()` answers the pinned rank, visible to the
    /// program as a drawn prim (the only self-handle lockstep gives).
    #[test]
    fn player_index_reaches_the_program() {
        let src = r##"
use game;
fn draw(w) {
    game::text(0.0px, 0.0px, f"{game::player()}", 10.0px, "#fff");
}
"##;
        let mut ga = Game::compile(src).unwrap();
        let mut a = Rollback::new(1, 3, 4, 0);
        let prims = a.advance(&mut ga, pf(&[]), 0.016).unwrap();
        assert!(!ga.finished, "driver didn't synthesize");
        assert!(format!("{prims:?}").contains("\"1\""), "{prims:?}");
    }

    /// With a delay, our input lands `delay` frames after it's taken,
    /// and the warmup frames before it are neutral and confirmed for
    /// everyone, no peer sends them, so none may stay predicted.
    #[test]
    fn delay_holds_input_and_warmup_is_confirmed() {
        let (mut ga, mut gb) = (game(), game());
        let mut a = Rollback::new(0, 2, 16, 2);
        let mut b = Rollback::new(1, 2, 16, 2);
        let fa = |f: u64| pf(if f % 2 == 0 { &["w"] } else { &[] });
        for f in 0..8u64 {
            a.advance(&mut ga, fa(f), 0.016).unwrap();
            b.advance(&mut gb, pf(&["x"]), 0.016).unwrap();
            // Each side's input for frame f + 2 crosses with no lag: the
            // delay covers it, so nothing past warmup is predicted.
            a.confirm(&mut ga, 1, f + 2, pf(&["x"])).unwrap();
            b.confirm(&mut gb, 0, f + 2, fa(f)).unwrap();
        }
        assert!(
            !b.predicted_at(0, 0) && !b.predicted_at(0, 1),
            "warmup is confirmed"
        );
        assert!(
            (2..8).all(|f| !b.predicted_at(0, f)),
            "the delay covered the wire"
        );
        assert_eq!(b.confirmed(), Some(7));
        for f in 0..8u64 {
            assert_eq!(a.sig_at(f), b.sig_at(f), "frame {f} diverged");
        }
    }

    /// The confirmed watermark stops at the first predicted frame, and
    /// stays there for good once that frame leaves the history.
    #[test]
    fn confirmed_stops_at_the_first_prediction() {
        let mut ga = game();
        let mut a = Rollback::new(0, 2, 4, 0);
        assert_eq!(a.confirmed(), None);
        a.advance(&mut ga, pf(&[]), 0.016).unwrap();
        a.confirm(&mut ga, 1, 0, pf(&["x"])).unwrap();
        assert_eq!(a.confirmed(), Some(0));
        a.advance(&mut ga, pf(&[]), 0.016).unwrap(); // frame 1 predicted
        a.advance(&mut ga, pf(&[]), 0.016).unwrap();
        a.confirm(&mut ga, 1, 2, pf(&["x"])).unwrap();
        assert_eq!(a.confirmed(), Some(0));
        for _ in 0..6 {
            a.advance(&mut ga, pf(&[]), 0.016).unwrap();
        }
        // Frame 1 fell out of the 4-frame window unconfirmed.
        a.confirm(&mut ga, 1, 1, pf(&["x"])).unwrap();
        assert_eq!(a.confirmed(), Some(0));
    }
}
