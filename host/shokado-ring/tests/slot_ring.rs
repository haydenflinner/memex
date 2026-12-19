//! The fenced slot ring, the named persistent buffers, the pass graph and
//! the layout hot swap, with plain-number fences and no GPU.
//!
//!   cargo test --locked -p shokado-ring
//!
//! The cases follow `host/web/test/slotring_kit.test.lina` one for one.
//! `trace_matches_the_lina_kit` runs the same calls as the Lina suite's
//! `parity_trace` and expects the same fault codes.

// r[verify bento.ring.lifecycle]
// r[verify bento.ring.fence]
// r[verify bento.ring.backpressure]
// r[verify bento.ring.high-water]
// r[verify bento.ring.topology]
// r[verify bento.ring.feedback]
// r[verify bento.ring.hotswap]
// r[verify bento.ring.stale]
// r[verify bento.ring.validate]
// r[verify bento.ring.parity]

use shokado_ring::*;

fn inst() -> RingLayout {
    RingLayout::new("Inst", 16, &["records"])
}

fn tri() -> RingLayout {
    RingLayout::new("Tri", 12, &["records", INDEX_BUFFER])
}

/// A valid instance draw of `n` records in the ring's current layout.
fn good(r: &Ring, n: u64) -> DrawDesc {
    DrawDesc {
        topology: Topology::Instances,
        indexed: false,
        vertex_count: n,
        spans: vec![DrawSpan::new("records", 0, n * r.layout().stride)],
        indices: vec![],
        first: 0,
        count: n,
    }
}

/// An indexed triangle draw of `n` vertices with `ix`.
fn tris(n: u64, ix: &[u32]) -> DrawDesc {
    DrawDesc {
        topology: Topology::Triangles,
        indexed: true,
        vertex_count: n,
        spans: vec![
            DrawSpan::new("records", 0, n * 12),
            DrawSpan::new(INDEX_BUFFER, 128, ix.len() as u64 * INDEX_BYTES),
        ],
        indices: ix.to_vec(),
        first: 0,
        count: ix.len() as u64,
    }
}

/// Writes and publishes one good frame of `n` records; gives the slot.
fn put(r: &mut Ring, n: u64) -> usize {
    let lease = r.begin_write(n * r.layout().stride).expect("a free slot");
    let d = good(r, n);
    r.publish(lease.slot, &d).expect("a good publish");
    lease.slot
}

fn states(r: &Ring) -> String {
    r.states()
        .iter()
        .map(|s| s.name())
        .collect::<Vec<_>>()
        .join(",")
}

fn code<T>(res: &Result<T, RingError>) -> &'static str {
    match res {
        Ok(_) => "ok",
        Err(e) => e.code(),
    }
}

/// A small linear congruential generator, the same as the Lina suite's.
fn next_seed(seed: u64) -> u64 {
    (seed * 1103515245 + 12345) % 2147483648
}

// ── Lifecycle ────────────────────────────────────────────────────────

#[test]
fn fresh_ring_is_free_with_at_least_two_slots() {
    let r = Ring::new(3, inst());
    assert_eq!(states(&r), "free,free,free");
    assert_eq!(r.generation(), 0);
    assert_eq!(r.check(), Ok(()));
    assert_eq!(Ring::new(1, inst()).slots().len(), 2);
    assert_eq!(Ring::new(0, inst()).slots().len(), 2);
}

#[test]
fn lifecycle_walks_free_writing_published_in_flight_free() {
    let mut r = Ring::new(2, inst());
    let mut seen = Vec::new();
    let lease = r.begin_write(64).unwrap();
    seen.push(states(&r));
    let d = good(&r, 4);
    r.publish(lease.slot, &d).unwrap();
    seen.push(states(&r));
    r.pin(1).unwrap();
    seen.push(states(&r));
    put(&mut r, 4);
    seen.push(states(&r));
    r.complete(1).unwrap();
    seen.push(states(&r));
    assert_eq!(
        seen,
        [
            "writing,free",
            "published,free",
            "in_flight,free",
            "in_flight,published",
            "free,published"
        ]
    );
}

#[test]
fn publish_needs_a_writing_slot() {
    let mut r = Ring::new(2, inst());
    let d = good(&r, 1);
    assert_eq!(
        r.publish(0, &d),
        Err(RingError::NotWriting {
            slot: 0,
            state: SlotState::Free
        })
    );
    put(&mut r, 1);
    r.pin(1).unwrap();
    assert_eq!(
        r.publish(0, &d),
        Err(RingError::NotWriting {
            slot: 0,
            state: SlotState::InFlight
        })
    );
    assert_eq!(r.publish(7, &d), Err(RingError::NoSlot { slot: 7 }));
    assert_eq!(r.stats().refused, 2);
}

#[test]
fn acquire_refuses_writing_current_and_in_flight_slots() {
    let mut r = Ring::new(3, inst());
    let w = r.begin_write(16).unwrap();
    assert_eq!(
        r.begin_write_at(w.slot, 16),
        Err(RingError::SlotBusy {
            slot: 0,
            state: SlotState::Writing
        })
    );
    let c = put(&mut r, 1);
    assert_eq!(
        r.begin_write_at(c, 16),
        Err(RingError::SlotBusy {
            slot: 1,
            state: SlotState::Published
        })
    );
    r.pin(1).unwrap();
    assert_eq!(
        r.begin_write_at(c, 16),
        Err(RingError::SlotBusy {
            slot: 1,
            state: SlotState::InFlight
        })
    );
    assert_eq!(r.begin_write_at(9, 16), Err(RingError::NoSlot { slot: 9 }));
    assert_eq!(r.begin_write_at(2, 16).map(|l| l.slot), Ok(2));
}

#[test]
fn abandon_returns_a_writing_slot() {
    let mut r = Ring::new(2, inst());
    let lease = r.begin_write(16).unwrap();
    assert_eq!(r.abandon(lease.slot), Ok(()));
    assert_eq!(states(&r), "free,free");
    assert_eq!(code(&r.abandon(lease.slot)), "not_writing");
    assert_eq!(code(&r.abandon(5)), "no_slot");
}

#[test]
fn retire_refuses_current_free_and_unfenced_slots() {
    let mut r = Ring::new(3, inst());
    let a = put(&mut r, 1);
    r.pin(1).unwrap();
    put(&mut r, 1);
    let current = r.current().unwrap();
    assert_eq!(r.retire(current), Err(RingError::RetireCurrent { slot: 1 }));
    assert_eq!(
        r.retire(a),
        Err(RingError::FenceNotReached {
            slot: 0,
            read: 1,
            completed: 0
        })
    );
    assert_eq!(
        r.retire(2),
        Err(RingError::NotInFlight {
            slot: 2,
            state: SlotState::Free
        })
    );
    // A signal moves the fence but frees nothing by itself.
    r.signal(1).unwrap();
    assert_eq!(states(&r), "in_flight,published,free");
    assert!(!r.settled());
    assert_eq!(r.retire(a), Ok(()));
    assert_eq!(states(&r), "free,published,free");
    assert_eq!(r.stats().retired, 1);
    assert!(r.settled());
}

// ── Fences ──────────────────────────────────────────────────────────

#[test]
fn pins_are_monotonic_and_last_read_only_grows() {
    let mut r = Ring::new(2, inst());
    assert_eq!(code(&r.pin(1)), "nothing_published");
    let c = put(&mut r, 1);
    assert!(r.pin(3).is_ok());
    assert!(r.pin(3).is_ok(), "one frame pins the slot twice");
    assert_eq!(
        r.pin(2),
        Err(RingError::FenceRegressed {
            slot: 0,
            fence: 2,
            submitted: 3
        })
    );
    assert_eq!(r.slot(c).unwrap().last_read, 3);
    assert!(r.pin(5).is_ok());
    assert_eq!(r.slot(c).unwrap().last_read, 5);
    r.complete(4).unwrap();
    assert_eq!(
        r.pin(4),
        Err(RingError::FenceRegressed {
            slot: 0,
            fence: 4,
            submitted: 5
        })
    );
    r.complete(5).unwrap();
    assert_eq!(
        r.pin(5),
        Err(RingError::FenceComplete {
            slot: 0,
            fence: 5,
            completed: 5
        })
    );
    assert!(r.pin(6).is_ok());
}

#[test]
fn complete_ignores_a_late_fence_and_refuses_one_ahead() {
    let mut r = Ring::new(2, inst());
    put(&mut r, 1);
    r.pin(4).unwrap();
    assert_eq!(
        r.complete(5),
        Err(RingError::FenceAhead {
            fence: 5,
            submitted: 4
        })
    );
    assert!(r.complete(4).is_ok());
    assert!(r.complete(2).is_ok());
    assert_eq!(r.completed(), 4);
}

#[test]
fn partial_then_full_fence_retirement() {
    let mut r = Ring::new(4, inst());
    put(&mut r, 1);
    r.pin(1).unwrap();
    put(&mut r, 1);
    r.pin(2).unwrap();
    put(&mut r, 1);
    assert_eq!(states(&r), "in_flight,in_flight,published,free");
    assert_eq!(r.complete(1), Ok(1));
    assert_eq!(states(&r), "free,in_flight,published,free");
    assert_eq!(r.complete(2), Ok(1));
    assert_eq!(states(&r), "free,free,published,free");
}

#[test]
fn the_current_slot_is_reread_and_never_freed() {
    let mut r = Ring::new(2, inst());
    let c = put(&mut r, 2);
    for f in 1..30 {
        let frame = r.pin(f).unwrap();
        assert_eq!((frame.slot, frame.content_gen), (c, 1));
        r.complete(f).unwrap();
        assert_eq!(r.slot(c).unwrap().state, SlotState::Published);
    }
    assert_eq!(r.stats().retired, 0);
}

// ── Backpressure ────────────────────────────────────────────────────

#[test]
fn saturation_is_backpressure_and_keeps_the_draw() {
    let mut r = Ring::new(2, inst());
    put(&mut r, 1);
    r.pin(1).unwrap();
    put(&mut r, 1);
    assert_eq!(
        r.begin_write(16),
        Err(RingError::Saturated {
            slots: 2,
            in_flight: 1
        })
    );
    assert_eq!(r.stats().saturated, 1);
    assert_eq!(r.generation(), 2);
    r.pin(2).unwrap();
    assert_eq!(code(&r.begin_write(16)), "saturated");
    r.complete(1).unwrap();
    assert_eq!(r.begin_write(16).map(|l| l.slot), Ok(0));
    assert_eq!(states(&r), "writing,in_flight");
}

#[test]
fn free_slots_rotate_least_recently_published() {
    let mut r = Ring::new(3, inst());
    let order: Vec<usize> = (0..5).map(|_| put(&mut r, 1)).collect();
    assert_eq!(order, [0, 1, 2, 0, 1]);
}

// ── High water ──────────────────────────────────────────────────────

#[test]
fn high_water_grows_monotonic_and_counts() {
    let mut r = Ring::new(3, inst());
    let a = r.begin_write(1000).unwrap();
    assert_eq!(a.alloc_bytes, 1024);
    assert_eq!(r.begin_write(300).unwrap().alloc_bytes, 1024);
    assert_eq!(r.begin_write(2000).unwrap().alloc_bytes, 2048);
    r.abandon(a.slot).unwrap();
    let d = r.begin_write(10).unwrap();
    assert_eq!((d.slot, d.alloc_bytes), (0, 2048));
    let s = r.slot(d.slot).unwrap();
    assert_eq!((s.high_water_bytes, s.requested_bytes), (1000, 10));
    assert_eq!((r.stats().grew, r.high_water_bytes()), (4, 2000));
}

#[test]
fn arenas_never_shrink_under_random_requests() {
    for seed in [7u64, 99] {
        let mut r = Ring::new(3, inst());
        let mut s = seed;
        for _ in 0..60 {
            s = next_seed(s);
            let before: Vec<u64> = r.slots().iter().map(|x| x.alloc_bytes).collect();
            if let Ok(lease) = r.begin_write((s / 65536) % 3000) {
                r.abandon(lease.slot).unwrap();
            }
            for (k, b) in before.iter().enumerate() {
                assert!(r.slot(k).unwrap().alloc_bytes >= *b);
            }
        }
        assert_eq!(r.check(), Ok(()));
    }
}

#[test]
fn pool_named_buffers_keep_their_high_water() {
    let mut p = BufPool::new();
    assert_eq!(
        p.reserve("field", 4, 100).map(|e| (e.alloc_bytes, e.grows)),
        Ok((512, 1))
    );
    assert_eq!(
        p.reserve("field", 4, 60).map(|e| (e.alloc_bytes, e.grows)),
        Ok((512, 1))
    );
    let e = p.get("field").unwrap();
    assert_eq!((e.len, e.high_water_elems, e.capacity()), (60, 100, 128));
    assert_eq!(
        p.reserve("field", 4, 300).map(|e| (e.alloc_bytes, e.grows)),
        Ok((1280, 2))
    );
    assert_eq!(
        p.reserve("field", 16, 10).map(|e| (e.alloc_bytes, e.grows)),
        Ok((1280, 2))
    );
    let f = p.get("field").unwrap();
    assert_eq!(
        (f.high_water_elems, f.high_water_bytes, f.capacity()),
        (10, 1200, 80)
    );
    assert_eq!(
        p.reserve("tmp", 0, 4).map(|_| ()),
        Err(PoolError::BadRequest { name: "tmp".into() })
    );
    assert_eq!(
        p.reserve("", 4, 4).map(|_| ()).map_err(|e| e.code()),
        Err("bad_request")
    );
    assert_eq!(
        p.reserve("huge", 8, u64::MAX)
            .map(|_| ())
            .map_err(|e| e.code()),
        Err("bad_request")
    );
    assert_eq!(p.grows(), 2);
}

// ── Pass graphs and feedback ────────────────────────────────────────

/// Goose's game of life with a blur: `field` is a ping-pong pair.
fn life() -> PassGraph {
    PassGraph {
        buffers: vec![
            BufDecl::new("field", BufKind::Feedback),
            BufDecl::new("rule", BufKind::Input),
            BufDecl::new("tmp", BufKind::Scratch),
            BufDecl::new("px", BufKind::State),
        ],
        passes: vec![
            PassDecl::new("blur", &["field@prev"], &["tmp"]),
            PassDecl::new("step", &["tmp", "rule"], &["field@next"]),
            PassDecl::new("show", &["field@next"], &["px"]),
        ],
    }
}

fn with_passes(passes: Vec<PassDecl>) -> Result<GraphCheck, GraphError> {
    PassGraph {
        buffers: life().buffers,
        passes,
    }
    .check()
}

#[test]
fn ping_pong_feedback_graph_orders_and_edges() {
    let c = life().check().unwrap();
    assert_eq!(c.order, [0, 1, 2]);
    let edges: Vec<String> = c
        .edges
        .iter()
        .map(|e| {
            format!(
                "{}>{}:{}{}",
                e.from,
                e.to,
                e.buffer,
                if e.feedback { "~" } else { "" }
            )
        })
        .collect();
    assert_eq!(edges.join(" "), "1>0:field@prev~ 0>1:tmp 1>2:field@next");
    assert_eq!(
        persistent_buffers(&life()),
        ["field#0", "field#1", "rule", "px"]
    );
}

#[test]
fn graph_rejects_missing_and_misused_buffers() {
    let unknown = with_passes(vec![
        PassDecl::new("a", &["nope"], &["tmp"]),
        PassDecl::new("b", &["tmp"], &["field@next"]),
    ]);
    assert_eq!(
        unknown,
        Err(GraphError::UnknownBuffer {
            pass: 0,
            name: "nope".into()
        })
    );
    assert_eq!(
        with_passes(vec![PassDecl::new("a", &["field@prev@x"], &["tmp"])])
            .unwrap_err()
            .code(),
        "unknown_buffer"
    );
    assert_eq!(
        with_passes(vec![PassDecl::new("a", &["field"], &["field@next"])])
            .unwrap_err()
            .code(),
        "feedback_port"
    );
    assert_eq!(
        with_passes(vec![PassDecl::new("a", &["tmp@prev"], &["field@next"])])
            .unwrap_err()
            .code(),
        "feedback_undeclared"
    );
    assert_eq!(
        with_passes(vec![PassDecl::new("a", &[], &["field@prev"])]),
        Err(GraphError::FeedbackWritePrev {
            pass: 0,
            name: "field@prev".into()
        })
    );
    assert_eq!(
        with_passes(vec![PassDecl::new("a", &[], &["rule", "field@next"])]),
        Err(GraphError::InputWritten {
            pass: 0,
            name: "rule".into()
        })
    );
    assert_eq!(
        with_passes(vec![PassDecl::new("a", &["field@prev"], &["tmp"])]),
        Err(GraphError::FeedbackUnwritten {
            name: "field@next".into()
        })
    );
    assert_eq!(
        with_passes(vec![PassDecl::new("a", &["tmp"], &["field@next"])]),
        Err(GraphError::MissingProducer { name: "tmp".into() })
    );
    let dup = PassGraph {
        buffers: vec![
            BufDecl::new("field", BufKind::Feedback),
            BufDecl::new("field", BufKind::State),
        ],
        passes: life().passes,
    };
    assert_eq!(
        dup.check(),
        Err(GraphError::DuplicateBuffer {
            at: 1,
            name: "field".into()
        })
    );
    let bad = PassGraph {
        buffers: vec![BufDecl::new("a@b", BufKind::State)],
        passes: vec![],
    };
    assert_eq!(bad.check().unwrap_err().code(), "bad_buffer");
}

#[test]
fn graph_detects_non_feedback_cycles() {
    let g = with_passes(vec![
        PassDecl::new("a", &["px"], &["tmp"]),
        PassDecl::new("b", &["tmp"], &["px", "field@next"]),
    ]);
    assert_eq!(
        g,
        Err(GraphError::Cycle {
            first: 0,
            passes: vec!["a".into(), "b".into()]
        })
    );
    // The same loop through a feedback pair crosses frames: no cycle.
    assert!(life().check().is_ok());
}

#[test]
fn graph_puts_producers_before_consumers() {
    let late = with_passes(vec![
        PassDecl::new("show", &["tmp"], &["px"]),
        PassDecl::new("blur", &["field@prev"], &["tmp", "field@next"]),
    ]);
    assert_eq!(
        late,
        Err(GraphError::ConsumerBeforeProducer {
            pass: 0,
            name: "tmp".into()
        })
    );
    // In place, read-only state, and a later second writer are all fine.
    let in_place = with_passes(vec![
        PassDecl::new("decay", &["px"], &["px"]),
        PassDecl::new("blur", &["field@prev"], &["tmp", "field@next"]),
    ]);
    assert!(in_place.is_ok());
    assert!(with_passes(vec![PassDecl::new(
        "a",
        &["px", "field@prev"],
        &["tmp", "field@next"]
    )])
    .is_ok());
    let rewrite = with_passes(vec![
        PassDecl::new("a", &[], &["tmp"]),
        PassDecl::new("b", &["tmp"], &["field@next"]),
        PassDecl::new("c", &[], &["tmp"]),
    ]);
    assert!(rewrite.is_ok());
}

#[test]
fn feedback_phys_names_alternate_each_frame() {
    assert_eq!(phys_name("field@next", 0), "field#0");
    assert_eq!(phys_name("field@prev", 0), "field#1");
    assert_eq!(phys_name("field@next", 7), "field#1");
    assert_eq!(phys_name("tmp", 7), "tmp");
    for f in 0..64 {
        assert_eq!(phys_name("x@prev", f + 1), phys_name("x@next", f));
        assert_ne!(phys_name("x@prev", f), phys_name("x@next", f));
    }
    let binds = |frame: u64| -> String {
        frame_binds(&life(), frame)
            .iter()
            .map(|b| format!("{} {}", if b.write { "w" } else { "r" }, b.phys))
            .collect::<Vec<_>>()
            .join(",")
    };
    assert_eq!(
        binds(0),
        "r field#1,w tmp,r tmp,r rule,w field#0,r field#0,w px"
    );
    assert_eq!(
        binds(1),
        "r field#0,w tmp,r tmp,r rule,w field#1,r field#1,w px"
    );
}

#[test]
fn multi_step_animate_converges() {
    // Each frame: next = prev + (target - prev) / 2, through the bindings.
    let run = |frames: u64, target: f64| -> f64 {
        let mut cells: Vec<(String, f64)> = Vec::new();
        let get = |cells: &Vec<(String, f64)>, k: &str| {
            cells.iter().find(|c| c.0 == k).map_or(0.0, |c| c.1)
        };
        for f in 0..frames {
            let prev = get(&cells, phys_name("field@prev", f).as_str());
            let next = phys_name("field@next", f);
            let v = prev + (target - prev) / 2.0;
            match cells.iter_mut().find(|c| c.0 == next) {
                Some(c) => c.1 = v,
                None => cells.push((next, v)),
            }
        }
        get(&cells, phys_name("field@next", frames - 1).as_str())
    };
    assert!((run(40, 3.0) - 3.0).abs() < 1e-6);
    assert!((run(1, 3.0) - 1.5).abs() < 1e-12);
    assert!((run(2, 3.0) - 2.25).abs() < 1e-12);
}

// ── Hot swap ────────────────────────────────────────────────────────

#[test]
fn hotswap_keeps_the_old_slot_tear_free_until_cutover() {
    let mut r = Ring::new(3, inst());
    let first = put(&mut r, 4);
    r.pin(1).unwrap();
    let old_job = r.begin_write(64).unwrap();
    assert_eq!(
        r.begin_hotswap(RingLayout::new("Inst", 24, &["records"])),
        2
    );
    let frame = r.pin(2).unwrap();
    assert_eq!(
        (frame.slot, frame.content_gen, frame.layout_gen, frame.count),
        (first, 1, 1, 4)
    );
    let d = good(&r, 4);
    assert_eq!(
        r.publish(old_job.slot, &d),
        Err(RingError::StaleGeneration {
            slot: 1,
            job: 1,
            active: 2
        })
    );
    assert_eq!(states(&r), "in_flight,free,free");
    let frame = r.pin(3).unwrap();
    assert_eq!((frame.slot, frame.layout_gen), (0, 1));
    let fresh = r.begin_write(96).unwrap();
    assert_eq!(r.publish(fresh.slot, &d), Ok(2));
    assert_eq!(states(&r), "in_flight,published,free");
    let frame = r.pin(4).unwrap();
    assert_eq!((frame.slot, frame.layout_gen), (1, 2));
    r.complete(3).unwrap();
    assert_eq!(states(&r), "free,in_flight,free");
    let st = r.stats();
    assert_eq!((st.stale, st.cutovers, st.hotswaps), (1, 1, 1));
}

#[test]
fn two_swaps_make_middle_jobs_stale() {
    let mut r = Ring::new(3, inst());
    put(&mut r, 1);
    r.begin_hotswap(RingLayout::new("B", 20, &["records"]));
    let mid = r.begin_write(20).unwrap();
    r.begin_hotswap(RingLayout::new("C", 24, &["records"]));
    let last = r.begin_write(24).unwrap();
    let d = good(&r, 1);
    assert_eq!(
        r.publish(mid.slot, &d),
        Err(RingError::StaleGeneration {
            slot: 1,
            job: 2,
            active: 3
        })
    );
    assert!(r.publish(last.slot, &d).is_ok());
    assert_eq!(r.drawn_layout(), 3);
}

#[test]
fn stale_generation_publish_is_rejected_and_reclaimed() {
    let mut r = Ring::new(2, inst());
    put(&mut r, 1);
    let old = r.begin_write(16).unwrap();
    r.begin_hotswap(RingLayout::new("B", 32, &["records"]));
    assert_eq!(code(&r.begin_write(32)), "saturated");
    let d = good(&r, 1);
    assert_eq!(code(&r.publish(old.slot, &d)), "stale_generation");
    let again = r.begin_write(32).unwrap();
    assert_eq!(again.slot, 1);
    assert!(r.publish(again.slot, &d).is_ok());
    assert_eq!(r.last_error(), None);
}

// ── Publish validation ──────────────────────────────────────────────

/// Publishes `d` into a fresh slot of a ring that already shows one good
/// frame, and checks that a refused publish keeps that frame and frees
/// the slot.
fn bad_publish(layout: RingLayout, bytes: u64, d: DrawDesc) -> Result<u64, RingError> {
    let indexed = layout.buffers.len() > 1;
    let mut r = Ring::new(3, layout);
    let l0 = r.begin_write(512).unwrap();
    let base = if indexed {
        tris(3, &[0, 1, 2])
    } else {
        good(&r, 2)
    };
    r.publish(l0.slot, &base).unwrap();
    r.pin(1).unwrap();
    let l = r.begin_write(bytes).unwrap();
    let res = r.publish(l.slot, &d);
    if res.is_err() {
        assert_eq!(r.generation(), 1, "the good frame still shows");
        assert_eq!(r.current(), Some(l0.slot));
        assert_eq!(r.slot(l0.slot).unwrap().state, SlotState::InFlight);
        assert_eq!(r.slot(l.slot).unwrap().state, SlotState::Free);
        assert_eq!(r.last_error(), res.as_ref().err());
    }
    res
}

fn invalid(res: Result<u64, RingError>) -> PublishError {
    match res {
        Err(RingError::Invalid { slot: 1, error }) => error,
        other => panic!("expected an invalid publish of slot 1, got {:?}", other),
    }
}

#[test]
fn out_of_bounds_indices_keep_the_previous_slot() {
    assert_eq!(bad_publish(tri(), 512, tris(3, &[0, 1, 2])), Ok(2));
    assert_eq!(
        invalid(bad_publish(tri(), 512, tris(3, &[0, 1, 3]))),
        PublishError::IndexOutOfRange {
            at: 2,
            index: 3,
            count: 3
        }
    );
    assert_eq!(
        invalid(bad_publish(tri(), 512, tris(3, &[0, 1]))),
        PublishError::Ragged { len: 2, per: 3 }
    );
    let short_ix = DrawDesc {
        indices: vec![0, 1, 2, 2],
        ..tris(3, &[0, 1, 2, 2, 1, 0])
    };
    assert_eq!(
        invalid(bad_publish(tri(), 512, short_ix)),
        PublishError::Ragged { len: 4, per: 3 }
    );
    let unindexed = DrawDesc {
        indexed: false,
        ..tris(3, &[0, 1, 2])
    };
    assert_eq!(
        invalid(bad_publish(tri(), 512, unindexed)),
        PublishError::UnexpectedIndices { len: 3 }
    );
    let range = DrawDesc {
        first: 2,
        count: 3,
        ..tris(3, &[0, 1, 2])
    };
    assert_eq!(
        invalid(bad_publish(tri(), 512, range)),
        PublishError::DrawRange {
            end: Some(5),
            limit: 3
        }
    );
    let one_past = DrawDesc {
        first: 1,
        ..tris(3, &[0, 1, 2])
    };
    assert_eq!(
        invalid(bad_publish(tri(), 512, one_past)),
        PublishError::DrawRange {
            end: Some(4),
            limit: 3
        }
    );
    let tail = DrawDesc {
        first: 1,
        count: 2,
        ..tris(3, &[0, 1, 2])
    };
    assert_eq!(bad_publish(tri(), 512, tail), Ok(2));
    let points = DrawDesc {
        topology: Topology::Points,
        ..tris(3, &[0, 1, 2])
    };
    assert_eq!(
        invalid(bad_publish(tri(), 512, points)).code(),
        "bad_topology"
    );
    let no_index = DrawDesc {
        spans: vec![DrawSpan::new("records", 0, 36)],
        ..tris(3, &[0, 1, 2])
    };
    assert_eq!(
        invalid(bad_publish(tri(), 512, no_index)),
        PublishError::BufferSet {
            name: "index".into()
        }
    );
    let small_ix = DrawDesc {
        spans: vec![
            DrawSpan::new("records", 0, 36),
            DrawSpan::new(INDEX_BUFFER, 128, 8),
        ],
        ..tris(3, &[0, 1, 2])
    };
    assert_eq!(
        invalid(bad_publish(tri(), 512, small_ix)),
        PublishError::ShortBuffer {
            name: "index".into(),
            need: 12,
            have: 8
        }
    );
}

#[test]
fn bad_spans_and_ranges_keep_the_previous_slot() {
    let r = Ring::new(2, inst());
    let g4 = good(&r, 4);
    assert_eq!(bad_publish(inst(), 64, g4.clone()), Ok(2));
    let more = DrawDesc {
        vertex_count: 5,
        ..g4.clone()
    };
    assert_eq!(
        invalid(bad_publish(inst(), 64, more)),
        PublishError::ShortBuffer {
            name: "records".into(),
            need: 80,
            have: 64
        }
    );
    let past = DrawDesc {
        spans: vec![DrawSpan::new("records", 500, 64)],
        ..g4.clone()
    };
    assert_eq!(
        invalid(bad_publish(inst(), 64, past)),
        PublishError::SpanOverflow {
            at: 0,
            name: "records".into(),
            end: Some(564),
            alloc: 512
        }
    );
    let wrap = DrawDesc {
        spans: vec![DrawSpan::new("records", u64::MAX, 64)],
        ..g4.clone()
    };
    assert_eq!(
        invalid(bad_publish(inst(), 64, wrap)),
        PublishError::SpanOverflow {
            at: 0,
            name: "records".into(),
            end: None,
            alloc: 512
        }
    );
    let extra = DrawDesc {
        spans: vec![
            DrawSpan::new("records", 0, 64),
            DrawSpan::new("colors", 64, 16),
        ],
        ..g4.clone()
    };
    assert_eq!(
        invalid(bad_publish(inst(), 64, extra)),
        PublishError::BufferSet {
            name: "colors".into()
        }
    );
    let twice = DrawDesc {
        spans: vec![
            DrawSpan::new("records", 0, 64),
            DrawSpan::new("records", 64, 64),
        ],
        ..g4.clone()
    };
    assert_eq!(
        invalid(bad_publish(inst(), 64, twice)),
        PublishError::BufferSet {
            name: "records".into()
        }
    );
    let none = DrawDesc {
        spans: vec![],
        ..g4.clone()
    };
    assert_eq!(
        invalid(bad_publish(inst(), 64, none)),
        PublishError::BufferSet {
            name: "records".into()
        }
    );
    let stray = DrawDesc {
        indices: vec![0],
        ..g4.clone()
    };
    assert_eq!(
        invalid(bad_publish(inst(), 64, stray)),
        PublishError::UnexpectedIndices { len: 1 }
    );
    let overrun = DrawDesc {
        first: u64::MAX,
        count: 2,
        ..g4
    };
    assert_eq!(
        invalid(bad_publish(inst(), 64, overrun)),
        PublishError::DrawRange {
            end: None,
            limit: 4
        }
    );
    let overlap = DrawDesc {
        spans: vec![
            DrawSpan::new("records", 0, 36),
            DrawSpan::new(INDEX_BUFFER, 32, 12),
        ],
        ..tris(3, &[0, 1, 2])
    };
    assert_eq!(
        invalid(bad_publish(tri(), 512, overlap)),
        PublishError::SpanOverlap {
            first: 0,
            second: 1,
            names: "records/index".into()
        }
    );
    let lines = DrawDesc {
        topology: Topology::Lines,
        indexed: false,
        vertex_count: 3,
        spans: vec![DrawSpan::new("records", 0, 24)],
        indices: vec![],
        first: 0,
        count: 3,
    };
    let line_layout = RingLayout::new("L", 8, &["records"]);
    assert_eq!(
        invalid(bad_publish(line_layout, 64, lines)),
        PublishError::Ragged { len: 3, per: 2 }
    );
}

#[test]
fn a_refused_publish_counts_once_and_a_good_one_clears_it() {
    let mut r = Ring::new(2, inst());
    let lease = r.begin_write(16).unwrap();
    let d = DrawDesc {
        vertex_count: 9,
        ..good(&r, 1)
    };
    assert_eq!(code(&r.publish(lease.slot, &d)), "short_buffer");
    assert_eq!(
        (r.stats().refused, r.last_error().map(|e| e.code())),
        (1, Some("short_buffer"))
    );
    put(&mut r, 1);
    assert_eq!(
        (r.stats().refused, r.last_error(), r.stats().published),
        (1, None, 1)
    );
    assert!(format!(
        "{}",
        RingError::Invalid {
            slot: 1,
            error: PublishError::Ragged { len: 4, per: 3 }
        }
    )
    .contains("not a whole number"));
}

// ── Random calls: tear-free and the invariants ──────────────────────

/// Random writes, publishes (good, bad and stale), pins, fence signals,
/// hot swaps and abandons. After each call the invariants hold, and each
/// frame not yet completed still finds its slot with the content it read.
fn random_law(seed: u64, steps: usize) {
    let mut r = Ring::new(3, inst());
    let mut pins: Vec<(u64, usize, u64)> = Vec::new();
    let mut writing: Vec<usize> = Vec::new();
    let (mut s, mut fence, mut published) = (seed, 0u64, 0u64);
    for _ in 0..steps {
        s = next_seed(s);
        match (s / 65536) % 9 {
            0 | 1 => {
                if let Ok(lease) = r.begin_write(((s / 1024) % 8 + 1) * 16) {
                    writing.push(lease.slot);
                }
            }
            op @ (2 | 3) => {
                if !writing.is_empty() {
                    let k = writing.remove(0);
                    let n = r.slot(k).unwrap().requested_bytes / r.layout().stride;
                    let d = if op == 3 && s % 4 == 0 {
                        DrawDesc {
                            vertex_count: n + 1,
                            ..good(&r, n)
                        }
                    } else {
                        good(&r, n)
                    };
                    if r.publish(k, &d).is_ok() {
                        published += 1;
                    }
                }
            }
            4 | 5 => {
                if r.current().is_some() {
                    fence += 1;
                    if let Ok(frame) = r.pin(fence) {
                        pins.push((fence, frame.slot, frame.content_gen));
                    }
                }
            }
            6 => {
                if r.submitted() > r.completed() {
                    let _ = r.complete(r.completed() + 1 + s % 2);
                }
            }
            7 => {
                if s % 5 == 0 {
                    r.begin_hotswap(RingLayout::new("Inst", 16, &["records"]));
                }
            }
            _ => {
                if !writing.is_empty() && s % 3 == 0 {
                    let k = writing.remove(0);
                    r.abandon(k).unwrap();
                }
            }
        }
        assert_eq!(r.check(), Ok(()), "seed {}", seed);
        assert!(r.settled(), "seed {}", seed);
        for &(f, k, content) in &pins {
            if f > r.completed() {
                let slot = r.slot(k).unwrap();
                assert_eq!(
                    slot.content_gen, content,
                    "seed {}: frame {} lost its slot",
                    seed, f
                );
                assert!(
                    !matches!(slot.state, SlotState::Free | SlotState::Writing),
                    "seed {}",
                    seed
                );
            }
        }
    }
    assert_eq!(r.stats().published, published);
    assert!(
        published > 5 && r.stats().saturated > 0,
        "seed {}: {:?}",
        seed,
        r.stats()
    );
}

#[test]
fn random_calls_keep_pinned_frames_tear_free() {
    for seed in [1, 42, 2026, 31337] {
        random_law(seed, 400);
    }
}

// ── Parity and the crate's own rules ────────────────────────────────

#[test]
fn trace_matches_the_lina_kit() {
    let mut r = Ring::new(2, RingLayout::new("Inst", 16, &["records"]));
    let mut out: Vec<String> = Vec::new();
    let a = r.begin_write(64).unwrap();
    let d = good(&r, 4);
    out.push(code(&r.publish(a.slot, &d)).into());
    out.push(code(&r.pin(1)).into());
    let b = r.begin_write(64).unwrap();
    out.push(code(&r.begin_write(64)).into());
    r.begin_hotswap(RingLayout::new("Inst", 32, &["records"]));
    let d2 = good(&r, 2);
    out.push(code(&r.publish(b.slot, &d2)).into());
    let c = r.begin_write(64).unwrap();
    let d3 = DrawDesc {
        vertex_count: 3,
        ..good(&r, 2)
    };
    out.push(code(&r.publish(c.slot, &d3)).into());
    let e = r.begin_write(64).unwrap();
    out.push(code(&r.publish(e.slot, &d2)).into());
    out.push(code(&r.begin_write(64)).into());
    out.push(code(&r.complete(1)).into());
    out.push(
        r.states()
            .iter()
            .map(|s| s.name())
            .collect::<Vec<_>>()
            .join("/"),
    );
    out.push(code(&r.retire(0)).into());
    out.push(code(&r.pin(1)).into());
    out.push(code(&r.complete(2)).into());
    assert_eq!(
        out.join(" "),
        "ok ok saturated stale_generation short_buffer ok saturated ok free/published not_in_flight fence_complete fence_ahead"
    );
}

#[test]
fn crate_has_no_dependencies_and_forbids_unsafe() {
    let root = env!("CARGO_MANIFEST_DIR");
    let manifest = std::fs::read_to_string(format!("{}/Cargo.toml", root)).unwrap();
    let mut section = String::new();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line.to_string();
            continue;
        }
        if section.contains("dependencies") {
            assert!(
                line.is_empty() || line.starts_with('#'),
                "{} lists `{}`",
                section,
                line
            );
        }
    }
    assert!(manifest.contains("[dependencies]"));
    let lib = std::fs::read_to_string(format!("{}/src/lib.rs", root)).unwrap();
    assert!(lib.starts_with("#![forbid(unsafe_code)]"));
    let mut files = 0;
    for entry in std::fs::read_dir(format!("{}/src", root)).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let uses = text.matches("unsafe").count() - text.matches("unsafe_code").count();
        assert_eq!(uses, 0, "{} says unsafe", path.display());
        files += 1;
    }
    assert!(files >= 5);
}
