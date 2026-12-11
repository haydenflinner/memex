//! Gumbel MCTS plays the Clash clone end to end: a generated alphabet
//! of card-slot + deploy-tile moves, the crowns/hp score channels as
//! value, `w.over` as the terminal. The heavy match eval is `#[ignore]`
//! — run it with `--release --ignored`; the smoke test runs in the
//! normal suite.

use literate_eval::explore::Action;
use literate_eval::game::{Ev, Key};
use literate_eval::mcts::{play, BeliefSpec, MctsSpec};

fn clash_src() -> String {
    let own = include_str!("../../../web/games/clash.lina");
    literate_eval::splice_includes(own, crate::shipped)
    .unwrap_or_else(|missing| panic!("clash: missing includes {missing:?}"))
}

/// Field geometry from clash.mimas: FX=460, T=20 px per tile, 18×32
/// tiles; the arena's top edge is FY=44 (y counts down), so row ty's
/// centre sits at 54 + 20·ty. Our half is rows 18..31.
fn click(tx: i32, ty: i32) -> Ev {
    Ev::MouseDown {
        player: 0,
        x: 460.0 + tx as f64 * 20.0 + 10.0,
        y: 54.0 + ty as f64 * 20.0,
        button: "left".into(),
    }
}

/// wait + every hand slot × a tile grid on our half. Each move is
/// "select slot s, click (tx,ty)". The key-down and the click land in
/// the same frame's event batch.
fn clash_actions() -> Vec<Action> {
    let mut acts = vec![Action::Keys(vec![])];
    for slot in 1..=4usize {
        for &ty in &[19, 23, 27, 30] {
            for &tx in &[1, 4, 8, 12, 16] {
                acts.push(Action::Events {
                    held: vec![],
                    evs: vec![
                        Ev::KeyDown {
                            player: 0,
                            key: Key::from_dom(&slot.to_string()),
                        },
                        click(tx, ty),
                    ],
                });
            }
        }
    }
    acts
}

/// Deck-watch for belief channels: `w.decks` holds each side's draw
/// queue (element index = side), the first 4 are the hand. Foe side
/// 1, 8-card cycle. A played card returns after 4 more foe plays.
fn clash_belief() -> BeliefSpec {
    BeliefSpec {
        watch: vec!["w.decks".into()],
        foe: 1.0,
        hand: 4,
        deck: 8,
    }
}

/// The team a bot side id names in clash's `w.objs`/`w.units` filters,
/// side ids are the per-side array slots (blue 0, red 1).
fn team(side: i64) -> &'static str {
    if side == 0 {
        "Blue"
    } else {
        "Red"
    }
}

/// ME-minus-FOE value: crowns dominate, structure hp is the shaping,
/// a little for banked elixir. `me` = the side we score for (1 gives
/// the foe's-perspective mirror for self-play).
fn clash_score(me: i64) -> Vec<(f64, String)> {
    let foe = 1 - me;
    let (mt, ft) = (team(me), team(foe));
    vec![
        (4.0, format!("w.crowns.{me}")),
        (-4.0, format!("w.crowns.{foe}")),
        (0.001, format!("sum:w.objs.side={mt}.*.hp")),
        (-0.001, format!("sum:w.objs.side={ft}.*.hp")),
        (0.05, format!("w.elixir.{me}")),
    ]
}

/// The puppet channel: the patched source compiles, a queued
/// `[h, tx, ty]` lands as a real deck play (deck-diff sees it), and
/// the scripted `ai_step` stays silent while the foe is puppeted.
#[test]
fn clash_selfplay_puppet_moves() {
    use literate_eval::game::{Game, Input};
    let mut g = Game::compile(&clash_selfplay_src()).unwrap();
    g.set_rng_seed(7);
    g.deck_watch = clash_belief().watch;
    g.play_hand = clash_belief().hand;
    // One frame first so `w` exists, then baseline the hand BEFORE
    // the queued play lands (a post-play "baseline" would swallow it).
    g.feed_and_frame(Default::default(), vec![]).unwrap();
    g.observe();
    g.set_bot_puppet(1, true);
    g.queue_bot(1, [0.0, 8.5, 12.5]); // hand slot 0 (giant) at a foe tile
    let frame = Input {
        dt: 1.0 / 60.0,
        ..Default::default()
    };
    // Past the scripted AI's first proactive tick (~372 f): every foe
    // play must be ours, the puppet replaced ai_step.
    for _ in 0..500 {
        if g.feed_and_frame(frame.clone(), vec![]).is_err() {
            break;
        }
        g.observe();
    }
    let foe: Vec<f64> = g
        .plays
        .iter()
        .filter(|(s, _)| *s == 1.0)
        .map(|(_, c)| *c)
        .collect();
    assert_eq!(foe.len(), 1, "only the queued play: {foe:?}");
    assert_eq!(foe[0], 4.0, "queued slot 0 was the giant");
}

/// The self-play variant: the foe's scripted `ai_step` stays as the
/// non-puppet fallback, and a per-frame `game::bot_take` poll plays
/// queued `[h, tx, ty]` moves for puppeted sides. The host drives
/// an opponent with zero changes to the shipped .mimas. `bot_pend`
/// holds a popped move until `play` can afford it (play() returning
/// false would otherwise silently eat the pick).
fn clash_selfplay_src() -> String {
    let s = clash_src();
    let field = "    sel: int,                       // selected hand index, -1 = none";
    let init = "        sel = -1, crowns = [0, 0], ai_t = 1.5s, next_id = 1,";
    let tick = "    w.ai_t -= dt;\n    if w.ai_t <= 0.0s {\n        w.ai_t = 1.3s;\n        ai_step(w);\n    }";
    for needle in [field, init, tick] {
        assert!(s.contains(needle), "clash: patch anchor drifted: {needle}");
    }
    s.replace(
        field,
        "    sel: int,                       // selected hand index, -1 = none\n    bot_pend: [[float]],            // self-play: queued move awaiting afford",
    )
    .replace(
        init,
        "        sel = -1, crowns = [0, 0], ai_t = 1.5s, next_id = 1,\n        bot_pend = [[], []],",
    )
    .replace(
        tick,
        "    w.ai_t -= dt;\n    if w.ai_t <= 0.0s {\n        w.ai_t = 1.3s;\n        if !game::bot_puppet(slot(FOE).to_float()) { ai_step(w); }\n    }\n    bot_ai_step(w, slot(ME));\n    bot_ai_step(w, slot(FOE));",
    ) + "\n// Host-driven self-play hook: consume one queued\n// `game::bot_take` play per frame for puppeted sides.\n// bot_pend keeps a popped move until play() can afford it.\n// The wire channel is plain floats; tile-typing happens at the play().\nfn bot_ai_step(w: W, side: int) {\n    if w.bot_pend[side].len() == 0 {\n        let m = game::bot_take(side.to_float());\n        if m[0] >= 0.0 { w.bot_pend[side] = m; }\n    }\n    if w.bot_pend[side].len() > 0 {\n        let m = w.bot_pend[side];\n        if play(w, if side == 0 { ME } else { FOE }, m[0].to_int(), m[1] * 1.0tile, m[2] * 1.0tile) { w.bot_pend[side] = []; }\n    }\n}\n"
}

/// The `game::bot_take` encoding for the same alphabet: action index
/// → `[hand, tx, ty]` `play` args (tile centres, like our clicks), or
/// None for wait. Foe rows mirror ours across the 32-row field.
#[cfg(feature = "bot")]
fn clash_plays(side: i64) -> Vec<Option<[f64; 3]>> {
    let rows: &[i32] = if side == 0 {
        &[19, 23, 27, 30]
    } else {
        &[12, 8, 4, 1]
    };
    let mut plays = vec![None];
    for slot in 1..=4usize {
        for &ty in rows {
            for &tx in &[1, 4, 8, 12, 16] {
                plays.push(Some([slot as f64 - 1.0, tx as f64 + 0.5, ty as f64 + 0.5]));
            }
        }
    }
    plays
}

/// The score/terminal channels read live `w` state through `sample`'s
/// filter+aggregate path syntax, and one committed MCTS move runs
/// without faulting.
#[test]
fn clash_channels_and_one_move() {
    let src = clash_src();
    let spec = MctsSpec {
        actions: clash_actions(),
        hold: 30,
        sims: 16,
        top_k: 8,
        moves: 1,
        rollout: 0,
        score: clash_score(0),
        terminal: vec!["w.over".into()],
        belief: Some(clash_belief()),
        ..Default::default()
    };
    let mut g = literate_eval::game::Game::compile(&src).unwrap();
    g.feed_and_frame(Default::default(), vec![]).unwrap();
    let s = g.sample(&[
        "w.over".into(),
        "w.elixir.0".into(),
        "count:w.units.side=Red.*".into(),
        "sum:w.objs.side=Red.*.hp".into(),
    ]);
    assert_eq!(s[0], Some(0.0));
    assert_eq!(s[2], Some(0.0), "no foe units at t=0");
    assert!(s[3].unwrap() > 0.0, "foe towers are up");

    let p = play(&src, &spec).unwrap();
    assert!(p.error.is_none(), "{:?}", p.error);
    assert_eq!(p.tape.len(), 1);
    assert_eq!(p.moves[0].pi.len(), p.moves[0].q.len());
    assert!(p.moves[0].pi.iter().sum::<f64>() > 0.99);
}

/// A variant `w.over` samples as its declaration ordinal. `Playing` is
/// 0 (falsy, the terminal channel keeps rolling), a decided variant is
/// nonzero. This is what lets an enum `over` field stand in for the int
/// flag MCTS channels were built for.
#[test]
fn over_variant_samples_as_ordinal() {
    let src = r##"use game;

enum Out { Playing, Won { t: float }, Draw }
struct W { over: Out }

fn init() -> W { W { over = Out::Playing } }
fn tick(w: W, inp: Input, evs: [Ev]) -> W {
    if inp.mouse_down { w.over = Out::Won { t = 1.0 } }
    w
}
fn draw(w: W) {}
"##;
    let mut g = literate_eval::game::Game::compile(src).unwrap();
    g.feed_and_frame(Default::default(), vec![]).unwrap();
    // the synthesized driver holds the world as `__w`
    assert_eq!(g.sample(&["__w.over".into()])[0], Some(0.0));
    let inp = literate_eval::game::Input {
        mouse_down: true,
        ..Default::default()
    };
    g.feed_and_frame(inp, vec![]).unwrap();
    assert_eq!(g.sample(&["__w.over".into()])[0], Some(1.0));
}

/// The belief feed: `observe` reads plays straight off the deck (a
/// card leaving the hand zone is a play) and `belief:` channels turn
/// the log into the cycle model: seen ≥1 for a card the foe played,
/// since/avail in range, plays counted.
#[test]
fn clash_belief_tracks_foe_plays() {
    let src = clash_src();
    let mut g = literate_eval::game::Game::compile(&src).unwrap();
    g.set_rng_seed(7);
    g.deck_watch = clash_belief().watch;
    g.play_hand = clash_belief().hand;
    let frame = literate_eval::game::Input {
        dt: 1.0 / 60.0,
        ..Default::default()
    };
    // The foe AI's proactive push fires at elixir ≥ 7 (~6.2 s ≈ 372
    // frames); 600 frames is comfortably past it.
    for _ in 0..600 {
        if g.feed_and_frame(frame.clone(), vec![]).is_err() {
            break;
        }
        g.observe();
    }
    let foe: Vec<f64> = g
        .plays
        .iter()
        .filter(|(s, _)| *s == 1.0)
        .map(|(_, c)| *c)
        .collect();
    assert!(!foe.is_empty(), "no foe plays observed: {:?}", g.plays);
    // Exact play detection: the foe AI's first proactive card is its
    // giant (deck card 4).
    assert_eq!(foe[0], 4.0, "first foe play: {:?}", g.plays);
    let c = foe[0] as i64;
    let spec = MctsSpec {
        features: vec![
            format!("belief:seen:1:{c}"),
            format!("belief:since:1:{c}"),
            format!("belief:avail:1:{c}"),
            "belief:plays:1".into(),
        ],
        belief: Some(clash_belief()),
        ..Default::default()
    };
    let v = literate_eval::mcts::eval_features(&mut g, &spec);
    eprintln!("foe plays {foe:?} → beliefs for card {c}: {v:?}");
    assert!(v[0] >= 1.0, "card {c} was played but seen={}", v[0]);
    assert!((0.0..=1.0).contains(&v[1]) && (0.0..=1.0).contains(&v[2]));
    assert!(v[3] > 0.0);
}

/// A committed deploy action must actually select+play the card:
/// after enough wait for elixir, forcing slot-1 deploys spends elixir
/// and puts units on the field.
#[test]
fn clash_deploy_action_lands() {
    let src = clash_src();
    let acts = clash_actions();
    // wait one move (30 frames = 0.5s (elixir starts at 5), then
    // commit slot-1 tile (8,19)) action index 1+0*4... layout: slot 1
    // owns indices 1..=20, (ty=19 row, tx=1..16 step) → find it.
    let deploy = 1 + 2; // slot 1, ty=19 row, tx=8 (col 2)
    // wait → deploy → two more waits to clear DEPLOY_T before sampling
    let tape = vec![0, deploy, 0, 0];
    let mut g = literate_eval::explore::replay(&src, &acts, &tape, 30, 0, literate_eval::game::Secs(1.0 / 60.0)).unwrap();
    let s = g.sample(&["w.elixir.0".into(), "count:w.units.side=Blue.*".into()]);
    assert!(s[1].unwrap() > 0.0, "deploy didn't land: {s:?}");
}

#[test]
#[ignore]
fn clash_mcts_vs_builtin_ai() {
    let src = clash_src();
    let acts = clash_actions();
    let score = clash_score(0);
    let mut wins = 0;
    let n_seeds = 3;
    for seed in 0..n_seeds {
        let spec = MctsSpec {
            actions: acts.clone(),
            hold: 60,
            sims: 32,
            top_k: 8,
            moves: 300,
            rollout: 2,
            score: score.clone(),
            terminal: vec!["w.over".into()],
            seed,
            belief: Some(clash_belief()),
            ..Default::default()
        };
        let p = play(&src, &spec).unwrap();
        let mut g = literate_eval::explore::replay(&src, &acts, &p.tape, spec.hold, seed, spec.dt).unwrap();
        let over = g.sample(&["w.over".into()])[0].unwrap_or(0.0);
        eprintln!(
            "seed {seed}: moves={} expanded={} score={:.2} over={over}",
            p.tape.len(),
            p.expanded,
            p.score
        );
        assert!(p.error.is_none(), "{:?}", p.error);
        if over == 1.0 {
            wins += 1;
        }
    }
    eprintln!("MCTS wins {wins}/{n_seeds}");
}

/// Public-information feature paths for the distilled net: clock,
/// elixir, crowns, selected slot, my full deck order, unit counts and
/// a per-card histogram of what each side has ON THE FIELD (the honest
/// part of "track the opponent's hand", units are visible; the undealt
/// deck is not). No `w.decks.1.*`, no foe elixir.
#[cfg(feature = "bot")]
fn clash_features(me: i64) -> Vec<String> {
    let foe = 1 - me;
    let (mt, ft) = (team(me), team(foe));
    let mut f = vec![
        "w.t".into(),
        format!("w.elixir.{me}"),
        format!("w.crowns.{me}"),
        format!("w.crowns.{foe}"),
        "w.sel".into(),
        format!("count:w.units.side={mt}.*"),
        format!("count:w.units.side={ft}.*"),
        format!("sum:w.objs.side={mt}.*.hp"),
        format!("sum:w.objs.side={ft}.*.hp"),
    ];
    for i in 0..8 {
        f.push(format!("w.decks.{me}.{i}"));
    }
    for c in 0..20 {
        f.push(format!("count:w.units.side={mt}.card={c}.*"));
    }
    for c in 0..20 {
        f.push(format!("count:w.units.side={ft}.card={c}.*"));
    }
    // Belief channels (31 cards): the observed-play cycle model,
    // `avail` is "probably in the opponent's hand right now", `since`
    // how deep in the cycle it is, `seen` the running count. This is
    // what lets the net learn "they already burned skarmy — the log
    // lands". Role-relative, so one net plays either seat.
    f.push(format!("belief:plays:{foe}"));
    for c in 0..31 {
        f.push(format!("belief:avail:{foe}:{c}"));
    }
    for c in 0..31 {
        f.push(format!("belief:since:{foe}:{c}"));
    }
    for c in 0..31 {
        f.push(format!("belief:seen:{foe}:{c}"));
    }
    f
}

/// Commit argmax(net) every `hold` frames, no search. Returns
/// (w.over, score) replayed from the committed tape.
#[cfg(feature = "bot")]
fn net_only_eval(
    src: &str,
    acts: &[Action],
    spec: &MctsSpec,
    net: &literate_eval::bot::PolicyNet,
    norm: &literate_eval::bot::BotNorm,
    max_moves: usize,
    seed: u64,
) -> (f64, f64) {
    use literate_eval::explore::segment;
    use literate_eval::game::{Game, Key};
    let device = literate_eval::bot::infer_device();
    let mut g = Game::compile(src).unwrap();
    g.set_rng_seed(seed);
    g.deck_watch = clash_belief().watch;
    g.play_hand = clash_belief().hand;
    g.feed_and_frame(Default::default(), vec![]).unwrap();
    g.observe();
    let mut tape = Vec::new();
    let mut last = None;
    for _ in 0..max_moves {
        let over = g.sample(&["w.over".into()])[0].unwrap_or(0.0);
        if over > 0.0 || g.finished {
            break;
        }
        let x = literate_eval::mcts::eval_features(&mut g, spec);
        let logits = net.infer_logits(&device, &x, norm);
        let a = logits
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        tape.push(a);
        for (i, e) in segment(acts, last, a, spec.hold, spec.dt) {
            if g.feed_and_frame(i, e).is_err() {
                break;
            }
            g.observe();
        }
        last = Some(a);
    }
    let over = g.sample(&["w.over".into()])[0].unwrap_or(0.0);
    let score = clash_score(0)
        .iter()
        .map(|(w, _)| w)
        .zip(
            g.sample(
                &clash_score(0)
                    .iter()
                    .map(|(_, p)| p.clone())
                    .collect::<Vec<_>>(),
            ),
        )
        .map(|(w, v)| w * v.unwrap_or(0.0))
        .sum();
    (over, score)
}

/// Distillation eval: teacher games → tiny MLP → play net-only and
/// net-prior-MCTS matches. `cargo test -p literate-eval --release
/// --features bot --test it -- --ignored --nocapture clash::`.
#[cfg(feature = "bot")]
#[test]
#[ignore]
fn clash_distill_eval() {
    use literate_eval::bot::{distill, DistillSpec, PolicyNet};
    let src = clash_src();
    let acts = clash_actions();
    let feats = clash_features(0);
    let base = MctsSpec {
        actions: acts.clone(),
        hold: 60,
        sims: 32,
        top_k: 8,
        moves: 300,
        rollout: 2,
        score: clash_score(0),
        terminal: vec!["w.over".into()],
        features: feats.clone(),
        belief: Some(clash_belief()),
        ..Default::default()
    };
    let d = distill(
        &src,
        &DistillSpec {
            mcts: base.clone(),
            matches: 2,
            selfplay: None,
            hidden: 64,
            epochs: 40,
            batch: 64,
            lr: 3e-3,
        },
    )
    .unwrap();
    eprintln!(
        "distilled: {} samples, {} feats -> {} actions, losses [{:.3} .. {:.3}]",
        d.samples,
        d.in_dim,
        d.out_dim,
        d.losses.first().copied().unwrap_or(f64::NAN),
        d.losses.last().copied().unwrap_or(f64::NAN),
    );
    let device = literate_eval::bot::infer_device();
    let net = PolicyNet::load_bytes(&device, &d.weights, d.in_dim, d.out_dim, d.hidden).unwrap();

    // Net only (no search): argmax per move.
    for seed in 10..12 {
        let (over, score) = net_only_eval(&src, &acts, &base, &net, &d.norm, 300, seed);
        eprintln!("net-only seed {seed}: over={over} score={score:.2}");
    }

    // Net as the learned prior inside the same search.
    let net2 = &net;
    let norm2 = &d.norm;
    let device2 = &device;
    let spec2 = base.clone();
    let mut prior = move |g: &mut literate_eval::game::Game| -> Vec<f64> {
        let x = literate_eval::mcts::eval_features(g, &spec2);
        net2.infer_logits(device2, &x, norm2)
    };
    for seed in 20..23 {
        let mut spec = base.clone();
        spec.seed = seed;
        let p =
            literate_eval::mcts::play_with(&src, &spec, Some(Box::new(&mut prior))).unwrap();
        let mut g =
            literate_eval::explore::replay(&src, &acts, &p.tape, spec.hold, spec.seed, spec.dt).unwrap();
        let over = g.sample(&["w.over".into()])[0].unwrap_or(0.0);
        eprintln!(
            "net-prior MCTS seed {seed}: moves={} score={:.2} over={over}",
            p.tape.len(),
            p.score
        );
    }
}

/// Iterated distillation: round 0 distills vs the scripted AI, round 1
/// re-distills on self-play matches (MCTS(gen0 prior) as ME vs gen0
/// argmax as the puppeted FOE) then a net-vs-net head-to-head plus
/// net-only-vs-scripted for both generations. Report only; no asserts
/// on who wins (that's the experiment).
/// `cargo test -p literate-eval --release --features bot --test it --
/// --ignored --nocapture clash::clash_selfplay_eval`.
#[cfg(feature = "bot")]
#[test]
#[ignore]
fn clash_selfplay_eval() {
    use literate_eval::bot::{distill, DistillSpec, PolicyNet, PrevNet, SelfPlay};
    let src = clash_src();
    let acts = clash_actions();
    let feats = clash_features(0);
    let base = MctsSpec {
        actions: acts.clone(),
        hold: 60,
        sims: 32,
        top_k: 8,
        moves: 300,
        rollout: 2,
        score: clash_score(0),
        terminal: vec!["w.over".into()],
        features: feats.clone(),
        belief: Some(clash_belief()),
        ..Default::default()
    };

    // Round 0: teacher vs the scripted AI.
    let d0 = distill(
        &src,
        &DistillSpec {
            mcts: base.clone(),
            matches: 2,
            selfplay: None,
            hidden: 64,
            epochs: 40,
            batch: 64,
            lr: 3e-3,
        },
    )
    .unwrap();
    eprintln!("gen0: {} samples", d0.samples);

    // Round 1: self-play, MCTS with the gen0 prior vs the gen0 net
    // itself as the puppeted foe. The foe spec is the same alphabet
    // with role-relative (mirrored) features.
    let sp = SelfPlay {
        src: clash_selfplay_src(),
        foe: MctsSpec {
            features: clash_features(1),
            belief: Some(clash_belief()),
            ..Default::default()
        },
        plays: clash_plays(1),
        side: 1.0,
        gen: Some(PrevNet::from(&d0)),
    };
    let d1 = distill(
        &src,
        &DistillSpec {
            mcts: base.clone(),
            matches: 2,
            selfplay: Some(sp),
            hidden: 64,
            epochs: 40,
            batch: 64,
            lr: 3e-3,
        },
    )
    .unwrap();
    eprintln!("gen1: {} samples", d1.samples);

    let device = literate_eval::bot::infer_device();
    let net0 = PolicyNet::load_bytes(&device, &d0.weights, d0.in_dim, d0.out_dim, d0.hidden)
        .unwrap();
    let net1 = PolicyNet::load_bytes(&device, &d1.weights, d1.in_dim, d1.out_dim, d1.hidden)
        .unwrap();

    // Each gen net-only vs the scripted AI (the fixed benchmark).
    for (tag, net, norm) in [("gen0", &net0, &d0.norm), ("gen1", &net1, &d1.norm)] {
        for seed in 30..32 {
            let (over, score) = net_only_eval(&src, &acts, &base, net, norm, 300, seed);
            eprintln!("{tag} net-only vs scripted seed {seed}: over={over} score={score:.2}");
        }
    }

    // Head-to-head: gen1 argmax (side 0) vs gen0 argmax (puppeted 1).
    for seed in 40..42 {
        let (over, score) = h2h_match(&acts, &base, &net1, &d1.norm, &net0, &d0.norm, 300, seed);
        eprintln!("h2h gen1-vs-gen0 seed {seed}: over={over} score={score:.2}");
    }
}

/// Mirrored spec the puppeted foe reads. Same alphabet, role-relative
/// features (its "me" is side 1).
#[cfg(feature = "bot")]
fn clash_foe_spec() -> MctsSpec {
    MctsSpec {
        features: clash_features(1),
        belief: Some(clash_belief()),
        ..Default::default()
    }
}

/// Net-vs-net match: `me` argmax drives side 0 via inputs, `foe` argmax
/// is the puppeted side 1 through `bot_take`. One pick per
/// hold-segment, the same cadence the MCTS driver uses. Returns
/// (w.over, side-0 score).
#[cfg(feature = "bot")]
#[allow(clippy::too_many_arguments)]
fn h2h_match(
    acts: &[Action],
    me_spec: &MctsSpec,
    me: &literate_eval::bot::PolicyNet,
    me_norm: &literate_eval::bot::BotNorm,
    foe: &literate_eval::bot::PolicyNet,
    foe_norm: &literate_eval::bot::BotNorm,
    max_moves: usize,
    seed: u64,
) -> (f64, f64) {
    use literate_eval::explore::segment;
    use literate_eval::game::{Game, Key};
    let device = literate_eval::bot::infer_device();
    let foe_spec = clash_foe_spec();
    let foe_plays = clash_plays(1);
    let mut g = Game::compile(&clash_selfplay_src()).unwrap();
    g.set_rng_seed(seed);
    g.deck_watch = clash_belief().watch;
    g.play_hand = clash_belief().hand;
    g.set_bot_puppet(1, true);
    g.feed_and_frame(Default::default(), vec![]).unwrap();
    g.observe();
    let mut last = None;
    for _ in 0..max_moves {
        if g.finished || g.sample(&["w.over".into()])[0].unwrap_or(0.0) > 0.0 {
            break;
        }
        if g.bot_idle(1) {
            let fx = literate_eval::mcts::eval_features(&mut g, &foe_spec);
            let fl = foe.infer_logits(&device, &fx, foe_norm);
            if let Some((fa, _)) = fl.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) {
                if let Some(t) = foe_plays.get(fa).copied().flatten() {
                    g.queue_bot(1, t);
                }
            }
        }
        let x = literate_eval::mcts::eval_features(&mut g, me_spec);
        let logits = me.infer_logits(&device, &x, me_norm);
        let (a, _) = logits
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        for (i, e) in segment(acts, last, a, me_spec.hold, me_spec.dt) {
            if g.feed_and_frame(i, e).is_err() || g.finished {
                break;
            }
            g.observe();
        }
        last = Some(a);
    }
    let over = g.sample(&["w.over".into()])[0].unwrap_or(0.0);
    let score: f64 = clash_score(0)
        .iter()
        .map(|(w, _)| w)
        .zip(
            g.sample(
                &clash_score(0)
                    .iter()
                    .map(|(_, p)| p.clone())
                    .collect::<Vec<_>>(),
            ),
        )
        .map(|(w, v)| w * v.unwrap_or(0.0))
        .sum();
    (over, score)
}

/// Iterated distillation over generations: keep every gen's weights at
/// `bots/clash/gen-N.json` (a `PrevNet` record, resumable: the loop
/// continues from the highest saved gen), elo-score each new gen
/// against its parent, and net-only-eval it vs the scripted AI.
/// `cargo test -p literate-eval --release --features bot --test it --
/// --ignored --nocapture clash::clash_selfplay_generations`. Rounds: CLASH_GENS
/// (default 4).
#[cfg(feature = "bot")]
#[test]
#[ignore]
fn clash_selfplay_generations() {
    use literate_eval::bot::{distill, DistillSpec, PolicyNet, PrevNet, SelfPlay};
    let src = clash_src();
    let acts = clash_actions();
    let base = MctsSpec {
        actions: acts.clone(),
        hold: 60,
        sims: 32,
        top_k: 8,
        moves: 300,
        rollout: 2,
        score: clash_score(0),
        terminal: vec!["w.over".into()],
        features: clash_features(0),
        belief: Some(clash_belief()),
        ..Default::default()
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bots/clash");
    std::fs::create_dir_all(&dir).unwrap();
    // Resume from the highest saved generation.
    let mut start = 0usize;
    let mut prev: Option<PrevNet> = None;
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(n) = name
            .strip_prefix("gen-")
            .and_then(|s| s.strip_suffix(".json"))
            .and_then(|s| s.parse::<usize>().ok())
        {
            if n >= start {
                start = n + 1;
                prev = Some(
                    serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap(),
                );
            }
        }
    }
    if let Some(p) = &prev {
        eprintln!("resuming from gen{} (in_dim={})", start - 1, p.in_dim);
    }
    let rounds = std::env::var("CLASH_GENS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(4);
    let mut elo: std::collections::BTreeMap<String, f64> = Default::default();
    for g in start..start + rounds {
        let mut spec = base.clone();
        spec.seed = spec.seed.wrapping_add(g as u64 * 977);
        let d = distill(
            &src,
            &DistillSpec {
                mcts: spec.clone(),
                matches: 2,
                selfplay: prev.as_ref().map(|p| SelfPlay {
                    src: clash_selfplay_src(),
                    foe: clash_foe_spec(),
                    plays: clash_plays(1),
                    side: 1.0,
                    gen: Some(p.clone()),
                }),
                hidden: 64,
                epochs: 40,
                batch: 64,
                lr: 3e-3,
            },
        )
        .unwrap();
        let device = literate_eval::bot::infer_device();
        let net =
            PolicyNet::load_bytes(&device, &d.weights, d.in_dim, d.out_dim, d.hidden).unwrap();
        let (over, score) = net_only_eval(&src, &acts, &base, &net, &d.norm, 300, 30);
        eprintln!(
            "gen{g}: samples={} vs-scripted over={over} score={score:.2}",
            d.samples
        );
        if let Some(p) = &prev {
            let pnet = PolicyNet::load_bytes(&device, &p.weights, p.in_dim, p.out_dim, p.hidden)
                .unwrap();
            let (over2, score2) =
                h2h_match(&acts, &spec, &net, &d.norm, &pnet, &p.norm, 300, 40);
            let me_tag = format!("gen{g}");
            let fo_tag = format!("gen{}", g - 1);
            let ra = *elo.get(&me_tag).unwrap_or(&1000.0);
            let rb = *elo.get(&fo_tag).unwrap_or(&1000.0);
            let ea = 1.0 / (1.0 + 10f64.powf((rb - ra) / 400.0));
            let sa = if over2 == 1.0 {
                1.0
            } else if over2 == 2.0 {
                0.0
            } else {
                0.5
            };
            let k = 32.0;
            let r_me = ra + k * (sa - ea);
            let r_fo = rb + k * ((1.0 - sa) - (1.0 - ea));
            elo.insert(me_tag.clone(), r_me);
            elo.insert(fo_tag.clone(), r_fo);
            eprintln!(
                "  h2h vs gen{g0}: over={over2} score={score2:.2} elo {me_tag}={r_me:.0} {fo_tag}={r_fo:.0}",
                g0 = g - 1,
            );
        }
        let p = PrevNet::from(&d);
        std::fs::write(
            dir.join(format!("gen-{g}.json")),
            serde_json::to_string_pretty(&p).unwrap(),
        )
        .unwrap();
        prev = Some(p);
    }
    eprintln!("elo ladder: {:?}", elo);
}
/// Record roundtrip: a distilled record must reload to bit-identical
/// logits (guards against silently-empty records, and `Param` clone
/// re-rolls uninitialized params, so materialize before cloning).
#[cfg(feature = "bot")]
#[test]
fn clash_record_roundtrip() {
    use burn::module::Module;
    use literate_eval::bot::{infer_device, PolicyNet};
    let device = infer_device();
    let net = PolicyNet::init(&device, 4, 3, 8);
    let x = burn::tensor::Tensor::<2>::from_floats([[1.0f32, 2.0, 3.0, 4.0]], &device);
    let (ref_pi, _) = net.forward(x.clone()); // materializes lazy params
    let bytes = net.clone().into_record().into_bytes().unwrap().to_vec();
    let loaded = PolicyNet::load_bytes(&device, &bytes, 4, 3, 8).unwrap();
    let (got_pi, _) = loaded.forward(x);
    let diff: f32 = (ref_pi - got_pi).abs().max().into_scalar::<f32>();
    assert_eq!(diff, 0.0, "record roundtrip changed logits: {bytes:?}");
}
