//! Shared Bento 3D shader compilation and `wgpu 30` multi-pass WGSL lowering.
//!
//! Compiles all five shared Shokado/Bento 3D shaders (`shadow_depth`, `sky_dome`,
//! `pbr_instanced`, `bloom_kawase`, `post_comic`) through `literate_shokado_wasm`
//! (`Shokado -> SPIR-V -> Naga -> WGSL`) and validates the lowered `wgpu 30`
//! multi-pass render shaders with `naga` (targeting Metal, DX12, and Vulkan).

use crate::scene3d::SceneError;
use bytemuck::{Pod, Zeroable};
use literate_shokado_wasm::compile_bento;

pub const SHADER_CARD_NAMES: [&str; 5] = [
    "shadow_depth",
    "sky_dome",
    "pbr_instanced",
    "bloom_kawase",
    "post_comic",
];

/// Shared `.bento` shader sources (4 from `host/web/memex/scene3d/shaders/` +
/// companion `shadow_depth.bento`).
pub const SHADOW_DEPTH_BENTO: &str = include_str!("shadow_depth.bento");
pub const SKY_DOME_BENTO: &str = include_str!("../../../web/memex/scene3d/shaders/sky_dome.bento");
pub const PBR_INSTANCED_BENTO: &str =
    include_str!("../../../web/memex/scene3d/shaders/pbr_instanced.bento");
pub const BLOOM_KAWASE_BENTO: &str =
    include_str!("../../../web/memex/scene3d/shaders/bloom_kawase.bento");
pub const POST_COMIC_BENTO: &str =
    include_str!("../../../web/memex/scene3d/shaders/post_comic.bento");

/// One compiled Bento 3D shader card verified through Shokado -> SPIR-V -> Naga.
#[derive(Clone, Debug)]
pub struct CompiledBentoCard {
    pub name: &'static str,
    pub entry_names: Vec<String>,
    pub spirv_bytes: usize,
    pub wgsl_entries: Vec<(String, String)>,
}

/// Complete compiled & validated shader bundle for the 5-pass `wgpu 30` renderer.
#[derive(Clone, Debug)]
pub struct BentoShaderBundle {
    pub cards: Vec<CompiledBentoCard>,
    pub source_blake3: String,
}

impl BentoShaderBundle {
    /// Compile all 5 shared `.bento` cards via Shokado -> SPIR-V -> Naga -> WGSL,
    /// AND statically validate every multi-pass `wgpu` WGSL module via `naga`.
    // r[impl scene3d.native.bento-lowering]
    pub fn compile_all() -> Result<Self, SceneError> {
        let sources: [(&'static str, &str); 5] = [
            ("shadow_depth", SHADOW_DEPTH_BENTO),
            ("sky_dome", SKY_DOME_BENTO),
            ("pbr_instanced", PBR_INSTANCED_BENTO),
            ("bloom_kawase", BLOOM_KAWASE_BENTO),
            ("post_comic", POST_COMIC_BENTO),
        ];

        let mut hasher = blake3::Hasher::new();
        let mut cards = Vec::with_capacity(sources.len());

        for (name, src) in sources {
            hasher.update(name.as_bytes());
            hasher.update(src.as_bytes());

            let res = compile_bento(src, &format!("{name}.bento"));
            if !res.ok || res.entries.is_empty() {
                let diags = res
                    .diagnostics
                    .iter()
                    .map(|d| format!("[{}:{}:{}] {}", d.severity, d.line, d.col, d.message))
                    .collect::<Vec<_>>()
                    .join("; ");
                return Err(SceneError::ShaderCompile {
                    card: name.to_owned(),
                    diagnostics: if diags.is_empty() {
                        "Shokado emitted zero shader entry points".into()
                    } else {
                        diags
                    },
                });
            }

            let mut entry_names = Vec::with_capacity(res.entries.len());
            let mut spirv_bytes = 0usize;
            let mut wgsl_entries = Vec::with_capacity(res.entries.len());
            for ep in res.entries {
                validate_wgsl_source(&format!("{name}::{}", ep.name), &ep.wgsl)?;
                spirv_bytes += ep.spirv_bytes;
                entry_names.push(ep.name.clone());
                wgsl_entries.push((ep.name, ep.wgsl));
            }
            cards.push(CompiledBentoCard {
                name,
                entry_names,
                spirv_bytes,
                wgsl_entries,
            });
        }

        // Validate all 5 lowered multi-pass wgpu WGSL pipeline shaders via naga.
        validate_all_pass_wgsl()?;

        Ok(Self {
            cards,
            source_blake3: hasher.finalize().to_hex().to_string(),
        })
    }
}

/// Validate one WGSL shader string with `naga` (syntax, types, bindings, uniformity).
// r[impl scene3d.native.bento-lowering]
pub fn validate_wgsl_source(label: &str, wgsl: &str) -> Result<(), SceneError> {
    let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| SceneError::ShaderCompile {
        card: label.to_owned(),
        diagnostics: format!("naga wgsl parse: {}", e.emit_to_string(wgsl)),
    })?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    validator
        .validate(&module)
        .map_err(|e| SceneError::ShaderCompile {
            card: label.to_owned(),
            diagnostics: format!("naga wgsl validate: {}", e.emit_to_string(wgsl)),
        })?;
    Ok(())
}

/// Statically validate all 5 lowered multi-pass WGSL render shaders via `naga`.
pub fn validate_all_pass_wgsl() -> Result<(), SceneError> {
    for (name, src) in [
        ("pass:shadow_depth", SHADOW_DEPTH_WGSL),
        ("pass:sky_dome", SKY_DOME_WGSL),
        ("pass:pbr_instanced", PBR_INSTANCED_WGSL),
        ("pass:bloom_kawase", BLOOM_KAWASE_WGSL),
        ("pass:post_comic", POST_COMIC_WGSL),
    ] {
        validate_wgsl_source(name, src)?;
    }
    Ok(())
}

// ============================================================================
// GPU Vertex & Uniform Layouts (`bytemuck::Pod`, 16-byte aligned)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MeshVertex {
    pub pos: [f32; 3],
    pub norm: [f32; 3],
    pub col: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct InstanceMat {
    pub col0: [f32; 4],
    pub col1: [f32; 4],
    pub col2: [f32; 4],
    pub col3: [f32; 4],
}

impl InstanceMat {
    pub fn from_cols(m: [[f32; 4]; 4]) -> Self {
        Self {
            col0: m[0],
            col1: m[1],
            col2: m[2],
            col3: m[3],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ShadowPassUniforms {
    pub light_vp: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct SkyPassUniforms {
    pub resolution: [f32; 2],
    pub yaw: f32,
    pub pitch: f32,
    pub sun_dir: [f32; 4],
    pub zenith: [f32; 4],
    pub horizon: [f32; 4],
    pub ground: [f32; 4],
    pub sun_color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct PbrFrameUniforms {
    pub vp: [[f32; 4]; 4],
    pub light_vp: [[f32; 4]; 4],
    pub cam_pos: [f32; 4],
    /// xyz = sun_dir, w = shadow_texel_world
    pub sun_dir: [f32; 4],
    /// xyz = sun_col, w = has_shadow (0.0 or 1.0)
    pub sun_col: [f32; 4],
    /// xyz = hemi_sky, w = shadow_res (2048.0)
    pub hemi_sky: [f32; 4],
    pub hemi_ground: [f32; 4],
    pub fog_col: [f32; 4],
    /// x = near, y = far, z = fog_enabled, w = exposure
    pub fog_params: [f32; 4],
}

/// Per-material PBR uniform block padded to 256 bytes for dynamic uniform offsets.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct PbrMaterialUniforms {
    /// rgb = linear albedo, w = opacity
    pub mat_col: [f32; 4],
    /// x = rough, y = metal, z = clearcoat, w = wetness
    pub mat_pbr: [f32; 4],
    /// xyz = linear HDR emissive, w = clearcoat_rough
    pub mat_emissive: [f32; 4],
    /// x = use_vert_col (0.0 or 1.0)
    pub mat_flags: [f32; 4],
    pub _pad: [[f32; 4]; 12],
}

impl PbrMaterialUniforms {
    pub fn new(
        mat_col: [f32; 4],
        mat_pbr: [f32; 4],
        mat_emissive: [f32; 4],
        use_vert_col: bool,
    ) -> Self {
        Self {
            mat_col,
            mat_pbr,
            mat_emissive,
            mat_flags: [if use_vert_col { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
            _pad: [[0.0; 4]; 12],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct BloomPassUniforms {
    pub texel: [f32; 2],
    pub mode: f32,
    pub offset: f32,
    pub threshold: f32,
    pub knee: f32,
    pub _pad0: f32,
    pub _pad1: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct PostPassUniforms {
    pub resolution: [f32; 2],
    pub post_mode: f32,
    pub dot_size: f32,
    pub color_keep: f32,
    pub bloom_amt: f32,
    pub dpr: f32,
    pub exposure: f32,
}

// ============================================================================
// Lowered 5-Pass wgpu 30 WGSL Shaders (1:1 parity with shared *.bento math)
// ============================================================================

/// Pass 1: 2048x2048 depth-only directional sun shadow map.
pub const SHADOW_DEPTH_WGSL: &str = r#"
struct ShadowUniforms {
    light_vp: mat4x4<f32>,
};

@group(0) @binding(0)
var<uniform> u_shadow: ShadowUniforms;

struct VertIn {
    @location(0) pos: vec3<f32>,
    @location(1) norm: vec3<f32>,
    @location(2) col: vec3<f32>,
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
};

@vertex
fn vs_shadow(in: VertIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);
    return u_shadow.light_vp * (model * vec4<f32>(in.pos, 1.0));
}
"#;

/// Pass 2: Analytical Rayleigh/Mie atmospheric sky dome (matches `sky_dome.bento`).
pub const SKY_DOME_WGSL: &str = r#"
struct SkyUniforms {
    resolution: vec2<f32>,
    yaw: f32,
    pitch: f32,
    sun_dir: vec4<f32>,
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    ground: vec4<f32>,
    sun_color: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_sky: SkyUniforms;

struct SkyVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vi: u32) -> SkyVsOut {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: SkyVsOut;
    out.uv = p;
    out.pos = vec4<f32>(p * 2.0 - vec2<f32>(1.0, 1.0), 0.9999, 1.0);
    return out;
}

fn safe_norm3(v: vec3<f32>) -> vec3<f32> {
    return v / max(length(v), 1e-6);
}

@fragment
fn fs_sky(in: SkyVsOut) -> @location(0) vec4<f32> {
    let uv = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
    let aspect = u_sky.resolution.x / max(u_sky.resolution.y, 1.0);
    let cy = cos(u_sky.yaw);
    let sy = sin(u_sky.yaw);
    let cp = cos(u_sky.pitch);
    let sp = sin(u_sky.pitch);
    let fwd = vec3<f32>(-sy * cp, sp, -cy * cp);
    let right = vec3<f32>(cy, 0.0, -sy);
    let up = cross(right, fwd);
    let d = safe_norm3(fwd + right * (uv.x * aspect * 0.72) + up * (uv.y * 0.72));
    let s = safe_norm3(u_sky.sun_dir.xyz);
    var col: vec3<f32>;
    if (d.y < 0.0) {
        let g = clamp(-d.y * 2.5, 0.0, 1.0);
        col = mix(u_sky.horizon.xyz, u_sky.ground.xyz, vec3<f32>(pow(g, 0.65)));
    } else {
        let elev = clamp(d.y, 0.0, 1.0);
        let base = mix(u_sky.horizon.xyz, u_sky.zenith.xyz, vec3<f32>(pow(elev, 0.48)));
        let mu = max(dot(d, s), 0.0);
        let rayleigh = 0.75 * (1.0 + mu * mu);
        let g_mie = 0.76;
        let denom = max(1.0 + g_mie * g_mie - 2.0 * g_mie * mu, 0.04);
        let mie = (1.0 - g_mie * g_mie) / (4.0 * 3.14159265 * pow(denom, 1.5));
        let haze = max(u_sky.sun_color.w, 0.25);
        let glow = u_sky.sun_color.xyz * (mie * 0.14 * haze);
        let disc = u_sky.sun_color.xyz * smoothstep(0.9991, 0.9997, mu) * 3.0;
        let hband = u_sky.horizon.xyz * (pow(1.0 - elev, 4.2) * 0.22 * haze);
        col = base * mix(0.88, 1.08, rayleigh * 0.5) + glow + disc + hband;
    }
    return vec4<f32>(col, 1.0);
}
"#;

/// Pass 3: Instanced PBR + dual-lobe clearcoat (`IOR 1.5`) + procedural
/// wet-asphalt puddles + 2048x2048 16-tap rotated Poisson PCF shadows + fog
/// (matches `pbr_instanced.bento`).
pub const PBR_INSTANCED_WGSL: &str = r#"
struct PbrFrameUniforms {
    vp: mat4x4<f32>,
    light_vp: mat4x4<f32>,
    cam_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_col: vec4<f32>,
    hemi_sky: vec4<f32>,
    hemi_ground: vec4<f32>,
    fog_col: vec4<f32>,
    fog_params: vec4<f32>,
};

struct PbrMaterialUniforms {
    mat_col: vec4<f32>,
    mat_pbr: vec4<f32>,
    mat_emissive: vec4<f32>,
    mat_flags: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_frame: PbrFrameUniforms;
@group(0) @binding(1)
var shadow_map: texture_depth_2d;
@group(0) @binding(2)
var shadow_sampler: sampler_comparison;

@group(1) @binding(0)
var<uniform> u_mat: PbrMaterialUniforms;

struct VertIn {
    @location(0) pos: vec3<f32>,
    @location(1) norm: vec3<f32>,
    @location(2) col: vec3<f32>,
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_norm: vec3<f32>,
    @location(2) vert_col: vec3<f32>,
    @location(3) shadow_pos: vec4<f32>,
};

fn safe_norm3(v: vec3<f32>) -> vec3<f32> {
    return v / max(length(v), 1e-6);
}

@vertex
fn vs_pbr(in: VertIn) -> VsOut {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);
    let wp = model * vec4<f32>(in.pos, 1.0);
    let normal_mat = mat3x3<f32>(in.m0.xyz, in.m1.xyz, in.m2.xyz);
    let wn = safe_norm3(normal_mat * in.norm);
    let ndl = clamp(dot(wn, safe_norm3(u_frame.sun_dir.xyz)), 0.0, 1.0);
    let n_off = u_frame.sun_dir.w * (0.45 + 1.35 * (1.0 - ndl));

    var out: VsOut;
    out.world_pos = wp.xyz;
    out.world_norm = wn;
    out.vert_col = select(vec3<f32>(1.0, 1.0, 1.0), in.col, u_mat.mat_flags.x > 0.5);
    out.shadow_pos = u_frame.light_vp * vec4<f32>(wp.xyz + wn * n_off, 1.0);
    out.clip_pos = u_frame.vp * wp;
    return out;
}

const POISSON16: array<vec2<f32>, 16> = array<vec2<f32>, 16>(
    vec2<f32>(-0.94201624, -0.39906216),
    vec2<f32>( 0.94558609, -0.76890725),
    vec2<f32>(-0.09418410, -0.92938870),
    vec2<f32>( 0.34495938,  0.29387760),
    vec2<f32>(-0.91588581,  0.45771432),
    vec2<f32>(-0.81544232, -0.87912464),
    vec2<f32>(-0.38277543,  0.27676845),
    vec2<f32>( 0.97484398,  0.75648379),
    vec2<f32>( 0.44323325, -0.97511554),
    vec2<f32>( 0.53742981, -0.47373420),
    vec2<f32>(-0.26496911, -0.41893023),
    vec2<f32>( 0.79197514,  0.19090188),
    vec2<f32>(-0.24188840,  0.99706507),
    vec2<f32>(-0.81409955,  0.91437590),
    vec2<f32>( 0.19984126,  0.78641367),
    vec2<f32>( 0.14383161, -0.14100790)
);

fn dist_ggx(ndh: f32, r: f32) -> f32 {
    let a = max(r * r, 0.002);
    let a2 = a * a;
    let d = ndh * ndh * (a2 - 1.0) + 1.0;
    return a2 / max(3.14159265 * d * d, 1e-5);
}

fn geom_smith(ndv: f32, ndl: f32, r: f32) -> f32 {
    let k = (r + 1.0) * (r + 1.0) * 0.125;
    let gv = ndv / max(ndv * (1.0 - k) + k, 1e-5);
    let gl = ndl / max(ndl * (1.0 - k) + k, 1e-5);
    return gv * gl;
}

fn hash21(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let d = dot(q, vec2<f32>(q.y + 33.33, q.x + 33.33));
    let r = q + vec2<f32>(d, d);
    return fract((r.x + r.y) * r.x);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (vec2<f32>(3.0, 3.0) - f * 2.0);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn puddle_mask(wxz: vec2<f32>, wet: f32) -> f32 {
    if (wet <= 0.001) {
        return 0.0;
    }
    let wx = vnoise(wxz * 0.18 + vec2<f32>(3.7, 11.2));
    let wz = vnoise(wxz * 0.18 + vec2<f32>(19.4, 5.8));
    let warped = wxz + vec2<f32>(wx - 0.5, wz - 0.5) * 1.4;
    let n1 = vnoise(warped * 0.14);
    let n2 = vnoise(warped * 0.34 + vec2<f32>(17.3, 9.1));
    let n3 = vnoise(warped * 0.82 + vec2<f32>(41.7, 23.4));
    let fbm = 0.54 * n1 + 0.31 * n2 + 0.15 * n3;
    let thresh = mix(0.66, 0.47, wet);
    return smoothstep(thresh, thresh + 0.09, fbm) * wet;
}

fn asphalt_grain(wxz: vec2<f32>) -> f32 {
    return 0.65 * vnoise(wxz * 4.2) + 0.35 * vnoise(wxz * 11.7 + vec2<f32>(5.2, 13.8));
}

fn sample_sky_env(d: vec3<f32>, l: vec3<f32>, zenith: vec3<f32>, horizon: vec3<f32>, sun_col: vec3<f32>) -> vec3<f32> {
    let h = clamp(d.y * 1.45, 0.0, 1.0);
    let sky = mix(horizon, zenith, vec3<f32>(pow(h, 0.58)));
    let hglint = horizon * (pow(clamp(1.0 - abs(d.y), 0.0, 1.0), 4.5) * 0.42);
    let mu = max(dot(d, l), 0.0);
    let mie = pow(mu, 18.0) * 0.38 + pow(mu, 256.0) * 2.1;
    return sky + hglint + sun_col * mie;
}

fn sample_shadow_pcf16(sp: vec4<f32>, frag_xy: vec2<f32>, ndl: f32) -> f32 {
    let inv_w = 1.0 / max(sp.w, 1e-5);
    let ndc = sp.xyz * inv_w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let depth = ndc.z;
    let in_bounds = uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0 && depth >= 0.0 && depth <= 1.0;

    let res = max(u_frame.hemi_sky.w, 256.0);
    let bias = max(0.0012 * (1.0 - clamp(ndl, 0.0, 1.0)), 0.00032) * (2048.0 / res);
    let radius = 2.15 / res;
    let ang = fract(52.9829189 * fract(dot(frag_xy, vec2<f32>(0.06711056, 0.00583715)))) * 6.2831853;
    let ca = cos(ang);
    let sa = sin(ang);

    let ref_z = clamp(depth - bias, 0.0, 1.0);
    var poisson = POISSON16;
    var lit: f32 = 0.0;
    for (var i: u32 = 0u; i < 16u; i = i + 1u) {
        let tap = poisson[i];
        let rot = vec2<f32>(tap.x * ca - tap.y * sa, tap.x * sa + tap.y * ca) * radius;
        let sample_uv = clamp(uv + rot, vec2<f32>(0.0), vec2<f32>(1.0));
        lit = lit + textureSampleCompareLevel(shadow_map, shadow_sampler, sample_uv, ref_z);
    }
    let pcf = mix(0.18, 1.0, lit * 0.0625);
    return select(1.0, pcf, in_bounds && u_frame.sun_col.w > 0.5);
}

@fragment
fn fs_pbr(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let base_n = safe_norm3(select(-in.world_norm, in.world_norm, front_facing));
    let v = safe_norm3(u_frame.cam_pos.xyz - in.world_pos);
    let l = safe_norm3(u_frame.sun_dir.xyz);
    let base_albedo = select(u_mat.mat_col.rgb, u_mat.mat_col.rgb * in.vert_col, u_mat.mat_flags.x > 0.5);

    let wet = clamp(u_mat.mat_pbr.w, 0.0, 1.0);
    let cc = clamp(u_mat.mat_pbr.z, 0.0, 1.0);
    let up_face = smoothstep(0.55, 0.92, clamp(base_n.y, 0.0, 1.0));
    let puddle = puddle_mask(in.world_pos.xz, wet) * up_face;
    let grain = asphalt_grain(in.world_pos.xz);

    var n = base_n;
    if (wet > 0.01) {
        let ds = wet * (1.0 - puddle) * 0.045;
        let gx = asphalt_grain(in.world_pos.xz + vec2<f32>(0.08, 0.0)) - asphalt_grain(in.world_pos.xz - vec2<f32>(0.08, 0.0));
        let gz = asphalt_grain(in.world_pos.xz + vec2<f32>(0.0, 0.08)) - asphalt_grain(in.world_pos.xz - vec2<f32>(0.0, 0.08));
        let bumped = safe_norm3(base_n + vec3<f32>(gx * ds, 0.0, gz * ds));
        n = safe_norm3(mix(bumped, vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(puddle * 0.88)));
    }

    let h = safe_norm3(v + l);
    let wet_dark = mix(1.0, mix(0.62 + grain * 0.10, 0.38, puddle), wet);
    let albedo = base_albedo * wet_dark;
    let damp_rough = mix(clamp(u_mat.mat_pbr.x, 0.04, 1.0), clamp(0.56 + grain * 0.12, 0.50, 0.68), wet);
    let rough = mix(damp_rough, 0.045, puddle);
    let metal = clamp(u_mat.mat_pbr.y, 0.0, 1.0);

    let ndl = max(dot(n, l), 0.0);
    let ndv = max(dot(n, v), 0.001);
    let ndh = max(dot(n, h), 0.0);
    let hdv = max(dot(h, v), 0.0);
    let shadow = sample_shadow_pcf16(in.shadow_pos, in.clip_pos.xy, ndl);

    let f0 = mix(vec3<f32>(0.04, 0.04, 0.04), albedo, vec3<f32>(metal));
    let f = f0 + (vec3<f32>(1.0, 1.0, 1.0) - f0) * pow(clamp(1.0 - hdv, 0.0, 1.0), 5.0);
    let d_ggx = dist_ggx(ndh, rough);
    let g_sm = geom_smith(ndv, ndl, rough);
    let spec = f * (d_ggx * g_sm) / max(4.0 * ndv * max(ndl, 0.001), 0.001);
    let kd = (vec3<f32>(1.0, 1.0, 1.0) - f) * (1.0 - metal);

    // Dual-lobe clearcoat top-coat (IOR 1.5 -> F0 = 0.04, KHR_materials_clearcoat).
    let cc_rough = clamp(u_mat.mat_emissive.w, 0.03, 0.28);
    let cc_d = dist_ggx(ndh, cc_rough);
    let cc_g = geom_smith(ndv, ndl, cc_rough);
    let cc_f = 0.04 + 0.96 * pow(clamp(1.0 - hdv, 0.0, 1.0), 5.0);
    let cc_spec = u_frame.sun_col.xyz * ((cc_d * cc_g * cc_f) / max(4.0 * ndv * max(ndl, 0.001), 0.001) * cc * ndl * shadow);
    let base_atten = 1.0 - cc_f * cc;
    let direct = (albedo * kd * 0.3183099 + spec) * u_frame.sun_col.xyz * (ndl * shadow * base_atten);

    let hemi = albedo * mix(u_frame.hemi_ground.xyz, u_frame.hemi_sky.xyz, vec3<f32>(n.y * 0.5 + 0.5)) * (1.0 - metal * 0.52);
    let refl = reflect(-v, n);
    let horizon_col = mix(u_frame.hemi_ground.xyz * 0.85, u_frame.hemi_sky.xyz, vec3<f32>(0.48));
    let env_col = sample_sky_env(refl, l, u_frame.hemi_sky.xyz, horizon_col, u_frame.sun_col.xyz);
    let fres_graz = 0.04 + 0.96 * pow(clamp(1.0 - ndv, 0.0, 1.0), 5.0);
    let puddle_env = env_col * (puddle * (0.03 + 0.78 * fres_graz) * 0.62);
    let cc_env = env_col * (cc * fres_graz * 0.68);
    let metal_env = (env_col * f0) * (metal * (0.28 + 0.72 * fres_graz) * (1.0 - rough * 0.60) * 0.78);
    let damp_sheen = env_col * (wet * (1.0 - puddle) * pow(clamp(1.0 - ndv, 0.0, 1.0), 4.0) * 0.14);
    let rim = env_col * (pow(clamp(1.0 - ndv, 0.0, 1.0), 3.6) * (0.04 + cc * 0.18));

    var col = direct + cc_spec + hemi + puddle_env + cc_env + metal_env + damp_sheen + rim + u_mat.mat_emissive.xyz;
    if (u_frame.fog_params.z > 0.5) {
        let dist = length(u_frame.cam_pos.xyz - in.world_pos);
        let ff = clamp((dist - u_frame.fog_params.x) / max(u_frame.fog_params.y - u_frame.fog_params.x, 0.1), 0.0, 1.0);
        col = mix(col, u_frame.fog_col.xyz, vec3<f32>(ff));
    }
    return vec4<f32>(col, u_mat.mat_col.a);
}
"#;

/// Pass 4: Half-resolution Dual-Kawase bright-pass & 8-tap tent blur
/// (matches `bloom_kawase.bento`).
pub const BLOOM_KAWASE_WGSL: &str = r#"
struct BloomUniforms {
    texel: vec2<f32>,
    mode: f32,
    offset: f32,
    threshold: f32,
    knee: f32,
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(0)
var<uniform> u_bloom: BloomUniforms;
@group(0) @binding(1)
var src_tex: texture_2d<f32>;
@group(0) @binding(2)
var src_sampler: sampler;

struct FullVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) tex_uv: vec2<f32>,
};

@vertex
fn vs_bloom(@builtin(vertex_index) vi: u32) -> FullVsOut {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: FullVsOut;
    out.tex_uv = vec2<f32>(p.x, 1.0 - p.y);
    out.pos = vec4<f32>(p * 2.0 - vec2<f32>(1.0, 1.0), 0.0, 1.0);
    return out;
}

fn extract_bright(c: vec3<f32>, thresh: f32, knee: f32) -> vec3<f32> {
    let br = max(c.r, max(c.g, c.b));
    let k = max(knee, 0.001);
    let soft = clamp(br - thresh + k, 0.0, 2.0 * k);
    let contrib = (soft * soft) / (4.0 * k);
    let w = max(contrib, br - thresh) / max(br, 1e-5);
    return c * max(w, 0.0);
}

@fragment
fn fs_bloom(in: FullVsOut) -> @location(0) vec4<f32> {
    let uv = in.tex_uv;
    let o = u_bloom.texel * u_bloom.offset;
    if (u_bloom.mode < 0.5) {
        let c0 = extract_bright(textureSampleLevel(src_tex, src_sampler, uv, 0.0).rgb, u_bloom.threshold, u_bloom.knee) * 4.0;
        let c1 = extract_bright(textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(-o.x, -o.y), 0.0).rgb, u_bloom.threshold, u_bloom.knee);
        let c2 = extract_bright(textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>( o.x, -o.y), 0.0).rgb, u_bloom.threshold, u_bloom.knee);
        let c3 = extract_bright(textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(-o.x,  o.y), 0.0).rgb, u_bloom.threshold, u_bloom.knee);
        let c4 = extract_bright(textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>( o.x,  o.y), 0.0).rgb, u_bloom.threshold, u_bloom.knee);
        return vec4<f32>((c0 + c1 + c2 + c3 + c4) * 0.125, 1.0);
    }
    var acc = vec3<f32>(0.0, 0.0, 0.0);
    acc = acc + textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(-o.x * 2.0, 0.0), 0.0).rgb;
    acc = acc + textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(-o.x, o.y), 0.0).rgb * 2.0;
    acc = acc + textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(0.0, o.y * 2.0), 0.0).rgb;
    acc = acc + textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(o.x, o.y), 0.0).rgb * 2.0;
    acc = acc + textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(o.x * 2.0, 0.0), 0.0).rgb;
    acc = acc + textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(o.x, -o.y), 0.0).rgb * 2.0;
    acc = acc + textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(0.0, -o.y * 2.0), 0.0).rgb;
    acc = acc + textureSampleLevel(src_tex, src_sampler, uv + vec2<f32>(-o.x, -o.y), 0.0).rgb * 2.0;
    return vec4<f32>(acc / 12.0, 1.0);
}
"#;

/// Pass 5: ACES filmic tonemap + additive dual-Kawase bloom composite +
/// optional color-preserving comic/halftone pass (matches `post_comic.bento`).
pub const POST_COMIC_WGSL: &str = r#"
struct PostUniforms {
    resolution: vec2<f32>,
    post_mode: f32,
    dot_size: f32,
    color_keep: f32,
    bloom_amt: f32,
    dpr: f32,
    exposure: f32,
};

@group(0) @binding(0)
var<uniform> u_post: PostUniforms;
@group(0) @binding(1)
var scene_tex: texture_2d<f32>;
@group(0) @binding(2)
var bloom_tex: texture_2d<f32>;
@group(0) @binding(3)
var lin_sampler: sampler;

struct PostVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) tex_uv: vec2<f32>,
};

@vertex
fn vs_post(@builtin(vertex_index) vi: u32) -> PostVsOut {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: PostVsOut;
    out.tex_uv = vec2<f32>(p.x, 1.0 - p.y);
    out.pos = vec4<f32>(p * 2.0 - vec2<f32>(1.0, 1.0), 0.0, 1.0);
    return out;
}

fn luma_rgb(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    let num = x * (2.51 * x + vec3<f32>(0.03));
    let den = x * (2.43 * x + vec3<f32>(0.59)) + vec3<f32>(0.14);
    return clamp(num / max(den, vec3<f32>(1e-5)), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_post(in: PostVsOut) -> @location(0) vec4<f32> {
    let texel = vec2<f32>(1.0, 1.0) / max(u_post.resolution, vec2<f32>(1.0, 1.0));
    let uv = in.tex_uv;
    let raw = textureSampleLevel(scene_tex, lin_sampler, uv, 0.0).rgb;
    let bloom = textureSampleLevel(bloom_tex, lin_sampler, uv, 0.0).rgb;
    let hdr = (raw + bloom * max(u_post.bloom_amt, 0.0)) * max(u_post.exposure, 0.01);
    let mapped = pow(aces(hdr), vec3<f32>(1.0 / 2.2));

    // Compute halftone grid & derivatives unconditionally to satisfy strict WGSL uniformity.
    let px = max(3.0, u_post.dot_size * max(u_post.dpr, 1.0));
    let rad = 15.0 * 0.0174532925;
    let ca = cos(rad);
    let sa = sin(rad);
    let rp = vec2<f32>(ca * in.pos.x - sa * in.pos.y, sa * in.pos.x + ca * in.pos.y);
    let q = fract(rp / px) - vec2<f32>(0.5, 0.5);
    let d = length(q) * 2.0;
    let aa = max(fwidth(d) * 1.4, 0.025);

    if (u_post.post_mode < 0.5 || u_post.post_mode > 2.5) {
        return vec4<f32>(mapped, 1.0);
    }

    let comic = select(0.0, 1.0, u_post.post_mode > 1.5);
    let l0 = luma_rgb(mapped);
    let radius = sqrt(clamp(1.0 - l0, 0.0, 1.0));
    let cover = 1.0 - smoothstep(radius - aa, radius + aa, d);
    let paper = mix(vec3<f32>(0.958, 0.941, 0.891), vec3<f32>(0.945, 0.918, 0.842), vec3<f32>(comic));
    var col = mapped;
    if (comic > 0.5) {
        let sat = 1.0 + 0.35 + u_post.color_keep * 0.65;
        let vivid = clamp(vec3<f32>(l0) + (mapped - vec3<f32>(l0)) * sat, vec3<f32>(0.0), vec3<f32>(1.0));
        let qcol = floor(vivid * 4.0 + vec3<f32>(0.5)) / 3.0;
        col = mix(mapped, qcol, vec3<f32>(0.72));
    }
    let ink = mix(vec3<f32>(0.105, 0.087, 0.071), clamp(col * 0.42 + vec3<f32>(0.018, 0.014, 0.010), vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(comic));
    let dot_out = mix(paper, ink, vec3<f32>(cover));
    var outc = mix(dot_out, col * mix(1.0, 0.74, cover * 0.55), vec3<f32>(comic * clamp(u_post.color_keep, 0.0, 1.0)));
    if (comic > 0.5) {
        let lx = abs(
            luma_rgb(textureSampleLevel(scene_tex, lin_sampler, uv + vec2<f32>(texel.x * 1.3, 0.0), 0.0).rgb) -
            luma_rgb(textureSampleLevel(scene_tex, lin_sampler, uv - vec2<f32>(texel.x * 1.3, 0.0), 0.0).rgb)
        );
        let ly = abs(
            luma_rgb(textureSampleLevel(scene_tex, lin_sampler, uv + vec2<f32>(0.0, texel.y * 1.3), 0.0).rgb) -
            luma_rgb(textureSampleLevel(scene_tex, lin_sampler, uv - vec2<f32>(0.0, texel.y * 1.3), 0.0).rgb)
        );
        let edge = smoothstep(0.09, 0.26, lx + ly);
        outc = mix(outc, vec3<f32>(0.055, 0.041, 0.029), vec3<f32>(edge * 0.42));
    }
    return vec4<f32>(outc, 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify scene3d.native.bento-lowering]
    #[test]
    fn all_five_shared_bento_cards_and_wgpu_pass_shaders_compile_and_validate() {
        let bundle = BentoShaderBundle::compile_all()
            .expect("all 5 shared Bento cards and wgpu pass WGSL shaders must validate cleanly");
        assert_eq!(bundle.cards.len(), 5);
        for (card, expected) in bundle.cards.iter().zip(SHADER_CARD_NAMES.iter()) {
            assert_eq!(card.name, *expected);
            assert!(
                card.spirv_bytes > 0,
                "card '{}' must produce non-empty SPIR-V",
                card.name
            );
            assert!(
                card.entry_names.iter().any(|e| e == "vs")
                    && card.entry_names.iter().any(|e| e == "fs"),
                "card '{}' missing vs/fs entries: {:?}",
                card.name,
                card.entry_names
            );
        }
        assert_eq!(bundle.source_blake3.len(), 64);
    }

    // r[verify scene3d.native.bento-lowering]
    #[test]
    fn uniform_structs_satisfy_wgpu_alignment_invariants() {
        assert_eq!(std::mem::size_of::<MeshVertex>(), 36);
        assert_eq!(std::mem::size_of::<InstanceMat>(), 64);
        assert_eq!(std::mem::size_of::<ShadowPassUniforms>(), 64);
        assert_eq!(std::mem::size_of::<SkyPassUniforms>(), 96);
        assert_eq!(std::mem::size_of::<PbrFrameUniforms>(), 240);
        assert_eq!(std::mem::size_of::<PbrMaterialUniforms>(), 256);
        assert_eq!(std::mem::size_of::<BloomPassUniforms>(), 32);
        assert_eq!(std::mem::size_of::<PostPassUniforms>(), 32);
    }
}
