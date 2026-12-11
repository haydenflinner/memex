//! Native wgpu context (Metal on macOS/iOS, Vulkan/DX12 elsewhere) + headless & CPU fallback.

use bytemuck::{Pod, Zeroable};

use crate::gpu::pipelines::{BentoComputePipelines, PRESENT_BLIT_WGSL};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PresentUniforms {
    screen_size: [f32; 2],
    canvas_size: [f32; 2],
    pan: [f32; 2],
    zoom: f32,
    rotation: f32,
    flip_x: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
    bg_color: [f32; 4],
}

struct SurfacePresenter {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    canvas_tex: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
}

struct GpuInner {
    device: wgpu::Device,
    queue: wgpu::Queue,
    compute: BentoComputePipelines,
    presenter: Option<SurfacePresenter>,
}

/// GPU context owning a wgpu device/queue, optional presentation surface, and
/// precompiled Shokado/Bento compute pipelines. Falls back cleanly to CPU when
/// constructed via `GpuContext::new_cpu()`.
pub struct GpuContext {
    inner: Option<GpuInner>,
}

impl GpuContext {
    /// Create a surface-backed native GPU context (winit window or iOS `CAMetalLayer`).
    pub async fn new(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        limits: wgpu::Limits,
        width: u32,
        height: u32,
    ) -> Self {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
            .expect("paint-core: suitable GPU adapter");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("paint-core"),
                required_features: wgpu::Features::empty(),
                required_limits: limits.using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .expect("paint-core: GPU device");

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .unwrap_or(wgpu::TextureFormat::Bgra8Unorm);

        let mut config = surface
            .get_default_config(&adapter, width.max(1), height.max(1))
            .expect("paint-core: surface default config");
        config.format = format;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.alpha_mode = caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);
        config.desired_maximum_frame_latency = 2;
        surface.configure(&device, &config);

        let compute = BentoComputePipelines::new(&device);
        let presenter = build_presenter(&device, surface, config);
        Self {
            inner: Some(GpuInner {
                device,
                queue,
                compute,
                presenter: Some(presenter),
            }),
        }
    }

    /// Create a headless GPU context (real wgpu device/queue, no swapchain surface).
    pub fn new_headless(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let compute = BentoComputePipelines::new(&device);
        Self {
            inner: Some(GpuInner {
                device,
                queue,
                compute,
                presenter: None,
            }),
        }
    }

    /// Create a pure-CPU context for headless testing environments without a GPU adapter.
    pub fn new_cpu() -> Self {
        Self { inner: None }
    }

    /// Try to acquire a headless wgpu adapter/device, falling back to pure CPU if unavailable.
    pub fn try_headless_or_cpu() -> Self {
        pollster::block_on(async {
            let instance = wgpu::Instance::default();
            let Some(adapter) = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    ..Default::default()
                })
                .await
                .ok()
            else {
                return Self::new_cpu();
            };
            let Ok((device, queue)) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("paint-core-headless"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
            else {
                return Self::new_cpu();
            };
            Self::new_headless(device, queue)
        })
    }

    pub fn has_gpu(&self) -> bool {
        self.inner.is_some()
    }

    pub fn has_surface(&self) -> bool {
        self.inner
            .as_ref()
            .is_some_and(|i| i.presenter.is_some())
    }

    pub fn device_queue_compute(
        &self,
    ) -> Option<(&wgpu::Device, &wgpu::Queue, &BentoComputePipelines)> {
        self.inner
            .as_ref()
            .map(|i| (&i.device, &i.queue, &i.compute))
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let Some(inner) = self.inner.as_mut() else {
            return;
        };
        let Some(pres) = inner.presenter.as_mut() else {
            return;
        };
        let w = width.max(1);
        let h = height.max(1);
        if pres.config.width != w || pres.config.height != h {
            pres.config.width = w;
            pres.config.height = h;
            pres.surface.configure(&inner.device, &pres.config);
        }
    }

    /// Upload the composited premultiplied RGBA8 canvas and present it to the surface.
    #[allow(clippy::too_many_arguments)]
    pub fn present_canvas(
        &mut self,
        canvas_w: u32,
        canvas_h: u32,
        canvas_premul_rgba: &[u8],
        pan_x: f32,
        pan_y: f32,
        zoom: f32,
        rotation: f32,
        flip_x: bool,
        bg_color: [f32; 4],
    ) {
        let Some(inner) = self.inner.as_mut() else {
            return;
        };
        let Some(pres) = inner.presenter.as_mut() else {
            return;
        };
        if canvas_w == 0 || canvas_h == 0 || canvas_premul_rgba.len() < (canvas_w * canvas_h * 4) as usize {
            return;
        }

        let need_new = pres
            .canvas_tex
            .as_ref()
            .map_or(true, |(tw, th, _, _)| *tw != canvas_w || *th != canvas_h);
        if need_new {
            let tex = inner.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("paint-core:canvas"),
                size: wgpu::Extent3d {
                    width: canvas_w,
                    height: canvas_h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            pres.canvas_tex = Some((canvas_w, canvas_h, tex, view));
        }

        let (_, _, tex, view) = pres.canvas_tex.as_ref().unwrap();
        inner.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &canvas_premul_rgba[..(canvas_w * canvas_h * 4) as usize],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(canvas_w * 4),
                rows_per_image: Some(canvas_h),
            },
            wgpu::Extent3d {
                width: canvas_w,
                height: canvas_h,
                depth_or_array_layers: 1,
            },
        );

        let u = PresentUniforms {
            screen_size: [pres.config.width as f32, pres.config.height as f32],
            canvas_size: [canvas_w as f32, canvas_h as f32],
            pan: [pan_x, pan_y],
            zoom,
            rotation,
            flip_x: if flip_x { 1.0 } else { 0.0 },
            pad0: 0.0,
            pad1: 0.0,
            pad2: 0.0,
            bg_color,
        };
        inner
            .queue
            .write_buffer(&pres.uniform_buf, 0, bytemuck::bytes_of(&u));

        let frame = match pres.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                pres.surface.configure(&inner.device, &pres.config);
                return;
            }
            other => {
                log::warn!("paint-core surface acquire: {other:?}");
                return;
            }
        };
        let target_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let bg = inner.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("paint-core:present-bg"),
            layout: &pres.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pres.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&pres.sampler),
                },
            ],
        });

        let mut enc = inner
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("paint-core:present"),
            });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("paint-core:present-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg_color[0] as f64,
                            g: bg_color[1] as f64,
                            b: bg_color[2] as f64,
                            a: bg_color[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pres.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        inner.queue.submit(Some(enc.finish()));
        inner.queue.present(frame);
    }
}

fn build_presenter(
    device: &wgpu::Device,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
) -> SurfacePresenter {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("paint-core:present-blit"),
        source: wgpu::ShaderSource::Wgsl(PRESENT_BLIT_WGSL.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("paint-core:present-pipeline"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: config.format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("paint-core:present-sampler"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("paint-core:present-uniforms"),
        size: std::mem::size_of::<PresentUniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    SurfacePresenter {
        surface,
        config,
        pipeline,
        sampler,
        uniform_buf,
        canvas_tex: None,
    }
}
