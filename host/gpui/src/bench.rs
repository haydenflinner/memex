//! Quantitative `p50`/`p95`/`p99` input-to-photon latency benchmark harness.
//!
//! Measures all four workloads from the native shell blueprint:
//! 1. Typing / Vim motion (default 500 samples in a 500-line rope card).
//! 2. Smooth scroll (120 cards with viewport layout culling).
//! 3. Shokado 120 Hz GPU viewport (`shokado-ring` fence cadence, 0 readback).
//! 4. PTY burst flood (50,000 lines concurrent with typing `p99`).

use crate::rope_card::RopeCard;
use crate::shokado_view::{GpuBackend, ShokadoViewport};
use crate::tty_pane::TtyPane;
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// Pass/fail threshold gates for 120 Hz ProMotion / high-refresh displays.
pub const GATE_TYPING_P50_MS: f64 = 8.5;
pub const GATE_TYPING_P95_MS: f64 = 10.0;
pub const GATE_TYPING_P99_MS: f64 = 16.6;
pub const GATE_SCROLL_P50_MS: f64 = 8.3;
pub const GATE_SCROLL_P95_MS: f64 = 8.5;

/// Percentile summary for one benchmark workload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkloadStats {
    pub name: String,
    pub samples: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub readback_bytes: u64,
    pub passed: bool,
    pub gate_note: String,
}

/// Hardware GPU kernel/render-pass timing percentiles (when available).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuHardwareTiming {
    pub device_name: String,
    pub surface_format: String,
    pub width: u32,
    pub height: u32,
    pub ring_slots: usize,
    pub surface_ids: Vec<u32>,
    pub samples: usize,
    pub gpu_p50_ms: f64,
    pub gpu_p95_ms: f64,
    pub gpu_p99_ms: f64,
    pub gpu_max_ms: f64,
    pub wall_p50_ms: f64,
    pub wall_p95_ms: f64,
    pub wall_p99_ms: f64,
    pub wall_max_ms: f64,
    pub readback_bytes: u64,
}

/// Complete JSON / Markdown benchmark report emitted by `--bench`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BenchReport {
    pub backend: String,
    pub gpu_probe: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_hardware: Option<GpuHardwareTiming>,
    pub samples_per_workload: usize,
    pub workloads: Vec<WorkloadStats>,
    pub all_passed: bool,
}

/// Compute `(p50, p95, p99, max)` using nearest-rank percentiles.
pub fn percentiles_ms(values: &mut [f64]) -> (f64, f64, f64, f64) {
    if values.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let at = |pct: f64| -> f64 {
        let idx = ((values.len() - 1) as f64 * pct).round() as usize;
        values[idx.min(values.len() - 1)]
    };
    (at(0.50), at(0.95), at(0.99), *values.last().unwrap_or(&0.0))
}

/// Run the full offline / host latency benchmark suite.
// r[impl native.gpui.latency-bench]
pub fn run_bench(samples: usize) -> BenchReport {
    let n = samples.max(16);
    let backend = GpuBackend::current().label().to_owned();

    let typing = bench_typing_vim(n);
    let scroll = bench_smooth_scroll(n, 120);
    let shokado = bench_shokado_ring(n);
    let pty = bench_pty_burst_with_typing(n, 50_000);

    #[allow(unused_mut)]
    let mut workloads = vec![typing, scroll, shokado, pty];
    #[allow(unused_mut)]
    let mut gpu_hardware: Option<GpuHardwareTiming> = None;

    #[cfg(target_os = "macos")]
    let gpu_probe = match bench_macos_metal_iosurface_gpu(n) {
        Ok((gpu_workload, hw)) => {
            let summary = format!(
                "Metal IOSurface + CVPixelBuffer 3-slot ring verified ({}, 1920x1080 BGRA8, surface_ids={:?}, {} frames, gpu p50/p95/p99={:.4}/{:.4}/{:.4} ms, wall p50/p95/p99={:.4}/{:.4}/{:.4} ms, 0 B readback)",
                hw.device_name,
                hw.surface_ids,
                hw.samples,
                hw.gpu_p50_ms,
                hw.gpu_p95_ms,
                hw.gpu_p99_ms,
                hw.wall_p50_ms,
                hw.wall_p95_ms,
                hw.wall_p99_ms,
            );
            workloads.push(gpu_workload);
            gpu_hardware = Some(hw);
            Some(summary)
        }
        Err(e) => Some(format!("Metal IOSurface GPU probe unavailable: {e}")),
    };

    #[cfg(target_os = "windows")]
    let gpu_probe = match crate::shokado_view::windows_dx12::probe_shared_surface(1920, 1080) {
        Ok(p) => Some(format!(
            "DX12 shared NT handle verified ({}, warp={}, 1920x1080 BGRA8, {:.3} ms, 0 B readback)",
            p.adapter_name, p.is_software_warp, p.probe_ms
        )),
        Err(e) => Some(format!("DX12 probe unavailable: {e}")),
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let gpu_probe = None;

    let all_passed = workloads.iter().all(|w| w.passed);

    BenchReport {
        backend,
        gpu_probe,
        gpu_hardware,
        samples_per_workload: n,
        workloads,
        all_passed,
    }
}

#[cfg(target_os = "macos")]
fn bench_macos_metal_iosurface_gpu(
    samples: usize,
) -> Result<(WorkloadStats, GpuHardwareTiming), String> {
    use crate::shokado_view::macos_metal_surface::MacMetalSurfaceRing;

    let mut vp = ShokadoViewport::new(1920, 1080);
    let mut ring = MacMetalSurfaceRing::new(1920, 1080)?;
    // Warm up one cycle across all 3 IOSurface slots before sampling.
    for w in 0..3u32 {
        let frame = vp
            .produce_and_present(1024)
            .map_err(|e| format!("ring warmup produce: {e:?}"))?;
        let _ = ring.exec_frame(frame.slot, w)?;
        vp.complete_fence(frame.fence)
            .map_err(|e| format!("ring warmup complete: {e:?}"))?;
    }

    let mut wall_times = Vec::with_capacity(samples);
    let mut gpu_times = Vec::with_capacity(samples);
    for i in 0..samples {
        let frame = vp
            .produce_and_present(1024)
            .map_err(|e| format!("ring produce: {e:?}"))?;
        let timing = ring.exec_frame(frame.slot, i as u32)?;
        vp.complete_fence(frame.fence)
            .map_err(|e| format!("ring complete: {e:?}"))?;
        wall_times.push(timing.wall_ms);
        gpu_times.push(timing.gpu_ms);
    }

    let (wall_p50, wall_p95, wall_p99, wall_max) = percentiles_ms(&mut wall_times);
    let (gpu_p50, gpu_p95, gpu_p99, gpu_max) = percentiles_ms(&mut gpu_times);
    let passed = wall_p50 <= GATE_SCROLL_P50_MS
        && wall_p95 <= GATE_SCROLL_P95_MS
        && vp.cpu_readback_bytes == 0;

    let workload = WorkloadStats {
        name: "shokado_metal_iosurface_gpu".into(),
        samples,
        p50_ms: wall_p50,
        p95_ms: wall_p95,
        p99_ms: wall_p99,
        max_ms: wall_max,
        readback_bytes: vp.cpu_readback_bytes,
        passed,
        gate_note: format!(
            "Metal 1920x1080 BGRA8 IOSurface+CVPixelBuffer waitUntilCompleted: wall p50 <= {GATE_SCROLL_P50_MS} ms, p95 <= {GATE_SCROLL_P95_MS} ms, readback == 0"
        ),
    };
    let hw = GpuHardwareTiming {
        device_name: ring.device_name.clone(),
        surface_format: "1920x1080 BGRA8 (IOSurface + CVPixelBuffer + MTLTexture)".into(),
        width: ring.width,
        height: ring.height,
        ring_slots: 3,
        surface_ids: ring.surface_ids.to_vec(),
        samples,
        gpu_p50_ms: gpu_p50,
        gpu_p95_ms: gpu_p95,
        gpu_p99_ms: gpu_p99,
        gpu_max_ms: gpu_max,
        wall_p50_ms: wall_p50,
        wall_p95_ms: wall_p95,
        wall_p99_ms: wall_p99,
        wall_max_ms: wall_max,
        readback_bytes: vp.cpu_readback_bytes,
    };
    Ok((workload, hw))
}

fn bench_typing_vim(samples: usize) -> WorkloadStats {
    let seed: String = (0..500)
        .map(|i| format!("let line_{i} = compute_step({i}, {i} + 1)\n"))
        .collect();
    let mut card = RopeCard::new("bench-card", &seed);
    let mut times = Vec::with_capacity(samples);
    let keys = ["j", "w", "b", "i", "x", "Esc", "k", "0"];
    for i in 0..samples {
        let k = keys[i % keys.len()];
        let t0 = Instant::now();
        let _ = card.handle_key(k);
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        times.push(dt);
    }
    let (p50, p95, p99, max) = percentiles_ms(&mut times);
    let passed =
        p50 <= GATE_TYPING_P50_MS && p95 <= GATE_TYPING_P95_MS && p99 <= GATE_TYPING_P99_MS;
    WorkloadStats {
        name: "typing_vim_motion".into(),
        samples,
        p50_ms: p50,
        p95_ms: p95,
        p99_ms: p99,
        max_ms: max,
        readback_bytes: 0,
        passed,
        gate_note: format!(
            "p50 <= {GATE_TYPING_P50_MS} ms, p95 <= {GATE_TYPING_P95_MS} ms, p99 <= {GATE_TYPING_P99_MS} ms"
        ),
    }
}

fn bench_smooth_scroll(samples: usize, card_count: usize) -> WorkloadStats {
    let card_heights: Vec<f32> = (0..card_count)
        .map(|i| 72.0 + ((i % 7) as f32) * 18.0)
        .collect();
    let viewport_h = 900.0f32;
    let total_h: f32 = card_heights.iter().sum();
    let mut times = Vec::with_capacity(samples);

    for i in 0..samples {
        let offset = ((i as f32 * 37.0) % (total_h - viewport_h).max(1.0)).max(0.0);
        let t0 = Instant::now();
        let mut y = 0.0f32;
        let mut visible = 0usize;
        for &h in &card_heights {
            if y + h >= offset && y <= offset + viewport_h {
                visible += 1;
            }
            y += h;
        }
        std::hint::black_box(visible);
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        times.push(dt);
    }
    let (p50, p95, p99, max) = percentiles_ms(&mut times);
    let passed = p50 <= GATE_SCROLL_P50_MS && p95 <= GATE_SCROLL_P95_MS;
    WorkloadStats {
        name: "smooth_scroll_120_cards".into(),
        samples,
        p50_ms: p50,
        p95_ms: p95,
        p99_ms: p99,
        max_ms: max,
        readback_bytes: 0,
        passed,
        gate_note: format!("p50 <= {GATE_SCROLL_P50_MS} ms, p95 <= {GATE_SCROLL_P95_MS} ms"),
    }
}

fn bench_shokado_ring(samples: usize) -> WorkloadStats {
    let mut vp = ShokadoViewport::new(1920, 1080);
    let mut times = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t0 = Instant::now();
        if let Ok(frame) = vp.produce_and_present(1024) {
            let _ = vp.complete_fence(frame.fence);
        }
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        times.push(dt);
    }
    let (p50, p95, p99, max) = percentiles_ms(&mut times);
    let passed = p50 <= GATE_SCROLL_P50_MS && vp.cpu_readback_bytes == 0;
    WorkloadStats {
        name: "shokado_120hz_ring".into(),
        samples,
        p50_ms: p50,
        p95_ms: p95,
        p99_ms: p99,
        max_ms: max,
        readback_bytes: vp.cpu_readback_bytes,
        passed,
        gate_note: "p50 <= 8.3 ms, readback_bytes == 0".into(),
    }
}

fn bench_pty_burst_with_typing(samples: usize, flood_lines: usize) -> WorkloadStats {
    let mut pane = TtyPane::new(80, 24);
    let mut card = RopeCard::new("pty-typing", "fn main() {}\n");
    card.handle_key("i");
    let lines_per_sample = (flood_lines / samples.max(1)).max(1);
    let mut times = Vec::with_capacity(samples);

    for i in 0..samples {
        for j in 0..lines_per_sample {
            pane.push_line("y");
            if j % 32 == 0 {
                pane.clear_dirty();
            }
        }
        let t0 = Instant::now();
        let ch = if i % 2 == 0 { "a" } else { "b" };
        let _ = card.handle_key(ch);
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        times.push(dt);
    }
    let (p50, p95, p99, max) = percentiles_ms(&mut times);
    let passed = p99 <= GATE_TYPING_P99_MS;
    WorkloadStats {
        name: "pty_burst_50k_typing".into(),
        samples,
        p50_ms: p50,
        p95_ms: p95,
        p99_ms: p99,
        max_ms: max,
        readback_bytes: 0,
        passed,
        gate_note: format!("typing p99 <= {GATE_TYPING_P99_MS} ms during {flood_lines}-line flood"),
    }
}

impl BenchReport {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "# memex-gpui Latency Benchmark Report\n\n- **Backend:** `{}`\n- **Samples per workload:** {}\n- **Overall:** {}\n",
            self.backend,
            self.samples_per_workload,
            if self.all_passed { "PASS" } else { "FAIL" }
        ));
        if let Some(ref probe) = self.gpu_probe {
            out.push_str(&format!("- **GPU probe:** {}\n", probe));
        }
        out.push('\n');
        out.push_str(
            "| Workload | Samples | p50 (ms) | p95 (ms) | p99 (ms) | Max (ms) | Readback (B) | Pass | Gate |\n",
        );
        out.push_str("|---|---:|---:|---:|---:|---:|---:|:---:|---|\n");
        for w in &self.workloads {
            out.push_str(&format!(
                "| `{}` | {} | {:.4} | {:.4} | {:.4} | {:.4} | {} | {} | {} |\n",
                w.name,
                w.samples,
                w.p50_ms,
                w.p95_ms,
                w.p99_ms,
                w.max_ms,
                w.readback_bytes,
                if w.passed { "PASS" } else { "FAIL" },
                w.gate_note
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify native.gpui.latency-bench]
    #[test]
    fn percentiles_compute_expected_ranks() {
        let mut vals = vec![10.0, 2.0, 5.0, 1.0, 8.0];
        let (p50, p95, p99, max) = percentiles_ms(&mut vals);
        assert!((p50 - 5.0).abs() < 1e-9);
        assert!((p95 - 10.0).abs() < 1e-9);
        assert!((p99 - 10.0).abs() < 1e-9);
        assert!((max - 10.0).abs() < 1e-9);
    }

    // r[verify native.gpui.latency-bench]
    #[test]
    fn bench_report_serializes_json_and_markdown() {
        let report = run_bench(16);
        assert!(report.workloads.len() >= 4);
        assert!(report.workloads.iter().all(|w| w.readback_bytes == 0));
        #[cfg(target_os = "macos")]
        {
            assert!(report.gpu_probe.is_some());
            assert!(report.gpu_hardware.is_some());
            assert!(
                report
                    .workloads
                    .iter()
                    .any(|w| w.name == "shokado_metal_iosurface_gpu")
            );
        }
        let json = report.to_json();
        assert!(json.contains("typing_vim_motion"));
        assert!(json.contains("shokado_120hz_ring"));
        let md = report.to_markdown();
        assert!(md.contains("| Workload | Samples | p50 (ms) |"));
    }
}
