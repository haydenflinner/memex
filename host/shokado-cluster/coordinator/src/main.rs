//! Mimas -> Shokado IR Distributed Multi-Machine GPU Coordinator & 235x Benchmark.
//!
//! 1. Lowers a real Mimas chess analytics kernel directly into Shokado IR ->
//!    SPIR-V -> Naga WGSL (+ native Apple Metal AIR + Windows DXIL + Checked CPU VM).
//! 2. Benchmarks storage formats on the exact same chess dataset:
//!    - Raw PGN text (~500 B/game, Drake's 2014 baseline) + real local Unix `awk` timing
//!    - Vortex BtrBlocks / FastLanes columnar compression (real `vortex-btrblocks`)
//!    - GPU-direct bit-packed `.skdcol` (4 B/game, zero-decode GPU storage buffer)
//! 3. Dispatches the EXACT SAME Mimas-lowered WGSL kernel concurrently across
//!    heterogeneous GPU workers (MacBook Pro Apple Silicon Metal + Windows NVIDIA RTX 3080),
//!    aggregates tiny 32-byte associative histograms over LAN, and verifies bit-exactness
//!    against ground truth and Shokado's Checked CPU VM.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::time::{Duration, Instant};

use literate_shokado_wasm::{eval_lina_shokado_vm, lower_lina_to_shokado};
use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
mod metal_air {
    use super::*;

    #[repr(C)]
    struct MetalAirRunner {
        _private: [u8; 0],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct MetalAirBenchResult {
        pub ok: c_int,
        pub gpu_name: [c_char; 128],
        pub error: [c_char; 256],
        pub lib_compile_ms: f64,
        pub pipe_compile_ms: f64,
        pub gpu_ms: f64,
        pub wall_ms: f64,
        pub counts: [u32; 8],
        pub games_slot: u32,
        pub counts_slot: u32,
        pub params_slot: u32,
    }

    extern "C" {
        fn metal_air_runner_new(
            air_bytes: *const u8,
            air_len: usize,
            entry_name: *const c_char,
            entry_len: usize,
        ) -> *mut MetalAirRunner;
        fn metal_air_runner_free(r: *mut MetalAirRunner);
        fn metal_air_alloc_shared(bytes: usize) -> *mut c_void;
        fn metal_air_free_shared(ptr: *mut c_void);
        fn metal_air_run_zerocopy(
            r: *mut MetalAirRunner,
            games_ptr: *mut c_void,
            n_games: usize,
            min_elo: u32,
            workgroups: u32,
            wg_size: u32,
            trials: c_int,
        ) -> MetalAirBenchResult;
        fn metal_air_run_mmap_file(
            r: *mut MetalAirRunner,
            path: *const c_char,
            n_games: usize,
            min_elo: u32,
            workgroups: u32,
            wg_size: u32,
            trials: c_int,
        ) -> MetalAirBenchResult;
    }

    #[derive(Debug, Serialize)]
    pub struct MetalAirScaleReport {
        pub label: String,
        pub games: usize,
        pub skdcol_mb: f64,
        pub pgn_equiv_gb: f64,
        pub gpu_name: String,
        pub lib_compile_ms: f64,
        pub pipe_compile_ms: f64,
        pub gpu_ms: f64,
        pub wall_ms: f64,
        pub bandwidth_gbps: f64,
        pub billion_games_per_sec: f64,
        pub vs_drake_12s: f64,
        pub vs_drake_tuned_1140ms: f64,
        pub counts: [u32; 5],
        pub exact_match: bool,
        pub slots: [u32; 3],
    }

    fn cstr(buf: &[c_char]) -> String {
        unsafe { CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned() }
    }

    pub fn run_metal_air_suite(
        air_blob: &[u8],
        entry_name: &str,
        min_elo: u32,
    ) -> Result<Vec<MetalAirScaleReport>, String> {
        let runner = unsafe {
            metal_air_runner_new(
                air_blob.as_ptr(),
                air_blob.len(),
                entry_name.as_ptr() as *const c_char,
                entry_name.len(),
            )
        };
        if runner.is_null() {
            return Err("metal_air_runner_new returned null".into());
        }

        let mut reports = Vec::new();
        let scales: &[(&str, usize, u32, bool)] = &[
            ("1x_drake_metal_air_zerocopy", 3_500_000, 128, false),
            ("1x_drake_metal_air_mmap_disk", 3_500_000, 128, true),
            ("10x_drake_metal_air_zerocopy", 35_000_000, 256, false),
            ("10x_drake_metal_air_mmap_disk", 35_000_000, 256, true),
            ("40x_drake_metal_air_zerocopy", 140_000_000, 256, false),
            ("80x_drake_metal_air_zerocopy", 280_000_000, 256, false),
        ];

        for &(label, n_games, workgroups, via_mmap) in scales {
            let (expected, _) = cpu_ground_truth(n_games, min_elo);
            let res = if via_mmap {
                let path = format!("/tmp/shokado_metal_air_{n_games}.skdcol");
                {
                    let mut buf = Vec::with_capacity(n_games);
                    for id in 0..n_games as u64 {
                        buf.push(synth_game(id));
                    }
                    std::fs::write(&path, bytemuck::cast_slice(&buf))
                        .map_err(|e| format!("write mmap file: {e}"))?;
                }
                let cpath = std::ffi::CString::new(path.as_str()).unwrap();
                let r = unsafe {
                    metal_air_run_mmap_file(runner, cpath.as_ptr(), n_games, min_elo, workgroups, 256, 7)
                };
                let _ = std::fs::remove_file(&path);
                r
            } else {
                let byte_len = n_games * 4;
                let ptr = unsafe { metal_air_alloc_shared(byte_len) };
                if ptr.is_null() {
                    unsafe { metal_air_runner_free(runner) };
                    return Err(format!("metal_air_alloc_shared({byte_len}) failed"));
                }
                let slice = unsafe { std::slice::from_raw_parts_mut(ptr as *mut u32, n_games) };
                for (i, slot) in slice.iter_mut().enumerate() {
                    *slot = synth_game(i as u64);
                }
                let r = unsafe {
                    metal_air_run_zerocopy(runner, ptr, n_games, min_elo, workgroups, 256, 7)
                };
                unsafe { metal_air_free_shared(ptr) };
                r
            };

            if res.ok == 0 {
                unsafe { metal_air_runner_free(runner) };
                return Err(format!("Metal AIR {label} failed: {}", cstr(&res.error)));
            }

            let counts = [res.counts[0], res.counts[1], res.counts[2], res.counts[3], res.counts[4]];
            assert_eq!(
                counts, expected,
                "Metal AIR count mismatch on {label}: got {:?}, expected {:?}",
                counts, expected
            );

            let bytes = (n_games * 4) as f64;
            let bw_gbps = (bytes / 1e9) / (res.gpu_ms / 1000.0);
            let bgps = (n_games as f64 / 1e9) / (res.gpu_ms / 1000.0);
            let scale = n_games as f64 / 3_500_000.0;
            let drake_12s = (12_000.0 * scale) / res.wall_ms;
            let drake_tuned = (1_140.0 * scale) / res.wall_ms;

            reports.push(MetalAirScaleReport {
                label: label.to_string(),
                games: n_games,
                skdcol_mb: bytes / 1e6,
                pgn_equiv_gb: (n_games as f64 * 427.17) / 1e9,
                gpu_name: cstr(&res.gpu_name),
                lib_compile_ms: res.lib_compile_ms,
                pipe_compile_ms: res.pipe_compile_ms,
                gpu_ms: res.gpu_ms,
                wall_ms: res.wall_ms,
                bandwidth_gbps: bw_gbps,
                billion_games_per_sec: bgps,
                vs_drake_12s: drake_12s,
                vs_drake_tuned_1140ms: drake_tuned,
                counts,
                exact_match: counts == expected,
                slots: [res.games_slot, res.counts_slot, res.params_slot],
            });
        }

        unsafe { metal_air_runner_free(runner) };
        Ok(reports)
    }
}

/// The real Mimas source lowered directly into Shokado IR -> SPIR-V -> WGSL (+ AIR/DXIL/VM).
///
/// Bit-packed `.skdcol` chess game layout (1 u32 = 4 bytes/game):
///   bits  0..2  : result (0 = draw, 1 = white win, 2 = black win, 3 = other)
///   bits  2..14 : white_elo (0..4095)
///   bits 14..26 : black_elo (0..4095)
///   bits 26..32 : ply_bucket (0..63, ply / 4)
pub const MIMAS_CHESS_KERNEL: &str = r#"
fn classify_game(packed: u32, min_elo: u32) -> u32 {
    let white_elo = (packed >> 2) & 4095;
    let black_elo = (packed >> 14) & 4095;
    if white_elo < min_elo || black_elo < min_elo {
        return 4;
    }
    return packed & 3;
}

fn agg_chess(games: [u32], counts: [u32], n_games: u32, min_elo: u32, stride: u32) @kernel(256) {
    let tid = gpu_tid();
    let i: u32 = tid;
    let draws: u32 = 0;
    let white_wins: u32 = 0;
    let black_wins: u32 = 0;
    let filtered: u32 = 0;
    let total_ply_b: u32 = 0;

    while i < n_games {
        let g = games[i];
        let bucket = classify_game(g, min_elo);
        if bucket == 0 {
            draws += 1;
            total_ply_b += (g >> 26) & 63;
        } else if bucket == 1 {
            white_wins += 1;
            total_ply_b += (g >> 26) & 63;
        } else if bucket == 2 {
            black_wins += 1;
            total_ply_b += (g >> 26) & 63;
        } else {
            filtered += 1;
        }
        i += stride;
    }

    if draws > 0 { atomic_add(counts, 0, draws); }
    if white_wins > 0 { atomic_add(counts, 1, white_wins); }
    if black_wins > 0 { atomic_add(counts, 2, black_wins); }
    if filtered > 0 { atomic_add(counts, 3, filtered); }
    if total_ply_b > 0 { atomic_add(counts, 4, total_ply_b); }
}
"#;

/// Exact same deterministic game generator as `shokado-worker`.
#[inline(always)]
fn synth_game(game_id: u64) -> u32 {
    let mut z = game_id.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^= z >> 31;

    let r_roll = (z & 0xff) as u32;
    let result: u32 = if r_roll < 59 {
        0
    } else if r_roll < 166 {
        1
    } else if r_roll < 253 {
        2
    } else {
        3
    };
    let w_elo: u32 = 1200 + (((z >> 8) & 0x3ff) as u32) + (((z >> 18) & 0x1ff) as u32);
    let b_elo: u32 = 1200 + (((z >> 27) & 0x3ff) as u32) + (((z >> 37) & 0x1ff) as u32);
    let ply_bucket: u32 = 4 + (((z >> 48) % 40) as u32);

    (result & 3) | ((w_elo & 4095) << 2) | ((b_elo & 4095) << 14) | ((ply_bucket & 63) << 26)
}

fn cpu_ground_truth(total_rows: usize, min_elo: u32) -> ([u32; 5], f64) {
    let t0 = Instant::now();
    let mut counts = [0u32; 5];
    for id in 0..total_rows as u64 {
        let g = synth_game(id);
        let w_elo = (g >> 2) & 4095;
        let b_elo = (g >> 14) & 4095;
        if w_elo < min_elo || b_elo < min_elo {
            counts[3] = counts[3].wrapping_add(1);
        } else {
            let res = (g & 3) as usize;
            if res < 3 {
                counts[res] = counts[res].wrapping_add(1);
                counts[4] = counts[4].wrapping_add((g >> 26) & 63);
            } else {
                counts[3] = counts[3].wrapping_add(1);
            }
        }
    }
    (counts, t0.elapsed().as_secs_f64() * 1000.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HealthResponse {
    ok: bool,
    node: String,
    gpu_name: String,
    backend: String,
    os: String,
    arch: String,
    shard_start: u64,
    rows: usize,
    shard_bytes: usize,
    cached_pipelines: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LoadResponse {
    ok: bool,
    node: String,
    shard_start: u64,
    rows: usize,
    shard_bytes: usize,
    gen_ms: f64,
    upload_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RunResponse {
    ok: bool,
    node: String,
    gpu_name: String,
    backend: String,
    os: String,
    shard_start: u64,
    rows: usize,
    shard_bytes: usize,
    counts: Vec<u32>,
    compile_ms: f64,
    pipeline_cached: bool,
    upload_ms: f64,
    gpu_ms: f64,
    total_ms: f64,
}

fn http_request(addr: &str, method: &str, path: &str, body: Option<&str>) -> Result<String, String> {
    let host = addr.strip_prefix("http://").unwrap_or(addr);
    let mut stream = TcpStream::connect(host).map_err(|e| format!("connect {host}: {e}"))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let payload = body.unwrap_or("");
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write {host}: {e}"))?;
    stream.flush().map_err(|e| format!("flush {host}: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| format!("read status {host}: {e}"))?;
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let t = line.trim();
        if t.is_empty() {
            break;
        }
        if let Some((k, v)) = t.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().ok();
            }
        }
    }
    let mut resp_body = Vec::new();
    if let Some(cl) = content_length {
        resp_body.resize(cl, 0);
        reader
            .read_exact(&mut resp_body)
            .map_err(|e| format!("read body {host}: {e}"))?;
    } else {
        reader
            .read_to_end(&mut resp_body)
            .map_err(|e| format!("read body {host}: {e}"))?;
    }
    String::from_utf8(resp_body).map_err(|e| format!("utf8 {host}: {e}"))
}

#[derive(Debug, Serialize)]
struct FormatComparison {
    games: usize,
    raw_pgn_bytes: usize,
    raw_pgn_sample_games: usize,
    raw_pgn_awk_sample_ms: f64,
    raw_pgn_awk_full_est_ms: f64,
    vortex_btrblocks_bytes: usize,
    vortex_compress_ms: f64,
    skdcol_bytes: usize,
    skdcol_vs_pgn_ratio: f64,
    vortex_vs_pgn_ratio: f64,
}

fn benchmark_formats(games: usize) -> FormatComparison {
    // 1. Measure real Vortex BtrBlocks/FastLanes compression on the exact same columns
    use vortex_array::arrays::{Primitive, PrimitiveArray, Struct, StructArray};
    use vortex_array::dtype::FieldNames;
    use vortex_array::serde::SerializeOptions;
    use vortex_array::session::ArraySession;
    use vortex_array::validity::Validity;
    use vortex_array::{ArrayContext, IntoArray, VortexSessionExecute};
    use vortex_btrblocks::schemes::integer;
    use vortex_btrblocks::BtrBlocksCompressorBuilder;
    use vortex_buffer::{Buffer, ByteBufferMut};
    use vortex_session::VortexSession;

    let mut results_col = Vec::with_capacity(games);
    let mut welo_col = Vec::with_capacity(games);
    let mut belo_col = Vec::with_capacity(games);
    let mut ply_col = Vec::with_capacity(games);
    for id in 0..games as u64 {
        let g = synth_game(id);
        results_col.push((g & 3) as u8);
        welo_col.push(((g >> 2) & 4095) as u16);
        belo_col.push(((g >> 14) & 4095) as u16);
        ply_col.push(((g >> 26) & 63) as u8);
    }

    let t_vtx = Instant::now();
    let arrays = ArraySession::empty();
    arrays.register(Primitive);
    arrays.register(Struct);
    arrays.register(vortex_array::arrays::Constant);
    arrays.register(vortex_array::arrays::Dict);
    arrays.register(vortex_array::arrays::Null);
    arrays.register(vortex_array::arrays::Bool);
    arrays.register(vortex_array::arrays::Masked);
    let session = VortexSession::empty()
        .with_some(arrays)
        .with::<vortex_array::optimizer::kernels::KernelSession>()
        .with::<vortex_array::dtype::session::DTypeSession>()
        .with_some(vortex_array::scalar_fn::session::ScalarFnSession::empty())
        .with::<vortex_array::stats::session::StatsSession>()
        .with::<vortex_array::aggregate_fn::session::AggregateFnSession>()
        .with::<vortex_array::memory::MemorySession>();
    vortex_fastlanes::initialize(&session);
    vortex_runend::initialize(&session);
    vortex_sequence::initialize(&session);
    vortex_sparse::initialize(&session);
    vortex_zigzag::initialize(&session);

    let compressor = BtrBlocksCompressorBuilder::empty()
        .with_new_scheme(&integer::FoRScheme)
        .with_new_scheme(&integer::ZigZagScheme)
        .with_new_scheme(&integer::BitPackingScheme)
        .with_new_scheme(&integer::SparseScheme)
        .with_new_scheme(&integer::IntDictScheme)
        .with_new_scheme(&integer::RunEndScheme)
        .with_new_scheme(&integer::SequenceScheme)
        .with_new_scheme(&integer::IntRLEScheme)
        .build();

    let s_arr = StructArray::try_new(
        FieldNames::from(["result", "white_elo", "black_elo", "ply_bucket"]),
        vec![
            PrimitiveArray::new(Buffer::from(results_col), Validity::NonNullable).into_array(),
            PrimitiveArray::new(Buffer::from(welo_col), Validity::NonNullable).into_array(),
            PrimitiveArray::new(Buffer::from(belo_col), Validity::NonNullable).into_array(),
            PrimitiveArray::new(Buffer::from(ply_col), Validity::NonNullable).into_array(),
        ],
        games,
        Validity::NonNullable,
    )
    .expect("struct array")
    .into_array();

    let compressed = compressor
        .compress(&s_arr, &mut session.create_execution_ctx())
        .expect("vortex compress");
    let ctx = ArrayContext::empty();
    let mut blob = ByteBufferMut::empty();
    for buf in compressed
        .serialize(&ctx, &session, &SerializeOptions::default())
        .expect("vortex serialize")
    {
        blob.extend_from_slice(buf.as_ref());
    }
    let vortex_bytes = blob.len();
    let vortex_ms = t_vtx.elapsed().as_secs_f64() * 1000.0;

    // 2. Generate a realistic 350,000-game (~175 MB = 1/10th of Drake's 1.75 GB) PGN file
    //    in /tmp, time real Unix `awk` on this Mac, and immediately delete the temp file.
    let sample_games = 350_000usize.min(games);
    let pgn_path = "/tmp/shokado_235x_sample.pgn";
    let mut pgn_bytes_sample = 0usize;
    {
        let f = std::fs::File::create(pgn_path).expect("create sample pgn");
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        for id in 0..sample_games as u64 {
            let g = synth_game(id);
            let res_str = match g & 3 {
                0 => "1/2-1/2",
                1 => "1-0",
                2 => "0-1",
                _ => "*",
            };
            let w_elo = (g >> 2) & 4095;
            let b_elo = (g >> 14) & 4095;
            let rec = format!(
                "[Event \"Rated Blitz game\"]\n\
                 [Site \"https://lichess.org/g{id:08x}\"]\n\
                 [White \"PlayerW{id}\"]\n\
                 [Black \"PlayerB{id}\"]\n\
                 [Result \"{res_str}\"]\n\
                 [WhiteElo \"{w_elo}\"]\n\
                 [BlackElo \"{b_elo}\"]\n\
                 [ECO \"C50\"]\n\
                 [Opening \"Italian Game\"]\n\
                 [TimeControl \"180+0\"]\n\n\
                 1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 4. c3 Nf6 5. d4 exd4 6. cxd4 Bb4+ 7. Bd2 Bxd2+ 8. Nbxd2 d5 9. exd5 Nxd5 10. Qb3 Nce7 11. O-O O-O 12. Rfe1 c6 13. Ne4 b6 14. Ne5 Be6 15. Ng5 Bf5 16. Rac1 Rc8 17. Qf3 {res_str}\n\n"
            );
            pgn_bytes_sample += rec.len();
            w.write_all(rec.as_bytes()).expect("write pgn");
        }
        w.flush().expect("flush pgn");
    }

    let awk_prog = r#"
        /^\[WhiteElo / { split($0, a, "\""); w = a[2] + 0; next }
        /^\[BlackElo / { split($0, a, "\""); b = a[2] + 0; next }
        /^\[Result /   { split($0, a, "\""); r = a[2]; next }
        /^1\. / {
            if (w >= 2000 && b >= 2000) {
                if (r == "1/2-1/2") d++;
                else if (r == "1-0") ww++;
                else if (r == "0-1") bw++;
                else filt++;
            } else { filt++; }
        }
        END { printf "%d %d %d %d\n", d, ww, bw, filt }
    "#;
    let t_awk = Instant::now();
    let awk_out = Command::new("awk")
        .arg(awk_prog)
        .arg(pgn_path)
        .output()
        .expect("run awk");
    let awk_sample_ms = t_awk.elapsed().as_secs_f64() * 1000.0;
    let _ = std::fs::remove_file(pgn_path);
    eprintln!(
        "[format] Unix awk on {sample_games} games ({:.1} MB PGN): {:.1} ms -> {}",
        pgn_bytes_sample as f64 / 1e6,
        awk_sample_ms,
        String::from_utf8_lossy(&awk_out.stdout).trim()
    );

    let scale = games as f64 / sample_games as f64;
    let raw_pgn_bytes = (pgn_bytes_sample as f64 * scale) as usize;
    let skdcol_bytes = games * 4;

    FormatComparison {
        games,
        raw_pgn_bytes,
        raw_pgn_sample_games: sample_games,
        raw_pgn_awk_sample_ms: awk_sample_ms,
        raw_pgn_awk_full_est_ms: awk_sample_ms * scale,
        vortex_btrblocks_bytes: vortex_bytes,
        vortex_compress_ms: vortex_ms,
        skdcol_bytes,
        skdcol_vs_pgn_ratio: raw_pgn_bytes as f64 / skdcol_bytes as f64,
        vortex_vs_pgn_ratio: raw_pgn_bytes as f64 / vortex_bytes as f64,
    }
}

#[derive(Debug, Serialize)]
struct DistributedRunReport {
    label: String,
    total_games: usize,
    pgn_equiv_gb: f64,
    skdcol_mb: f64,
    min_elo: u32,
    cold_upload: bool,
    split_desc: String,
    wall_ms: f64,
    merge_us: f64,
    merged_counts: [u32; 5],
    exact_match: bool,
    speedup_vs_hadoop: f64,
    speedup_vs_drake_12s: f64,
    speedup_vs_drake_1140ms: f64,
    nodes: Vec<RunResponse>,
}

fn dispatch_parallel(
    workers: &[String],
    wgsl: &str,
    entry: &str,
    bindings: (u32, u32, u32),
    min_elo: u32,
    cold_upload: bool,
    workgroups: u32,
) -> (f64, f64, Vec<RunResponse>, [u32; 5]) {
    let (games_b, counts_b, uniform_b) = bindings;
    let payload = serde_json::json!({
        "wgsl": wgsl,
        "entry": entry,
        "min_elo": min_elo,
        "extra_uniforms": [workgroups * 256],
        "workgroups": workgroups,
        "cold_upload": cold_upload,
        "games_binding": games_b,
        "counts_binding": counts_b,
        "uniform_binding": uniform_b,
    })
    .to_string();

    let t_wall = Instant::now();
    let responses: Vec<RunResponse> = std::thread::scope(|s| {
        let handles: Vec<_> = workers
            .iter()
            .map(|url| {
                let body = payload.clone();
                s.spawn(move || {
                    let txt = http_request(url, "POST", "/run", Some(&body))
                        .unwrap_or_else(|e| panic!("worker {url} failed: {e}"));
                    serde_json::from_str::<RunResponse>(&txt)
                        .unwrap_or_else(|e| panic!("bad JSON from {url}: {e} -> {txt}"))
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    let t_merge = Instant::now();
    let mut merged = [0u32; 5];
    for r in &responses {
        for i in 0..5 {
            merged[i] = merged[i].wrapping_add(r.counts[i]);
        }
    }
    let merge_us = t_merge.elapsed().as_secs_f64() * 1e6;
    let wall_ms = t_wall.elapsed().as_secs_f64() * 1000.0;
    (wall_ms, merge_us, responses, merged)
}

fn load_shards(workers: &[String], partitions: &[(u64, usize)]) {
    std::thread::scope(|s| {
        let handles: Vec<_> = workers
            .iter()
            .zip(partitions.iter())
            .map(|(url, &(start, rows))| {
                s.spawn(move || {
                    let body = serde_json::json!({ "start": start, "rows": rows }).to_string();
                    let txt = http_request(url, "POST", "/load", Some(&body))
                        .unwrap_or_else(|e| panic!("load {url} failed: {e}"));
                    let _: LoadResponse = serde_json::from_str(&txt)
                        .unwrap_or_else(|e| panic!("bad /load JSON from {url}: {e}"));
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    });
}

fn run_bench_case(
    label: &str,
    workers: &[String],
    partitions: &[(u64, usize)],
    wgsl: &str,
    entry: &str,
    bindings: (u32, u32, u32),
    min_elo: u32,
    cold_upload: bool,
    split_desc: &str,
    expected: [u32; 5],
    trials: usize,
) -> DistributedRunReport {
    let total_games: usize = partitions.iter().map(|p| p.1).sum();
    load_shards(workers, partitions);

    // 1 warmup call (compiles & caches GPU pipeline on every worker)
    let _ = dispatch_parallel(workers, wgsl, entry, bindings, min_elo, cold_upload, 256);

    // Take best-of-N warm wall time (and verify bit-exact match on every trial)
    let mut best: Option<(f64, f64, Vec<RunResponse>, [u32; 5])> = None;
    for _ in 0..trials {
        let r = dispatch_parallel(workers, wgsl, entry, bindings, min_elo, cold_upload, 256);
        assert_eq!(
            r.3, expected,
            "MISMATCH on {label}: got {:?}, expected {:?}",
            r.3, expected
        );
        if best.as_ref().is_none_or(|b| r.0 < b.0) {
            best = Some(r);
        }
    }
    let (wall_ms, merge_us, nodes, merged_counts) = best.unwrap();
    // Hadoop baseline scales linearly with dataset size (1,560,000 ms for 3.5M games / 1.75 GB)
    let scale = total_games as f64 / 3_500_000.0;
    let hadoop_ms = 1_560_000.0 * scale;
    let drake_12s_ms = 12_000.0 * scale;
    let drake_1140ms = 1_140.0 * scale;

    DistributedRunReport {
        label: label.to_string(),
        total_games,
        pgn_equiv_gb: (total_games as f64 * 500.0) / 1e9,
        skdcol_mb: (total_games * 4) as f64 / 1e6,
        min_elo,
        cold_upload,
        split_desc: split_desc.to_string(),
        wall_ms,
        merge_us,
        merged_counts,
        exact_match: merged_counts == expected,
        speedup_vs_hadoop: hadoop_ms / wall_ms,
        speedup_vs_drake_12s: drake_12s_ms / wall_ms,
        speedup_vs_drake_1140ms: drake_1140ms / wall_ms,
        nodes,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // The second worker is a machine on the tailnet; its address comes from
    // SHOKADO_REMOTE_WORKER (or --workers) so no address lives in the source.
    let mut worker_urls: Vec<String> = vec!["http://127.0.0.1:7740".to_string()];
    if let Ok(remote) = std::env::var("SHOKADO_REMOTE_WORKER") {
        if !remote.trim().is_empty() {
            worker_urls.push(remote.trim().to_string());
        }
    }
    let mut out_json: Option<String> = None;
    let mut metal_air_only = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--workers" if i + 1 < args.len() => {
                worker_urls = args[i + 1]
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_json = Some(args[i + 1].clone());
                i += 2;
            }
            "--metal-air-only" => {
                metal_air_only = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    // Step 1: Lower Mimas AST -> Shokado IR -> SPIR-V -> WGSL + Metal AIR + Windows DXIL + VM!
    let t_lower = Instant::now();
    let lowered = lower_lina_to_shokado(MIMAS_CHESS_KERNEL, "chess_235x.mim");
    let lower_ms = t_lower.elapsed().as_secs_f64() * 1000.0;
    assert!(
        lowered.ok,
        "Mimas->Shokado IR lowering failed: {:?}",
        lowered.diagnostics
    );
    let kernel = &lowered.entries[0];
    let games_b = kernel
        .bindings
        .iter()
        .find(|b| b.kind == "storage_read")
        .map(|b| b.binding)
        .unwrap_or(3);
    let counts_b = kernel
        .bindings
        .iter()
        .find(|b| b.kind == "storage_read_write")
        .map(|b| b.binding)
        .unwrap_or(4);
    let uniform_b = kernel
        .bindings
        .iter()
        .find(|b| b.kind == "uniform")
        .map(|b| b.binding)
        .unwrap_or(2);
    let bindings = (games_b, counts_b, uniform_b);

    eprintln!(
        "=== 1. Mimas -> Shokado IR Lowering ({lower_ms:.2} ms) ===\n\
         Entry: {} (workgroup {:?}, reflected bindings: games=@{}, counts=@{}, params=@{})\n\
         Targets: SPIR-V = {} B | WGSL = {} B | Apple Metal AIR = {} B | Windows DXIL = {} B",
        kernel.name,
        kernel.workgroup_size,
        games_b,
        counts_b,
        uniform_b,
        kernel.spirv_bytes,
        kernel.wgsl.len(),
        kernel.air_bytes,
        kernel.dxil_bytes,
    );

    // Step 2: Cross-check `classify_game` on Shokado's Checked CPU VM for 100 real rows!
    let min_elo = 2000u32;
    let mut vm_checked = 0usize;
    for id in 0..100u64 {
        let g = synth_game(id);
        let expected_bucket = {
            let w = (g >> 2) & 4095;
            let b = (g >> 14) & 4095;
            if w < min_elo || b < min_elo {
                4
            } else {
                g & 3
            }
        };
        let r = eval_lina_shokado_vm(
            MIMAS_CHESS_KERNEL,
            "classify_game",
            &format!("[{g}, {min_elo}]"),
        );
        assert!(r.ok, "VM eval failed: {:?}", r.diagnostics);
        assert_eq!(r.value, Some(serde_json::json!(expected_bucket)));
        vm_checked += 1;
    }
    eprintln!("=== 2. Shokado Checked CPU VM: {vm_checked}/100 bit-exact matches! ===");

    #[cfg(target_os = "macos")]
    {
        if !kernel.air_blob.is_empty() {
            eprintln!("=== 2b. Desktop Native Apple Metal AIR Fast Path (Zero-Copy Unified Memory) ===");
            match metal_air::run_metal_air_suite(&kernel.air_blob, &kernel.name, min_elo) {
                Ok(mreports) => {
                    println!(
                        "\n{:<32} | {:>10} | {:>8} | {:>8} | {:>9} | {:>10} | {:>11} | {:>9}",
                        "Metal AIR Zero-Copy Run",
                        "Games",
                        "GPU ms",
                        "Wall ms",
                        "GB/s",
                        "vs Drake12",
                        "vs Drake1.1",
                        "Exact?"
                    );
                    println!("{}", "-".repeat(118));
                    for r in &mreports {
                        println!(
                            "{:<32} | {:>10} | {:>8.3} | {:>8.3} | {:>7.1} | {:>9.0}x | {:>10.0}x | {:>9}",
                            r.label,
                            r.games,
                            r.gpu_ms,
                            r.wall_ms,
                            r.bandwidth_gbps,
                            r.vs_drake_12s,
                            r.vs_drake_tuned_1140ms,
                            if r.exact_match { "BIT-EXACT" } else { "DIFF" },
                        );
                    }
                    if let Some(first) = mreports.first() {
                        eprintln!(
                            "Metal AIR metallib load: {:.2} ms | pipeline compile: {:.2} ms | GPU: {} | slots={:?}",
                            first.lib_compile_ms, first.pipe_compile_ms, first.gpu_name, first.slots
                        );
                    }
                    if metal_air_only {
                        if let Some(path) = out_json {
                            let j = serde_json::json!({
                                "lower_ms": lower_ms,
                                "air_bytes": kernel.air_bytes,
                                "spirv_bytes": kernel.spirv_bytes,
                                "dxil_bytes": kernel.dxil_bytes,
                                "metal_air": mreports,
                            });
                            std::fs::write(&path, serde_json::to_string_pretty(&j).unwrap())
                                .expect("write metal air json");
                            eprintln!("Wrote Metal AIR report to {path}");
                        }
                        return;
                    }
                }
                Err(e) => {
                    eprintln!("Metal AIR fast path error: {e}");
                    if metal_air_only {
                        std::process::exit(1);
                    }
                }
            }
        }
    }

    // Step 3: Storage Format Benchmark (Raw PGN vs Vortex BtrBlocks vs .skdcol) at 3.5M games
    eprintln!("=== 3. Benchmarking Formats (3.5M games = 1x Drake) ===");
    let fmt = benchmark_formats(3_500_000);
    eprintln!(
        "Raw PGN: {:.1} MB | Vortex BtrBlocks: {:.2} MB ({:.1}x smaller, {:.0} ms) | .skdcol GPU-direct: {:.2} MB ({:.1}x smaller)",
        fmt.raw_pgn_bytes as f64 / 1e6,
        fmt.vortex_btrblocks_bytes as f64 / 1e6,
        fmt.vortex_vs_pgn_ratio,
        fmt.vortex_compress_ms,
        fmt.skdcol_bytes as f64 / 1e6,
        fmt.skdcol_vs_pgn_ratio,
    );

    // Step 4: Probe cluster health
    let mut healths = Vec::new();
    for url in &worker_urls {
        let txt = http_request(url, "GET", "/health", None)
            .unwrap_or_else(|e| panic!("worker {url} unreachable: {e}"));
        let h: HealthResponse = serde_json::from_str(&txt).expect("parse health");
        eprintln!(
            "[node] {} -> {} ({}, {}, {})",
            h.node, h.gpu_name, h.backend, h.os, h.arch
        );
        healths.push(h);
    }

    // Step 5: Ground truth & live 1-node vs 2-node distributed GPU benchmarks!
    let (gt_3_5m, cpu_3_5m_ms) = cpu_ground_truth(3_500_000, min_elo);
    let (gt_35m, cpu_35m_ms) = cpu_ground_truth(35_000_000, min_elo);
    let (gt_140m, cpu_140m_ms) = cpu_ground_truth(140_000_000, min_elo);
    eprintln!(
        "[cpu ground truth] 3.5M: {:.1} ms {:?} | 35M: {:.1} ms | 140M: {:.1} ms",
        cpu_3_5m_ms, gt_3_5m, cpu_35m_ms, cpu_140m_ms
    );

    let mut runs = Vec::new();
    let mac_only = vec![worker_urls[0].clone()];
    let win_only = if worker_urls.len() >= 2 {
        vec![worker_urls[1].clone()]
    } else {
        vec![]
    };

    // 1x Drake (3.5M games = 1.75 GB PGN equiv, 14 MB .skdcol)
    runs.push(run_bench_case(
        "1x_drake_mac_only_warm",
        &mac_only,
        &[(0, 3_500_000)],
        &kernel.wgsl,
        &kernel.name,
        bindings,
        min_elo,
        false,
        "100% Mac Metal (VRAM warm)",
        gt_3_5m,
        5,
    ));
    runs.push(run_bench_case(
        "1x_drake_mac_only_cold_upload",
        &mac_only,
        &[(0, 3_500_000)],
        &kernel.wgsl,
        &kernel.name,
        bindings,
        min_elo,
        true,
        "100% Mac Metal (RAM->GPU upload + compute)",
        gt_3_5m,
        5,
    ));

    if worker_urls.len() >= 2 {
        runs.push(run_bench_case(
            "1x_drake_cluster_50_50_warm",
            &worker_urls,
            &[(0, 1_750_000), (1_750_000, 1_750_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            false,
            "50% Mac Metal + 50% Win RTX 3080 (VRAM warm)",
            gt_3_5m,
            5,
        ));
        runs.push(run_bench_case(
            "1x_drake_cluster_50_50_cold_upload",
            &worker_urls,
            &[(0, 1_750_000), (1_750_000, 1_750_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            true,
            "50% Mac Metal + 50% Win RTX 3080 (RAM->GPU + compute)",
            gt_3_5m,
            5,
        ));

        // 10x Drake (35M games = 17.5 GB PGN equiv, 140 MB .skdcol)
        runs.push(run_bench_case(
            "10x_drake_mac_only_warm",
            &mac_only,
            &[(0, 35_000_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            false,
            "100% Mac Metal (VRAM warm)",
            gt_35m,
            5,
        ));
        runs.push(run_bench_case(
            "10x_drake_cluster_50_50_warm",
            &worker_urls,
            &[(0, 17_500_000), (17_500_000, 17_500_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            false,
            "50% Mac Metal + 50% Win RTX 3080 (VRAM warm)",
            gt_35m,
            5,
        ));
        runs.push(run_bench_case(
            "10x_drake_cluster_50_50_cold_upload",
            &worker_urls,
            &[(0, 17_500_000), (17_500_000, 17_500_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            true,
            "50% Mac Metal + 50% Win RTX 3080 (RAM->GPU + compute)",
            gt_35m,
            5,
        ));

        // Measure auto-calibrated throughput ratio from the 50/50 35M run!
        let r50 = runs.iter().find(|r| r.label == "10x_drake_cluster_50_50_warm").unwrap();
        let mac_rate = r50.nodes[0].rows as f64 / r50.nodes[0].gpu_ms.max(0.01);
        let win_rate = r50.nodes[1].rows as f64 / r50.nodes[1].gpu_ms.max(0.01);
        let mac_share = (mac_rate / (mac_rate + win_rate)).clamp(0.15, 0.85);
        let mac_35m = ((35_000_000.0 * mac_share) as usize) & !255;
        let win_35m = 35_000_000 - mac_35m;
        let split_label_35 = format!(
            "Smart {:.0}% Mac / {:.0}% Win RTX 3080 (auto-balanced)",
            mac_share * 100.0,
            (1.0 - mac_share) * 100.0
        );
        runs.push(run_bench_case(
            "10x_drake_cluster_smart_warm",
            &worker_urls,
            &[(0, mac_35m), (mac_35m as u64, win_35m)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            false,
            &split_label_35,
            gt_35m,
            5,
        ));

        // 40x Drake (140M games = 60 GB raw PGN equiv, 560 MB .skdcol)
        // Compare 1-node Mac alone, 1-node Windows RTX 3080 alone, and 2-node Cluster!
        runs.push(run_bench_case(
            "40x_drake_mac_only_warm",
            &mac_only,
            &[(0, 140_000_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            false,
            "100% Mac M3 Max (VRAM warm)",
            gt_140m,
            5,
        ));
        runs.push(run_bench_case(
            "40x_drake_win_only_warm",
            &win_only,
            &[(0, 140_000_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            false,
            "100% Win RTX 3080 (VRAM warm)",
            gt_140m,
            5,
        ));
        runs.push(run_bench_case(
            "40x_drake_mac_only_cold_upload",
            &mac_only,
            &[(0, 140_000_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            true,
            "100% Mac M3 Max (560 MB RAM->GPU + compute)",
            gt_140m,
            3,
        ));
        runs.push(run_bench_case(
            "40x_drake_win_only_cold_upload",
            &win_only,
            &[(0, 140_000_000)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            true,
            "100% Win RTX 3080 (560 MB RAM->GPU + compute)",
            gt_140m,
            3,
        ));
        let mac_140m_warm = ((140_000_000.0 * mac_share) as usize) & !255;
        let win_140m_warm = 140_000_000 - mac_140m_warm;
        runs.push(run_bench_case(
            "40x_drake_cluster_smart_warm",
            &worker_urls,
            &[(0, mac_140m_warm), (mac_140m_warm as u64, win_140m_warm)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            false,
            &split_label_35,
            gt_140m,
            5,
        ));

        // Auto-calibrate cold-upload ratio from the single-node cold runs!
        let r_mac_c = runs.iter().find(|r| r.label == "40x_drake_mac_only_cold_upload").unwrap();
        let r_win_c = runs.iter().find(|r| r.label == "40x_drake_win_only_cold_upload").unwrap();
        let mac_c_rate = 140_000_000.0 / r_mac_c.nodes[0].total_ms.max(0.1);
        let win_c_rate = 140_000_000.0 / r_win_c.nodes[0].total_ms.max(0.1);
        let mac_c_share = (mac_c_rate / (mac_c_rate + win_c_rate)).clamp(0.20, 0.80);
        let mac_140m_c = ((140_000_000.0 * mac_c_share) as usize) & !255;
        let win_140m_c = 140_000_000 - mac_140m_c;
        let cold_split_label = format!(
            "Smart {:.0}% Mac / {:.0}% Win RTX 3080 (RAM->GPU + compute)",
            mac_c_share * 100.0,
            (1.0 - mac_c_share) * 100.0
        );
        runs.push(run_bench_case(
            "40x_drake_cluster_smart_cold",
            &worker_urls,
            &[(0, mac_140m_c), (mac_140m_c as u64, win_140m_c)],
            &kernel.wgsl,
            &kernel.name,
            bindings,
            min_elo,
            true,
            &cold_split_label,
            gt_140m,
            3,
        ));
    }

    println!("\n{:<36} | {:>10} | {:>8} | {:>10} | {:>12} | {:>10}",
        "Benchmark", "Games", "Wall ms", "vs Hadoop", "vs Drake 12s", "Exact?");
    println!("{}", "-".repeat(102));
    for r in &runs {
        println!(
            "{:<36} | {:>10} | {:>8.2} | {:>9.0}x | {:>11.0}x | {:>10}",
            r.label,
            r.total_games,
            r.wall_ms,
            r.speedup_vs_hadoop,
            r.speedup_vs_drake_12s,
            if r.exact_match { "BIT-EXACT" } else { "DIFF" },
        );
        for n in &r.nodes {
            println!(
                "   -> {:<14} ({:<24}) rows={:>9} gpu={:>6.2}ms up={:>6.2}ms tot={:>6.2}ms counts={:?}",
                n.node,
                &n.gpu_name[..n.gpu_name.len().min(24)],
                n.rows,
                n.gpu_ms,
                n.upload_ms,
                n.total_ms,
                &n.counts[..5],
            );
        }
    }

    let report = serde_json::json!({
        "lower_ms": lower_ms,
        "ir": lowered.ir,
        "wgsl": kernel.wgsl,
        "spirv_bytes": kernel.spirv_bytes,
        "air_bytes": kernel.air_bytes,
        "dxil_bytes": kernel.dxil_bytes,
        "vm_checked_samples": vm_checked,
        "formats": fmt,
        "cluster_nodes": healths,
        "cpu_ground_truth_ms": {
            "3.5M": cpu_3_5m_ms,
            "35M": cpu_35m_ms,
            "140M": cpu_140m_ms,
        },
        "runs": runs,
    });

    if let Some(path) = out_json {
        std::fs::write(&path, serde_json::to_string_pretty(&report).unwrap())
            .expect("write json report");
        eprintln!("Wrote JSON report to {path}");
    }
}
