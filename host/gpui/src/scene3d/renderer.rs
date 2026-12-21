//! Multi-pass `wgpu 30.0.1` native Shokado 3D PBR renderer.
//!
//! Executes five passes in deterministic order:
//! 1. `2048x2048` depth-only directional sun shadow map (`shadow_depth`)
//! 2. Analytical Rayleigh/Mie sky dome (`sky_dome`)
//! 3. Instanced PBR opaque + transparent passes (`pbr_instanced`) with
//!    procedural wet-asphalt puddles, dual-lobe `KHR_materials_clearcoat`,
//!    emissive HDR bloom feed, and 16-tap rotated Poisson PCF shadows
//! 4. Half-resolution Dual-Kawase bright-pass & 8-tap blur (`bloom_kawase`)
//! 5. ACES filmic tonemap + additive bloom + optional comic/halftone (`post_comic`)
//!
//! Renders to an offscreen RGBA8 texture with zero window-server dependency
//! (works headless on Vulkan/llvmpipe, Metal, and DX12).

use crate::scene3d::cmd::{MaterialState, NodeGeomKind, PostPreset, SceneCmd, SceneGraph};
use crate::scene3d::glb::{
    decode_glb_bytes, DecodedGlb, GlbGenerationGuard, GlbMaterial, GlbSwapOutcome,
    GlbVehicleKinematics, GlbWheelInfo,
};
use crate::scene3d::shaders::{
    BentoShaderBundle, BloomPassUniforms, InstanceMat, MeshVertex, PbrFrameUniforms,
    PbrMaterialUniforms, PostPassUniforms, ShadowPassUniforms, SkyPassUniforms, BLOOM_KAWASE_WGSL,
    PBR_INSTANCED_WGSL, POST_COMIC_WGSL, SHADOW_DEPTH_WGSL, SKY_DOME_WGSL,
};
use crate::scene3d::SceneError;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::time::Instant;
use wgpu::util::DeviceExt;

pub const SHADOW_MAP_SIZE: u32 = 2048;

/// Ordered render pass stages executed each frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassStage {
    ShadowDepth2048,
    SkyDome,
    PbrInstanced,
    BloomKawase,
    PostComposite,
}

/// Canonical 5-pass execution order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderPassOrder {
    pub stages: [PassStage; 5],
}

impl Default for RenderPassOrder {
    fn default() -> Self {
        Self {
            stages: [
                PassStage::ShadowDepth2048,
                PassStage::SkyDome,
                PassStage::PbrInstanced,
                PassStage::BloomKawase,
                PassStage::PostComposite,
            ],
        }
    }
}

/// Per-frame GPU + CPU telemetry emitted by [`WgpuSceneRenderer`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameTelemetry {
    pub width: u32,
    pub height: u32,
    pub shadow_size: u32,
    pub cpu_encode_ms: f64,
    pub shadow_ms: f64,
    pub main_ms: f64,
    pub bloom_ms: f64,
    pub total_ms: f64,
    pub draws: u32,
    pub instances: u32,
    pub culled: u32,
    pub glb_swaps: u64,
    pub glb_disposed_buffers: u64,
    pub wheel_spin_rad: f32,
    pub bento_blake3: String,
    pub backend: String,
    pub adapter: String,
}

struct GpuMesh {
    vbo: wgpu::Buffer,
    ibo: wgpu::Buffer,
    index_count: u32,
    has_color: bool,
}

struct GpuGlbPart {
    mesh: GpuMesh,
    material: GlbMaterial,
    world_mat: [[f32; 4]; 4],
    wheel: Option<GlbWheelInfo>,
    wheel_radius: f32,
}

struct GpuGlbAsset {
    parts: Vec<GpuGlbPart>,
    kinematics: GlbVehicleKinematics,
}

struct OffscreenTargets {
    width: u32,
    height: u32,
    bloom_w: u32,
    bloom_h: u32,
    _hdr_tex: wgpu::Texture,
    hdr_view: wgpu::TextureView,
    _depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    _bloom_a_tex: wgpu::Texture,
    bloom_a_view: wgpu::TextureView,
    _bloom_b_tex: wgpu::Texture,
    bloom_b_view: wgpu::TextureView,
    out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
}

/// Backend-agnostic `wgpu 30.0.1` multi-pass Shokado 3D renderer.
pub struct WgpuSceneRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    backend_label: String,
    adapter_name: String,
    bento_blake3: String,

    shadow_pipeline: wgpu::RenderPipeline,
    shadow_ubo: wgpu::Buffer,
    shadow_bg: wgpu::BindGroup,
    _shadow_tex: wgpu::Texture,
    shadow_view: wgpu::TextureView,

    sky_pipeline: wgpu::RenderPipeline,
    sky_ubo: wgpu::Buffer,
    sky_bg: wgpu::BindGroup,

    pbr_opaque_pipeline: wgpu::RenderPipeline,
    pbr_trans_pipeline: wgpu::RenderPipeline,
    pbr_frame_ubo: wgpu::Buffer,
    pbr_frame_bg: wgpu::BindGroup,
    pbr_mat_bgl: wgpu::BindGroupLayout,

    bloom_pipeline: wgpu::RenderPipeline,
    bloom_bgl: wgpu::BindGroupLayout,
    bloom_down_ubo: wgpu::Buffer,
    bloom_up_ubo: wgpu::Buffer,

    post_pipeline: wgpu::RenderPipeline,
    post_bgl: wgpu::BindGroupLayout,
    post_ubo: wgpu::Buffer,
    linear_sampler: wgpu::Sampler,

    targets: OffscreenTargets,
    prim_cache: HashMap<String, GpuMesh>,
    buffer_cache: HashMap<String, (u64, GpuMesh)>,
    glb_assets: HashMap<String, GpuGlbAsset>,
    glb_guard: GlbGenerationGuard,
    last_wheel_spin_rad: f32,

    pub graph: SceneGraph,
    pub pass_order: RenderPassOrder,
}

impl WgpuSceneRenderer {
    /// Initialize a headless `wgpu 30.0.1` renderer (hardware GPU preferred,
    /// automatic software fallback adapter for headless CI such as Vulkan llvmpipe).
    /// Returns [`SceneError::NoGpuAdapter`] if no adapter exists.
    // r[impl scene3d.native.multipass-pbr]
    pub fn new_headless(width: u32, height: u32) -> Result<Self, SceneError> {
        let bundle = BentoShaderBundle::compile_all()?;
        pollster::block_on(Self::new_async(width, height, bundle))
    }

    async fn new_async(
        width: u32,
        height: u32,
        bundle: BentoShaderBundle,
    ) -> Result<Self, SceneError> {
        let instance = wgpu::Instance::default();
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
        {
            Ok(a) => a,
            Err(hw_err) => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: true,
                    ..Default::default()
                })
                .await
                .map_err(|sw_err| SceneError::NoGpuAdapter {
                    detail: format!("hardware: {hw_err}; fallback: {sw_err}"),
                })?,
        };

        let info = adapter.get_info();
        let backend_label = format!("{:?}", info.backend);
        let adapter_name = info.name.clone();

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("shokado-scene3d"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| SceneError::GpuDevice {
                detail: format!("{e}"),
            })?;

        Self::from_device(
            device,
            queue,
            width,
            height,
            backend_label,
            adapter_name,
            bundle.source_blake3,
        )
    }

    fn from_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
        backend_label: String,
        adapter_name: String,
        bento_blake3: String,
    ) -> Result<Self, SceneError> {
        let w = width.max(1);
        let h = height.max(1);

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene3d:linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene3d:shadow-cmp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene3d:shadow-2048"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let vertex_buffers = [Some(mesh_vertex_layout()), Some(instance_mat_layout())];

        // ── Pass 1: Shadow Depth Pipeline ────────────────────────────────────
        let shadow_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene3d:shadow_depth"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_DEPTH_WGSL.into()),
        });
        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d:shadow-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene3d:shadow-pl"),
            bind_group_layouts: &[Some(&shadow_bgl)],
            immediate_size: 0,
        });
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene3d:shadow-pipe"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shadow_mod,
                entry_point: Some("vs_shadow"),
                buffers: &vertex_buffers,
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.75,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let shadow_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d:shadow-ubo"),
            size: std::mem::size_of::<ShadowPassUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d:shadow-bg"),
            layout: &shadow_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_ubo.as_entire_binding(),
            }],
        });

        // ── Pass 2: Sky Dome Pipeline ────────────────────────────────────────
        let sky_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene3d:sky_dome"),
            source: wgpu::ShaderSource::Wgsl(SKY_DOME_WGSL.into()),
        });
        let sky_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d:sky-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let sky_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene3d:sky-pl"),
            bind_group_layouts: &[Some(&sky_bgl)],
            immediate_size: 0,
        });
        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene3d:sky-pipe"),
            layout: Some(&sky_pl),
            vertex: wgpu::VertexState {
                module: &sky_mod,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_mod,
                entry_point: Some("fs_sky"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sky_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d:sky-ubo"),
            size: std::mem::size_of::<SkyPassUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sky_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d:sky-bg"),
            layout: &sky_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: sky_ubo.as_entire_binding(),
            }],
        });

        // ── Pass 3: Main Instanced PBR Pipelines (Opaque & Transparent) ──────
        let pbr_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene3d:pbr_instanced"),
            source: wgpu::ShaderSource::Wgsl(PBR_INSTANCED_WGSL.into()),
        });
        let pbr_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d:pbr-frame-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let pbr_mat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d:pbr-mat-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<PbrMaterialUniforms>() as u64,
                    ),
                },
                count: None,
            }],
        });
        let pbr_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene3d:pbr-pl"),
            bind_group_layouts: &[Some(&pbr_frame_bgl), Some(&pbr_mat_bgl)],
            immediate_size: 0,
        });
        let make_pbr_pipe = |label: &str, transparent: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pbr_pl),
                vertex: wgpu::VertexState {
                    module: &pbr_mod,
                    entry_point: Some("vs_pbr"),
                    buffers: &vertex_buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &pbr_mod,
                    entry_point: Some("fs_pbr"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: if transparent {
                            Some(wgpu::BlendState::ALPHA_BLENDING)
                        } else {
                            None
                        },
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!transparent),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pbr_opaque_pipeline = make_pbr_pipe("scene3d:pbr-opaque", false);
        let pbr_trans_pipeline = make_pbr_pipe("scene3d:pbr-trans", true);
        let pbr_frame_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d:pbr-frame-ubo"),
            size: std::mem::size_of::<PbrFrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pbr_frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d:pbr-frame-bg"),
            layout: &pbr_frame_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pbr_frame_ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });

        // ── Pass 4: Dual-Kawase Bloom Pipeline ───────────────────────────────
        let bloom_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene3d:bloom_kawase"),
            source: wgpu::ShaderSource::Wgsl(BLOOM_KAWASE_WGSL.into()),
        });
        let bloom_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d:bloom-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bloom_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene3d:bloom-pl"),
            bind_group_layouts: &[Some(&bloom_bgl)],
            immediate_size: 0,
        });
        let bloom_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene3d:bloom-pipe"),
            layout: Some(&bloom_pl),
            vertex: wgpu::VertexState {
                module: &bloom_mod,
                entry_point: Some("vs_bloom"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &bloom_mod,
                entry_point: Some("fs_bloom"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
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
        let bloom_down_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d:bloom-down-ubo"),
            size: std::mem::size_of::<BloomPassUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bloom_up_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d:bloom-up-ubo"),
            size: std::mem::size_of::<BloomPassUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // ── Pass 5: ACES + Bloom Composite + Optional Comic Post Pipeline ────
        let post_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene3d:post_comic"),
            source: wgpu::ShaderSource::Wgsl(POST_COMIC_WGSL.into()),
        });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d:post-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene3d:post-pl"),
            bind_group_layouts: &[Some(&post_bgl)],
            immediate_size: 0,
        });
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene3d:post-pipe"),
            layout: Some(&post_pl),
            vertex: wgpu::VertexState {
                module: &post_mod,
                entry_point: Some("vs_post"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_mod,
                entry_point: Some("fs_post"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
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
        let post_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d:post-ubo"),
            size: std::mem::size_of::<PostPassUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let targets = create_offscreen_targets(&device, w, h);

        Ok(Self {
            device,
            queue,
            backend_label,
            adapter_name,
            bento_blake3,
            shadow_pipeline,
            shadow_ubo,
            shadow_bg,
            _shadow_tex: shadow_tex,
            shadow_view,
            sky_pipeline,
            sky_ubo,
            sky_bg,
            pbr_opaque_pipeline,
            pbr_trans_pipeline,
            pbr_frame_ubo,
            pbr_frame_bg,
            pbr_mat_bgl,
            bloom_pipeline,
            bloom_bgl,
            bloom_down_ubo,
            bloom_up_ubo,
            post_pipeline,
            post_bgl,
            post_ubo,
            linear_sampler,
            targets,
            prim_cache: HashMap::new(),
            buffer_cache: HashMap::new(),
            glb_assets: HashMap::new(),
            glb_guard: GlbGenerationGuard::new(),
            last_wheel_spin_rad: 0.0,
            graph: SceneGraph::new(),
            pass_order: RenderPassOrder::default(),
        })
    }

    pub fn width(&self) -> u32 {
        self.targets.width
    }

    pub fn height(&self) -> u32 {
        self.targets.height
    }

    pub fn backend_label(&self) -> &str {
        &self.backend_label
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn output_texture(&self) -> &wgpu::Texture {
        &self.targets.out_tex
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.targets.width == w && self.targets.height == h {
            return;
        }
        self.targets = create_offscreen_targets(&self.device, w, h);
    }

    /// Apply a batch of `SceneCmd`s to the retained scene graph, disposing GPU
    /// resources cleanly on `Reset` or `Despawn`.
    pub fn apply_cmds(&mut self, cmds: &[SceneCmd]) -> Result<(), SceneError> {
        for c in cmds {
            match c {
                SceneCmd::Reset => {
                    self.buffer_cache.clear();
                    self.glb_assets.clear();
                    self.glb_guard.reset();
                    self.last_wheel_spin_rad = 0.0;
                }
                SceneCmd::Despawn { id } => {
                    self.buffer_cache.remove(id);
                    if self.glb_assets.remove(id).is_some() {
                        self.glb_guard.remove_slot(id);
                    }
                }
                _ => {}
            }
        }
        self.graph.apply_cmds(cmds)
    }

    /// Decode and hot-swap a binary glTF 2.0 `.glb` onto node `id` with
    /// monotonic generation guard, preserving wheel kinematics and disposing
    /// previous GPU vertex/index buffers.
    // r[impl scene3d.native.glb-wheels]
    pub fn hot_swap_glb(
        &mut self,
        id: &str,
        bytes: &[u8],
        generation: u64,
    ) -> Result<GlbSwapOutcome, SceneError> {
        let decoded: DecodedGlb = decode_glb_bytes(bytes)?;
        let (next_gen, disposed_buffers) =
            self.glb_guard
                .accept_swap(id, generation, decoded.parts.len())?;

        let prev_kin = self
            .glb_assets
            .remove(id)
            .map(|a| a.kinematics)
            .unwrap_or_default();

        let mut gpu_parts = Vec::with_capacity(decoded.parts.len());
        for pt in decoded.parts {
            let mesh = upload_mesh(
                &self.device,
                &pt.positions,
                &pt.normals,
                &pt.colors,
                &pt.indices,
            );
            gpu_parts.push(GpuGlbPart {
                mesh,
                material: pt.material,
                world_mat: pt.world_mat,
                wheel: pt.wheel,
                wheel_radius: pt.wheel_radius,
            });
        }

        let part_count = gpu_parts.len();
        self.glb_assets.insert(
            id.to_owned(),
            GpuGlbAsset {
                parts: gpu_parts,
                kinematics: prev_kin,
            },
        );
        let slot = self.graph.ensure_node(id);
        if part_count > 0 {
            self.graph.node_geom_kind[slot] = NodeGeomKind::Glb;
            self.graph.node_geom_key[slot] = format!("glb:{id}");
            self.graph.node_radius[slot] = decoded.radius;
            self.graph.node_visible[slot] = true;
        }
        Ok(GlbSwapOutcome {
            id: id.to_owned(),
            generation: next_gen,
            part_count,
            wheel_part_count: decoded.wheel_part_count,
            disposed_buffers,
        })
    }

    /// Execute all 5 GPU render passes into the offscreen RGBA8 output texture
    /// (zero CPU readback).
    // r[impl scene3d.native.multipass-pbr]
    pub fn render_frame(&mut self) -> Result<FrameTelemetry, SceneError> {
        let t_total = Instant::now();
        let w = self.targets.width;
        let h = self.targets.height;
        let aspect = (w as f32) / (h.max(1) as f32);

        // 1. Update articulated GLB wheel kinematics from root vehicle motion.
        let mut glb_ids: Vec<String> = self.glb_assets.keys().cloned().collect();
        glb_ids.sort();
        let glb_id_set: HashSet<String> = glb_ids.iter().cloned().collect();
        let mut glb_root_mats: Vec<(String, [[f32; 4]; 4])> = Vec::new();
        for gid in &glb_ids {
            let Some(slot) = self.graph.find_node(gid) else {
                continue;
            };
            if !self.graph.node_visible[slot] {
                continue;
            }
            let pos = self.graph.node_pos[slot];
            let yaw = self.graph.node_euler[slot][0];
            let root_mat = self.graph.node_motor[slot].to_mat4_cols(self.graph.node_scale[slot]);
            if let Some(asset) = self.glb_assets.get_mut(gid) {
                let wr = asset
                    .parts
                    .iter()
                    .find(|p| p.wheel.is_some())
                    .map(|p| p.wheel_radius)
                    .unwrap_or(0.34);
                asset
                    .kinematics
                    .update_from_root_pose(pos[0], pos[2], yaw, wr)?;
                self.last_wheel_spin_rad = asset.kinematics.spin_rad;
            }
            glb_root_mats.push((gid.clone(), root_mat));
        }

        // 2. Frustum cull and batch visible primitive/buffer instances.
        let (batches, mut total_instances, culled) = self.graph.plan_batches(aspect, &glb_id_set);

        // Ensure procedural & buffer meshes exist on GPU.
        for b in &batches {
            if b.geom_kind == NodeGeomKind::Buffer {
                let bid = b.geom_key.strip_prefix("buf:").unwrap_or(&b.geom_key);
                if let Some(buf_data) = self.graph.buffers.get(bid) {
                    let need = self
                        .buffer_cache
                        .get(bid)
                        .is_none_or(|(rev, _)| *rev != buf_data.revision);
                    if need {
                        let mesh = upload_mesh(
                            &self.device,
                            &buf_data.positions,
                            &buf_data.normals,
                            &buf_data.colors,
                            &buf_data.indices,
                        );
                        self.buffer_cache
                            .insert(bid.to_owned(), (buf_data.revision, mesh));
                    }
                }
            } else if !self.prim_cache.contains_key(&b.geom_key) {
                let (pos, norm, idx) = build_primitive_mesh(b.geom_kind, &b.geom_dims);
                let mesh = upload_mesh(&self.device, &pos, &norm, &[], &idx);
                self.prim_cache.insert(b.geom_key.clone(), mesh);
            }
        }

        // Pack all instance matrices and per-batch materials into flat GPU buffers.
        struct DrawItem {
            mesh_source: MeshSource,
            inst_offset: u64,
            inst_count: u32,
            mat_dyn_offset: u32,
            transparent: bool,
        }
        enum MeshSource {
            Prim(String),
            Buf(String),
            GlbPart(String, usize),
        }

        let mut all_instances: Vec<InstanceMat> = Vec::new();
        let mut all_materials: Vec<PbrMaterialUniforms> = Vec::new();
        let mut draw_items: Vec<DrawItem> = Vec::new();
        let fallback_mat = MaterialState::default();

        for b in &batches {
            let m = self.graph.materials.get(&b.mat_id).unwrap_or(&fallback_mat);
            let has_color = match b.geom_kind {
                NodeGeomKind::Buffer => {
                    let bid = b.geom_key.strip_prefix("buf:").unwrap_or(&b.geom_key);
                    self.buffer_cache
                        .get(bid)
                        .is_some_and(|(_, gm)| gm.has_color)
                }
                _ => false,
            };
            let inst_offset = (all_instances.len() * std::mem::size_of::<InstanceMat>()) as u64;
            for &mm in &b.model_mats {
                all_instances.push(InstanceMat::from_cols(mm));
            }
            let mat_dyn_offset =
                (all_materials.len() * std::mem::size_of::<PbrMaterialUniforms>()) as u32;
            all_materials.push(PbrMaterialUniforms::new(
                [m.color[0], m.color[1], m.color[2], m.opacity],
                [m.rough, m.metal, m.clearcoat, m.wetness],
                [
                    m.emissive[0],
                    m.emissive[1],
                    m.emissive[2],
                    m.clearcoat_rough,
                ],
                m.vertex_colors && has_color,
            ));
            let mesh_source = if b.geom_kind == NodeGeomKind::Buffer {
                MeshSource::Buf(
                    b.geom_key
                        .strip_prefix("buf:")
                        .unwrap_or(&b.geom_key)
                        .to_owned(),
                )
            } else {
                MeshSource::Prim(b.geom_key.clone())
            };
            draw_items.push(DrawItem {
                mesh_source,
                inst_offset,
                inst_count: b.model_mats.len() as u32,
                mat_dyn_offset,
                transparent: m.opacity < 0.99,
            });
        }

        for (gid, root_mat) in &glb_root_mats {
            let Some(asset) = self.glb_assets.get(gid) else {
                continue;
            };
            let spin = asset.kinematics.spin_rad;
            let steer = asset.kinematics.steer_rad;
            for (pi, pt) in asset.parts.iter().enumerate() {
                let part_mat = compute_glb_part_world_mat(
                    *root_mat,
                    pt.world_mat,
                    pt.wheel.as_ref(),
                    spin,
                    steer,
                );
                let inst_offset = (all_instances.len() * std::mem::size_of::<InstanceMat>()) as u64;
                all_instances.push(InstanceMat::from_cols(part_mat));
                let mat_dyn_offset =
                    (all_materials.len() * std::mem::size_of::<PbrMaterialUniforms>()) as u32;
                let gm = &pt.material;
                all_materials.push(PbrMaterialUniforms::new(
                    gm.base_color,
                    [gm.roughness, gm.metallic, gm.clearcoat, gm.wetness],
                    [
                        gm.emissive[0],
                        gm.emissive[1],
                        gm.emissive[2],
                        gm.clearcoat_roughness,
                    ],
                    gm.vertex_colors && pt.mesh.has_color,
                ));
                draw_items.push(DrawItem {
                    mesh_source: MeshSource::GlbPart(gid.clone(), pi),
                    inst_offset,
                    inst_count: 1,
                    mat_dyn_offset,
                    transparent: gm.base_color[3] < 0.99,
                });
                total_instances += 1;
            }
        }

        if all_instances.is_empty() {
            all_instances.push(InstanceMat::from_cols(crate::scene3d::cmd::mat4_identity()));
        }
        if all_materials.is_empty() {
            all_materials.push(PbrMaterialUniforms::new(
                [0.7, 0.7, 0.7, 1.0],
                [0.5, 0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 0.06],
                false,
            ));
        }

        let inst_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("scene3d:instances"),
                contents: bytemuck::cast_slice(&all_instances),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let mat_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("scene3d:materials"),
                contents: bytemuck::cast_slice(&all_materials),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let mat_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d:mat-bg"),
            layout: &self.pbr_mat_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &mat_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<PbrMaterialUniforms>() as u64),
                }),
            }],
        });

        // 3. Upload frame uniforms (shadow frustum, sky dome, PBR, bloom, post).
        let (sun_dir, sun_col, hemi_sky, hemi_ground) = self.graph.lighting_summary();
        let vp = self.graph.camera.view_proj_wgpu(aspect);
        let shadow_frustum = self.graph.compute_shadow_frustum(SHADOW_MAP_SIZE);

        let shadow_u = ShadowPassUniforms {
            light_vp: shadow_frustum.light_vp,
        };
        self.queue
            .write_buffer(&self.shadow_ubo, 0, bytemuck::bytes_of(&shadow_u));

        let sky = self.graph.sky.color;
        let horizon = if self.graph.fog.enabled {
            [
                self.graph.fog.color[0] * 0.86,
                self.graph.fog.color[1] * 0.88,
                self.graph.fog.color[2] * 0.90,
            ]
        } else {
            [sky[0] * 0.92, sky[1] * 0.92, sky[2] * 0.95]
        };
        let sky_u = SkyPassUniforms {
            resolution: [w as f32, h as f32],
            yaw: self.graph.camera.yaw,
            pitch: self.graph.camera.pitch,
            sun_dir: [sun_dir[0], sun_dir[1], sun_dir[2], 0.0],
            zenith: [sky[0] * 0.48, sky[1] * 0.62, sky[2] * 0.92, 1.0],
            horizon: [horizon[0], horizon[1], horizon[2], 1.0],
            ground: [hemi_ground[0], hemi_ground[1], hemi_ground[2], 1.0],
            sun_color: [sun_col[0], sun_col[1], sun_col[2], 1.0],
        };
        self.queue
            .write_buffer(&self.sky_ubo, 0, bytemuck::bytes_of(&sky_u));

        let pbr_u = PbrFrameUniforms {
            vp,
            light_vp: shadow_frustum.light_vp,
            cam_pos: [
                self.graph.camera.x,
                self.graph.camera.y,
                self.graph.camera.z,
                1.0,
            ],
            sun_dir: [
                sun_dir[0],
                sun_dir[1],
                sun_dir[2],
                shadow_frustum.texel_world,
            ],
            sun_col: [sun_col[0], sun_col[1], sun_col[2], 1.0],
            hemi_sky: [
                hemi_sky[0],
                hemi_sky[1],
                hemi_sky[2],
                SHADOW_MAP_SIZE as f32,
            ],
            hemi_ground: [hemi_ground[0], hemi_ground[1], hemi_ground[2], 0.0],
            fog_col: [
                self.graph.fog.color[0],
                self.graph.fog.color[1],
                self.graph.fog.color[2],
                1.0,
            ],
            fog_params: [
                self.graph.fog.near,
                self.graph.fog.far,
                if self.graph.fog.enabled { 1.0 } else { 0.0 },
                1.0,
            ],
        };
        self.queue
            .write_buffer(&self.pbr_frame_ubo, 0, bytemuck::bytes_of(&pbr_u));

        let bloom_down_u = BloomPassUniforms {
            texel: [1.0 / (w as f32), 1.0 / (h as f32)],
            mode: 0.0,
            offset: 1.5,
            threshold: 0.95,
            knee: 0.28,
            _pad0: 0.0,
            _pad1: 0.0,
        };
        let bloom_up_u = BloomPassUniforms {
            texel: [
                1.0 / (self.targets.bloom_w as f32),
                1.0 / (self.targets.bloom_h as f32),
            ],
            mode: 1.0,
            offset: 1.75,
            threshold: 0.95,
            knee: 0.28,
            _pad0: 0.0,
            _pad1: 0.0,
        };
        self.queue
            .write_buffer(&self.bloom_down_ubo, 0, bytemuck::bytes_of(&bloom_down_u));
        self.queue
            .write_buffer(&self.bloom_up_ubo, 0, bytemuck::bytes_of(&bloom_up_u));

        let post_mode = match self.graph.post.preset {
            PostPreset::Halftone => 1.0,
            PostPreset::Comic => 2.0,
            PostPreset::Bloom | PostPreset::Cinematic => 3.0,
            PostPreset::None => 0.0,
        };
        let post_u = PostPassUniforms {
            resolution: [w as f32, h as f32],
            post_mode,
            dot_size: if self.graph.post.amount > 0.0 {
                self.graph.post.amount
            } else {
                6.0
            },
            color_keep: self.graph.post.comic_color_keep,
            bloom_amt: self.graph.post.bloom_amount,
            dpr: 1.0,
            exposure: 1.0,
        };
        self.queue
            .write_buffer(&self.post_ubo, 0, bytemuck::bytes_of(&post_u));

        let bloom_down_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d:bloom-down-bg"),
            layout: &self.bloom_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.bloom_down_ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.targets.hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
            ],
        });
        let bloom_up_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d:bloom-up-bg"),
            layout: &self.bloom_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.bloom_up_ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.targets.bloom_a_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
            ],
        });
        let post_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene3d:post-bg"),
            layout: &self.post_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.post_ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.targets.hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.targets.bloom_b_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
            ],
        });

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("scene3d:frame"),
            });
        let mut draw_calls = 0u32;

        // ── Pass 1: 2048x2048 Directional Sun Shadow Depth Pass ──────────────
        let t_shadow = Instant::now();
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d:pass1-shadow-2048"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, &self.shadow_bg, &[]);
            for item in &draw_items {
                if item.transparent {
                    continue;
                }
                let Some(mesh) = (match &item.mesh_source {
                    MeshSource::Prim(k) => self.prim_cache.get(k),
                    MeshSource::Buf(k) => self.buffer_cache.get(k).map(|(_, m)| m),
                    MeshSource::GlbPart(gid, pi) => self
                        .glb_assets
                        .get(gid)
                        .and_then(|a| a.parts.get(*pi))
                        .map(|p| &p.mesh),
                }) else {
                    continue;
                };
                if mesh.index_count == 0 {
                    continue;
                }
                let inst_bytes =
                    (item.inst_count as u64) * (std::mem::size_of::<InstanceMat>() as u64);
                pass.set_vertex_buffer(0, mesh.vbo.slice(..));
                pass.set_vertex_buffer(
                    1,
                    inst_buf.slice(item.inst_offset..item.inst_offset + inst_bytes),
                );
                pass.set_index_buffer(mesh.ibo.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..item.inst_count);
            }
        }
        let shadow_ms = t_shadow.elapsed().as_secs_f64() * 1000.0;

        // ── Pass 2 & 3: Sky Dome + Instanced PBR Opaque & Transparent ────────
        let t_main = Instant::now();
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d:pass2-3-sky-pbr"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.hdr_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: sky[0] as f64,
                            g: sky[1] as f64,
                            b: sky[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // Pass 2: Analytical Rayleigh/Mie Sky Dome
            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.sky_bg, &[]);
            pass.draw(0..3, 0..1);

            // Pass 3: Opaque then Transparent Instanced PBR
            for want_trans in [false, true] {
                pass.set_pipeline(if want_trans {
                    &self.pbr_trans_pipeline
                } else {
                    &self.pbr_opaque_pipeline
                });
                pass.set_bind_group(0, &self.pbr_frame_bg, &[]);
                for item in &draw_items {
                    if item.transparent != want_trans {
                        continue;
                    }
                    let Some(mesh) = (match &item.mesh_source {
                        MeshSource::Prim(k) => self.prim_cache.get(k),
                        MeshSource::Buf(k) => self.buffer_cache.get(k).map(|(_, m)| m),
                        MeshSource::GlbPart(gid, pi) => self
                            .glb_assets
                            .get(gid)
                            .and_then(|a| a.parts.get(*pi))
                            .map(|p| &p.mesh),
                    }) else {
                        continue;
                    };
                    if mesh.index_count == 0 {
                        continue;
                    }
                    let inst_bytes =
                        (item.inst_count as u64) * (std::mem::size_of::<InstanceMat>() as u64);
                    pass.set_bind_group(1, &mat_bg, &[item.mat_dyn_offset]);
                    pass.set_vertex_buffer(0, mesh.vbo.slice(..));
                    pass.set_vertex_buffer(
                        1,
                        inst_buf.slice(item.inst_offset..item.inst_offset + inst_bytes),
                    );
                    pass.set_index_buffer(mesh.ibo.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.index_count, 0, 0..item.inst_count);
                    draw_calls += 1;
                }
            }
        }
        let main_ms = t_main.elapsed().as_secs_f64() * 1000.0;

        // ── Pass 4: Half-Res Dual-Kawase Bright-Pass + Blur ──────────────────
        let t_bloom = Instant::now();
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d:pass4a-bloom-down"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.bloom_a_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.bloom_pipeline);
            pass.set_bind_group(0, &bloom_down_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d:pass4b-bloom-up"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.bloom_b_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.bloom_pipeline);
            pass.set_bind_group(0, &bloom_up_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // ── Pass 5: ACES + Bloom Composite + Optional Comic/Halftone ─────────
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d:pass5-post-composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.out_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.post_pipeline);
            pass.set_bind_group(0, &post_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        let bloom_ms = t_bloom.elapsed().as_secs_f64() * 1000.0;
        let cpu_encode_ms = t_total.elapsed().as_secs_f64() * 1000.0;

        self.queue.submit(Some(enc.finish()));
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());

        let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
        let wheel_spin_rad = self
            .last_wheel_spin_rad
            .abs()
            .max(self.graph.xf_wheel_spin_rad);

        Ok(FrameTelemetry {
            width: w,
            height: h,
            shadow_size: SHADOW_MAP_SIZE,
            cpu_encode_ms,
            shadow_ms,
            main_ms,
            bloom_ms,
            total_ms,
            draws: draw_calls,
            instances: total_instances,
            culled,
            glb_swaps: self.glb_guard.total_swaps,
            glb_disposed_buffers: self.glb_guard.total_disposed_buffers,
            wheel_spin_rad,
            bento_blake3: self.bento_blake3.clone(),
            backend: self.backend_label.clone(),
            adapter: self.adapter_name.clone(),
        })
    }

    /// Render a frame and read back tightly packed RGBA8 pixels (`width * height * 4` B)
    /// for headless PNG capture and verification.
    // r[impl scene3d.native.headless-capture]
    pub fn render_to_rgba8(&mut self) -> Result<(Vec<u8>, FrameTelemetry), SceneError> {
        let telemetry = self.render_frame()?;
        let w = self.targets.width;
        let h = self.targets.height;
        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let read_size = (padded_bpr as u64) * (h as u64);

        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d:readback-staging"),
            size: read_size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("scene3d:readback-copy"),
            });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.targets.out_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(enc.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| SceneError::Readback {
                detail: format!("device poll: {e}"),
            })?;
        rx.recv()
            .map_err(|e| SceneError::Readback {
                detail: format!("map channel: {e}"),
            })?
            .map_err(|e| SceneError::Readback {
                detail: format!("map_async: {e}"),
            })?;

        let mapped = slice.get_mapped_range().map_err(|e| SceneError::Readback {
            detail: format!("get_mapped_range: {e}"),
        })?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let start = y * (padded_bpr as usize);
            rgba.extend_from_slice(&mapped[start..start + (unpadded_bpr as usize)]);
        }
        drop(mapped);
        staging.unmap();
        Ok((rgba, telemetry))
    }
}

fn compute_glb_part_world_mat(
    root_mat: [[f32; 4]; 4],
    part_world: [[f32; 4]; 4],
    wheel: Option<&GlbWheelInfo>,
    spin_rad: f32,
    steer_rad: f32,
) -> [[f32; 4]; 4] {
    use crate::scene3d::cmd::{mat4_mul, Motor3};
    if let Some(wi) = wheel {
        let syaw = if wi.is_front { steer_rad } else { 0.0 };
        let wheel_rot = Motor3::from_trs_yxz(
            wi.translation[0],
            wi.translation[1],
            wi.translation[2],
            syaw,
            -spin_rad,
            0.0,
        )
        .to_mat4_cols(1.0);
        let q = wi.rotation;
        let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        let (qx, qy, qz, qw) = if len > 1e-6 {
            (q[0] / len, q[1] / len, q[2] / len, q[3] / len)
        } else {
            (0.0, 0.0, 0.0, 1.0)
        };
        let x2 = qx + qx;
        let y2 = qy + qy;
        let z2 = qz + qz;
        let xx = qx * x2;
        let xy = qx * y2;
        let xz = qx * z2;
        let yy = qy * y2;
        let yz = qy * z2;
        let zz = qz * z2;
        let wx = qw * x2;
        let wy = qw * y2;
        let wz = qw * z2;
        let s = wi.scale;
        let wheel_loc = [
            [
                (1.0 - (yy + zz)) * s[0],
                (xy + wz) * s[0],
                (xz - wy) * s[0],
                0.0,
            ],
            [
                (xy - wz) * s[1],
                (1.0 - (xx + zz)) * s[1],
                (yz + wx) * s[1],
                0.0,
            ],
            [
                (xz + wy) * s[2],
                (yz - wx) * s[2],
                (1.0 - (xx + yy)) * s[2],
                0.0,
            ],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let sub = mat4_mul(mat4_mul(wheel_rot, wheel_loc), wi.sub_mat);
        let par = mat4_mul(wi.parent_mat, sub);
        mat4_mul(root_mat, par)
    } else {
        mat4_mul(root_mat, part_world)
    }
}

fn create_offscreen_targets(device: &wgpu::Device, width: u32, height: u32) -> OffscreenTargets {
    let w = width.max(1);
    let h = height.max(1);
    let bloom_w = (w / 2).max(1);
    let bloom_h = (h / 2).max(1);

    let make_tex =
        |label: &str, tw: u32, th: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: tw,
                    height: th,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };

    let (hdr_tex, hdr_view) = make_tex(
        "scene3d:hdr",
        w,
        h,
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let (depth_tex, depth_view) = make_tex(
        "scene3d:depth",
        w,
        h,
        wgpu::TextureFormat::Depth32Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    let (bloom_a_tex, bloom_a_view) = make_tex(
        "scene3d:bloom-a",
        bloom_w,
        bloom_h,
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let (bloom_b_tex, bloom_b_view) = make_tex(
        "scene3d:bloom-b",
        bloom_w,
        bloom_h,
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let (out_tex, out_view) = make_tex(
        "scene3d:out-rgba8",
        w,
        h,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
    );

    OffscreenTargets {
        width: w,
        height: h,
        bloom_w,
        bloom_h,
        _hdr_tex: hdr_tex,
        hdr_view,
        _depth_tex: depth_tex,
        depth_view,
        _bloom_a_tex: bloom_a_tex,
        bloom_a_view,
        _bloom_b_tex: bloom_b_tex,
        bloom_b_view,
        out_tex,
        out_view,
    }
}

fn mesh_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 3] = [
        wgpu::VertexAttribute {
            offset: 0,
            shader_location: 0,
            format: wgpu::VertexFormat::Float32x3,
        },
        wgpu::VertexAttribute {
            offset: 12,
            shader_location: 1,
            format: wgpu::VertexFormat::Float32x3,
        },
        wgpu::VertexAttribute {
            offset: 24,
            shader_location: 2,
            format: wgpu::VertexFormat::Float32x3,
        },
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<MeshVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &ATTRS,
    }
}

fn instance_mat_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 4] = [
        wgpu::VertexAttribute {
            offset: 0,
            shader_location: 3,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 16,
            shader_location: 4,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 32,
            shader_location: 5,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 48,
            shader_location: 6,
            format: wgpu::VertexFormat::Float32x4,
        },
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<InstanceMat>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRS,
    }
}

fn upload_mesh(
    device: &wgpu::Device,
    pos: &[[f32; 3]],
    norm: &[[f32; 3]],
    col: &[[f32; 3]],
    idx: &[u32],
) -> GpuMesh {
    let has_color = col.len() == pos.len() && !col.is_empty();
    let mut verts = Vec::with_capacity(pos.len().max(1));
    for i in 0..pos.len() {
        verts.push(MeshVertex {
            pos: pos[i],
            norm: norm.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
            col: if has_color { col[i] } else { [1.0, 1.0, 1.0] },
        });
    }
    if verts.is_empty() {
        verts.push(MeshVertex {
            pos: [0.0; 3],
            norm: [0.0, 1.0, 0.0],
            col: [1.0; 3],
        });
    }
    let idx_slice: &[u32] = if idx.is_empty() { &[0, 0, 0] } else { idx };
    let vbo = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("scene3d:mesh-vbo"),
        contents: bytemuck::cast_slice(&verts),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let ibo = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("scene3d:mesh-ibo"),
        contents: bytemuck::cast_slice(idx_slice),
        usage: wgpu::BufferUsages::INDEX,
    });
    GpuMesh {
        vbo,
        ibo,
        index_count: idx.len() as u32,
        has_color,
    }
}

// ============================================================================
// Procedural Primitive Geometry Builders (matching `shokado_scene.lina`)
// ============================================================================

pub fn build_primitive_mesh(
    kind: NodeGeomKind,
    dims: &[f32],
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let d0 = dims.first().copied().unwrap_or(1.0).max(1e-4);
    let d1 = dims.get(1).copied().unwrap_or(d0).max(1e-4);
    let d2 = dims.get(2).copied().unwrap_or(d0).max(1e-4);
    match kind {
        NodeGeomKind::Box => build_box(d0, d1, d2),
        NodeGeomKind::Plane => build_plane(d0, d1),
        NodeGeomKind::Sphere => build_sphere(d0),
        NodeGeomKind::Cylinder => build_cylinder(d0, d1),
        NodeGeomKind::Capsule => build_capsule(d0, d1),
        _ => build_box(1.0, 1.0, 1.0),
    }
}

fn build_box(w: f32, h: f32, d: f32) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let (x, y, z) = (w * 0.5, h * 0.5, d * 0.5);
    let pos = vec![
        [-x, -y, z],
        [x, -y, z],
        [x, y, z],
        [-x, y, z],
        [x, -y, -z],
        [-x, -y, -z],
        [-x, y, -z],
        [x, y, -z],
        [-x, y, z],
        [x, y, z],
        [x, y, -z],
        [-x, y, -z],
        [-x, -y, -z],
        [x, -y, -z],
        [x, -y, z],
        [-x, -y, z],
        [x, -y, z],
        [x, -y, -z],
        [x, y, -z],
        [x, y, z],
        [-x, -y, -z],
        [-x, -y, z],
        [-x, y, z],
        [-x, y, -z],
    ];
    let norm = vec![
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
        [0.0, 0.0, -1.0],
        [0.0, 0.0, -1.0],
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, -1.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
    ];
    let mut idx = Vec::with_capacity(36);
    for f in 0..6u32 {
        let b = f * 4;
        idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    (pos, norm, idx)
}

fn build_plane(w: f32, d: f32) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let (x, z) = (w * 0.5, d * 0.5);
    let pos = vec![[-x, 0.0, z], [x, 0.0, z], [x, 0.0, -z], [-x, 0.0, -z]];
    let norm = vec![[0.0, 1.0, 0.0]; 4];
    let idx = vec![0, 1, 2, 0, 2, 3];
    (pos, norm, idx)
}

fn build_sphere(r: f32) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let (seg_w, seg_h) = (20u32, 14u32);
    let mut pos = Vec::new();
    let mut norm = Vec::new();
    let mut idx = Vec::new();
    for iy in 0..=seg_h {
        let phi = (iy as f32 / seg_h as f32) * PI;
        let (sp, cp) = phi.sin_cos();
        for ix in 0..=seg_w {
            let theta = (ix as f32 / seg_w as f32) * 2.0 * PI;
            let (st, ct) = theta.sin_cos();
            let n = [-ct * sp, cp, st * sp];
            pos.push([n[0] * r, n[1] * r, n[2] * r]);
            norm.push(n);
        }
    }
    let row = seg_w + 1;
    for iy in 0..seg_h {
        for ix in 0..seg_w {
            let a = iy * row + ix;
            let b = a + 1;
            let c = a + row;
            let d = c + 1;
            idx.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    (pos, norm, idx)
}

fn build_cylinder(r: f32, h: f32) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let seg = 24u32;
    let hy = h * 0.5;
    let mut pos = Vec::new();
    let mut norm = Vec::new();
    let mut idx = Vec::new();
    for i in 0..=seg {
        let a = (i as f32 / seg as f32) * 2.0 * PI;
        let (sa, ca) = a.sin_cos();
        pos.push([ca * r, -hy, sa * r]);
        pos.push([ca * r, hy, sa * r]);
        norm.push([ca, 0.0, sa]);
        norm.push([ca, 0.0, sa]);
    }
    for i in 0..seg {
        let b = i * 2;
        idx.extend_from_slice(&[b, b + 1, b + 3, b, b + 3, b + 2]);
    }
    let top_c = pos.len() as u32;
    pos.push([0.0, hy, 0.0]);
    norm.push([0.0, 1.0, 0.0]);
    for i in 0..=seg {
        let a = (i as f32 / seg as f32) * 2.0 * PI;
        pos.push([a.cos() * r, hy, a.sin() * r]);
        norm.push([0.0, 1.0, 0.0]);
    }
    for i in 0..seg {
        idx.extend_from_slice(&[top_c, top_c + 1 + i + 1, top_c + 1 + i]);
    }
    let bot_c = pos.len() as u32;
    pos.push([0.0, -hy, 0.0]);
    norm.push([0.0, -1.0, 0.0]);
    for i in 0..=seg {
        let a = (i as f32 / seg as f32) * 2.0 * PI;
        pos.push([a.cos() * r, -hy, a.sin() * r]);
        norm.push([0.0, -1.0, 0.0]);
    }
    for i in 0..seg {
        idx.extend_from_slice(&[bot_c, bot_c + 1 + i, bot_c + 1 + i + 1]);
    }
    (pos, norm, idx)
}

fn build_capsule(r: f32, len: f32) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    let (seg_w, seg_h) = (16u32, 12u32);
    let hy = len * 0.5;
    let mut pos = Vec::new();
    let mut norm = Vec::new();
    let mut idx = Vec::new();
    for iy in 0..=seg_h {
        let phi = (iy as f32 / seg_h as f32) * PI;
        let (sp, cp) = phi.sin_cos();
        let off_y = if cp >= 0.0 { hy } else { -hy };
        for ix in 0..=seg_w {
            let theta = (ix as f32 / seg_w as f32) * 2.0 * PI;
            let (st, ct) = theta.sin_cos();
            let n = [-ct * sp, cp, st * sp];
            pos.push([n[0] * r, n[1] * r + off_y, n[2] * r]);
            norm.push(n);
        }
    }
    let row = seg_w + 1;
    for iy in 0..seg_h {
        for ix in 0..seg_w {
            let a = iy * row + ix;
            let b = a + 1;
            let c = a + row;
            let d = c + 1;
            idx.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    (pos, norm, idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify scene3d.native.multipass-pbr]
    #[test]
    fn pass_graph_order_matches_five_stage_pbr_contract() {
        let order = RenderPassOrder::default();
        assert_eq!(
            order.stages,
            [
                PassStage::ShadowDepth2048,
                PassStage::SkyDome,
                PassStage::PbrInstanced,
                PassStage::BloomKawase,
                PassStage::PostComposite,
            ]
        );
        assert_eq!(SHADOW_MAP_SIZE, 2048);
    }

    #[test]
    fn procedural_primitives_produce_valid_indexed_triangles() {
        for (kind, dims) in [
            (NodeGeomKind::Box, vec![1.0, 2.0, 3.0]),
            (NodeGeomKind::Plane, vec![10.0, 10.0]),
            (NodeGeomKind::Sphere, vec![0.5]),
            (NodeGeomKind::Cylinder, vec![0.35, 0.28]),
            (NodeGeomKind::Capsule, vec![0.3, 1.0]),
        ] {
            let (p, n, i) = build_primitive_mesh(kind, &dims);
            assert!(!p.is_empty());
            assert_eq!(p.len(), n.len());
            assert_eq!(i.len() % 3, 0);
            assert!(i.iter().all(|&vi| (vi as usize) < p.len()));
        }
    }
}
