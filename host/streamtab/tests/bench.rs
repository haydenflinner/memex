//! The 2,000,000-row benchmark: open, random windows, and a filtered
//! aggregate over every row, each checked against values computed straight
//! from the generator's formulas (the eager answer without a parse), with
//! the heap measured by a counting allocator.
//!
//! Run it in release: `cargo test -p literate-streamtab --release --test bench -- --nocapture`.
//! The time limits apply only to an optimized build.
// r[verify data.stream.index]
// r[verify data.stream.pushdown]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use literate_streamtab::{synth, Answer, FileSource, Query, Table};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = LIVE.fetch_add(l.size(), Relaxed) + l.size();
            PEAK.fetch_max(now, Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Relaxed);
    }
}

#[global_allocator]
static A: Counting = Counting;

/// Run `f` and return its result with the heap it added at its peak.
fn peak_of<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = LIVE.load(Relaxed);
    PEAK.store(base, Relaxed);
    let v = f();
    (v, PEAK.load(Relaxed) - base)
}

const N: u64 = 2_000_000;
const OPTIMIZED: bool = !cfg!(debug_assertions);

fn mb(b: usize) -> f64 {
    b as f64 / (1024.0 * 1024.0)
}

/// The answers computed from the formulas: no CSV parse at all.
struct Expect {
    count_qty_gt_500: u64,
    sum_price_oslo: f64,
    mean_qty: f64,
    by_city_sum_qty: Vec<(String, f64, f64)>,
}

fn expect() -> Expect {
    let mut c = 0u64;
    let mut sp = 0.0f64;
    let mut sq = 0.0f64;
    let mut order: Vec<String> = Vec::new();
    let mut by: std::collections::HashMap<&'static str, (usize, f64, f64)> = Default::default();
    for r in 0..N {
        let q = synth::qty(r);
        if q > 500 {
            c += 1;
        }
        let city = synth::city(r);
        if city == "Oslo" {
            // the same text → f64 the table does, in the same order
            let cents = synth::price_cents(r);
            sp += format!("{}.{:02}", cents / 100, cents % 100).parse::<f64>().unwrap();
        }
        sq += q as f64;
        let n = order.len();
        let e = by.entry(city).or_insert_with(|| {
            order.push(city.to_string());
            (n, 0.0, 0.0)
        });
        e.1 += q as f64;
        e.2 += 1.0;
    }
    let mut groups: Vec<(String, f64, f64)> = vec![(String::new(), 0.0, 0.0); order.len()];
    for (k, (i, s, n)) in by {
        groups[i] = (k.to_string(), s, n);
    }
    Expect { count_qty_gt_500: c, sum_price_oslo: sp, mean_qty: sq / N as f64, by_city_sum_qty: groups }
}

fn check_table<S: literate_streamtab::Source>(t: &mut Table<S>, label: &str, want: &Expect) {
    assert_eq!(t.rows(), N);
    assert_eq!(t.header(), ["id", "city", "qty", "price", "day"]);

    // random windows: 100 rows each, anywhere
    let mut worst = 0f64;
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let offsets: Vec<u64> = (0..200)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % (N - 100)
        })
        .chain([0, 500_000, 999_990, 1_999_900])
        .collect();
    let (_, win_heap) = peak_of(|| {
        for &off in &offsets {
            let t0 = Instant::now();
            let w = t.window(off, 100);
            worst = worst.max(t0.elapsed().as_secs_f64() * 1e3);
            assert_eq!(w.len(), 100);
            assert_eq!(w[0], synth::row(off).to_vec(), "{label} row {off}");
            assert_eq!(w[99], synth::row(off + 99).to_vec(), "{label} row {}", off + 99);
        }
    });
    println!("[{label}] window(100) worst of {}: {worst:.3} ms, heap peak {:.2} MB", offsets.len(), mb(win_heap));
    if OPTIMIZED {
        assert!(worst < 5.0, "{label}: a window took {worst} ms");
    }

    // filtered aggregates over all 2M rows
    let asks: [(&str, Box<dyn Fn(&Answer)>); 4] = [
        ("count where qty > 500", Box::new(|a| assert_eq!(a, &Answer::Scalars { names: vec!["count".into()], values: vec![Some(want.count_qty_gt_500 as f64)], matched: want.count_qty_gt_500 }))),
        ("sum(price) where city == Oslo", Box::new(|a| match a {
            Answer::Scalars { values, .. } => assert_eq!(values[0].unwrap().to_bits(), want.sum_price_oslo.to_bits()),
            _ => panic!(),
        })),
        ("mean(qty)", Box::new(|a| match a {
            Answer::Scalars { values, .. } => assert_eq!(values[0], Some(want.mean_qty)),
            _ => panic!(),
        })),
        ("sum(qty), count by city", Box::new(|a| match a {
            Answer::Groups { keys, values, .. } => {
                assert_eq!(keys.len(), want.by_city_sum_qty.len());
                for ((k, v), (wk, ws, wn)) in keys.iter().zip(values).zip(&want.by_city_sum_qty) {
                    assert_eq!(&k[0], wk);
                    assert_eq!(v[0], Some(*ws));
                    assert_eq!(v[1], Some(*wn));
                }
            }
            _ => panic!(),
        })),
    ];
    for (ask, check) in asks.iter() {
        let q = Query::parse_ask(ask, t.header()).unwrap();
        let t0 = Instant::now();
        let (a, heap) = peak_of(|| t.query(&q).unwrap());
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        check(&a);
        println!("[{label}] {ask:<32} {ms:8.1} ms, heap peak {:.2} MB", mb(heap));
        // one row group's kept columns, the mask, the accumulators
        assert!(heap < 4 << 20, "{label}: {ask} held {heap} bytes");
    }
    // the zone maps make a selective range filter skip groups
    let q = Query::parse_ask("count where id >= 1999000", t.header()).unwrap();
    t.query(&q).unwrap();
    let t0 = Instant::now();
    let a = t.query(&q).unwrap();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    assert_eq!(a, Answer::Scalars { names: vec!["count".into()], values: vec![Some(1000.0)], matched: 1000 });
    println!("[{label}] count where id >= 1999000 (zone maps) {ms:.2} ms");
    println!("[{label}] resident beyond the source: {} bytes ({} groups)", t.resident_bytes(), t.groups());
}

#[test]
fn two_million_rows() {
    let want = expect();
    let bytes = synth::csv(N);
    println!("dataset: {N} rows, {:.1} MB of CSV", mb(bytes.len()));

    // in memory (the browser case: bytes in wasm memory)
    let t0 = Instant::now();
    let (t, heap) = peak_of(|| Table::open(bytes.clone()).unwrap());
    let open_ms = t0.elapsed().as_secs_f64() * 1e3;
    let mut t = t;
    println!("[mem] open {open_ms:.1} ms, heap added by open (beyond the bytes) {:.3} MB", mb(heap.saturating_sub(bytes.len())));
    if OPTIMIZED {
        assert!(open_ms < 200.0, "open took {open_ms} ms");
    }
    check_table(&mut t, "mem", &want);
    drop(t);

    // from a file: the bytes stay on disk
    let path = std::env::temp_dir().join(format!("streamtab-bench-{}.csv", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    drop(bytes);
    let t0 = Instant::now();
    let (t, heap) = peak_of(|| Table::open(FileSource::open(&path).unwrap()).unwrap());
    let open_ms = t0.elapsed().as_secs_f64() * 1e3;
    let mut t = t;
    println!("[file] open {open_ms:.1} ms, heap peak during open {:.2} MB", mb(heap));
    assert!(heap < 3 << 20, "file open held {heap} bytes");
    if OPTIMIZED {
        assert!(open_ms < 200.0, "file open took {open_ms} ms");
    }
    check_table(&mut t, "file", &want);
    let _ = std::fs::remove_file(&path);
}
