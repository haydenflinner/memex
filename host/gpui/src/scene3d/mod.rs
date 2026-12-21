//! Backend-agnostic native Shokado 3D scene graph & `wgpu 30` multi-pass PBR renderer.
//!
//! Designed with zero `gpui` coupling so desktop (`Metal` / `DX12` / `Vulkan`)
//! and mobile (`Vulkan`) hosts can share one single-source-of-truth 3D engine:
//!
//! - [`cmd`]: exact 12-command `SceneCmd` decoder + SoA `Motor3` scene graph
//!   matching `host/web/lessons/scene3d-graph-kit.lina` and `host/eval/src/scene.rs`.
//! - [`glb`]: native glTF 2.0 binary (`.glb`) PBR + `KHR_materials_clearcoat`
//!   loader with articulated wheel child-node kinematics and generation-guarded
//!   hot-swap disposal.
//! - [`shaders`]: shared Bento 3D shader compilation (`pbr_instanced`,
//!   `shadow_depth`, `sky_dome`, `bloom_kawase`, `post_comic`) through Shokado
//!   -> SPIR-V -> Naga -> `wgpu 30`.
//! - [`renderer`]: 5-pass `wgpu 30` PBR pipeline (`2048x2048` 16-tap rotated
//!   Poisson PCF shadows, analytical Rayleigh/Mie sky dome, instanced PBR with
//!   wet-asphalt puddles & dual-lobe clearcoat, dual-Kawase bloom, ACES +
//!   optional comic/halftone post pass) and offscreen RGBA8 readback.
//! - [`capture`]: lossless RGBA8 PNG encoder and JSON frame-time telemetry.

pub mod capture;
pub mod cmd;
pub mod glb;
pub mod renderer;
pub mod scenes;
pub mod shaders;

use std::fmt;

/// Closed error type for all native Shokado 3D operations.
///
/// Every decode, shader compilation, GLB parsing, ring ingestion, GPU adapter,
/// and offscreen capture failure is returned explicitly through this enum with
/// zero invalid sentinels.
#[derive(Clone, Debug, PartialEq)]
pub enum SceneError {
    InvalidCommand {
        index: usize,
        reason: String,
    },
    MalformedFrame {
        reason: String,
    },
    InvalidKinematics {
        reason: String,
    },
    GlbParse {
        reason: String,
    },
    StaleGlbGeneration {
        id: String,
        requested: u64,
        current: u64,
    },
    ShaderCompile {
        card: String,
        diagnostics: String,
    },
    NoGpuAdapter {
        detail: String,
    },
    GpuDevice {
        detail: String,
    },
    RendererNotAttached,
    Ring {
        code: String,
        detail: String,
    },
    Readback {
        detail: String,
    },
    Io {
        detail: String,
    },
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCommand { index, reason } => {
                write!(f, "invalid SceneCmd[{index}]: {reason}")
            }
            Self::MalformedFrame { reason } => write!(f, "malformed scene frame: {reason}"),
            Self::InvalidKinematics { reason } => write!(f, "invalid wheel kinematics: {reason}"),
            Self::GlbParse { reason } => write!(f, "GLB decode error: {reason}"),
            Self::StaleGlbGeneration {
                id,
                requested,
                current,
            } => write!(
                f,
                "stale GLB swap for '{id}': generation {requested} <= current {current}"
            ),
            Self::ShaderCompile { card, diagnostics } => {
                write!(f, "Bento shader '{card}' failed validation: {diagnostics}")
            }
            Self::NoGpuAdapter { detail } => write!(f, "no compatible wgpu adapter: {detail}"),
            Self::GpuDevice { detail } => write!(f, "wgpu device error: {detail}"),
            Self::RendererNotAttached => {
                write!(
                    f,
                    "Shokado 3D wgpu renderer is not attached to this viewport"
                )
            }
            Self::Ring { code, detail } => write!(f, "shokado-ring fault ({code}): {detail}"),
            Self::Readback { detail } => write!(f, "offscreen texture readback failed: {detail}"),
            Self::Io { detail } => write!(f, "scene3d I/O error: {detail}"),
        }
    }
}

impl std::error::Error for SceneError {}

impl From<shokado_ring::RingError> for SceneError {
    fn from(err: shokado_ring::RingError) -> Self {
        Self::Ring {
            code: err.code().to_owned(),
            detail: err.to_string(),
        }
    }
}

pub use capture::{encode_rgba8_png, write_png_file, write_telemetry_json};
pub use cmd::{
    decode_scene_cmds_json, decode_scene_frame, encode_scene_frame, is_front_wheel_name,
    is_wheel_node_name, step_wheel_spin, CameraState, FogState, Frustum6, InstancedBatch,
    LightKind, LightState, MaterialState, Motor3, NodeGeomKind, PostPreset, PostState, SceneCmd,
    SceneGraph, ShadowFrustum, SkyState,
};
pub use glb::{
    decode_glb_bytes, DecodedGlb, GlbGenerationGuard, GlbMaterial, GlbPart, GlbSwapOutcome,
    GlbWheelInfo,
};
pub use renderer::{
    FrameTelemetry, PassStage, RenderPassOrder, WgpuSceneRenderer, SHADOW_MAP_SIZE,
};
pub use scenes::{
    build_scene_frame, run_headless_capture, CaptureConfig, CaptureReport, ScenePreset,
};
pub use shaders::{BentoShaderBundle, CompiledBentoCard, SHADER_CARD_NAMES};
