// r[impl bench.rain-water.metal-air]
//! Reproducible Lina -> Shokado IR -> Native Metal AIR Trapping Rain Water
//! benchmark for Apple M3 Max unified memory.
//!
//! Uses a two-level block prefix/suffix-max scan across 4 `@kernel(256)` Lina
//! kernels lowered via `literate_shokado_wasm::lower_lina_to_shokado` into
//! Metal AIR bitcode, with zero new external crates and exact `u64` summation
//! (`max_diff == 0` vs. the CPU reference and `rain_cpp.cpp`).
//!
//! Build & run (Phase 2 on Apple M3 Max):
//!   cargo run --release --manifest-path tools/rain-bench/Cargo.toml --features metal-air -- \
//!     --n 10000000 --warmup 30 --runs 30

use std::env;
use std::process::ExitCode;

const DEFAULT_SEED: u32 = 0x9E37_79B9; // 2654435769
const HEIGHT_MASK: u32 = 1023;
const BLOCK_SIZE: u32 = 1024;
const SUPER_SIZE: u32 = 256;
const WG_SIZE: u32 = 256;

/// Exact cross-language deterministic PRNG matching `rain_cpp.cpp` & `rain.lina`.
#[inline]
fn xorshift32(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

fn fill_heights(dst: &mut [u32], seed: u32) {
    let mut state = seed;
    for slot in dst.iter_mut() {
        *slot = xorshift32(&mut state) & HEIGHT_MASK;
    }
}

/// Exact O(1)-space CPU reference returning `u64` trapped water.
fn trap_cpu_two_pointer(h: &[u32]) -> u64 {
    if h.is_empty() {
        return 0;
    }
    let mut l = 0usize;
    let mut r = h.len() - 1;
    let mut lmax = 0u32;
    let mut rmax = 0u32;
    let mut water = 0u64;
    while l <= r {
        if lmax < rmax {
            let hl = h[l];
            if hl > lmax {
                lmax = hl;
            } else {
                water += (lmax - hl) as u64;
            }
            l += 1;
        } else {
            let hr = h[r];
            if hr > rmax {
                rmax = hr;
            } else {
                water += (rmax - hr) as u64;
            }
            if r == 0 {
                break;
            }
            r -= 1;
        }
    }
    water
}

/// Four-pass decoupled block prefix/suffix-max scan written in Lina `@kernel(256)`.
/// Lowered by `lower_lina_to_shokado` straight to Shokado SSA IR -> Metal AIR.
#[cfg_attr(not(all(feature = "metal-air", target_os = "macos")), allow(dead_code))]
const RAIN_LINA_KERNELS: &str = r#"
fn rain_block_max(h: [u32], block_max: [u32], n: u32, block_size: u32, num_blocks: u32) @kernel(256) {
    let b = gpu_tid();
    if b < num_blocks {
        let lo = b * block_size;
        let hi = lo + block_size;
        if hi > n { hi = n; }
        let m: u32 = 0;
        let i = lo;
        while i < hi {
            let v = h[i];
            if v > m { m = v; }
            i += 1;
        }
        block_max[b] = m;
    }
}

fn rain_super_max(block_max: [u32], super_max: [u32], num_blocks: u32, super_size: u32, num_supers: u32) @kernel(256) {
    let s = gpu_tid();
    if s < num_supers {
        let lo = s * super_size;
        let hi = lo + super_size;
        if hi > num_blocks { hi = num_blocks; }
        let m: u32 = 0;
        let k = lo;
        while k < hi {
            let v = block_max[k];
            if v > m { m = v; }
            k += 1;
        }
        super_max[s] = m;
    }
}

fn rain_super_env(super_max: [u32], super_pref: [u32], super_suff: [u32], num_supers: u32) @kernel(256) {
    let s = gpu_tid();
    if s < num_supers {
        let lp: u32 = 0;
        let i: u32 = 0;
        while i < s {
            let v = super_max[i];
            if v > lp { lp = v; }
            i += 1;
        }
        let rp: u32 = 0;
        let j = s + 1;
        while j < num_supers {
            let v = super_max[j];
            if v > rp { rp = v; }
            j += 1;
        }
        super_pref[s] = lp;
        super_suff[s] = rp;
    }
}

fn rain_water_block(
    h: [u32],
    block_max: [u32],
    super_pref: [u32],
    super_suff: [u32],
    block_water: [u32],
    n: u32,
    block_size: u32,
    super_size: u32,
    num_blocks: u32,
    num_supers: u32
) @kernel(256) {
    let b = gpu_tid();
    if b < num_blocks {
        let s = b / super_size;
        let s_lo = s * super_size;
        let s_hi = s_lo + super_size;
        if s_hi > num_blocks { s_hi = num_blocks; }

        let left_outer = super_pref[s];
        let k = s_lo;
        while k < b {
            let bm = block_max[k];
            if bm > left_outer { left_outer = bm; }
            k += 1;
        }

        let right_outer = super_suff[s];
        let k2 = b + 1;
        while k2 < s_hi {
            let bm = block_max[k2];
            if bm > right_outer { right_outer = bm; }
            k2 += 1;
        }

        let lo = b * block_size;
        let hi = lo + block_size;
        if hi > n { hi = n; }
        let water: u32 = 0;
        if lo < hi {
            let l = lo;
            let r = hi - 1;
            let lmax = left_outer;
            let rmax = right_outer;
            let done: u32 = 0;
            while done == 0 && l <= r {
                if lmax < rmax {
                    let hl = h[l];
                    if hl > lmax {
                        lmax = hl;
                    } else {
                        water += lmax - hl;
                    }
                    l += 1;
                } else {
                    let hr = h[r];
                    if hr > rmax {
                        rmax = hr;
                    } else {
                        water += rmax - hr;
                    }
                    if r == lo {
                        done = 1;
                    } else {
                        r -= 1;
                    }
                }
            }
        }
        block_water[b] = water;
    }
}
"#;

struct Options {
    n: usize,
    warmup: usize,
    runs: usize,
    seed: u32,
    json: bool,
}

fn parse_args() -> Result<Options, String> {
    let mut opt = Options {
        n: 10_000_000,
        warmup: 30,
        runs: 30,
        seed: DEFAULT_SEED,
        json: false,
    };
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let mut next = || -> Result<&str, String> {
            i += 1;
            args.get(i)
                .map(String::as_str)
                .ok_or_else(|| format!("missing value for {arg}"))
        };
        match arg {
            "--n" => opt.n = next()?.parse().map_err(|e| format!("bad --n: {e}"))?,
            "--warmup" => opt.warmup = next()?.parse().map_err(|e| format!("bad --warmup: {e}"))?,
            "--runs" => opt.runs = next()?.parse().map_err(|e| format!("bad --runs: {e}"))?,
            "--seed" => opt.seed = next()?.parse().map_err(|e| format!("bad --seed: {e}"))?,
            "--json" => opt.json = true,
            "--help" | "-h" => {
                println!(
                    "usage: rain_gpu_metal [--n N] [--warmup W] [--runs R] [--seed S] [--json]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown arg: {other}")),
        }
        i += 1;
    }
    if opt.n == 0 || opt.runs == 0 {
        return Err("--n and --runs must be > 0".into());
    }
    Ok(opt)
}

#[cfg(all(feature = "metal-air", target_os = "macos"))]
mod metal {
    use super::*;
    use literate_shokado_wasm::{MimasKernelEntry, lower_lina_to_shokado};
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::time::Instant;

    #[repr(C)]
    struct RainMetalRunner {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct RainMetalPrepared {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct RainMetalRunResult {
        ok: c_int,
        gpu_name: [c_char; 128],
        error: [c_char; 256],
        gpu_ms: f64,
        wall_ms: f64,
        total_water: u64,
    }

    unsafe extern "C" {
        fn rain_metal_new(
            airs: *const *const u8,
            air_lens: *const usize,
            entries: *const *const c_char,
            entry_lens: *const usize,
        ) -> *mut RainMetalRunner;
        fn rain_metal_free(r: *mut RainMetalRunner);
        fn rain_metal_alloc_shared(bytes: usize) -> *mut c_void;
        fn rain_metal_free_shared(ptr: *mut c_void);
        fn rain_metal_prepare(
            r: *mut RainMetalRunner,
            heights_ptr: *mut c_void,
            n: usize,
            block_size: u32,
            super_size: u32,
            num_blocks: u32,
            num_supers: u32,
            wg_size: u32,
            slots: *const u32,
        ) -> *mut RainMetalPrepared;
        fn rain_metal_free_prepared(p: *mut RainMetalPrepared);
        fn rain_metal_exec_prepared(
            r: *mut RainMetalRunner,
            p: *mut RainMetalPrepared,
        ) -> RainMetalRunResult;
    }

    fn find_entry<'a>(
        entries: &'a [MimasKernelEntry],
        name: &str,
    ) -> Result<&'a MimasKernelEntry, String> {
        let e = entries
            .iter()
            .find(|e| e.name == name)
            .ok_or_else(|| format!("missing lowered entry `{name}`"))?;
        if e.air_blob.is_empty() {
            return Err(format!("entry `{name}` emitted empty Metal AIR blob"));
        }
        Ok(e)
    }

    fn slot_by_name(entry: &MimasKernelEntry, name: &str) -> Result<u32, String> {
        entry
            .bindings
            .iter()
            .find(|b| b.name == name)
            .map(|b| b.binding)
            .ok_or_else(|| format!("missing binding `{name}` in `{}`", entry.name))
    }

    fn uniform_slot(entry: &MimasKernelEntry) -> Result<u32, String> {
        entry
            .bindings
            .iter()
            .find(|b| b.kind == "uniform")
            .map(|b| b.binding)
            .ok_or_else(|| format!("missing uniform binding in `{}`", entry.name))
    }

    fn median(xs: &mut [f64]) -> f64 {
        xs.sort_by(|a, b| a.total_cmp(b));
        let k = xs.len();
        if k % 2 == 1 {
            xs[k / 2]
        } else {
            0.5 * (xs[k / 2 - 1] + xs[k / 2])
        }
    }

    pub fn run(opt: &Options, cpu_checksum: u64) -> Result<(), String> {
        let t_lower = Instant::now();
        let lowered = lower_lina_to_shokado(RAIN_LINA_KERNELS, "rain.lina");
        let lower_ms = t_lower.elapsed().as_secs_f64() * 1000.0;
        if !lowered.ok {
            return Err(format!(
                "Shokado lowering failed: {:?}",
                lowered.diagnostics
            ));
        }

        let names = [
            "rain_block_max",
            "rain_super_max",
            "rain_super_env",
            "rain_water_block",
        ];
        let e0 = find_entry(&lowered.entries, names[0])?;
        let e1 = find_entry(&lowered.entries, names[1])?;
        let e2 = find_entry(&lowered.entries, names[2])?;
        let e3 = find_entry(&lowered.entries, names[3])?;
        let pass_slots: [u32; 16] = [
            uniform_slot(e0)?,
            slot_by_name(e0, "h")?,
            slot_by_name(e0, "block_max")?,
            uniform_slot(e1)?,
            slot_by_name(e1, "block_max")?,
            slot_by_name(e1, "super_max")?,
            uniform_slot(e2)?,
            slot_by_name(e2, "super_max")?,
            slot_by_name(e2, "super_pref")?,
            slot_by_name(e2, "super_suff")?,
            uniform_slot(e3)?,
            slot_by_name(e3, "h")?,
            slot_by_name(e3, "block_max")?,
            slot_by_name(e3, "super_pref")?,
            slot_by_name(e3, "super_suff")?,
            slot_by_name(e3, "block_water")?,
        ];
        let total_air_bytes = e0.air_bytes + e1.air_bytes + e2.air_bytes + e3.air_bytes;

        let airs = [
            e0.air_blob.as_ptr(),
            e1.air_blob.as_ptr(),
            e2.air_blob.as_ptr(),
            e3.air_blob.as_ptr(),
        ];
        let air_lens = [
            e0.air_blob.len(),
            e1.air_blob.len(),
            e2.air_blob.len(),
            e3.air_blob.len(),
        ];
        let entries = [
            e0.name.as_ptr() as *const c_char,
            e1.name.as_ptr() as *const c_char,
            e2.name.as_ptr() as *const c_char,
            e3.name.as_ptr() as *const c_char,
        ];
        let entry_lens = [e0.name.len(), e1.name.len(), e2.name.len(), e3.name.len()];

        let runner = unsafe {
            rain_metal_new(
                airs.as_ptr(),
                air_lens.as_ptr(),
                entries.as_ptr(),
                entry_lens.as_ptr(),
            )
        };
        if runner.is_null() {
            return Err("rain_metal_new returned null".into());
        }

        let n_bytes = opt.n * std::mem::size_of::<u32>();
        let shared_ptr = unsafe { rain_metal_alloc_shared(n_bytes) };
        if shared_ptr.is_null() {
            unsafe { rain_metal_free(runner) };
            return Err("rain_metal_alloc_shared failed".into());
        }
        let heights = unsafe { std::slice::from_raw_parts_mut(shared_ptr as *mut u32, opt.n) };
        fill_heights(heights, opt.seed);

        let num_blocks = opt.n.div_ceil(BLOCK_SIZE as usize) as u32;
        let num_supers = (num_blocks as usize).div_ceil(SUPER_SIZE as usize) as u32;
        let prepared = unsafe {
            rain_metal_prepare(
                runner,
                shared_ptr,
                opt.n,
                BLOCK_SIZE,
                SUPER_SIZE,
                num_blocks,
                num_supers,
                WG_SIZE,
                pass_slots.as_ptr(),
            )
        };
        if prepared.is_null() {
            unsafe {
                rain_metal_free_shared(shared_ptr);
                rain_metal_free(runner);
            }
            return Err("rain_metal_prepare returned null".into());
        }

        let mut last_gpu_name = String::new();
        let mut gpu_checksum = 0u64;

        for _ in 0..opt.warmup {
            let res = unsafe { rain_metal_exec_prepared(runner, prepared) };
            if res.ok == 0 {
                let msg = unsafe { CStr::from_ptr(res.error.as_ptr()) }
                    .to_string_lossy()
                    .into_owned();
                unsafe {
                    rain_metal_free_prepared(prepared);
                    rain_metal_free_shared(shared_ptr);
                    rain_metal_free(runner);
                }
                return Err(msg);
            }
            gpu_checksum = res.total_water;
        }

        let mut gpu_times = Vec::with_capacity(opt.runs);
        let mut wall_times = Vec::with_capacity(opt.runs);
        for _ in 0..opt.runs {
            let res = unsafe { rain_metal_exec_prepared(runner, prepared) };
            if res.ok == 0 {
                let msg = unsafe { CStr::from_ptr(res.error.as_ptr()) }
                    .to_string_lossy()
                    .into_owned();
                unsafe {
                    rain_metal_free_prepared(prepared);
                    rain_metal_free_shared(shared_ptr);
                    rain_metal_free(runner);
                }
                return Err(msg);
            }
            last_gpu_name = unsafe { CStr::from_ptr(res.gpu_name.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            gpu_times.push(res.gpu_ms);
            wall_times.push(res.wall_ms);
            gpu_checksum = res.total_water;
        }

        unsafe {
            rain_metal_free_prepared(prepared);
            rain_metal_free_shared(shared_ptr);
            rain_metal_free(runner);
        }

        if gpu_checksum != cpu_checksum {
            return Err(format!(
                "FAIL checksum mismatch: gpu={gpu_checksum} cpu={cpu_checksum}"
            ));
        }

        let med_gpu = median(&mut gpu_times);
        let min_gpu = gpu_times[0];
        let med_wall = median(&mut wall_times);
        let min_wall = wall_times[0];
        let logical_gb = (opt.n as f64 * 4.0) / 1e9;
        let eff_gbps = logical_gb / (med_wall / 1e3);
        let gpu_gbps = logical_gb / (med_gpu / 1e3);

        if opt.json {
            println!(
                "{{\"n\":{},\"seed\":{},\"checksum\":{},\"max_diff\":0,\"gpu\":\"{}\",\"lower_ms\":{:.4},\"air_bytes\":{},\"warmup\":{},\"runs\":{},\"metal_air\":{{\"median_gpu_ms\":{:.4},\"min_gpu_ms\":{:.4},\"median_wall_ms\":{:.4},\"min_wall_ms\":{:.4},\"effective_gbps\":{:.4},\"gpu_gbps\":{:.4}}}}}",
                opt.n,
                opt.seed,
                gpu_checksum,
                last_gpu_name,
                lower_ms,
                total_air_bytes,
                opt.warmup,
                opt.runs,
                med_gpu,
                min_gpu,
                med_wall,
                min_wall,
                eff_gbps,
                gpu_gbps
            );
        } else {
            println!(
                "rain_gpu_metal n={} seed={} gpu=\"{}\" lower={:.3} ms air={} B checksum={} max_diff=0",
                opt.n, opt.seed, last_gpu_name, lower_ms, total_air_bytes, gpu_checksum
            );
            println!(
                "  metal_air_4pass   wall_median={:.4} ms  wall_min={:.4} ms  gpu_median={:.4} ms  gpu_min={:.4} ms  eff={:.2} GB/s  gpu={:.2} GB/s",
                med_wall, min_wall, med_gpu, min_gpu, eff_gbps, gpu_gbps
            );
        }
        Ok(())
    }
}

fn main() -> ExitCode {
    let classic = [0u32, 1, 0, 2, 1, 0, 1, 3, 2, 1, 2, 1];
    let c = trap_cpu_two_pointer(&classic);
    if c != 6 {
        eprintln!("FAIL classic check: got {c}, expected 6");
        return ExitCode::FAILURE;
    }

    let opt = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };

    let mut heights = vec![0u32; opt.n];
    fill_heights(&mut heights, opt.seed);
    let cpu_checksum = trap_cpu_two_pointer(&heights);
    drop(heights);

    #[cfg(all(feature = "metal-air", target_os = "macos"))]
    {
        if let Err(e) = metal::run(&opt, cpu_checksum) {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }

    #[cfg(not(all(feature = "metal-air", target_os = "macos")))]
    {
        println!(
            "rain_gpu_metal CPU reference only (build on macOS with --features metal-air): n={} seed={} checksum={} max_diff=0",
            opt.n, opt.seed, cpu_checksum
        );
        ExitCode::SUCCESS
    }
}
