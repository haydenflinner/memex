//! Round trips through the Rust coder and model alone (no Mimas).

use hutter::coder::{Decoder, Encoder};
use hutter::{Config, compress, decompress, flag};

#[test]
fn coder_extremes() {
    // probabilities at both ends and in the middle, bits against the odds
    let probs = [1u32, 2, 4095, 4094, 2048, 1000, 3000];
    let mut e = Encoder::new(Vec::new());
    let mut bits = Vec::new();
    for i in 0..20000u32 {
        let p = probs[(i % 7) as usize];
        let y = (i.wrapping_mul(2654435761) >> 7) & 1;
        e.encode(y, p);
        bits.push((y, p));
    }
    let out = e.finish();
    let mut d = Decoder::new(&out);
    for (k, &(y, p)) in bits.iter().enumerate() {
        assert_eq!(d.decode(p), y, "bit {k}");
    }
}

#[test]
fn model_round_trips() {
    let text = include_str!("twin.rs").as_bytes();
    let mut lcg: u32 = 7;
    let noise: Vec<u8> = (0..5000)
        .map(|_| {
            lcg = lcg.wrapping_mul(1103515245).wrapping_add(12345);
            (lcg >> 16) as u8
        })
        .collect();
    for d in [text.to_vec(), noise, vec![], vec![255u8; 3000]] {
        for &(f, _) in flag::NAMES {
            let cfg = Config::new(flag::ALL & !f, 12);
            assert_eq!(decompress(&compress(&d, cfg)).unwrap(), d, "{}", cfg.describe());
        }
        // only one of the two slot readings at a time, and neither
        let cfg = Config::new(flag::ALL & !flag::HISTORY & !flag::COUNTER, 12);
        assert_eq!(decompress(&compress(&d, cfg)).unwrap(), d, "{}", cfg.describe());
    }
}

#[test]
fn text_compresses() {
    let text = include_str!("twin.rs").as_bytes();
    let a = compress(text, Config::new(flag::ALL, 16));
    assert!(a.len() * 2 < text.len(), "{} -> {}", text.len(), a.len());
}
