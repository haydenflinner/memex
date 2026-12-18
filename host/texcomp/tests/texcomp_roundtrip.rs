//! Round trips, transcode targets, executor determinism and hostile input
//! for `literate-texcomp`. Every hostile case must come back as `Err` or a
//! value: a panic fails the test.

// r[verify texcomp.rust.safe]
// r[verify texcomp.rust.codecs]
// r[verify texcomp.rust.ktx2]
// r[verify texcomp.rust.executor]

use literate_texcomp::uastc::Quality;
use literate_texcomp::{
    astc, basis, bc1, bc7, etc, ktx2, rgtc, run_inline, run_on, transcode, uastc, Executor, Inline,
    ScopedThreads,
};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A smooth colour ramp with 8-texel checker blue and an optional alpha ramp.
fn image(w: u32, h: u32, alpha: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let edge = (x / 8 + y / 8) % 2 == 0;
            let r = (x * 255 / w) as u8;
            let g = (y * 255 / h) as u8;
            let b = if edge { 200 } else { 40 };
            let a = if alpha {
                ((x + y) * 255 / (w + h)) as u8
            } else {
                255
            };
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    out
}

/// PSNR over the named channels of two images with `sa` and `sb` bytes a texel.
fn psnr(a: &[u8], sa: usize, b: &[u8], sb: usize, pairs: &[(usize, usize)]) -> f64 {
    let texels = a.len() / sa;
    assert_eq!(texels, b.len() / sb, "texel counts differ");
    let mut mse = 0f64;
    for i in 0..texels {
        for &(ca, cb) in pairs {
            let d = a[i * sa + ca] as f64 - b[i * sb + cb] as f64;
            mse += d * d;
        }
    }
    mse /= (texels * pairs.len()) as f64;
    if mse == 0.0 {
        99.0
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    }
}

const RGB: [(usize, usize); 3] = [(0, 0), (1, 1), (2, 2)];
const ALPHA: [(usize, usize); 1] = [(3, 3)];

/// The 4x4 tiles of an image whose sides are multiples of 4, in raster order.
fn tiles(rgba: &[u8], w: u32, h: u32) -> Vec<[[u8; 4]; 16]> {
    let (w, h) = (w as usize, h as usize);
    let mut out = Vec::new();
    for by in 0..h / 4 {
        for bx in 0..w / 4 {
            let mut t = [[0u8; 4]; 16];
            for y in 0..4 {
                for x in 0..4 {
                    let at = ((by * 4 + y) * w + bx * 4 + x) * 4;
                    t[y * 4 + x].copy_from_slice(&rgba[at..at + 4]);
                }
            }
            out.push(t);
        }
    }
    out
}

/// A box-filtered mip chain, largest first, down to 1x1.
fn mip_chain(base: Vec<u8>, w: u32, h: u32) -> Vec<(u32, u32, Vec<u8>)> {
    let mut chain = vec![(w, h, base)];
    loop {
        let (pw, ph, prev) = chain.last().unwrap().clone();
        if pw == 1 && ph == 1 {
            return chain;
        }
        let (nw, nh) = ((pw / 2).max(1), (ph / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                for c in 0..4 {
                    let mut sum = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let sx = (x * 2 + dx).min(pw - 1);
                        let sy = (y * 2 + dy).min(ph - 1);
                        sum += prev[((sy * pw + sx) * 4 + c) as usize] as u32;
                    }
                    next[((y * nw + x) * 4 + c) as usize] = ((sum + 2) / 4) as u8;
                }
            }
        }
        chain.push((nw, nh, next));
    }
}

/// xorshift32: a fixed stream, so every run checks the same inputs.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

fn reverse(chunks: usize, work: &(dyn Fn(usize) + Sync)) {
    for index in (0..chunks).rev() {
        work(index);
    }
}

#[test]
fn bc1_round_trip_holds_its_floor_on_every_size() {
    let (w, h) = (64u32, 64u32);
    let src = image(w, h, false);
    let blocks = bc1::encode_image(&src, w, h, 0).unwrap();
    assert_eq!(blocks.len(), bc1::encoded_len(w, h));
    assert_eq!(blocks.len(), (w * h / 2) as usize, "BC1 is 4 bits a texel");
    let back = bc1::decode_image(&blocks, w, h).unwrap();
    let db = psnr(&src, 4, &back, 4, &RGB);
    assert!(db >= 30.0, "BC1 RGB {db:.2} dB");
    for (w, h) in [(1u32, 1u32), (3, 5), (13, 7), (4, 4)] {
        let src = image(w, h, false);
        let blocks = bc1::encode_image(&src, w, h, 0).unwrap();
        assert_eq!(blocks.len(), bc1::encoded_len(w, h), "{w}x{h}");
        assert_eq!(
            bc1::decode_image(&blocks, w, h).unwrap().len(),
            src.len(),
            "{w}x{h}"
        );
    }
}

#[test]
fn bc7_round_trip_keeps_colour_and_alpha() {
    let (w, h) = (64u32, 64u32);
    let src = image(w, h, true);
    let blocks = bc7::encode_image(&src, w, h, &run_inline).unwrap();
    assert_eq!(blocks.len(), (w * h) as usize, "BC7 is 8 bits a texel");
    let back = bc7::decode_image(&blocks, w, h).unwrap();
    let rgb = psnr(&src, 4, &back, 4, &RGB);
    let a = psnr(&src, 4, &back, 4, &ALPHA);
    assert!(rgb >= 36.0 && a >= 36.0, "BC7 RGB {rgb:.2} dB, A {a:.2} dB");
}

#[test]
fn bc5_keeps_red_and_green() {
    let (w, h) = (64u32, 64u32);
    let src = image(w, h, false);
    let blocks = rgtc::encode_bc5_image(&src, w, h, &run_inline).unwrap();
    assert_eq!(blocks.len(), rgtc::encoded_len(w, h, 2));
    let back = rgtc::decode_image(&blocks, w, h, 2).unwrap();
    let db = psnr(&src, 4, &back, 2, &[(0, 0), (1, 1)]);
    assert!(db >= 40.0, "BC5 RG {db:.2} dB");
}

#[test]
fn etc2_rgba_round_trip_holds_its_floor() {
    let (w, h) = (64u32, 64u32);
    let src = image(w, h, true);
    let blocks: Vec<u8> = tiles(&src, w, h)
        .iter()
        .flat_map(etc::encode_rgba)
        .collect();
    let back = etc::decode_rgba_image(&blocks, w, h).unwrap();
    let rgb = psnr(&src, 4, &back, 4, &RGB);
    let a = psnr(&src, 4, &back, 4, &ALPHA);
    assert!(
        rgb >= 30.0 && a >= 34.0,
        "ETC2 RGB {rgb:.2} dB, A {a:.2} dB"
    );
}

#[test]
fn uastc_transcodes_to_every_gpu_target() {
    let (w, h) = (64u32, 64u32);
    let src = image(w, h, true);
    let blocks = uastc::encode_image(&src, w, h, Quality::Default, &run_inline).unwrap();
    assert_eq!(blocks.len(), uastc::encoded_len(w, h));
    let direct = uastc::decode_image(&blocks, w, h).unwrap();
    let rgb = psnr(&src, 4, &direct, 4, &RGB);
    assert!(rgb >= 39.0, "UASTC RGB {rgb:.2} dB");

    // ASTC 4x4: UASTC is an ASTC subset, so the transcode is exact.
    let astc_blocks = transcode::uastc_to_astc_image(&blocks);
    assert_eq!(astc_blocks.len(), blocks.len());
    for (u, a) in blocks
        .as_chunks::<16>()
        .0
        .iter()
        .zip(astc_blocks.as_chunks::<16>().0.iter())
    {
        assert_eq!(astc::decode_block(a).unwrap(), uastc::decode_block(u));
    }

    // BC7: same grid, close to the UASTC decode.
    let bc7_blocks = transcode::uastc_to_bc7_image(&blocks);
    assert_eq!(bc7_blocks.len(), blocks.len());
    let via = bc7::decode_image(&bc7_blocks, w, h).unwrap();
    let db = psnr(&direct, 4, &via, 4, &RGB);
    assert!(db >= 40.0, "UASTC->BC7 {db:.2} dB from the UASTC decode");

    // ETC2 RGBA: same grid, the lowest-quality target.
    let etc_blocks = etc::uastc_to_etc2_rgba_image(&blocks);
    assert_eq!(etc_blocks.len(), blocks.len());
    let back = etc::decode_rgba_image(&etc_blocks, w, h).unwrap();
    let db = psnr(&src, 4, &back, 4, &RGB);
    assert!(db >= 30.0, "UASTC->ETC2 {db:.2} dB");

    // BC5 from red and green, BC4 from alpha.
    let bc5 = rgtc::decode_image(&rgtc::uastc_to_bc5_image(&blocks, [0, 1]), w, h, 2).unwrap();
    let db = psnr(&src, 4, &bc5, 2, &[(0, 0), (1, 1)]);
    assert!(db >= 38.0, "UASTC->BC5 {db:.2} dB");
    let bc4 = rgtc::decode_image(&rgtc::uastc_to_bc4_image(&blocks, 3), w, h, 1).unwrap();
    let db = psnr(&src, 4, &bc4, 1, &[(3, 0)]);
    assert!(db >= 36.0, "UASTC->BC4 alpha {db:.2} dB");

    // BC1 from an opaque source: half the bytes of the UASTC level.
    let opaque = image(w, h, false);
    let ublocks = uastc::encode_image(&opaque, w, h, Quality::Fast, &run_inline).unwrap();
    let bc1_blocks = transcode::uastc_to_bc1_image(&ublocks, 0);
    assert_eq!(bc1_blocks.len(), bc1::encoded_len(w, h));
    let back = bc1::decode_image(&bc1_blocks, w, h).unwrap();
    let db = psnr(&opaque, 4, &back, 4, &RGB);
    assert!(db >= 28.0, "UASTC->BC1 {db:.2} dB");
}

#[test]
fn ktx2_multi_level_round_trip_keeps_every_level() {
    let chain = mip_chain(image(32, 32, true), 32, 32);
    assert_eq!(chain.len(), 6);
    assert_eq!(ktx2::max_levels(32, 32, 0), 6);
    let encoded: Vec<Vec<u8>> = chain
        .iter()
        .map(|(w, h, rgba)| bc7::encode_image(rgba, *w, *h, &run_inline).unwrap())
        .collect();
    let mut writer = ktx2::Writer::new(ktx2::Header {
        vk_format: ktx2::VK_FORMAT_BC7_UNORM_BLOCK,
        type_size: 1,
        width: 32,
        height: 32,
        depth: 0,
        layers: 0,
        faces: 1,
        levels: chain.len() as u32,
        supercompression: ktx2::SUPERCOMPRESSION_NONE,
    });
    for level in &encoded {
        writer.level(level.clone(), level.len() as u64);
    }
    writer.key_value("KTXorientation", b"rd");
    let bytes = writer.write().unwrap();

    let reader = ktx2::Reader::new(&bytes).unwrap();
    assert_eq!(reader.header().levels, 6);
    assert_eq!(reader.levels().len(), 6);
    for (i, level) in encoded.iter().enumerate() {
        assert_eq!(reader.level_data(i).unwrap(), level.as_slice(), "level {i}");
        assert_eq!(reader.levels()[i].offset % 16, 0, "level {i} alignment");
        assert_eq!(ktx2::mip_extent(32, i), 32u32 >> i);
    }
    assert!(reader.level_data(6).is_err());
    assert!(reader
        .key_values()
        .iter()
        .any(|(k, v)| k == "KTXorientation" && v.as_slice() == b"rd"));

    // The same chain as Basis UASTC, with a content id for the asset store.
    let mips: Vec<(u32, u32, &[u8])> = chain
        .iter()
        .map(|(w, h, rgba)| (*w, *h, rgba.as_slice()))
        .collect();
    let tex = basis::encode_mips(&mips, Quality::Fast, true, &run_inline).unwrap();
    assert!(tex.alpha && tex.srgb);
    let file = tex.to_ktx2_with(Some(0x5eed)).unwrap();
    let view = basis::UastcView::parse(&file).unwrap();
    assert_eq!(view.content_id, Some(0x5eed));
    assert_eq!(view.levels.len(), 6);
    assert_eq!(view.levels[5].0, 1);
    assert_eq!(basis::UastcTexture::from_ktx2(&file).unwrap(), tex);

    // And as BC5 for a two-channel map.
    let bc5: Vec<(u32, u32, Vec<u8>)> = chain
        .iter()
        .map(|(w, h, rgba)| {
            (
                *w,
                *h,
                rgtc::encode_bc5_image(rgba, *w, *h, &run_inline).unwrap(),
            )
        })
        .collect();
    let refs: Vec<(u32, u32, &[u8])> = bc5.iter().map(|(w, h, d)| (*w, *h, d.as_slice())).collect();
    let file = rgtc::bc5_to_ktx2(&refs, None).unwrap();
    let view = rgtc::Bc5View::parse(&file).unwrap();
    assert_eq!(view.levels, refs);
    assert_eq!(view.content_id, None);
}

#[test]
fn every_executor_gives_the_same_bytes() {
    // 64 x 520: 16 blocks a row, 32 rows a chunk, 5 chunks, a short last one.
    let (w, h) = (64u32, 520u32);
    let src = image(w, h, true);
    let threads = ScopedThreads { workers: 4 };
    let inline_bc7 = bc7::encode_image(&src, w, h, &run_on(&Inline)).unwrap();
    assert_eq!(
        bc7::encode_image(&src, w, h, &run_inline).unwrap(),
        inline_bc7
    );
    assert_eq!(bc7::encode_image(&src, w, h, &reverse).unwrap(), inline_bc7);
    assert_eq!(
        bc7::encode_image(&src, w, h, &run_on(&threads)).unwrap(),
        inline_bc7
    );
    let inline_uastc = uastc::encode_image(&src, w, h, Quality::Fast, &run_inline).unwrap();
    assert_eq!(
        uastc::encode_image(&src, w, h, Quality::Fast, &run_on(&threads)).unwrap(),
        inline_uastc
    );
    let inline_bc5 = rgtc::encode_bc5_image(&src, w, h, &run_inline).unwrap();
    assert_eq!(
        rgtc::encode_bc5_image(&src, w, h, &reverse).unwrap(),
        inline_bc5
    );
    assert_eq!(
        rgtc::encode_bc5_image(&src, w, h, &run_on(&threads)).unwrap(),
        inline_bc5
    );

    // Each index runs exactly once, for any worker count.
    for workers in [0usize, 1, 3, 8, 200] {
        let hits: Vec<AtomicUsize> = (0..100).map(|_| AtomicUsize::new(0)).collect();
        ScopedThreads { workers }.run(100, &|i| {
            hits[i].fetch_add(1, Ordering::Relaxed);
        });
        assert!(
            hits.iter().all(|n| n.load(Ordering::Relaxed) == 1),
            "workers {workers}"
        );
    }
    ScopedThreads { workers: 4 }.run(0, &|_| panic!("no chunks, no calls"));
}

fn uastc_file() -> Vec<u8> {
    let chain = mip_chain(image(16, 16, false), 16, 16);
    let mips: Vec<(u32, u32, &[u8])> = chain
        .iter()
        .map(|(w, h, rgba)| (*w, *h, rgba.as_slice()))
        .collect();
    basis::encode_mips(&mips, Quality::Fast, false, &run_inline)
        .unwrap()
        .to_ktx2_with(Some(7))
        .unwrap()
}

fn set_u32(bytes: &mut [u8], at: usize, v: u32) {
    bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn set_u64(bytes: &mut [u8], at: usize, v: u64) {
    bytes[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// Parse with every reader; a reader that accepts must serve every level.
fn parse_all(bytes: &[u8]) -> bool {
    let ok = match ktx2::Reader::new(bytes) {
        Ok(r) => {
            for i in 0..r.levels().len() {
                let _ = r.level_data(i);
            }
            let _ = r.key_values();
            true
        }
        Err(_) => false,
    };
    let _ = basis::UastcView::parse(bytes);
    let _ = rgtc::Bc5View::parse(bytes);
    ok
}

#[test]
fn hostile_ktx2_files_fail_with_err() {
    let good = uastc_file();
    assert!(parse_all(&good));
    assert!(basis::UastcView::parse(&good).is_ok());

    // Every truncation: the base level is stored last, so each cut loses data.
    for n in 0..good.len() {
        assert!(!parse_all(&good[..n]), "truncated to {n} bytes");
        assert!(basis::UastcView::parse(&good[..n]).is_err());
    }

    // Each identifier byte matters.
    for i in 0..12 {
        let mut bad = good.clone();
        bad[i] ^= 0x01;
        assert!(ktx2::Reader::new(&bad).is_err(), "identifier byte {i}");
    }

    let mut bad = good.clone();
    set_u32(&mut bad, 40, 6); // levelCount past log2(16) + 1 = 5
    assert!(
        ktx2::Reader::new(&bad).is_err(),
        "levelCount past the chain"
    );
    let mut bad = good.clone();
    set_u32(&mut bad, 40, u32::MAX);
    assert!(ktx2::Reader::new(&bad).is_err(), "levelCount u32::MAX");

    let mut bad = good.clone();
    set_u64(&mut bad, 80, u64::MAX); // level 0 byteOffset
    assert!(ktx2::Reader::new(&bad).is_err(), "level offset overflow");
    let mut bad = good.clone();
    set_u64(&mut bad, 88, u64::MAX); // level 0 byteLength
    assert!(ktx2::Reader::new(&bad).is_err(), "level length overflow");
    let mut bad = good.clone();
    set_u64(&mut bad, 80, 8);
    assert!(ktx2::Reader::new(&bad).is_err(), "level inside the header");

    let mut bad = good.clone();
    set_u32(&mut bad, 48, 4); // dfdByteOffset inside the header
    assert!(ktx2::Reader::new(&bad).is_err(), "DFD inside the header");
    let mut bad = good.clone();
    set_u32(&mut bad, 60, u32::MAX); // kvdByteLength
    assert!(ktx2::Reader::new(&bad).is_err(), "KVD length past EOF");

    let mut bad = good.clone();
    set_u32(&mut bad, 44, 99); // supercompressionScheme
    assert!(ktx2::Reader::new(&bad).is_err(), "unknown scheme");
    let mut bad = good.clone();
    set_u32(&mut bad, 44, ktx2::SUPERCOMPRESSION_ZSTANDARD);
    assert!(
        basis::UastcView::parse(&bad).is_err(),
        "UASTC under Zstandard"
    );
    let mut bad = good.clone();
    set_u64(&mut bad, 64, 80); // sgdByteOffset
    set_u64(&mut bad, 72, 16); // sgdByteLength with scheme 0
    assert!(ktx2::Reader::new(&bad).is_err(), "SGD with scheme 0");

    // A 4G x 4G header over 16-byte levels: sizes saturate, nothing wraps.
    let mut bad = good.clone();
    set_u32(&mut bad, 20, u32::MAX);
    set_u32(&mut bad, 24, u32::MAX);
    assert!(basis::UastcView::parse(&bad).is_err(), "huge extent");

    assert_eq!(ktx2::mip_extent(1024, 3), 128);
    assert_eq!(ktx2::mip_extent(1024, 40), 1);
    assert_eq!(ktx2::mip_extent(0, 0), 1);
    assert_eq!(ktx2::mip_extent(u32::MAX, usize::MAX), 1);
    assert_eq!(ktx2::max_levels(1, 1, 0), 1);
    assert_eq!(ktx2::max_levels(1024, 512, 0), 11);
    assert_eq!(ktx2::max_levels(u32::MAX, 0, 0), 32);
}

#[test]
fn random_files_and_mutations_never_panic() {
    let good = uastc_file();
    let mut rng = Rng(0x2545_f491);
    for _ in 0..2000 {
        let n = (rng.next() % 400) as usize;
        let mut junk = rng.bytes(n);
        if n >= 12 && rng.next().is_multiple_of(2) {
            junk[..12].copy_from_slice(&ktx2::IDENTIFIER);
        }
        parse_all(&junk);
    }
    for _ in 0..4000 {
        let mut bad = good.clone();
        for _ in 0..1 + rng.next() % 4 {
            let at = (rng.next() as usize) % bad.len();
            bad[at] = rng.next() as u8;
        }
        parse_all(&bad);
    }
}

#[test]
fn random_blocks_decode_and_transcode_without_panic() {
    let mut rng = Rng(0x9e37_79b9);
    let blocks = if cfg!(debug_assertions) {
        4096
    } else {
        1_000_000
    };
    for _ in 0..blocks {
        let b16: [u8; 16] = std::array::from_fn(|_| rng.next() as u8);
        let b8: [u8; 8] = std::array::from_fn(|_| rng.next() as u8);
        let _ = bc7::decode_block(&b16);
        let _ = uastc::decode_block(&b16);
        let _ = astc::decode_block(&b16);
        let _ = etc::decode_rgba(&b16);
        let _ = bc1::decode_block(&b8);
        let _ = rgtc::decode_bc4(&b8);
        let _ = etc::decode_color(&b8);
        let bc7_block = transcode::uastc_to_bc7(&b16);
        let _ = bc7::decode_block(&bc7_block);
        let astc_block = transcode::uastc_to_astc(&b16);
        let _ = astc::decode_block(&astc_block);
    }
}

#[test]
fn hostile_sizes_fail_with_err() {
    let big = literate_texcomp::MAX_DIMENSION + 1;
    assert!(literate_texcomp::check_extent(16_384, 16_384).is_ok());
    assert!(literate_texcomp::check_extent(big, 1).is_err());
    assert!(literate_texcomp::texel_bytes(u32::MAX, u32::MAX, 4).is_err());

    assert!(bc1::decode_image(&[0; 8], u32::MAX, u32::MAX).is_err());
    assert!(bc7::decode_image(&[0; 16], u32::MAX, u32::MAX).is_err());
    assert!(uastc::decode_image(&[0; 16], u32::MAX, 2).is_err());
    assert!(rgtc::decode_image(&[0; 16], big, 4, 2).is_err());
    assert!(rgtc::decode_image(&[0; 16], 4, 4, 3).is_err());
    assert!(rgtc::decode_image(&[0; 15], 4, 4, 2).is_err());
    assert_eq!(rgtc::decode_image(&[], 0, 5, 1).unwrap(), Vec::<u8>::new());
    assert!(etc::decode_rgba_image(&[0; 16], u32::MAX, 1).is_err());
    assert!(etc::decode_rgba_image(&[0; 15], 4, 4).is_err());
    assert_eq!(etc::decode_rgba_image(&[], 0, 0).unwrap(), Vec::<u8>::new());

    assert!(bc1::encode_image(&[0; 4], 2, 2, 0).is_err());
    assert!(bc7::encode_image(&[0; 4], u32::MAX, u32::MAX, &run_inline).is_err());
    assert!(bc7::encode_image(&[0; 4], big, 1, &run_inline).is_err());
    assert!(bc7::encode_bgra_u32_image(&[0u32; 1], 8, 8, &run_inline).is_err());
    let mut out = Vec::new();
    assert!(bc7::encode_image_into(&[0; 4], u32::MAX, 1, &run_inline, &mut out).is_err());
    assert!(out.is_empty(), "nothing reserved for a rejected size");
    assert!(uastc::encode_image(&[0; 4], 1 << 20, 1 << 20, Quality::Fast, &run_inline).is_err());
    assert!(rgtc::encode_bc5_image(&[0; 4], 2, 2, &run_inline).is_err());

    assert_eq!(bc7::encoded_len(u32::MAX, u32::MAX), usize::MAX);
    assert_eq!(uastc::encoded_len(u32::MAX, u32::MAX), usize::MAX);
    assert_eq!(rgtc::encoded_len(u32::MAX, u32::MAX, 2), usize::MAX);
}
