//! One million entities, three systems: gravity, integrate, bounce.
//!
//! The systems are the ones on `host/web/lessons/gpu/ecs-gpu-bevy-bench.memex`.
//! Every mode runs the same arithmetic in f32 on the same seeded world. The
//! output is one JSON line per mode, so two machines can be compared line by line.
//!
//! CPU modes (no features): `oop`, `soa_systems`, `soa_fused`, `soa_fused_mt`.
//! `--features bevy`: `bevy`, `bevy_par`.
//! `--features gpu`: `wgpu` (the fused Shokado kernel, WGSL through wgpu).
//! `--features metal-air` (macOS): `metal_air` (the fused kernel as a Metal AIR blob).
//! With `gpu`, `dxil` reports the size of the DXIL blob. No D3D12 runner exists yet.
//!
//! r[verify bento.ecs.wave-fusion]

use std::time::Instant;

/// The page's systems, byte for byte. The test below fails if the page drifts.
pub const SYSTEMS: &str = r#"
struct Pos { x: float, y: float }
struct Vel { dx: float, dy: float }
struct Sim { dt: float, gravity: float, w: float, h: float }
fn gravity(v: inout Vel, s: Res<Sim>) { v.dy += s.value.gravity * s.value.dt }
fn integrate(p: inout Pos, v: Vel, s: Res<Sim>) {
    p.x += v.dx * s.value.dt
    p.y += v.dy * s.value.dt
}
fn bounce(p: inout Pos, v: inout Vel, s: Res<Sim>) {
    if p.x < 0.0 { p.x = 0.0; v.dx = 0.0 - v.dx }
    if p.x > s.value.w { p.x = s.value.w; v.dx = 0.0 - v.dx }
    if p.y > s.value.h { p.y = s.value.h; v.dy = 0.0 - v.dy * 0.9 }
}
"#;

/// The page's fuse spec with `frozen` on, no CPU score system and no baked fields.
/// `ecs-gpu-kit.lina` `fuse_spec` makes it; bits: Pos 1, Vel 2, Frozen 8.
pub const SPEC: &str = r#"{"kernels":[{"name":"fused_0","workgroup":256,"systems":[{"name":"gravity","with_bits":2,"without_bits":8},{"name":"integrate","with_bits":3,"without_bits":8},{"name":"bounce","with_bits":3,"without_bits":0}],"columns":[{"component":"Vel","field":"dx","ty":"f32","read":true,"write":true},{"component":"Vel","field":"dy","ty":"f32","read":true,"write":true},{"component":"Pos","field":"x","ty":"f32","read":true,"write":true},{"component":"Pos","field":"y","ty":"f32","read":true,"write":true}],"constants":[],"has_mask":true}]}"#;

const POS: u32 = 1;
const VEL: u32 = 2;
const FROZEN: u32 = 8;
const TAG_EVERY: usize = 10;

#[derive(Clone, Copy, Debug)]
pub struct Sim {
    pub dt: f32,
    pub gravity: f32,
    pub w: f32,
    pub h: f32,
}

impl Sim {
    fn page() -> Self {
        Sim {
            dt: 1.0 / 60.0,
            gravity: 120.0,
            w: 720.0,
            h: 405.0,
        }
    }
}

/// The world as named columns, the same layout the GPU binds.
#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub pos_x: Vec<f32>,
    pub pos_y: Vec<f32>,
    pub vel_dx: Vec<f32>,
    pub vel_dy: Vec<f32>,
    pub ecs_mask: Vec<u32>,
}

/// The R2 Weyl seed that `bentoecs.lina` uses, so the live page and the bench
/// start from the same world.
fn seed_value(i: usize, salt: usize, lo: f64, hi: f64) -> f32 {
    const STRIDES: [f64; 6] = [
        0.6180339887498949,
        0.7548776662466927,
        0.5698402909980532,
        0.4142135623730951,
        0.7320508075688772,
        0.2360679774997897,
    ];
    let a = STRIDES[salt % STRIDES.len()] + (salt / STRIDES.len()) as f64 * 0.1;
    let t = (i as f64 + 1.0) * a;
    (lo + (t - t.floor()) * (hi - lo)) as f32
}

pub fn seed(n: usize) -> World {
    // Salts follow the page's seed order: pos_x, pos_y, vel_dx, vel_dy.
    World {
        pos_x: (0..n).map(|i| seed_value(i, 0, 0.0, 720.0)).collect(),
        pos_y: (0..n).map(|i| seed_value(i, 1, 0.0, 300.0)).collect(),
        vel_dx: (0..n).map(|i| seed_value(i, 2, -80.0, 80.0)).collect(),
        vel_dy: (0..n).map(|i| seed_value(i, 3, -80.0, 40.0)).collect(),
        ecs_mask: (0..n)
            .map(|i| {
                if i % TAG_EVERY == 0 {
                    POS | VEL | FROZEN
                } else {
                    POS | VEL
                }
            })
            .collect(),
    }
}

impl World {
    fn len(&self) -> usize {
        self.pos_x.len()
    }

    /// f64 sum of every float column. Order-independent enough to compare modes.
    pub fn checksum(&self) -> f64 {
        let mut s = 0.0f64;
        for i in 0..self.len() {
            s += self.pos_x[i] as f64
                + self.pos_y[i] as f64
                + self.vel_dx[i] as f64
                + self.vel_dy[i] as f64;
        }
        s
    }

    /// Largest absolute difference against another world of the same order.
    pub fn max_diff(&self, other: &World) -> f64 {
        let cols = [
            (&self.pos_x, &other.pos_x),
            (&self.pos_y, &other.pos_y),
            (&self.vel_dx, &other.vel_dx),
            (&self.vel_dy, &other.vel_dy),
        ];
        let mut d = 0.0f64;
        for (a, b) in cols {
            for i in 0..a.len() {
                d = d.max((a[i] as f64 - b[i] as f64).abs());
            }
        }
        d
    }
}

// --- The three systems, written once for one entity ---------------------------

#[inline(always)]
fn runs(mask: u32, with: u32, without: u32) -> bool {
    (mask & with) == with && (mask & without) == 0
}

#[inline(always)]
fn sys_gravity(dy: &mut f32, s: &Sim) {
    *dy += s.gravity * s.dt;
}

#[inline(always)]
fn sys_integrate(x: &mut f32, y: &mut f32, dx: f32, dy: f32, s: &Sim) {
    *x += dx * s.dt;
    *y += dy * s.dt;
}

#[inline(always)]
fn sys_bounce(x: &mut f32, y: &mut f32, dx: &mut f32, dy: &mut f32, s: &Sim) {
    if *x < 0.0 {
        *x = 0.0;
        *dx = 0.0 - *dx;
    }
    if *x > s.w {
        *x = s.w;
        *dx = 0.0 - *dx;
    }
    if *y > s.h {
        *y = s.h;
        *dy = 0.0 - *dy * 0.9;
    }
}

#[inline(always)]
fn fused_one(x: &mut f32, y: &mut f32, dx: &mut f32, dy: &mut f32, m: u32, s: &Sim) {
    if runs(m, VEL, FROZEN) {
        sys_gravity(dy, s);
    }
    if runs(m, POS | VEL, FROZEN) {
        sys_integrate(x, y, *dx, *dy, s);
    }
    if runs(m, POS | VEL, 0) {
        sys_bounce(x, y, dx, dy, s);
    }
}

// --- CPU modes --------------------------------------------------------------------

/// Naive object-oriented Rust: one heap object per entity behind a trait.
mod oop {
    use super::*;

    pub trait Thing {
        fn update(&mut self, s: &Sim);
        fn write_back(&self, w: &mut World, i: usize);
    }

    struct Ball {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        mask: u32,
    }

    impl Thing for Ball {
        fn update(&mut self, s: &Sim) {
            fused_one(
                &mut self.x,
                &mut self.y,
                &mut self.dx,
                &mut self.dy,
                self.mask,
                s,
            );
        }
        fn write_back(&self, w: &mut World, i: usize) {
            w.pos_x[i] = self.x;
            w.pos_y[i] = self.y;
            w.vel_dx[i] = self.dx;
            w.vel_dy[i] = self.dy;
        }
    }

    pub fn build(w: &World) -> Vec<Box<dyn Thing>> {
        (0..w.len())
            .map(|i| {
                Box::new(Ball {
                    x: w.pos_x[i],
                    y: w.pos_y[i],
                    dx: w.vel_dx[i],
                    dy: w.vel_dy[i],
                    mask: w.ecs_mask[i],
                }) as Box<dyn Thing>
            })
            .collect()
    }

    pub fn frame(things: &mut [Box<dyn Thing>], s: &Sim) {
        for t in things.iter_mut() {
            t.update(s);
        }
    }

    pub fn into_world(things: &[Box<dyn Thing>], w: &mut World) {
        for (i, t) in things.iter().enumerate() {
            t.write_back(w, i);
        }
    }
}

/// One pass per system, the way an unfused schedule runs: every system reads
/// and writes its columns through memory.
fn soa_systems_frame(w: &mut World, s: &Sim) {
    let n = w.len();
    for i in 0..n {
        if runs(w.ecs_mask[i], VEL, FROZEN) {
            sys_gravity(&mut w.vel_dy[i], s);
        }
    }
    for i in 0..n {
        if runs(w.ecs_mask[i], POS | VEL, FROZEN) {
            sys_integrate(
                &mut w.pos_x[i],
                &mut w.pos_y[i],
                w.vel_dx[i],
                w.vel_dy[i],
                s,
            );
        }
    }
    for i in 0..n {
        if runs(w.ecs_mask[i], POS | VEL, 0) {
            sys_bounce(
                &mut w.pos_x[i],
                &mut w.pos_y[i],
                &mut w.vel_dx[i],
                &mut w.vel_dy[i],
                s,
            );
        }
    }
}

/// The fused kernel on the CPU: one pass, values stay in registers.
fn soa_fused_range(
    x: &mut [f32],
    y: &mut [f32],
    dx: &mut [f32],
    dy: &mut [f32],
    m: &[u32],
    s: &Sim,
) {
    for i in 0..x.len() {
        fused_one(&mut x[i], &mut y[i], &mut dx[i], &mut dy[i], m[i], s);
    }
}

fn soa_fused_frame(w: &mut World, s: &Sim) {
    soa_fused_range(
        &mut w.pos_x,
        &mut w.pos_y,
        &mut w.vel_dx,
        &mut w.vel_dy,
        &w.ecs_mask,
        s,
    );
}

fn soa_fused_mt_frame(w: &mut World, s: &Sim, threads: usize) {
    let chunk = w.len().div_ceil(threads.max(1)).max(1);
    std::thread::scope(|scope| {
        let parts = w
            .pos_x
            .chunks_mut(chunk)
            .zip(w.pos_y.chunks_mut(chunk))
            .zip(w.vel_dx.chunks_mut(chunk))
            .zip(w.vel_dy.chunks_mut(chunk))
            .zip(w.ecs_mask.chunks(chunk));
        for ((((x, y), dx), dy), m) in parts {
            scope.spawn(move || soa_fused_range(x, y, dx, dy, m, s));
        }
    });
}

// --- Bevy -------------------------------------------------------------------------

#[cfg(feature = "bevy")]
mod bevy {
    use super::*;
    use bevy_ecs::prelude::*;

    #[derive(Component, Clone, Copy)]
    struct P {
        x: f32,
        y: f32,
    }

    #[derive(Component, Clone, Copy)]
    struct V {
        dx: f32,
        dy: f32,
    }

    #[derive(Component)]
    struct Frozen;

    #[derive(Resource, Clone, Copy)]
    struct SimRes(Sim);

    fn gravity(mut q: Query<&mut V, Without<Frozen>>, s: Res<SimRes>) {
        for mut v in &mut q {
            sys_gravity(&mut v.dy, &s.0);
        }
    }

    fn integrate(mut q: Query<(&mut P, &V), Without<Frozen>>, s: Res<SimRes>) {
        for (mut p, v) in &mut q {
            let p = &mut *p;
            sys_integrate(&mut p.x, &mut p.y, v.dx, v.dy, &s.0);
        }
    }

    fn bounce(mut q: Query<(&mut P, &mut V)>, s: Res<SimRes>) {
        for (mut p, mut v) in &mut q {
            let (p, v) = (&mut *p, &mut *v);
            sys_bounce(&mut p.x, &mut p.y, &mut v.dx, &mut v.dy, &s.0);
        }
    }

    fn gravity_par(mut q: Query<&mut V, Without<Frozen>>, s: Res<SimRes>) {
        let s = s.0;
        q.par_iter_mut()
            .for_each(|mut v| sys_gravity(&mut v.dy, &s));
    }

    fn integrate_par(mut q: Query<(&mut P, &V), Without<Frozen>>, s: Res<SimRes>) {
        let s = s.0;
        q.par_iter_mut().for_each(|(mut p, v)| {
            let p = &mut *p;
            sys_integrate(&mut p.x, &mut p.y, v.dx, v.dy, &s);
        });
    }

    fn bounce_par(mut q: Query<(&mut P, &mut V)>, s: Res<SimRes>) {
        let s = s.0;
        q.par_iter_mut().for_each(|(mut p, mut v)| {
            let (p, v) = (&mut *p, &mut *v);
            sys_bounce(&mut p.x, &mut p.y, &mut v.dx, &mut v.dy, &s);
        });
    }

    pub struct Bench {
        world: bevy_ecs::world::World,
        schedule: Schedule,
    }

    pub fn build(w: &super::World, s: &Sim, parallel: bool) -> Bench {
        if parallel {
            bevy_tasks::ComputeTaskPool::get_or_init(bevy_tasks::TaskPool::default);
        }
        let mut world = bevy_ecs::world::World::new();
        world.insert_resource(SimRes(*s));
        for i in 0..w.len() {
            let p = P {
                x: w.pos_x[i],
                y: w.pos_y[i],
            };
            let v = V {
                dx: w.vel_dx[i],
                dy: w.vel_dy[i],
            };
            if w.ecs_mask[i] & FROZEN != 0 {
                world.spawn((p, v, Frozen));
            } else {
                world.spawn((p, v));
            }
        }
        let mut schedule = Schedule::default();
        if parallel {
            schedule.add_systems((gravity_par, integrate_par, bounce_par).chain());
        } else {
            schedule.add_systems((gravity, integrate, bounce).chain());
        }
        Bench { world, schedule }
    }

    impl Bench {
        pub fn frame(&mut self) {
            self.schedule.run(&mut self.world);
        }

        pub fn checksum(&mut self) -> f64 {
            let mut q = self.world.query::<(&P, &V)>();
            q.iter(&self.world)
                .map(|(p, v)| p.x as f64 + p.y as f64 + v.dx as f64 + v.dy as f64)
                .sum()
        }
    }
}

// --- GPU: the fused Shokado kernel ------------------------------------------------

#[cfg(feature = "gpu")]
mod gpu {
    use super::*;
    use literate_shokado_wasm::{
        eval_ecs_lane_vm, lower_ecs_fused, BindingReflection, MimasKernelEntry,
    };

    pub struct Lowered {
        pub entry: MimasKernelEntry,
        pub lower_ms: f64,
    }

    pub fn lower() -> Result<Lowered, String> {
        let t = Instant::now();
        let out = lower_ecs_fused(SYSTEMS, SPEC);
        let lower_ms = t.elapsed().as_secs_f64() * 1000.0;
        if !out.ok {
            return Err(format!("lower_ecs_fused failed: {:?}", out.diagnostics));
        }
        let entry = out
            .entries
            .into_iter()
            .find(|e| e.name == "fused_0")
            .ok_or("no fused_0 entry")?;
        Ok(Lowered { entry, lower_ms })
    }

    /// r[verify bento.ecs.vm-check]
    /// Runs the first `lanes` entities through the checked VM, one written column
    /// at a time, and compares with one CPU frame.
    pub fn vm_check(w: &World, s: &Sim, lanes: usize) -> Result<usize, String> {
        let mut cpu = World {
            pos_x: w.pos_x[..lanes].to_vec(),
            pos_y: w.pos_y[..lanes].to_vec(),
            vel_dx: w.vel_dx[..lanes].to_vec(),
            vel_dy: w.vel_dy[..lanes].to_vec(),
            ecs_mask: w.ecs_mask[..lanes].to_vec(),
        };
        soa_fused_frame(&mut cpu, s);
        let mut checked = 0;
        for i in 0..lanes {
            // Lane parameters: the kernel's columns in spec order, the mask, then
            // the live Sim fields in struct order.
            let args = format!(
                "[{}, {}, {}, {}, {}, {}, {}, {}, {}]",
                w.vel_dx[i],
                w.vel_dy[i],
                w.pos_x[i],
                w.pos_y[i],
                w.ecs_mask[i],
                s.dt,
                s.gravity,
                s.w,
                s.h
            );
            let want = [
                ("vel_dx", cpu.vel_dx[i]),
                ("vel_dy", cpu.vel_dy[i]),
                ("pos_x", cpu.pos_x[i]),
                ("pos_y", cpu.pos_y[i]),
            ];
            for (col, expect) in want {
                let r = eval_ecs_lane_vm(SYSTEMS, SPEC, &format!("fused_0__{col}"), &args);
                if !r.ok {
                    return Err(format!("VM lane {i} {col}: {:?}", r.diagnostics));
                }
                let got = r.value.and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
                let tol = 1e-4 * (expect.abs() as f64).max(1.0);
                if (got - expect as f64).abs() > tol {
                    return Err(format!("VM lane {i} {col}: got {got}, CPU {expect}"));
                }
                checked += 1;
            }
        }
        Ok(checked)
    }

    pub fn column<'a>(w: &'a World, name: &str) -> Option<&'a [u8]> {
        match name {
            "pos_x" => Some(bytemuck::cast_slice(&w.pos_x)),
            "pos_y" => Some(bytemuck::cast_slice(&w.pos_y)),
            "vel_dx" => Some(bytemuck::cast_slice(&w.vel_dx)),
            "vel_dy" => Some(bytemuck::cast_slice(&w.vel_dy)),
            "ecs_mask" => Some(bytemuck::cast_slice(&w.ecs_mask)),
            _ => None,
        }
    }

    pub fn column_mut<'a>(w: &'a mut World, name: &str) -> Option<&'a mut [u8]> {
        match name {
            "pos_x" => Some(bytemuck::cast_slice_mut(&mut w.pos_x)),
            "pos_y" => Some(bytemuck::cast_slice_mut(&mut w.pos_y)),
            "vel_dx" => Some(bytemuck::cast_slice_mut(&mut w.vel_dx)),
            "vel_dy" => Some(bytemuck::cast_slice_mut(&mut w.vel_dy)),
            "ecs_mask" => Some(bytemuck::cast_slice_mut(&mut w.ecs_mask)),
            _ => None,
        }
    }

    /// The uniform block by reflected field offsets: `n`, then live `sim_*` fields.
    pub fn pack_uniforms(b: &BindingReflection, n: usize, s: &Sim) -> Result<Vec<u8>, String> {
        let size = (b.size as usize).max(16).next_multiple_of(16);
        let mut bytes = vec![0u8; size];
        for f in &b.fields {
            let at = f.offset as usize;
            let word: [u8; 4] = match f.name.as_str() {
                "n" => (n as u32).to_le_bytes(),
                "sim_dt" => s.dt.to_le_bytes(),
                "sim_gravity" => s.gravity.to_le_bytes(),
                "sim_w" => s.w.to_le_bytes(),
                "sim_h" => s.h.to_le_bytes(),
                other => return Err(format!("unknown uniform field `{other}`")),
            };
            bytes[at..at + 4].copy_from_slice(&word);
        }
        Ok(bytes)
    }

    pub struct GpuRun {
        pub world: World,
        pub adapter: String,
        pub backend: String,
        pub upload_ms: f64,
        pub frames_ms: f64,
    }

    /// r[verify bento.ecs.persistent-soa]
    /// Upload once, run `frames` dispatches in one compute pass, read back once.
    pub fn run_wgpu(
        entry: &MimasKernelEntry,
        w: &World,
        s: &Sim,
        frames: usize,
    ) -> Result<GpuRun, String> {
        let n = w.len();
        let wg = entry.workgroup_size[0].max(1) as usize;
        let groups = n.div_ceil(wg);
        if groups > 65_535 {
            return Err(format!(
                "{n} entities need {groups} workgroups; the limit is 65535"
            ));
        }
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e:?}"))?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("ecs-bench"),
            required_features: wgpu::Features::empty(),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| format!("no device: {e:?}"))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fused_0"),
            source: wgpu::ShaderSource::Wgsl(entry.wgsl.as_str().into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fused_0"),
            layout: None,
            module: &shader,
            entry_point: None,
            compilation_options: Default::default(),
            cache: None,
        });

        let t_up = Instant::now();
        let mut buffers: Vec<(String, u32, wgpu::Buffer, u64)> = Vec::new();
        for b in &entry.bindings {
            let (bytes, usage) = if b.kind.starts_with("storage") {
                let data = column(w, &b.name)
                    .ok_or_else(|| format!("no column for binding `{}`", b.name))?
                    .to_vec();
                let usage = wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC;
                (data, usage)
            } else if b.kind == "uniform" {
                let usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
                (pack_uniforms(b, n, s)?, usage)
            } else {
                return Err(format!("binding `{}` has kind `{}`", b.name, b.kind));
            };
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(&b.name),
                size: bytes.len() as u64,
                usage,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, &bytes);
            buffers.push((b.name.clone(), b.binding, buf, bytes.len() as u64));
        }
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let upload_ms = t_up.elapsed().as_secs_f64() * 1000.0;

        let layout = pipeline.get_bind_group_layout(0);
        let entries: Vec<wgpu::BindGroupEntry> = buffers
            .iter()
            .map(|(_, binding, buf, _)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: buf.as_entire_binding(),
            })
            .collect();
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fused_0"),
            layout: &layout,
            entries: &entries,
        });

        let dispatch = |count: usize| {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frames"),
            });
            {
                let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("frames"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind, &[]);
                // WebGPU orders dispatches in one pass: frame f+1 sees frame f.
                for _ in 0..count {
                    pass.dispatch_workgroups(groups as u32, 1, 1);
                }
            }
            queue.submit(Some(enc.finish()));
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        };
        let t = Instant::now();
        dispatch(frames);
        let frames_ms = t.elapsed().as_secs_f64() * 1000.0;

        // Read back once, at the GPU → CPU boundary.
        let mut out = w.clone();
        for (name, _, buf, len) in &buffers {
            let Some(dst) = column_mut(&mut out, name) else {
                continue;
            };
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: *len,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("readback"),
            });
            enc.copy_buffer_to_buffer(buf, 0, &staging, 0, *len);
            queue.submit(Some(enc.finish()));
            let slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            rx.recv()
                .map_err(|e| format!("map recv: {e}"))?
                .map_err(|e| format!("map: {e:?}"))?;
            {
                let view = slice
                    .get_mapped_range()
                    .map_err(|e| format!("mapped range: {e:?}"))?;
                dst.copy_from_slice(&view);
            }
            staging.unmap();
        }

        Ok(GpuRun {
            world: out,
            adapter: info.name.clone(),
            backend: format!("{:?}", info.backend),
            upload_ms,
            frames_ms,
        })
    }
}

#[cfg(all(feature = "metal-air", target_os = "macos"))]
mod metal_air {
    use super::*;
    use literate_shokado_wasm::MimasKernelEntry;
    use std::ffi::{c_char, c_int, c_void, CStr};

    #[repr(C)]
    struct MetalAirRunner {
        _private: [u8; 0],
    }

    #[repr(C)]
    struct MetalAirColumnsResult {
        ok: c_int,
        error: [c_char; 256],
        gpu_ms: f64,
        wall_ms: f64,
    }

    extern "C" {
        fn metal_air_runner_new(
            air: *const u8,
            air_len: usize,
            entry: *const c_char,
            entry_len: usize,
        ) -> *mut MetalAirRunner;
        fn metal_air_runner_free(r: *mut MetalAirRunner);
        fn metal_air_binding_count(r: *mut MetalAirRunner) -> u32;
        fn metal_air_binding_at(
            r: *mut MetalAirRunner,
            i: u32,
            name: *mut c_char,
            cap: usize,
        ) -> u32;
        fn metal_air_run_columns(
            r: *mut MetalAirRunner,
            buffers: *const *mut c_void,
            lengths: *const usize,
            slots: *const u32,
            n: usize,
            workgroups: u32,
            wg_size: u32,
            frames: u32,
        ) -> MetalAirColumnsResult;
    }

    pub struct MetalRun {
        pub world: World,
        pub gpu_ms: f64,
        pub wall_ms: f64,
        pub slots: Vec<(String, u32)>,
    }

    /// Finds the Metal buffer index for each reflected binding: by its own name
    /// first, then by `storage<k>` in storage order, then `constant` for the
    /// uniform block. Confirmed on Apple Silicon: uniform `fused_0_params` maps
    /// to slot 0 and SoA storage columns map to slots 1..N.
    fn slot_for(air: &[(String, u32)], name: &str, storage_k: Option<usize>) -> Option<u32> {
        if let Some((_, i)) = air.iter().find(|(n, _)| n == name) {
            return Some(*i);
        }
        let key = match storage_k {
            Some(k) => format!("storage{k}"),
            None => "constant".to_string(),
        };
        air.iter().find(|(n, _)| n.contains(&key)).map(|(_, i)| *i)
    }

    pub fn run(
        entry: &MimasKernelEntry,
        w: &World,
        s: &Sim,
        frames: usize,
    ) -> Result<MetalRun, String> {
        if entry.air_blob.is_empty() {
            return Err("the lowering made no Metal AIR blob".into());
        }
        let r = unsafe {
            metal_air_runner_new(
                entry.air_blob.as_ptr(),
                entry.air_blob.len(),
                entry.name.as_ptr() as *const c_char,
                entry.name.len(),
            )
        };
        if r.is_null() {
            return Err("metal_air_runner_new returned null".into());
        }
        let mut air: Vec<(String, u32)> = Vec::new();
        for i in 0..unsafe { metal_air_binding_count(r) } {
            let mut name = [0 as c_char; 64];
            let slot = unsafe { metal_air_binding_at(r, i, name.as_mut_ptr(), name.len()) };
            let name = unsafe { CStr::from_ptr(name.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            air.push((name, slot));
        }

        let mut out = w.clone();
        let n = w.len();
        let mut uniforms: Vec<Vec<u8>> = Vec::new();
        let mut ptrs: Vec<*mut c_void> = Vec::new();
        let mut lens: Vec<usize> = Vec::new();
        let mut slots: Vec<u32> = Vec::new();
        let mut named: Vec<(String, u32)> = Vec::new();
        let mut storage_k = 0usize;
        for b in &entry.bindings {
            let (ptr, len, k) = if b.kind.starts_with("storage") {
                let col = gpu::column_mut(&mut out, &b.name)
                    .ok_or_else(|| format!("no column for `{}`", b.name))?;
                let k = storage_k;
                storage_k += 1;
                (col.as_mut_ptr() as *mut c_void, col.len(), Some(k))
            } else {
                uniforms.push(gpu::pack_uniforms(b, n, s)?);
                let u = uniforms.last_mut().unwrap();
                (u.as_mut_ptr() as *mut c_void, u.len(), None)
            };
            let slot = slot_for(&air, &b.name, k)
                .ok_or_else(|| format!("no Metal slot for `{}`; AIR has {:?}", b.name, air))?;
            ptrs.push(ptr);
            lens.push(len);
            slots.push(slot);
            named.push((b.name.clone(), slot));
        }
        let wg = entry.workgroup_size[0].max(1);
        let groups = n.div_ceil(wg as usize) as u32;
        let res = unsafe {
            metal_air_run_columns(
                r,
                ptrs.as_ptr(),
                lens.as_ptr(),
                slots.as_ptr(),
                ptrs.len(),
                groups,
                wg,
                frames as u32,
            )
        };
        unsafe { metal_air_runner_free(r) };
        if res.ok == 0 {
            let msg = unsafe { CStr::from_ptr(res.error.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            return Err(msg);
        }
        Ok(MetalRun {
            world: out,
            gpu_ms: res.gpu_ms,
            wall_ms: res.wall_ms,
            slots: named,
        })
    }
}

// --- Driver -------------------------------------------------------------------------

struct Args {
    entities: usize,
    frames: usize,
    threads: usize,
    modes: Vec<String>,
}

fn parse_args() -> Args {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut a = Args {
        entities: 1_000_000,
        frames: 300,
        threads,
        modes: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| panic!("{flag} needs a value"));
        match flag.as_str() {
            "--entities" => a.entities = value().parse().expect("--entities"),
            "--frames" => a.frames = value().parse().expect("--frames"),
            "--threads" => a.threads = value().parse().expect("--threads"),
            "--modes" => a.modes = value().split(',').map(str::to_string).collect(),
            other => panic!("unknown flag {other}"),
        }
    }
    if a.modes.is_empty() {
        a.modes = ["oop", "soa_systems", "soa_fused", "soa_fused_mt"]
            .map(String::from)
            .to_vec();
        if cfg!(feature = "bevy") {
            a.modes.extend(["bevy", "bevy_par"].map(String::from));
        }
        if cfg!(feature = "gpu") {
            a.modes.extend(["wgpu", "dxil"].map(String::from));
        }
        if cfg!(all(feature = "metal-air", target_os = "macos")) {
            a.modes.push("metal_air".into());
        }
    }
    a
}

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Report {
    mode: String,
    entities: usize,
    frames: usize,
    total_ms: f64,
    checksum: f64,
    max_diff: Option<f64>,
    extra: Vec<(String, String)>,
}

impl Report {
    fn print(&self) {
        let per = self.total_ms / self.frames.max(1) as f64;
        let eps = self.entities as f64 * 1000.0 / per.max(1e-9);
        let mut line = format!(
            "{{\"mode\":{},\"entities\":{},\"frames\":{},\"ms_per_frame\":{:.4},\"entities_per_sec\":{:.0},\"checksum\":{:.3}",
            json_str(&self.mode),
            self.entities,
            self.frames,
            per,
            eps,
            self.checksum
        );
        if let Some(d) = self.max_diff {
            line.push_str(&format!(",\"max_diff\":{d:e}"));
        }
        for (k, v) in &self.extra {
            line.push_str(&format!(",{}:{}", json_str(k), v));
        }
        line.push('}');
        println!("{line}");
    }
}

fn time_frames(frames: usize, mut f: impl FnMut()) -> f64 {
    let t = Instant::now();
    for _ in 0..frames {
        f();
    }
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let args = parse_args();
    let sim = Sim::page();
    let start = seed(args.entities);

    // The reference every other mode is compared with.
    let mut reference = start.clone();
    for _ in 0..args.frames {
        soa_fused_frame(&mut reference, &sim);
    }

    for mode in &args.modes {
        let base = |total_ms: f64, w: Option<&World>, checksum: f64| Report {
            mode: mode.clone(),
            entities: args.entities,
            frames: args.frames,
            total_ms,
            checksum,
            max_diff: w.map(|w| w.max_diff(&reference)),
            extra: Vec::new(),
        };
        match mode.as_str() {
            "oop" => {
                let mut things = oop::build(&start);
                let ms = time_frames(args.frames, || oop::frame(&mut things, &sim));
                let mut w = start.clone();
                oop::into_world(&things, &mut w);
                base(ms, Some(&w), w.checksum()).print();
            }
            "soa_systems" => {
                let mut w = start.clone();
                let ms = time_frames(args.frames, || soa_systems_frame(&mut w, &sim));
                base(ms, Some(&w), w.checksum()).print();
            }
            "soa_fused" => {
                let mut w = start.clone();
                let ms = time_frames(args.frames, || soa_fused_frame(&mut w, &sim));
                base(ms, Some(&w), w.checksum()).print();
            }
            "soa_fused_mt" => {
                let mut w = start.clone();
                let ms = time_frames(args.frames, || {
                    soa_fused_mt_frame(&mut w, &sim, args.threads)
                });
                let mut r = base(ms, Some(&w), w.checksum());
                r.extra.push(("threads".into(), args.threads.to_string()));
                r.print();
            }
            #[cfg(feature = "bevy")]
            "bevy" | "bevy_par" => {
                let mut b = bevy::build(&start, &sim, mode == "bevy_par");
                let ms = time_frames(args.frames, || b.frame());
                let mut r = base(ms, None, b.checksum());
                r.extra.push((
                    "checksum_delta".into(),
                    format!("{:e}", (r.checksum - reference.checksum()).abs()),
                ));
                r.print();
            }
            #[cfg(feature = "gpu")]
            "wgpu" | "dxil" | "metal_air" => {
                let lowered = match gpu::lower() {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("{mode}: {e}");
                        continue;
                    }
                };
                let e = &lowered.entry;
                let mut extra = vec![
                    ("lower_ms".to_string(), format!("{:.3}", lowered.lower_ms)),
                    ("wgsl_bytes".to_string(), e.wgsl.len().to_string()),
                    ("air_bytes".to_string(), e.air_bytes.to_string()),
                    ("dxil_bytes".to_string(), e.dxil_bytes.to_string()),
                ];
                match gpu::vm_check(&start, &sim, 4.min(start.len())) {
                    Ok(n) => extra.push(("vm_lanes_checked".into(), n.to_string())),
                    Err(err) => {
                        eprintln!("{mode}: checked VM disagrees with the CPU: {err}");
                        continue;
                    }
                }
                match mode.as_str() {
                    "dxil" => {
                        // The blob exists; no D3D12 runner runs it yet.
                        let mut r = base(0.0, None, 0.0);
                        r.extra = extra;
                        r.extra.push(("runner".into(), json_str("none")));
                        r.print();
                    }
                    "wgpu" => match gpu::run_wgpu(e, &start, &sim, args.frames) {
                        Ok(run) => {
                            let mut r = base(run.frames_ms, Some(&run.world), run.world.checksum());
                            r.extra = extra;
                            r.extra
                                .push(("upload_ms".into(), format!("{:.3}", run.upload_ms)));
                            r.extra.push(("adapter".into(), json_str(&run.adapter)));
                            r.extra.push(("backend".into(), json_str(&run.backend)));
                            r.print();
                        }
                        Err(err) => eprintln!("wgpu: {err}"),
                    },
                    #[cfg(all(feature = "metal-air", target_os = "macos"))]
                    "metal_air" => match metal_air::run(e, &start, &sim, args.frames) {
                        Ok(run) => {
                            let mut r = base(run.gpu_ms, Some(&run.world), run.world.checksum());
                            r.extra = extra;
                            r.extra
                                .push(("wall_ms".into(), format!("{:.3}", run.wall_ms)));
                            r.extra
                                .push(("slots".into(), json_str(&format!("{:?}", run.slots))));
                            r.print();
                        }
                        Err(err) => eprintln!("metal_air: {err}"),
                    },
                    _ => eprintln!("{mode}: needs --features metal-air on macOS"),
                }
            }
            other => eprintln!("{other}: unknown mode, or its feature is off"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_match_the_page() {
        let page = include_str!("../../../web/lessons/gpu/ecs-gpu-bevy-bench.memex");
        assert!(page.contains(SYSTEMS.trim()), "the page's SYSTEMS changed");
    }

    // r[verify bento.ecs.wave-fusion]
    #[test]
    fn fused_matches_three_passes() {
        let s = Sim::page();
        let mut a = seed(10_000);
        let mut b = a.clone();
        for _ in 0..120 {
            soa_systems_frame(&mut a, &s);
            soa_fused_frame(&mut b, &s);
        }
        assert_eq!(a, b);
        let mut c = seed(10_000);
        for _ in 0..120 {
            soa_fused_mt_frame(&mut c, &s, 4);
        }
        assert_eq!(b, c);
    }

    #[test]
    fn frozen_entities_only_bounce() {
        let s = Sim::page();
        let mut w = seed(20);
        let before = w.clone();
        soa_fused_frame(&mut w, &s);
        assert_eq!(w.vel_dy[0], before.vel_dy[0]);
        assert_ne!(w.vel_dy[1], before.vel_dy[1]);
    }
}
