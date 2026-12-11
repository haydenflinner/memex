//! Preflight-verified Shokado/Bento WGSL compute pipelines and wgpu dispatch helpers
//! (compiles to native Apple Metal AIR on macOS/iOS, Vulkan/DX12 elsewhere).

use bytemuck::{Pod, Zeroable};

pub mod baked {
    include!(concat!(env!("OUT_DIR"), "/shaders_baked.rs"));
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ComposeUniforms {
    pixel_count: u32,
    mode: u32,
    stride: u32,
    has_mask: u32,
    opacity: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FilterUniforms {
    width: u32,
    height: u32,
    kind: u32,
    stride: u32,
    p: [f32; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VeilUniforms {
    width: u32,
    height: u32,
    kind: u32,
    stride: u32,
    time: f32,
    amount: f32,
    speed: f32,
    pad0: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PaperUniforms {
    size: u32,
    variant: u32,
    stride: u32,
    pad0: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DabUniforms {
    tile_w: u32,
    tile_h: u32,
    tile_ox: i32,
    tile_oy: i32,
    cx: f32,
    cy: f32,
    radius: f32,
    softness: f32,
    aspect: f32,
    angle: f32,
    flow: f32,
    erase: u32,
    pattern: u32,
    seed: u32,
    stride: u32,
    pad0: u32,
    color: [f32; 4],
}

/// Native wgpu compute pipelines built directly from our Shokado/Bento WGSL shaders.
pub struct BentoComputePipelines {
    pub compose: wgpu::ComputePipeline,
    pub filter: wgpu::ComputePipeline,
    pub veil: wgpu::ComputePipeline,
    pub paper: wgpu::ComputePipeline,
    pub dab: wgpu::ComputePipeline,
}

impl BentoComputePipelines {
    pub fn new(device: &wgpu::Device) -> Self {
        let make = |label: &str, wgsl: &str, entry: &str| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(wgsl.into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            compose: make("bento:compose_tile", baked::COMPOSE_TILE_WGSL, "compose_tile"),
            filter: make(
                "bento:apply_static_filter",
                baked::APPLY_STATIC_FILTER_WGSL,
                "apply_static_filter",
            ),
            veil: make("bento:apply_veil", baked::APPLY_VEIL_WGSL, "apply_veil"),
            paper: make("bento:bake_paper", baked::BAKE_PAPER_WGSL, "bake_paper"),
            dab: make("bento:stamp_dab", baked::STAMP_DAB_WGSL, "stamp_dab"),
        }
    }

    fn make_storage_buf(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bytes: &[u8],
        read_write: bool,
    ) -> wgpu::Buffer {
        let size = align16(bytes.len().max(16)) as u64;
        let mut usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        if read_write {
            usage |= wgpu::BufferUsages::COPY_SRC;
        }
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        });
        if !bytes.is_empty() {
            queue.write_buffer(&buf, 0, bytes);
        }
        buf
    }

    fn make_uniform_buf(device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> wgpu::Buffer {
        let size = align16(bytes.len().max(16)) as u64;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buf, 0, bytes);
        buf
    }

    fn run_and_readback(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &wgpu::ComputePipeline,
        entries: &[wgpu::BindGroupEntry<'_>],
        out_buf: &wgpu::Buffer,
        out_len: usize,
        workgroups_x: u32,
    ) -> Result<Vec<u8>, String> {
        let layout = pipeline.get_bind_group_layout(0);
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries,
        });
        let read_size = align16(out_len.max(16)) as u64;
        let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("paint-core:readback"),
            size: read_size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("paint-core:compute"),
        });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(workgroups_x.max(1), 1, 1);
        }
        enc.copy_buffer_to_buffer(out_buf, 0, &read_buf, 0, read_size);
        queue.submit(Some(enc.finish()));

        let slice = read_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| format!("map recv: {e}"))?
            .map_err(|e| format!("map async: {e}"))?;
        let data = slice
            .get_mapped_range()
            .map_err(|e| format!("mapped range: {e}"))?;
        let out = data[..out_len].to_vec();
        drop(data);
        read_buf.unmap();
        Ok(out)
    }

    /// Execute `compose.bento::compose_tile` on GPU over premultiplied RGBA8 buffers.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_compose(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        dst_rgba: &[u8],
        src_rgba: &[u8],
        mask_r8: Option<&[u8]>,
        mode_id: u32,
        opacity: f32,
    ) -> Result<Vec<u8>, String> {
        let count = (dst_rgba.len() / 4).min(src_rgba.len() / 4) as u32;
        if count == 0 {
            return Ok(Vec::new());
        }
        let wg = ((count + 63) / 64).min(256).max(1);
        let stride = wg * 64;
        let u = ComposeUniforms {
            pixel_count: count,
            mode: mode_id,
            stride,
            has_mask: u32::from(mask_r8.is_some()),
            opacity,
            pad0: 0.0,
            pad1: 0.0,
            pad2: 0.0,
        };
        let mask_padded: Vec<u8> = match mask_r8 {
            Some(m) => {
                let words = ((count as usize) + 3) / 4;
                let mut v = vec![0u8; words * 4];
                let n = m.len().min(v.len());
                v[..n].copy_from_slice(&m[..n]);
                v
            }
            None => vec![0u8; 16],
        };
        let b_u = Self::make_uniform_buf(device, queue, bytemuck::bytes_of(&u));
        let b_dst = Self::make_storage_buf(device, queue, dst_rgba, true);
        let b_src = Self::make_storage_buf(device, queue, src_rgba, false);
        let b_msk = Self::make_storage_buf(device, queue, &mask_padded, false);
        Self::run_and_readback(
            device,
            queue,
            &self.compose,
            &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: b_u.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: b_dst.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: b_src.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: b_msk.as_entire_binding(),
                },
            ],
            &b_dst,
            (count as usize) * 4,
            wg,
        )
    }

    /// Execute `filters.bento::apply_static_filter` on GPU.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_filter(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src_rgba: &[u8],
        w: u32,
        h: u32,
        kind: u32,
        params: [f32; 8],
        lut: Option<&[f32; 33]>,
    ) -> Result<Vec<u8>, String> {
        let total = w * h;
        if total == 0 {
            return Ok(Vec::new());
        }
        let wg = ((total + 63) / 64).min(256).max(1);
        let stride = wg * 64;
        let u = FilterUniforms {
            width: w,
            height: h,
            kind,
            stride,
            p: params,
        };
        let default_lut = [0.0f32; 33];
        let lut_slice = lut.unwrap_or(&default_lut);
        let dst_zeros = vec![0u8; (total as usize) * 4];
        let b_u = Self::make_uniform_buf(device, queue, bytemuck::bytes_of(&u));
        let b_src = Self::make_storage_buf(device, queue, src_rgba, false);
        let b_dst = Self::make_storage_buf(device, queue, &dst_zeros, true);
        let b_lut = Self::make_storage_buf(device, queue, bytemuck::cast_slice(lut_slice), false);
        Self::run_and_readback(
            device,
            queue,
            &self.filter,
            &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: b_u.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: b_src.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: b_dst.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: b_lut.as_entire_binding(),
                },
            ],
            &b_dst,
            (total as usize) * 4,
            wg,
        )
    }

    /// Execute `veils.bento::apply_veil` on GPU.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_veil(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src_rgba: &[u8],
        w: u32,
        h: u32,
        kind: u32,
        time_s: f32,
        amount: f32,
        speed: f32,
    ) -> Result<Vec<u8>, String> {
        let total = w * h;
        if total == 0 {
            return Ok(Vec::new());
        }
        let wg = ((total + 63) / 64).min(256).max(1);
        let stride = wg * 64;
        let u = VeilUniforms {
            width: w,
            height: h,
            kind,
            stride,
            time: time_s,
            amount,
            speed,
            pad0: 0.0,
        };
        let dst_zeros = vec![0u8; (total as usize) * 4];
        let b_u = Self::make_uniform_buf(device, queue, bytemuck::bytes_of(&u));
        let b_src = Self::make_storage_buf(device, queue, src_rgba, false);
        let b_dst = Self::make_storage_buf(device, queue, &dst_zeros, true);
        Self::run_and_readback(
            device,
            queue,
            &self.veil,
            &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: b_u.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: b_src.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: b_dst.as_entire_binding(),
                },
            ],
            &b_dst,
            (total as usize) * 4,
            wg,
        )
    }

    /// Execute `paper.bento::bake_paper` on GPU, returning `size * size` R8 bytes.
    pub fn dispatch_paper(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: u32,
        variant: u32,
    ) -> Result<Vec<u8>, String> {
        let sz = size.max(1);
        let total = (sz * sz) as usize;
        let words = ((total + 3) / 4) as u32;
        let wg = ((words + 63) / 64).min(256).max(1);
        let stride = wg * 64;
        let u = PaperUniforms {
            size: sz,
            variant,
            stride,
            pad0: 0,
        };
        let out_zeros = vec![0u8; (words as usize) * 4];
        let b_u = Self::make_uniform_buf(device, queue, bytemuck::bytes_of(&u));
        let b_out = Self::make_storage_buf(device, queue, &out_zeros, true);
        let packed = Self::run_and_readback(
            device,
            queue,
            &self.paper,
            &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: b_u.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: b_out.as_entire_binding(),
                },
            ],
            &b_out,
            (words as usize) * 4,
            wg,
        )?;
        Ok(packed[..total].to_vec())
    }

    /// Execute `dab.bento::stamp_dab` on GPU over a flat premultiplied RGBA8 tile buffer.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_dab(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tile_rgba: &[u8],
        tile_w: u32,
        tile_h: u32,
        tile_ox: i32,
        tile_oy: i32,
        dab: &crate::brush::DabStamp,
    ) -> Result<Vec<u8>, String> {
        let total = tile_w * tile_h;
        if total == 0 {
            return Ok(Vec::new());
        }
        let wg = ((total + 63) / 64).min(256).max(1);
        let stride = wg * 64;
        let u = DabUniforms {
            tile_w,
            tile_h,
            tile_ox,
            tile_oy,
            cx: dab.cx,
            cy: dab.cy,
            radius: dab.radius,
            softness: dab.softness,
            aspect: dab.aspect,
            angle: dab.angle,
            flow: dab.flow,
            erase: u32::from(dab.erase),
            pattern: dab.pattern,
            seed: dab.seed,
            stride,
            pad0: 0,
            color: dab.color,
        };
        let b_u = Self::make_uniform_buf(device, queue, bytemuck::bytes_of(&u));
        let b_tile = Self::make_storage_buf(device, queue, tile_rgba, true);
        Self::run_and_readback(
            device,
            queue,
            &self.dab,
            &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: b_u.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: b_tile.as_entire_binding(),
                },
            ],
            &b_tile,
            (total as usize) * 4,
            wg,
        )
    }
}

#[inline]
fn align16(n: usize) -> usize {
    ((n + 15) / 16) * 16
}

/// Fullscreen present blit shader (WGSL -> native Metal AIR / Vulkan / DX12).
pub const PRESENT_BLIT_WGSL: &str = r#"
struct PresentUniforms {
    screen_size: vec2<f32>,
    canvas_size: vec2<f32>,
    pan: vec2<f32>,
    zoom: f32,
    rotation: f32,
    flip_x: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
    bg_color: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: PresentUniforms;
@group(0) @binding(1) var canvas_tex: texture_2d<f32>;
@group(0) @binding(2) var canvas_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    var out: VsOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let sp = in.pos.xy;
    let center = u.screen_size * 0.5 + u.pan;
    var d = (sp - center) / max(u.zoom, 0.001);
    if (u.flip_x > 0.5) {
        d.x = -d.x;
    }
    if (abs(u.rotation) > 1e-5) {
        let c = cos(-u.rotation);
        let s = sin(-u.rotation);
        d = vec2<f32>(d.x * c - d.y * s, d.x * s + d.y * c);
    }
    let cp = d + u.canvas_size * 0.5;
    if (cp.x < 0.0 || cp.y < 0.0 || cp.x >= u.canvas_size.x || cp.y >= u.canvas_size.y) {
        return u.bg_color;
    }
    let uv = cp / max(u.canvas_size, vec2<f32>(1.0, 1.0));
    let sample = textureSample(canvas_tex, canvas_samp, uv);
    // Checkerboard under transparent pixels, composited with premultiplied canvas sample
    let cx = u32(floor(cp.x / 12.0));
    let cy = u32(floor(cp.y / 12.0));
    let chk = select(0.18, 0.24, ((cx + cy) & 1u) == 0u);
    let bg = vec3<f32>(chk, chk, chk);
    let rgb = sample.rgb + bg * (1.0 - sample.a);
    return vec4<f32>(rgb, 1.0);
}
"#;
