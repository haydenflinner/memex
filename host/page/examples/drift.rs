//! Measure page-doc growth per stroke.
//! `cargo run -p literate-page --example drift -- [strokes] [points]`
//!
//! Writes synthetic ink and reports how `save()` (full doc) and
//! `save_incremental()` (change bytes since last save) grow. This is the
//! data for deciding a snapshot/compaction cadence: strokes are written
//! continuously, so the incremental stream is the per-stroke cost while
//! the full doc shows cumulative CRDT metadata.

use literate_page::{Ink, Page, Pen, Point};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let strokes: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(50);
    let points: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(60);
    let mut page = match Page::new() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let ink = Ink::from_pen(Pen::Code);
    let full0 = page.save().len();
    println!("empty doc: {full0} bytes");
    println!("{strokes} strokes of {points} points");
    println!(" {:>4} {:>10} {:>10}", "n", "full", "incr");
    let mut t = 0.0f64;
    let mut incr_total = 0usize;
    for i in 0..strokes {
        let s = page.start_stroke(Pen::Code, &ink).unwrap();
        for j in 0..points {
            page.push_point(
                &s,
                Point {
                    x: 40.0 + j as f64 * 2.0,
                    y: 100.0 + (i % 40) as f64 * 10.0 + (j as f64 * 0.3).sin() * 6.0,
                    pressure: 0.5,
                    time_ms: t,
                    ..Point::default()
                },
            )
            .unwrap();
            t += 16.0;
        }
        drop(s);
        incr_total += page.save_incremental().len();
        let full = page.save().len();
        if i % 10 == 9 || i + 1 == strokes {
            println!(" {:>4} {:>10} {:>10}", i + 1, full, incr_total);
        }
    }
    let pts = strokes * points;
    let growth = page.save().len() - full0;
    println!(
        "total {pts} points: {growth} bytes of doc growth ({:.1} bytes/point, {:.0} bytes/stroke)",
        growth as f64 / pts as f64,
        growth as f64 / strokes as f64
    );
    ExitCode::SUCCESS
}
