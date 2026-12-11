//! Shokado GPU Compute Worker (macOS Apple Silicon Metal / Windows NVIDIA RTX Vulkan & DX12).
//!
//! Receives WGSL compute shaders compiled from Mimas -> Shokado IR -> SPIR-V -> Naga,
//! executes them over a local bit-packed columnar shard (`.skdcol`), and returns a
//! tiny associative reduction (`[u32; 8]`, 32 bytes) over HTTP/1.1 JSON.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};

/// Bit-packed 32-bit chess game record (`.skdcol`, 4 bytes/game vs ~500 bytes raw PGN):
///   bits  0..2  : result (0 = draw, 1 = white win, 2 = black win, 3 = unfinished/other)
///   bits  2..14 : white_elo (0..4095)
///   bits 14..26 : black_elo (0..4095)
///   bits 26..32 : ply_bucket (0..63, representing ply / 4)
///
/// Pure function of `game_id` (SplitMix64 hash) so any shard range `[start..start+count]`
/// on any machine reproduces the exact same dataset bit-for-bit without copying GBs over LAN.
#[inline(always)]
pub fn synth_game(game_id: u64) -> u32 {
    let mut z = game_id.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^= z >> 31;

    // Realistic chess outcome distribution (~42% white win, ~34% black win, ~23% draw, ~1% other)
    let r_roll = (z & 0xff) as u32;
    let result: u32 = if r_roll < 59 {
        0 // draw (1/2-1/2)
    } else if r_roll < 166 {
        1 // white win (1-0)
    } else if r_roll < 253 {
        2 // black win (0-1)
    } else {
        3 // other/aborted
    };

    // Realistic FIDE/Lichess ELO distribution centered ~1850, range 1200..2850
    let w_elo: u32 = 1200 + (((z >> 8) & 0x3ff) as u32) + (((z >> 18) & 0x1ff) as u32);
    let b_elo: u32 = 1200 + (((z >> 27) & 0x3ff) as u32) + (((z >> 37) & 0x1ff) as u32);
    let ply_bucket: u32 = 4 + (((z >> 48) % 40) as u32); // 16..176 plies

    (result & 3) | ((w_elo & 4095) << 2) | ((b_elo & 4095) << 14) | ((ply_bucket & 63) << 26)
}

fn generate_shard(start: u64, count: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push(synth_game(start + i as u64));
    }
    out
}

fn load_shard_file(path: &PathBuf) -> std::io::Result<Vec<u32>> {
    let bytes = std::fs::read(path)?;
    if bytes.len() % 4 != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "shard file length is not a multiple of 4 bytes",
        ));
    }
    Ok(bytemuck::cast_slice::<u8, u32>(&bytes).to_vec())
}

fn save_shard_file(path: &PathBuf, data: &[u32]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, bytemuck::cast_slice(data))
}

struct CachedPipeline {
    pipeline: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
}

struct GpuWorker {
    node_name: String,
    adapter_name: String,
    backend: String,
    os: String,
    arch: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    shard_start: u64,
    shard_rows: usize,
    shard_host: Vec<u32>,
    shard_gpu: wgpu::Buffer,
    counts_gpu: wgpu::Buffer,
    staging_gpu: wgpu::Buffer,
    uniform_gpu: wgpu::Buffer,
    pipelines: HashMap<u64, CachedPipeline>,
    disk_path: Option<PathBuf>,
}

impl GpuWorker {
    fn new(node_name: String, start: u64, rows: usize, disk_path: Option<PathBuf>) -> Self {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .expect("no compatible GPU adapter found");

        let info = adapter.get_info();
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("shokado-worker"),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        }))
        .expect("failed to create wgpu device");

        let t0 = Instant::now();
        let shard_host = if let Some(ref p) = disk_path {
            if p.exists() {
                load_shard_file(p).unwrap_or_else(|_| generate_shard(start, rows))
            } else {
                let d = generate_shard(start, rows);
                let _ = save_shard_file(p, &d);
                d
            }
        } else {
            generate_shard(start, rows)
        };
        let actual_rows = shard_host.len();
        eprintln!(
            "[{node_name}] GPU: {} ({:?}) | shard [{start}..{}) = {} rows ({:.2} MiB) ready in {:.1} ms",
            info.name,
            info.backend,
            start + actual_rows as u64,
            actual_rows,
            (actual_rows * 4) as f64 / (1024.0 * 1024.0),
            t0.elapsed().as_secs_f64() * 1000.0,
        );

        let shard_gpu = Self::alloc_and_upload_shard(&device, &queue, &shard_host);

        let counts_gpu = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("counts_storage"),
            size: 64, // 16 u32 counters
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let staging_gpu = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("counts_staging"),
            size: 64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_gpu = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("query_uniforms"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            node_name,
            adapter_name: info.name,
            backend: format!("{:?}", info.backend),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            device,
            queue,
            shard_start: start,
            shard_rows: actual_rows,
            shard_host,
            shard_gpu,
            counts_gpu,
            staging_gpu,
            uniform_gpu,
            pipelines: HashMap::new(),
            disk_path,
        }
    }

    fn alloc_and_upload_shard(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &[u32],
    ) -> wgpu::Buffer {
        let byte_len = ((data.len().max(1)) * 4) as u64;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("games_shard_storage"),
            size: byte_len,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !data.is_empty() {
            queue.write_buffer(&buf, 0, bytemuck::cast_slice(data));
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        buf
    }

    fn reload_shard(&mut self, start: u64, rows: usize, write_disk: bool) -> (f64, f64) {
        let t_gen = Instant::now();
        self.shard_host = generate_shard(start, rows);
        self.shard_start = start;
        self.shard_rows = self.shard_host.len();
        if write_disk {
            if let Some(ref p) = self.disk_path {
                let _ = save_shard_file(p, &self.shard_host);
            }
        }
        let gen_ms = t_gen.elapsed().as_secs_f64() * 1000.0;

        let t_up = Instant::now();
        self.shard_gpu = Self::alloc_and_upload_shard(&self.device, &self.queue, &self.shard_host);
        let upload_ms = t_up.elapsed().as_secs_f64() * 1000.0;
        (gen_ms, upload_ms)
    }

    fn run_query(&mut self, req: &RunRequest) -> Result<RunResponse, String> {
        let t_total = Instant::now();

        // Optional cold-upload path (measures RAM -> VRAM copy + compute + readback)
        let mut upload_ms = 0.0;
        if req.cold_upload {
            let t_up = Instant::now();
            if !self.shard_host.is_empty() {
                self.queue
                    .write_buffer(&self.shard_gpu, 0, bytemuck::cast_slice(&self.shard_host));
            }
            upload_ms = t_up.elapsed().as_secs_f64() * 1000.0;
        }

        // Pipeline compilation (cached by WGSL + entry hash)
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        req.wgsl.hash(&mut hasher);
        req.entry.hash(&mut hasher);
        let key = hasher.finish();

        let t_compile = Instant::now();
        let pipeline_cached = self.pipelines.contains_key(&key);
        if !pipeline_cached {
            let shader = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("mimas_shokado_kernel"),
                    source: wgpu::ShaderSource::Wgsl(req.wgsl.as_str().into()),
                });
            let pipeline =
                self.device
                    .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some("mimas_shokado_pipeline"),
                        layout: None,
                        module: &shader,
                        entry_point: Some(&req.entry),
                        compilation_options: Default::default(),
                        cache: None,
                    });
            let bgl = pipeline.get_bind_group_layout(0);
            self.pipelines.insert(key, CachedPipeline { pipeline, bgl });
        }
        let compile_ms = t_compile.elapsed().as_secs_f64() * 1000.0;
        let cp = self.pipelines.get(&key).unwrap();

        // Zero output counters & write uniforms: [n_games, min_elo, extra...]
        let zeros = [0u32; 16];
        self.queue
            .write_buffer(&self.counts_gpu, 0, bytemuck::cast_slice(&zeros));

        let mut uvals = [0u32; 16];
        uvals[0] = self.shard_rows as u32;
        uvals[1] = req.min_elo;
        for (i, v) in req.extra_uniforms.iter().take(14).enumerate() {
            uvals[2 + i] = *v;
        }
        self.queue
            .write_buffer(&self.uniform_gpu, 0, bytemuck::cast_slice(&uvals));

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shokado_query_bg"),
            layout: &cp.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: req.games_binding,
                    resource: self.shard_gpu.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: req.counts_binding,
                    resource: self.counts_gpu.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: req.uniform_binding,
                    resource: self.uniform_gpu.as_entire_binding(),
                },
            ],
        });

        let workgroups = req.workgroups.unwrap_or(512).max(1);
        let t_gpu = Instant::now();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("shokado_query_enc"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("shokado_agg_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&cp.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(workgroups, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.counts_gpu, 0, &self.staging_gpu, 0, 64);
        self.queue.submit(Some(encoder.finish()));

        let slice = self.staging_gpu.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| format!("map recv error: {e}"))?
            .map_err(|e| format!("buffer map error: {e:?}"))?;

        let counts: Vec<u32> = {
            let view = slice
                .get_mapped_range()
                .map_err(|e| format!("mapped range error: {e:?}"))?;
            let u32s: &[u32] = bytemuck::cast_slice(&view);
            u32s[..8].to_vec()
        };
        self.staging_gpu.unmap();
        let gpu_ms = t_gpu.elapsed().as_secs_f64() * 1000.0;
        let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;

        Ok(RunResponse {
            ok: true,
            node: self.node_name.clone(),
            gpu_name: self.adapter_name.clone(),
            backend: self.backend.clone(),
            os: self.os.clone(),
            shard_start: self.shard_start,
            rows: self.shard_rows,
            shard_bytes: self.shard_rows * 4,
            counts,
            compile_ms,
            pipeline_cached,
            upload_ms,
            gpu_ms,
            total_ms,
        })
    }

    fn health(&self) -> HealthResponse {
        HealthResponse {
            ok: true,
            node: self.node_name.clone(),
            gpu_name: self.adapter_name.clone(),
            backend: self.backend.clone(),
            os: self.os.clone(),
            arch: self.arch.clone(),
            shard_start: self.shard_start,
            rows: self.shard_rows,
            shard_bytes: self.shard_rows * 4,
            cached_pipelines: self.pipelines.len(),
        }
    }
}

#[derive(Deserialize)]
struct LoadRequest {
    start: u64,
    rows: usize,
    #[serde(default)]
    write_disk: bool,
}

#[derive(Serialize)]
struct LoadResponse {
    ok: bool,
    node: String,
    shard_start: u64,
    rows: usize,
    shard_bytes: usize,
    gen_ms: f64,
    upload_ms: f64,
}

fn default_games_b() -> u32 { 3 }
fn default_counts_b() -> u32 { 4 }
fn default_uniform_b() -> u32 { 2 }

#[derive(Deserialize)]
struct RunRequest {
    wgsl: String,
    entry: String,
    #[serde(default)]
    min_elo: u32,
    #[serde(default)]
    extra_uniforms: Vec<u32>,
    #[serde(default)]
    workgroups: Option<u32>,
    #[serde(default)]
    cold_upload: bool,
    #[serde(default = "default_games_b")]
    games_binding: u32,
    #[serde(default = "default_counts_b")]
    counts_binding: u32,
    #[serde(default = "default_uniform_b")]
    uniform_binding: u32,
}

#[derive(Serialize)]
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

#[derive(Serialize)]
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

fn write_http_json(mut stream: TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn handle_client(stream: TcpStream, worker: Arc<Mutex<GpuWorker>>) {
    let _ = stream.set_nodelay(true);
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 2 {
        write_http_json(stream, "400 Bad Request", r#"{"ok":false,"error":"bad request"}"#);
        return;
    }
    let method = parts[0];
    let path = parts[1];

    let mut content_length: usize = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 && reader.read_exact(&mut body).is_err() {
        write_http_json(stream, "400 Bad Request", r#"{"ok":false,"error":"incomplete body"}"#);
        return;
    }

    match (method, path) {
        ("GET", "/health") => {
            let w = worker.lock().unwrap();
            let json = serde_json::to_string(&w.health()).unwrap();
            write_http_json(stream, "200 OK", &json);
        }
        ("POST", "/load") => match serde_json::from_slice::<LoadRequest>(&body) {
            Ok(req) => {
                let mut w = worker.lock().unwrap();
                let (gen_ms, upload_ms) = w.reload_shard(req.start, req.rows, req.write_disk);
                let resp = LoadResponse {
                    ok: true,
                    node: w.node_name.clone(),
                    shard_start: w.shard_start,
                    rows: w.shard_rows,
                    shard_bytes: w.shard_rows * 4,
                    gen_ms,
                    upload_ms,
                };
                write_http_json(stream, "200 OK", &serde_json::to_string(&resp).unwrap());
            }
            Err(e) => {
                write_http_json(
                    stream,
                    "400 Bad Request",
                    &serde_json::json!({"ok": false, "error": format!("bad /load JSON: {e}")})
                        .to_string(),
                );
            }
        },
        ("POST", "/run") => match serde_json::from_slice::<RunRequest>(&body) {
            Ok(req) => {
                let mut w = worker.lock().unwrap();
                match w.run_query(&req) {
                    Ok(resp) => {
                        write_http_json(stream, "200 OK", &serde_json::to_string(&resp).unwrap());
                    }
                    Err(e) => {
                        write_http_json(
                            stream,
                            "500 Internal Server Error",
                            &serde_json::json!({"ok": false, "error": e}).to_string(),
                        );
                    }
                }
            }
            Err(e) => {
                write_http_json(
                    stream,
                    "400 Bad Request",
                    &serde_json::json!({"ok": false, "error": format!("bad /run JSON: {e}")})
                        .to_string(),
                );
            }
        },
        _ => {
            write_http_json(stream, "404 Not Found", r#"{"ok":false,"error":"not found"}"#);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut bind = "0.0.0.0:7741".to_string();
    let mut node_name = std::env::consts::OS.to_string();
    let mut start: u64 = 0;
    let mut rows: usize = 1_750_000;
    let mut disk_path: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--bind" if i + 1 < args.len() => {
                bind = args[i + 1].clone();
                i += 2;
            }
            "--name" if i + 1 < args.len() => {
                node_name = args[i + 1].clone();
                i += 2;
            }
            "--start" if i + 1 < args.len() => {
                start = args[i + 1].parse().expect("invalid --start");
                i += 2;
            }
            "--rows" if i + 1 < args.len() => {
                rows = args[i + 1].parse().expect("invalid --rows");
                i += 2;
            }
            "--shard-file" if i + 1 < args.len() => {
                disk_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }

    let worker = Arc::new(Mutex::new(GpuWorker::new(node_name, start, rows, disk_path)));
    let listener = TcpListener::bind(&bind).expect("failed to bind TCP listener");
    eprintln!("shokado-worker listening on http://{bind}");

    for conn in listener.incoming() {
        if let Ok(stream) = conn {
            let w = Arc::clone(&worker);
            std::thread::spawn(move || handle_client(stream, w));
        }
    }
}
