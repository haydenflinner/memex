//! Exact 12-command `SceneCmd` wire decoder and retained SoA `Motor3` scene graph.
//!
//! Mirrors `host/eval/src/scene.rs` and `host/web/lessons/scene3d-graph-kit.lina`
//! byte-for-byte on wire tags, Euler `"YXZ"` convention, 6-plane frustum culling,
//! instanced batch collapse, texel-snapped `2048x2048` shadow frustum enclosure,
//! and articulated wheel kinematics.

use crate::scene3d::SceneError;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::PI;

/// Magic header for length-prefixed binary `SceneCmd` frames over `shokado-ring`.
pub const SCENE_FRAME_MAGIC: [u8; 4] = *b"SC3D";
/// Binary frame protocol version.
pub const SCENE_FRAME_VERSION: u16 = 1;
/// Hard upper bound on a single encoded scene frame (32 MiB) to guard ring ingestion.
pub const MAX_SCENE_FRAME_BYTES: usize = 32 * 1024 * 1024;

/// Exact 12-variant narrow waist matching `host/eval/src/scene.rs` and
/// `host/web/lessons/scene3d-graph-kit.lina`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SceneCmd {
    Reset,
    Mesh {
        id: String,
        geom: String,
        #[serde(default)]
        dims: Vec<f64>,
        #[serde(default)]
        mat: String,
    },
    Buffer {
        id: String,
        pos: Vec<f64>,
        #[serde(default)]
        norm: Vec<f64>,
        #[serde(default)]
        col: Vec<f64>,
        #[serde(default)]
        idx: Vec<i64>,
        #[serde(default)]
        mat: String,
    },
    Material {
        id: String,
        color: String,
        #[serde(default = "default_rough")]
        rough: f64,
        #[serde(default)]
        metal: f64,
        #[serde(default = "default_black_hex")]
        emissive: String,
        #[serde(default)]
        vertex_colors: bool,
        #[serde(default = "default_one")]
        opacity: f64,
        #[serde(default)]
        wire: bool,
    },
    Xf {
        id: String,
        x: f64,
        y: f64,
        z: f64,
        #[serde(default)]
        yaw: f64,
        #[serde(default)]
        pitch: f64,
        #[serde(default)]
        roll: f64,
        #[serde(default = "default_one")]
        s: f64,
    },
    Camera {
        x: f64,
        y: f64,
        z: f64,
        yaw: f64,
        pitch: f64,
        #[serde(default = "default_fov")]
        fov: f64,
    },
    Light {
        id: String,
        light: String,
        color: String,
        #[serde(default = "default_ground_hex")]
        ground: String,
        #[serde(default = "default_one")]
        intensity: f64,
        #[serde(default = "default_light_x")]
        x: f64,
        #[serde(default = "default_light_y")]
        y: f64,
        #[serde(default = "default_light_z")]
        z: f64,
    },
    Fog {
        color: String,
        near: f64,
        far: f64,
    },
    Sky {
        color: String,
    },
    Post {
        preset: String,
        #[serde(default)]
        amount: f64,
    },
    Hud {
        on: bool,
    },
    Despawn {
        id: String,
    },
}

fn default_rough() -> f64 {
    0.8
}
fn default_one() -> f64 {
    1.0
}
fn default_fov() -> f64 {
    70.0
}
fn default_black_hex() -> String {
    "#000000".to_owned()
}
fn default_ground_hex() -> String {
    "#444444".to_owned()
}
fn default_light_x() -> f64 {
    10.0
}
fn default_light_y() -> f64 {
    20.0
}
fn default_light_z() -> f64 {
    10.0
}

fn check_finite(index: usize, field: &str, v: f64) -> Result<(), SceneError> {
    if !v.is_finite() {
        return Err(SceneError::InvalidCommand {
            index,
            reason: format!("non-finite float in '{field}'"),
        });
    }
    Ok(())
}

fn check_non_empty(index: usize, field: &str, s: &str) -> Result<(), SceneError> {
    if s.trim().is_empty() {
        return Err(SceneError::InvalidCommand {
            index,
            reason: format!("empty '{field}'"),
        });
    }
    Ok(())
}

/// Parse `#rrggbb` or `#rgb` strictly into linear-space RGB floats `[0, 1]`.
pub fn parse_hex_rgb_strict(hex: &str) -> Result<[f32; 3], String> {
    let trimmed = hex.trim();
    let raw = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let parse_byte =
        |s: &str| u8::from_str_radix(s, 16).map_err(|_| format!("invalid hex '{hex}'"));
    let (r, g, b) = match raw.len() {
        6 => (
            parse_byte(&raw[0..2])?,
            parse_byte(&raw[2..4])?,
            parse_byte(&raw[4..6])?,
        ),
        3 => {
            let expand = |c: &str| -> Result<u8, String> {
                let v = u8::from_str_radix(c, 16).map_err(|_| format!("invalid hex '{hex}'"))?;
                Ok(v * 17)
            };
            (
                expand(&raw[0..1])?,
                expand(&raw[1..2])?,
                expand(&raw[2..3])?,
            )
        }
        _ => return Err(format!("expected #rgb or #rrggbb hex color, got '{hex}'")),
    };
    Ok([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0])
}

/// Convert sRGB channel `[0, 1]` to linear light.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Validate one `SceneCmd` strictly (finite floats, valid tags, bounds).
// r[impl scene3d.native.cmd-waist]
pub fn validate_scene_cmd(index: usize, cmd: &SceneCmd) -> Result<(), SceneError> {
    match cmd {
        SceneCmd::Reset | SceneCmd::Hud { .. } => Ok(()),
        SceneCmd::Mesh { id, geom, dims, .. } => {
            check_non_empty(index, "id", id)?;
            check_non_empty(index, "geom", geom)?;
            let valid_geom = matches!(
                geom.as_str(),
                "box" | "sphere" | "plane" | "capsule" | "cylinder" | "glb"
            ) || geom.starts_with("text:");
            if !valid_geom {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("unknown mesh geometry '{geom}'"),
                });
            }
            for (di, &d) in dims.iter().enumerate() {
                check_finite(index, &format!("dims[{di}]"), d)?;
                if d <= 0.0 {
                    return Err(SceneError::InvalidCommand {
                        index,
                        reason: format!("dims[{di}] must be > 0, got {d}"),
                    });
                }
            }
            Ok(())
        }
        SceneCmd::Buffer {
            id,
            pos,
            norm,
            col,
            idx,
            ..
        } => {
            check_non_empty(index, "id", id)?;
            if pos.len() % 3 != 0 {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("buffer pos length {} is not a multiple of 3", pos.len()),
                });
            }
            for &v in pos {
                check_finite(index, "pos", v)?;
            }
            if !norm.is_empty() && norm.len() != pos.len() {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!(
                        "buffer norm length {} must be empty or match pos length {}",
                        norm.len(),
                        pos.len()
                    ),
                });
            }
            for &v in norm {
                check_finite(index, "norm", v)?;
            }
            if !col.is_empty() && col.len() != pos.len() {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!(
                        "buffer col length {} must be empty or match pos length {}",
                        col.len(),
                        pos.len()
                    ),
                });
            }
            for &v in col {
                check_finite(index, "col", v)?;
            }
            let vcount = (pos.len() / 3) as i64;
            if idx.len() % 3 != 0 {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("buffer idx length {} is not a multiple of 3", idx.len()),
                });
            }
            for (ii, &vi) in idx.iter().enumerate() {
                if vi < 0 || (vcount > 0 && vi >= vcount) {
                    return Err(SceneError::InvalidCommand {
                        index,
                        reason: format!(
                            "buffer idx[{ii}]={vi} out of bounds for {vcount} vertices"
                        ),
                    });
                }
            }
            Ok(())
        }
        SceneCmd::Material {
            id,
            color,
            rough,
            metal,
            emissive,
            opacity,
            ..
        } => {
            check_non_empty(index, "id", id)?;
            parse_hex_rgb_strict(color)
                .map_err(|reason| SceneError::InvalidCommand { index, reason })?;
            parse_hex_rgb_strict(emissive)
                .map_err(|reason| SceneError::InvalidCommand { index, reason })?;
            check_finite(index, "rough", *rough)?;
            check_finite(index, "metal", *metal)?;
            check_finite(index, "opacity", *opacity)?;
            Ok(())
        }
        SceneCmd::Xf {
            id,
            x,
            y,
            z,
            yaw,
            pitch,
            roll,
            s,
        } => {
            check_non_empty(index, "id", id)?;
            for (name, val) in [
                ("x", *x),
                ("y", *y),
                ("z", *z),
                ("yaw", *yaw),
                ("pitch", *pitch),
                ("roll", *roll),
                ("s", *s),
            ] {
                check_finite(index, name, val)?;
            }
            if *s == 0.0 {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: "uniform scale 's' must be non-zero".into(),
                });
            }
            Ok(())
        }
        SceneCmd::Camera {
            x,
            y,
            z,
            yaw,
            pitch,
            fov,
        } => {
            for (name, val) in [
                ("x", *x),
                ("y", *y),
                ("z", *z),
                ("yaw", *yaw),
                ("pitch", *pitch),
                ("fov", *fov),
            ] {
                check_finite(index, name, val)?;
            }
            if *fov <= 0.0 || *fov >= 180.0 {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("camera fov must be in (0, 180), got {fov}"),
                });
            }
            Ok(())
        }
        SceneCmd::Light {
            id,
            light,
            color,
            ground,
            intensity,
            x,
            y,
            z,
        } => {
            check_non_empty(index, "id", id)?;
            if !matches!(light.as_str(), "sun" | "hemi" | "point" | "ambient") {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("unknown light kind '{light}'"),
                });
            }
            parse_hex_rgb_strict(color)
                .map_err(|reason| SceneError::InvalidCommand { index, reason })?;
            parse_hex_rgb_strict(ground)
                .map_err(|reason| SceneError::InvalidCommand { index, reason })?;
            for (name, val) in [("intensity", *intensity), ("x", *x), ("y", *y), ("z", *z)] {
                check_finite(index, name, val)?;
            }
            if *intensity < 0.0 {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("light intensity must be >= 0, got {intensity}"),
                });
            }
            Ok(())
        }
        SceneCmd::Fog { color, near, far } => {
            parse_hex_rgb_strict(color)
                .map_err(|reason| SceneError::InvalidCommand { index, reason })?;
            check_finite(index, "near", *near)?;
            check_finite(index, "far", *far)?;
            if *near < 0.0 || *far <= *near {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("fog requires 0 <= near < far, got near={near}, far={far}"),
                });
            }
            Ok(())
        }
        SceneCmd::Sky { color } => {
            parse_hex_rgb_strict(color)
                .map_err(|reason| SceneError::InvalidCommand { index, reason })?;
            Ok(())
        }
        SceneCmd::Post { preset, amount } => {
            if !matches!(
                preset.as_str(),
                "none" | "halftone" | "comic" | "bloom" | "cinematic"
            ) {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("unknown post preset '{preset}'"),
                });
            }
            check_finite(index, "amount", *amount)?;
            if *amount < 0.0 {
                return Err(SceneError::InvalidCommand {
                    index,
                    reason: format!("post amount must be >= 0, got {amount}"),
                });
            }
            Ok(())
        }
        SceneCmd::Despawn { id } => check_non_empty(index, "id", id),
    }
}

/// Decode and validate a JSON array of `SceneCmd` values.
// r[impl scene3d.native.cmd-waist]
pub fn decode_scene_cmds_json(bytes: &[u8]) -> Result<Vec<SceneCmd>, SceneError> {
    if bytes.is_empty() {
        return Err(SceneError::MalformedFrame {
            reason: "empty SceneCmd JSON payload".into(),
        });
    }
    if bytes.len() > MAX_SCENE_FRAME_BYTES {
        return Err(SceneError::MalformedFrame {
            reason: format!(
                "SceneCmd payload {} B exceeds limit {} B",
                bytes.len(),
                MAX_SCENE_FRAME_BYTES
            ),
        });
    }
    let cmds: Vec<SceneCmd> =
        serde_json::from_slice(bytes).map_err(|e| SceneError::MalformedFrame {
            reason: format!("JSON decode failed: {e}"),
        })?;
    for (i, c) in cmds.iter().enumerate() {
        validate_scene_cmd(i, c)?;
    }
    Ok(cmds)
}

/// Encode a validated `SceneCmd` batch into a length-prefixed `shokado-ring` frame:
/// `[magic: 4B "SC3D"][version: u16 LE][flags: u16 LE][payload_len: u32 LE][json_utf8]`.
pub fn encode_scene_frame(cmds: &[SceneCmd]) -> Result<Vec<u8>, SceneError> {
    for (i, c) in cmds.iter().enumerate() {
        validate_scene_cmd(i, c)?;
    }
    let json = serde_json::to_vec(cmds).map_err(|e| SceneError::MalformedFrame {
        reason: format!("JSON encode failed: {e}"),
    })?;
    if json.len() > MAX_SCENE_FRAME_BYTES {
        return Err(SceneError::MalformedFrame {
            reason: format!("encoded frame {} B exceeds limit", json.len()),
        });
    }
    let mut out = Vec::with_capacity(12 + json.len());
    out.extend_from_slice(&SCENE_FRAME_MAGIC);
    out.extend_from_slice(&SCENE_FRAME_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    Ok(out)
}

/// Decode a `shokado-ring` scene frame (either `SC3D` binary envelope or raw JSON array).
// r[impl scene3d.native.cmd-waist]
pub fn decode_scene_frame(bytes: &[u8]) -> Result<Vec<SceneCmd>, SceneError> {
    if bytes.is_empty() {
        return Err(SceneError::MalformedFrame {
            reason: "empty scene frame".into(),
        });
    }
    if bytes.starts_with(&SCENE_FRAME_MAGIC) {
        if bytes.len() < 12 {
            return Err(SceneError::MalformedFrame {
                reason: format!("truncated SC3D header ({} B < 12 B)", bytes.len()),
            });
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != SCENE_FRAME_VERSION {
            return Err(SceneError::MalformedFrame {
                reason: format!("unsupported SC3D version {version}"),
            });
        }
        let len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        if len > MAX_SCENE_FRAME_BYTES {
            return Err(SceneError::MalformedFrame {
                reason: format!("SC3D payload length {len} exceeds limit"),
            });
        }
        if 12 + len != bytes.len() {
            return Err(SceneError::MalformedFrame {
                reason: format!(
                    "SC3D length mismatch: header declares {len} B, buffer has {} B",
                    bytes.len().saturating_sub(12)
                ),
            });
        }
        return decode_scene_cmds_json(&bytes[12..12 + len]);
    }
    if bytes[0] == b'[' || bytes[0].is_ascii_whitespace() {
        return decode_scene_cmds_json(bytes);
    }
    Err(SceneError::MalformedFrame {
        reason: format!(
            "unrecognized scene frame magic {:02x?}",
            &bytes[..bytes.len().min(4)]
        ),
    })
}

// ============================================================================
// 8-Float PGA Motor3 & Column-Major 4x4 Matrix Math (matching scene3d-graph-kit)
// ============================================================================

/// Unit 3D projective geometric algebra rigid transform (`Motor3`), matching
/// `pga3-kit::Motor3` in `scene3d-graph-kit.lina` (translation + unit quaternion
/// in `"YXZ"` Euler order).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motor3 {
    pub qx: f32,
    pub qy: f32,
    pub qz: f32,
    pub qw: f32,
    pub tx: f32,
    pub ty: f32,
    pub tz: f32,
}

impl Default for Motor3 {
    fn default() -> Self {
        Self::identity()
    }
}

impl Motor3 {
    pub const fn identity() -> Self {
        Self {
            qx: 0.0,
            qy: 0.0,
            qz: 0.0,
            qw: 1.0,
            tx: 0.0,
            ty: 0.0,
            tz: 0.0,
        }
    }

    /// Build a normalized `Motor3` from translation and Euler `"YXZ"` radians
    /// (`Ry(yaw) * Rx(pitch) * Rz(roll)`), exact convention of `scene::xf`.
    pub fn from_trs_yxz(x: f32, y: f32, z: f32, yaw: f32, pitch: f32, roll: f32) -> Self {
        let (sy, cy) = (yaw * 0.5).sin_cos();
        let (sp, cp) = (pitch * 0.5).sin_cos();
        let (sr, cr) = (roll * 0.5).sin_cos();
        // q = qy * qx * qz
        let qx = cy * sp * cr + sy * cp * sr;
        let qy = sy * cp * cr - cy * sp * sr;
        let qz = cy * cp * sr - sy * sp * cr;
        let qw = cy * cp * cr + sy * sp * sr;
        Self {
            qx,
            qy,
            qz,
            qw,
            tx: x,
            ty: y,
            tz: z,
        }
        .normalize()
    }

    pub fn normalize(self) -> Self {
        let len =
            (self.qx * self.qx + self.qy * self.qy + self.qz * self.qz + self.qw * self.qw).sqrt();
        if len > 1e-6 {
            let inv = 1.0 / len;
            Self {
                qx: self.qx * inv,
                qy: self.qy * inv,
                qz: self.qz * inv,
                qw: self.qw * inv,
                ..self
            }
        } else {
            Self {
                qx: 0.0,
                qy: 0.0,
                qz: 0.0,
                qw: 1.0,
                ..self
            }
        }
    }

    pub fn rotate_vec3(self, v: [f32; 3]) -> [f32; 3] {
        let cx = self.qy * v[2] - self.qz * v[1];
        let cy = self.qz * v[0] - self.qx * v[2];
        let cz = self.qx * v[1] - self.qy * v[0];
        let ddx = self.qy * cz - self.qz * cy;
        let ddy = self.qz * cx - self.qx * cz;
        let ddz = self.qx * cy - self.qy * cx;
        [
            v[0] + 2.0 * (self.qw * cx + ddx),
            v[1] + 2.0 * (self.qw * cy + ddy),
            v[2] + 2.0 * (self.qw * cz + ddz),
        ]
    }

    pub fn transform_point(self, scale: f32, p: [f32; 3]) -> [f32; 3] {
        let r = self.rotate_vec3([p[0] * scale, p[1] * scale, p[2] * scale]);
        [r[0] + self.tx, r[1] + self.ty, r[2] + self.tz]
    }

    /// Compose `parent * local`.
    pub fn compose(parent: Self, local: Self) -> Self {
        let qx = parent.qw * local.qx + parent.qx * local.qw + parent.qy * local.qz
            - parent.qz * local.qy;
        let qy = parent.qw * local.qy - parent.qx * local.qz
            + parent.qy * local.qw
            + parent.qz * local.qx;
        let qz = parent.qw * local.qz + parent.qx * local.qy - parent.qy * local.qx
            + parent.qz * local.qw;
        let qw = parent.qw * local.qw
            - parent.qx * local.qx
            - parent.qy * local.qy
            - parent.qz * local.qz;
        let rt = parent.rotate_vec3([local.tx, local.ty, local.tz]);
        Self {
            qx,
            qy,
            qz,
            qw,
            tx: parent.tx + rt[0],
            ty: parent.ty + rt[1],
            tz: parent.tz + rt[2],
        }
        .normalize()
    }

    /// Column-major 4x4 matrix `[[f32; 4]; 4]` with uniform scale `s`.
    pub fn to_mat4_cols(self, s: f32) -> [[f32; 4]; 4] {
        let x2 = self.qx + self.qx;
        let y2 = self.qy + self.qy;
        let z2 = self.qz + self.qz;
        let xx = self.qx * x2;
        let xy = self.qx * y2;
        let xz = self.qx * z2;
        let yy = self.qy * y2;
        let yz = self.qy * z2;
        let zz = self.qz * z2;
        let wx = self.qw * x2;
        let wy = self.qw * y2;
        let wz = self.qw * z2;
        [
            [(1.0 - (yy + zz)) * s, (xy + wz) * s, (xz - wy) * s, 0.0],
            [(xy - wz) * s, (1.0 - (xx + zz)) * s, (yz + wx) * s, 0.0],
            [(xz + wy) * s, (yz - wx) * s, (1.0 - (xx + yy)) * s, 0.0],
            [self.tx, self.ty, self.tz, 1.0],
        ]
    }
}

pub fn mat4_identity() -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

pub fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for col in 0..4 {
        let b0 = b[col][0];
        let b1 = b[col][1];
        let b2 = b[col][2];
        let b3 = b[col][3];
        for row in 0..4 {
            out[col][row] = a[0][row] * b0 + a[1][row] * b1 + a[2][row] * b2 + a[3][row] * b3;
        }
    }
    out
}

/// Right-handed perspective matrix for `wgpu` (`z` in `[0.0, 1.0]`).
pub fn mat4_perspective_wgpu(fov_deg: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov_deg.clamp(1.0, 175.0) * 0.5 * PI / 180.0).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect.max(0.05), 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, -1.0],
        [0.0, 0.0, far * near * nf, 0.0],
    ]
}

/// Right-handed look-at view matrix.
pub fn mat4_look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = normalize3([eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]]);
    let r = normalize3(cross3(up, f));
    let u = cross3(f, r);
    [
        [r[0], u[0], f[0], 0.0],
        [r[1], u[1], f[1], 0.0],
        [r[2], u[2], f[2], 0.0],
        [-dot3(r, eye), -dot3(u, eye), -dot3(f, eye), 1.0],
    ]
}

/// Right-handed orthographic matrix for `wgpu` (`z` in `[0.0, 1.0]`).
pub fn mat4_ortho_wgpu(l: f32, r: f32, b: f32, t: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let rl = 1.0 / (r - l).max(0.001);
    let tb = 1.0 / (t - b).max(0.001);
    let fn_ = 1.0 / (far - near).max(0.001);
    [
        [2.0 * rl, 0.0, 0.0, 0.0],
        [0.0, 2.0 * tb, 0.0, 0.0],
        [0.0, 0.0, -fn_, 0.0],
        [-(r + l) * rl, -(t + b) * tb, -near * fn_, 1.0],
    ]
}

pub fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = dot3(v, v).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Yaw and pitch matching `scene::look_at` / `host/eval/src/scene.rs::aim`.
pub fn aim_yaw_pitch(dx: f32, dy: f32, dz: f32) -> (f32, f32) {
    let flat = (dx * dx + dz * dz).sqrt();
    ((-dx).atan2(-dz), dy.atan2(flat))
}

// ============================================================================
// Articulated Wheel Kinematics (matching scene3d-graph-kit §9b)
// ============================================================================

/// Returns `true` when a node name identifies an articulated wheel
/// (`Wheel_FL`, `Wheel_FR`, `Wheel_RL`, `Wheel_RR`, `wheel_*`, `wheel-*`).
pub fn is_wheel_node_name(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n == "wheel_fl"
        || n == "wheel_fr"
        || n == "wheel_rl"
        || n == "wheel_rr"
        || n.starts_with("wheel_")
        || n.starts_with("wheel-")
}

/// Returns `true` when a wheel node name identifies a steerable front wheel.
pub fn is_front_wheel_name(name: &str) -> bool {
    if !is_wheel_node_name(name) {
        return false;
    }
    let n = name.trim().to_ascii_lowercase();
    n == "wheel_fl"
        || n == "wheel_fr"
        || n.contains("_fl")
        || n.contains("_fr")
        || n.contains("front")
}

/// Integrate wheel roll angle proportionally to `linear_speed / wheel_radius`.
/// Rejects non-positive radius or negative `dt` with [`SceneError::InvalidKinematics`].
// r[impl scene3d.native.glb-wheels]
pub fn step_wheel_spin(
    spin_rad: f32,
    linear_speed_mps: f32,
    wheel_radius_m: f32,
    dt_s: f32,
) -> Result<f32, SceneError> {
    if !spin_rad.is_finite()
        || !linear_speed_mps.is_finite()
        || !wheel_radius_m.is_finite()
        || !dt_s.is_finite()
    {
        return Err(SceneError::InvalidKinematics {
            reason: "wheel kinematics inputs must be finite".into(),
        });
    }
    if wheel_radius_m <= 0.0 {
        return Err(SceneError::InvalidKinematics {
            reason: format!("wheel_radius_m must be > 0, got {wheel_radius_m}"),
        });
    }
    if dt_s < 0.0 {
        return Err(SceneError::InvalidKinematics {
            reason: format!("dt_s must be >= 0, got {dt_s}"),
        });
    }
    Ok(spin_rad + (linear_speed_mps * dt_s) / wheel_radius_m)
}

/// Clamp front steering angle; rear wheels always stay `0.0`.
pub fn clamp_steer_yaw(
    steer_yaw_rad: f32,
    max_steer_rad: f32,
    is_front: bool,
) -> Result<f32, SceneError> {
    if !steer_yaw_rad.is_finite() || !max_steer_rad.is_finite() || max_steer_rad < 0.0 {
        return Err(SceneError::InvalidKinematics {
            reason: "steer angles must be finite with max_steer_rad >= 0".into(),
        });
    }
    if !is_front {
        return Ok(0.0);
    }
    Ok(steer_yaw_rad.clamp(-max_steer_rad, max_steer_rad))
}

// ============================================================================
// Retained SoA Scene Graph State
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeGeomKind {
    None,
    Box,
    Sphere,
    Plane,
    Capsule,
    Cylinder,
    Buffer,
    Glb,
    Text,
}

impl NodeGeomKind {
    pub fn from_str_tag(s: &str) -> Self {
        match s {
            "box" => Self::Box,
            "sphere" => Self::Sphere,
            "plane" => Self::Plane,
            "capsule" => Self::Capsule,
            "cylinder" => Self::Cylinder,
            "buffer" => Self::Buffer,
            "glb" => Self::Glb,
            other if other.starts_with("text:") => Self::Text,
            _ => Self::Box,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Ambient,
    Hemi,
    Sun,
    Point,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostPreset {
    None,
    Halftone,
    Comic,
    Bloom,
    Cinematic,
}

impl PostPreset {
    pub fn from_str_tag(s: &str) -> Self {
        match s {
            "halftone" => Self::Halftone,
            "comic" => Self::Comic,
            "bloom" => Self::Bloom,
            "cinematic" => Self::Cinematic,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialState {
    pub id: String,
    pub color: [f32; 3],
    pub rough: f32,
    pub metal: f32,
    pub emissive: [f32; 3],
    pub vertex_colors: bool,
    pub opacity: f32,
    pub wire: bool,
    pub clearcoat: f32,
    pub clearcoat_rough: f32,
    pub wetness: f32,
}

impl Default for MaterialState {
    fn default() -> Self {
        Self {
            id: String::new(),
            color: [0.62, 0.62, 0.62],
            rough: 0.8,
            metal: 0.0,
            emissive: [0.0, 0.0, 0.0],
            vertex_colors: false,
            opacity: 1.0,
            wire: false,
            clearcoat: 0.0,
            clearcoat_rough: 0.06,
            wetness: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LightState {
    pub id: String,
    pub kind: LightKind,
    pub color: [f32; 3],
    pub ground: [f32; 3],
    pub intensity: f32,
    pub pos: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub fov_deg: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 1.6,
            z: 4.0,
            yaw: 0.0,
            pitch: 0.0,
            fov_deg: 70.0,
            near: 0.05,
            far: 600.0,
        }
    }
}

impl CameraState {
    /// Orthonormal camera basis `(right, up, forward)` with yaw 0 down `-Z`.
    pub fn basis(self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let fwd = normalize3([-sy * cp, sp, -cy * cp]);
        let right = normalize3([cy, 0.0, -sy]);
        let up = normalize3(cross3(right, fwd));
        (right, up, fwd)
    }

    pub fn view_proj_wgpu(self, aspect: f32) -> [[f32; 4]; 4] {
        let (_, _, fwd) = self.basis();
        let eye = [self.x, self.y, self.z];
        let target = [self.x + fwd[0], self.y + fwd[1], self.z + fwd[2]];
        let view = mat4_look_at(eye, target, [0.0, 1.0, 0.0]);
        let proj = mat4_perspective_wgpu(self.fov_deg, aspect, self.near, self.far);
        mat4_mul(proj, view)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogState {
    pub enabled: bool,
    pub color: [f32; 3],
    pub near: f32,
    pub far: f32,
}

impl Default for FogState {
    fn default() -> Self {
        Self {
            enabled: false,
            color: [0.529, 0.71, 0.878],
            near: 40.0,
            far: 160.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyState {
    pub color: [f32; 3],
}

impl Default for SkyState {
    fn default() -> Self {
        Self {
            color: [
                srgb_to_linear(0.529),
                srgb_to_linear(0.71),
                srgb_to_linear(0.878),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostState {
    pub preset: PostPreset,
    pub amount: f32,
    pub bloom_amount: f32,
    pub comic_color_keep: f32,
}

impl Default for PostState {
    fn default() -> Self {
        Self {
            preset: PostPreset::None,
            amount: 0.0,
            bloom_amount: 0.24,
            comic_color_keep: 0.76,
        }
    }
}

/// Raw custom triangle mesh from `SceneCmd::Buffer`.
#[derive(Clone, Debug, PartialEq)]
pub struct BufferMeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub radius: f32,
    pub revision: u64,
}

/// Six inward-facing frustum planes (`dot(n, p) + d >= 0` is inside).
#[derive(Clone, Copy, Debug)]
pub struct Frustum6 {
    pub planes: [[f32; 4]; 6],
}

impl Frustum6 {
    pub fn from_camera(cam: CameraState, aspect: f32) -> Self {
        let eye = [cam.x, cam.y, cam.z];
        let (right, up, fwd) = cam.basis();
        let half_v = (cam.fov_deg.clamp(1.0, 175.0) * 0.5 * PI / 180.0).tan();
        let half_h = half_v * aspect.max(0.1);
        let plane = |n: [f32; 3], p: [f32; 3]| -> [f32; 4] {
            let un = normalize3(n);
            [un[0], un[1], un[2], -dot3(un, p)]
        };
        let near_p = [
            eye[0] + fwd[0] * cam.near,
            eye[1] + fwd[1] * cam.near,
            eye[2] + fwd[2] * cam.near,
        ];
        let far_p = [
            eye[0] + fwd[0] * cam.far,
            eye[1] + fwd[1] * cam.far,
            eye[2] + fwd[2] * cam.far,
        ];
        let n_right = [
            fwd[0] * half_h - right[0],
            fwd[1] * half_h - right[1],
            fwd[2] * half_h - right[2],
        ];
        let n_left = [
            fwd[0] * half_h + right[0],
            fwd[1] * half_h + right[1],
            fwd[2] * half_h + right[2],
        ];
        let n_top = [
            fwd[0] * half_v - up[0],
            fwd[1] * half_v - up[1],
            fwd[2] * half_v - up[2],
        ];
        let n_bottom = [
            fwd[0] * half_v + up[0],
            fwd[1] * half_v + up[1],
            fwd[2] * half_v + up[2],
        ];
        Self {
            planes: [
                plane(fwd, near_p),
                plane([-fwd[0], -fwd[1], -fwd[2]], far_p),
                plane(n_left, eye),
                plane(n_right, eye),
                plane(n_top, eye),
                plane(n_bottom, eye),
            ],
        }
    }

    pub fn intersects_sphere(&self, center: [f32; 3], radius: f32) -> bool {
        let r = radius.max(0.0);
        for p in &self.planes {
            let sd = p[0] * center[0] + p[1] * center[1] + p[2] * center[2] + p[3];
            if sd < -r - 1e-4 {
                return false;
            }
        }
        true
    }
}

/// Texel-snapped directional sun shadow frustum.
#[derive(Clone, Copy, Debug)]
pub struct ShadowFrustum {
    pub light_vp: [[f32; 4]; 4],
    pub texel_world: f32,
    pub resolution: u32,
}

/// Grouped instanced draw batch produced by [`SceneGraph::plan_batches`].
#[derive(Clone, Debug)]
pub struct InstancedBatch {
    pub geom_key: String,
    pub geom_kind: NodeGeomKind,
    pub geom_dims: Vec<f32>,
    pub mat_id: String,
    pub model_mats: Vec<[[f32; 4]; 4]>,
}

/// Flat Structure-of-Arrays (SoA) retained 3D scene graph.
pub struct SceneGraph {
    // SoA node columns
    pub node_ids: Vec<String>,
    pub node_alive: Vec<bool>,
    pub node_visible: Vec<bool>,
    pub node_geom_kind: Vec<NodeGeomKind>,
    pub node_geom_key: Vec<String>,
    pub node_geom_dims: Vec<Vec<f32>>,
    pub node_mat_id: Vec<String>,
    pub node_motor: Vec<Motor3>,
    pub node_pos: Vec<[f32; 3]>,
    pub node_euler: Vec<[f32; 3]>,
    pub node_scale: Vec<f32>,
    pub node_radius: Vec<f32>,
    node_map: HashMap<String, usize>,
    node_free: Vec<usize>,

    pub materials: HashMap<String, MaterialState>,
    pub lights: HashMap<String, LightState>,
    pub buffers: HashMap<String, BufferMeshData>,
    pub use_default_lights: bool,
    pub camera: CameraState,
    pub fog: FogState,
    pub sky: SkyState,
    pub post: PostState,
    pub hud_on: bool,
    pub revision: u64,
    pub xf_wheel_spin_rad: f32,
    buffer_rev_counter: u64,
}

impl Default for SceneGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneGraph {
    pub fn new() -> Self {
        Self {
            node_ids: Vec::new(),
            node_alive: Vec::new(),
            node_visible: Vec::new(),
            node_geom_kind: Vec::new(),
            node_geom_key: Vec::new(),
            node_geom_dims: Vec::new(),
            node_mat_id: Vec::new(),
            node_motor: Vec::new(),
            node_pos: Vec::new(),
            node_euler: Vec::new(),
            node_scale: Vec::new(),
            node_radius: Vec::new(),
            node_map: HashMap::new(),
            node_free: Vec::new(),
            materials: HashMap::new(),
            lights: HashMap::new(),
            buffers: HashMap::new(),
            use_default_lights: true,
            camera: CameraState::default(),
            fog: FogState::default(),
            sky: SkyState::default(),
            post: PostState::default(),
            hud_on: true,
            revision: 0,
            xf_wheel_spin_rad: 0.0,
            buffer_rev_counter: 0,
        }
    }

    pub fn reset(&mut self) {
        self.node_ids.clear();
        self.node_alive.clear();
        self.node_visible.clear();
        self.node_geom_kind.clear();
        self.node_geom_key.clear();
        self.node_geom_dims.clear();
        self.node_mat_id.clear();
        self.node_motor.clear();
        self.node_pos.clear();
        self.node_euler.clear();
        self.node_scale.clear();
        self.node_radius.clear();
        self.node_map.clear();
        self.node_free.clear();
        self.materials.clear();
        self.lights.clear();
        self.buffers.clear();
        self.use_default_lights = true;
        self.fog = FogState::default();
        self.sky = SkyState::default();
        self.post = PostState::default();
        self.hud_on = true;
        self.xf_wheel_spin_rad = 0.0;
        self.revision += 1;
    }

    pub fn alive_node_count(&self) -> usize {
        self.node_alive.iter().filter(|&&a| a).count()
    }

    pub fn find_node(&self, id: &str) -> Option<usize> {
        let &slot = self.node_map.get(id)?;
        if self.node_alive.get(slot).copied().unwrap_or(false) {
            Some(slot)
        } else {
            None
        }
    }

    pub fn ensure_node(&mut self, id: &str) -> usize {
        if let Some(slot) = self.find_node(id) {
            return slot;
        }
        if let Some(slot) = self.node_free.pop() {
            self.node_ids[slot] = id.to_owned();
            self.node_alive[slot] = true;
            self.node_visible[slot] = false;
            self.node_geom_kind[slot] = NodeGeomKind::None;
            self.node_geom_key[slot].clear();
            self.node_geom_dims[slot].clear();
            self.node_mat_id[slot].clear();
            self.node_motor[slot] = Motor3::identity();
            self.node_pos[slot] = [0.0; 3];
            self.node_euler[slot] = [0.0; 3];
            self.node_scale[slot] = 1.0;
            self.node_radius[slot] = 0.5;
            self.node_map.insert(id.to_owned(), slot);
            return slot;
        }
        let slot = self.node_ids.len();
        self.node_ids.push(id.to_owned());
        self.node_alive.push(true);
        self.node_visible.push(false);
        self.node_geom_kind.push(NodeGeomKind::None);
        self.node_geom_key.push(String::new());
        self.node_geom_dims.push(Vec::new());
        self.node_mat_id.push(String::new());
        self.node_motor.push(Motor3::identity());
        self.node_pos.push([0.0; 3]);
        self.node_euler.push([0.0; 3]);
        self.node_scale.push(1.0);
        self.node_radius.push(0.5);
        self.node_map.insert(id.to_owned(), slot);
        slot
    }

    /// Apply a slice of validated `SceneCmd`s in exact call order.
    // r[impl scene3d.native.cmd-waist]
    pub fn apply_cmds(&mut self, cmds: &[SceneCmd]) -> Result<(), SceneError> {
        for (i, c) in cmds.iter().enumerate() {
            validate_scene_cmd(i, c)?;
            self.apply_validated(c);
        }
        Ok(())
    }

    fn apply_validated(&mut self, cmd: &SceneCmd) {
        match cmd {
            SceneCmd::Reset => self.reset(),
            SceneCmd::Mesh {
                id,
                geom,
                dims,
                mat,
            } => {
                let slot = self.ensure_node(id);
                let kind = NodeGeomKind::from_str_tag(geom);
                let fdims: Vec<f32> = dims.iter().map(|&d| d as f32).collect();
                if kind == NodeGeomKind::Text {
                    self.node_geom_kind[slot] = NodeGeomKind::Text;
                    self.node_geom_key[slot].clear();
                    self.node_visible[slot] = false;
                } else {
                    let gkey = canonical_geom_key(geom, &fdims, id);
                    self.node_geom_kind[slot] = kind;
                    self.node_geom_key[slot] = gkey;
                    self.node_radius[slot] = primitive_radius(kind, &fdims);
                    self.node_geom_dims[slot] = fdims;
                    self.node_mat_id[slot] = mat.clone();
                    self.node_visible[slot] = true;
                }
                self.revision += 1;
            }
            SceneCmd::Buffer {
                id,
                pos,
                norm,
                col,
                idx,
                mat,
            } => {
                let slot = self.ensure_node(id);
                if pos.is_empty() {
                    self.buffers.remove(id);
                    self.node_geom_kind[slot] = NodeGeomKind::None;
                    self.node_geom_key[slot].clear();
                    self.node_visible[slot] = false;
                } else {
                    let vcount = pos.len() / 3;
                    let mut positions = Vec::with_capacity(vcount);
                    let mut max_r = 0.25f32;
                    for i in 0..vcount {
                        let p = [
                            pos[i * 3] as f32,
                            pos[i * 3 + 1] as f32,
                            pos[i * 3 + 2] as f32,
                        ];
                        let d = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                        if d > max_r {
                            max_r = d;
                        }
                        positions.push(p);
                    }
                    let indices: Vec<u32> = if idx.is_empty() {
                        (0..vcount as u32).collect()
                    } else {
                        idx.iter().map(|&v| v as u32).collect()
                    };
                    let normals: Vec<[f32; 3]> = if norm.is_empty() {
                        compute_smooth_normals(&positions, &indices)
                    } else {
                        (0..vcount)
                            .map(|i| {
                                normalize3([
                                    norm[i * 3] as f32,
                                    norm[i * 3 + 1] as f32,
                                    norm[i * 3 + 2] as f32,
                                ])
                            })
                            .collect()
                    };
                    let colors: Vec<[f32; 3]> = if col.is_empty() {
                        Vec::new()
                    } else {
                        (0..vcount)
                            .map(|i| {
                                [
                                    col[i * 3] as f32,
                                    col[i * 3 + 1] as f32,
                                    col[i * 3 + 2] as f32,
                                ]
                            })
                            .collect()
                    };
                    self.buffer_rev_counter += 1;
                    self.buffers.insert(
                        id.clone(),
                        BufferMeshData {
                            positions,
                            normals,
                            colors,
                            indices,
                            radius: max_r,
                            revision: self.buffer_rev_counter,
                        },
                    );
                    self.node_geom_kind[slot] = NodeGeomKind::Buffer;
                    self.node_geom_key[slot] = format!("buf:{id}");
                    self.node_geom_dims[slot].clear();
                    self.node_mat_id[slot] = mat.clone();
                    self.node_radius[slot] = max_r;
                    self.node_visible[slot] = true;
                }
                self.revision += 1;
            }
            SceneCmd::Material {
                id,
                color,
                rough,
                metal,
                emissive,
                vertex_colors,
                opacity,
                wire,
            } => {
                let rgb = parse_hex_rgb_strict(color).unwrap_or([0.78, 0.78, 0.78]);
                let em = parse_hex_rgb_strict(emissive).unwrap_or([0.0, 0.0, 0.0]);
                let rough_f = (*rough as f32).clamp(0.04, 1.0);
                let metal_f = (*metal as f32).clamp(0.0, 1.0);
                let opacity_f = (*opacity as f32).clamp(0.0, 1.0);
                let cid = id.to_ascii_lowercase();
                let is_car = cid == "car"
                    || cid.contains("paint")
                    || cid.contains("kart")
                    || cid.contains("spoiler")
                    || cid.contains("helmet")
                    || cid.contains("ball")
                    || (rough_f <= 0.36 && metal_f >= 0.25);
                let is_wet_asphalt = cid.contains("asphalt")
                    || cid.contains("wet")
                    || cid.contains("puddle")
                    || cid == "sand";
                let is_water = cid == "water" || (rough_f <= 0.2 && opacity_f < 0.99);
                let is_surf_ramp = cid.starts_with("pl") && rough_f <= 0.45;
                let wetness = if is_wet_asphalt {
                    0.90
                } else if is_water {
                    0.82
                } else if is_surf_ramp {
                    0.42
                } else {
                    0.0
                };
                let clearcoat = if is_car {
                    0.92
                } else if is_surf_ramp {
                    0.38
                } else {
                    0.0
                };
                let clearcoat_rough = if is_car { 0.05 } else { 0.08 };
                let er0 = srgb_to_linear(em[0]);
                let eg0 = srgb_to_linear(em[1]);
                let eb0 = srgb_to_linear(em[2]);
                let em_gain = if er0 + eg0 + eb0 > 0.02 { 2.2 } else { 1.0 };
                self.materials.insert(
                    id.clone(),
                    MaterialState {
                        id: id.clone(),
                        color: [
                            srgb_to_linear(rgb[0]),
                            srgb_to_linear(rgb[1]),
                            srgb_to_linear(rgb[2]),
                        ],
                        rough: rough_f,
                        metal: metal_f,
                        emissive: [er0 * em_gain, eg0 * em_gain, eb0 * em_gain],
                        vertex_colors: *vertex_colors,
                        opacity: opacity_f,
                        wire: *wire,
                        clearcoat,
                        clearcoat_rough,
                        wetness,
                    },
                );
                self.revision += 1;
            }
            SceneCmd::Xf {
                id,
                x,
                y,
                z,
                yaw,
                pitch,
                roll,
                s,
            } => {
                let slot = self.ensure_node(id);
                let had_geom = self.node_geom_kind[slot] != NodeGeomKind::None;
                let prev_pitch = self.node_euler[slot][1];
                let prev_roll = self.node_euler[slot][2];
                let (xf, yf, zf) = (*x as f32, *y as f32, *z as f32);
                let (yawf, pitchf, rollf, sf) =
                    (*yaw as f32, *pitch as f32, *roll as f32, *s as f32);
                self.node_pos[slot] = [xf, yf, zf];
                self.node_euler[slot] = [yawf, pitchf, rollf];
                self.node_scale[slot] = sf;
                self.node_motor[slot] = Motor3::from_trs_yxz(xf, yf, zf, yawf, pitchf, rollf);
                if had_geom && (id == "Wheel_FL" || id == "Wheel_FL-sp0") {
                    let mut dp = (pitchf - prev_pitch).abs();
                    let mut dr = (rollf - prev_roll).abs();
                    if dp > PI {
                        dp = (2.0 * PI - dp).abs();
                    }
                    if dr > PI {
                        dr = (2.0 * PI - dr).abs();
                    }
                    let step_a = (dp + dr).min(1.5);
                    if step_a > 1e-4 {
                        self.xf_wheel_spin_rad += step_a;
                    }
                }
                self.revision += 1;
            }
            SceneCmd::Camera {
                x,
                y,
                z,
                yaw,
                pitch,
                fov,
            } => {
                self.camera.x = *x as f32;
                self.camera.y = *y as f32;
                self.camera.z = *z as f32;
                self.camera.yaw = *yaw as f32;
                self.camera.pitch = *pitch as f32;
                self.camera.fov_deg = (*fov as f32).clamp(1.0, 175.0);
            }
            SceneCmd::Light {
                id,
                light,
                color,
                ground,
                intensity,
                x,
                y,
                z,
            } => {
                self.use_default_lights = false;
                let rgb = parse_hex_rgb_strict(color).unwrap_or([1.0, 1.0, 1.0]);
                let grgb = parse_hex_rgb_strict(ground).unwrap_or([0.27, 0.27, 0.27]);
                let kind = match light.as_str() {
                    "sun" => LightKind::Sun,
                    "hemi" => LightKind::Hemi,
                    "point" => LightKind::Point,
                    _ => LightKind::Ambient,
                };
                self.lights.insert(
                    id.clone(),
                    LightState {
                        id: id.clone(),
                        kind,
                        color: [
                            srgb_to_linear(rgb[0]),
                            srgb_to_linear(rgb[1]),
                            srgb_to_linear(rgb[2]),
                        ],
                        ground: [
                            srgb_to_linear(grgb[0]),
                            srgb_to_linear(grgb[1]),
                            srgb_to_linear(grgb[2]),
                        ],
                        intensity: (*intensity as f32).max(0.0),
                        pos: [*x as f32, *y as f32, *z as f32],
                    },
                );
                self.revision += 1;
            }
            SceneCmd::Fog { color, near, far } => {
                let rgb = parse_hex_rgb_strict(color).unwrap_or([0.53, 0.71, 0.88]);
                self.fog = FogState {
                    enabled: true,
                    color: [
                        srgb_to_linear(rgb[0]),
                        srgb_to_linear(rgb[1]),
                        srgb_to_linear(rgb[2]),
                    ],
                    near: *near as f32,
                    far: *far as f32,
                };
            }
            SceneCmd::Sky { color } => {
                let rgb = parse_hex_rgb_strict(color).unwrap_or([0.53, 0.71, 0.88]);
                self.sky.color = [
                    srgb_to_linear(rgb[0]),
                    srgb_to_linear(rgb[1]),
                    srgb_to_linear(rgb[2]),
                ];
            }
            SceneCmd::Post { preset, amount } => {
                let p = PostPreset::from_str_tag(preset);
                let amt = *amount as f32;
                self.post.preset = p;
                self.post.amount = amt;
                match p {
                    PostPreset::Bloom | PostPreset::Cinematic => {
                        self.post.bloom_amount = if amt > 0.0 {
                            (amt * 0.16).min(1.35)
                        } else {
                            0.52
                        };
                    }
                    PostPreset::None => {
                        self.post.bloom_amount = 0.24;
                    }
                    _ => {}
                }
            }
            SceneCmd::Hud { on } => self.hud_on = *on,
            SceneCmd::Despawn { id } => {
                if let Some(slot) = self.find_node(id) {
                    self.node_alive[slot] = false;
                    self.node_visible[slot] = false;
                    self.node_geom_kind[slot] = NodeGeomKind::None;
                    self.node_geom_key[slot].clear();
                    self.node_map.remove(id);
                    self.node_free.push(slot);
                }
                self.buffers.remove(id);
                self.lights.remove(id);
                self.materials.remove(id);
                self.revision += 1;
            }
        }
    }

    /// Extract active directional sun and hemisphere lighting matching `shokado_scene.lina`.
    pub fn lighting_summary(&self) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        if self.use_default_lights {
            return (
                normalize3([0.46, 0.78, 0.30]),
                [2.2, 2.0, 1.75],
                [0.88, 0.94, 1.0],
                [0.22, 0.18, 0.13],
            );
        }
        let mut sun_dir = normalize3([0.46, 0.78, 0.30]);
        let mut sun_col = [0.0f32; 3];
        let mut hemi_sky = [0.15f32, 0.17, 0.22];
        let mut hemi_ground = [0.06f32, 0.05, 0.04];
        let mut has_primary_sun = false;
        // Sort by light id for deterministic selection across HashMap iteration order.
        let mut keys: Vec<&String> = self.lights.keys().collect();
        keys.sort();
        for k in keys {
            let l = &self.lights[k];
            match l.kind {
                LightKind::Sun => {
                    if !has_primary_sun || l.intensity > 1.0 {
                        sun_dir = normalize3(l.pos);
                        sun_col = [
                            l.color[0] * l.intensity,
                            l.color[1] * l.intensity,
                            l.color[2] * l.intensity,
                        ];
                        has_primary_sun = true;
                    }
                }
                LightKind::Hemi => {
                    hemi_sky = [
                        l.color[0] * l.intensity,
                        l.color[1] * l.intensity,
                        l.color[2] * l.intensity,
                    ];
                    hemi_ground = [
                        l.ground[0] * l.intensity * 0.6,
                        l.ground[1] * l.intensity * 0.6,
                        l.ground[2] * l.intensity * 0.6,
                    ];
                }
                LightKind::Ambient => {
                    for c in 0..3 {
                        hemi_sky[c] += l.color[c] * l.intensity;
                        hemi_ground[c] += l.color[c] * l.intensity;
                    }
                }
                LightKind::Point => {}
            }
        }
        (sun_dir, sun_col, hemi_sky, hemi_ground)
    }

    /// Compute texel-snapped `2048x2048` directional sun shadow frustum centered near camera focus.
    pub fn compute_shadow_frustum(&self, shadow_res: u32) -> ShadowFrustum {
        let (sun_dir, _, _, _) = self.lighting_summary();
        let (_, _, fwd) = self.camera.basis();
        let half = 28.0f32;
        let res = shadow_res.max(256);
        let texel_world = (half * 2.0) / (res as f32);
        let sx = ((self.camera.x + fwd[0] * 10.0) / texel_world).floor() * texel_world;
        let sy = ((self.camera.y + fwd[1] * 6.0) / texel_world).floor() * texel_world;
        let sz = ((self.camera.z + fwd[2] * 10.0) / texel_world).floor() * texel_world;
        let eye = [
            sx + sun_dir[0] * 58.0,
            sy + sun_dir[1] * 58.0,
            sz + sun_dir[2] * 58.0,
        ];
        let up = if sun_dir[1].abs() > 0.98 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let light_view = mat4_look_at(eye, [sx, sy, sz], up);
        let light_proj = mat4_ortho_wgpu(-half, half, -half, half, 1.0, 150.0);
        ShadowFrustum {
            light_vp: mat4_mul(light_proj, light_view),
            texel_world,
            resolution: res,
        }
    }

    /// Frustum-cull non-GLB visible nodes and group survivors into instanced
    /// batches by `(geom_key, mat_id)`. Returns `(batches, visible_instances, culled_count)`.
    pub fn plan_batches(
        &self,
        aspect: f32,
        skip_glb_ids: &std::collections::HashSet<String>,
    ) -> (Vec<InstancedBatch>, u32, u32) {
        let frustum = Frustum6::from_camera(self.camera, aspect);
        let mut batches: Vec<InstancedBatch> = Vec::new();
        let mut batch_idx: HashMap<String, usize> = HashMap::new();
        let mut instances = 0u32;
        let mut culled = 0u32;

        for i in 0..self.node_alive.len() {
            if !self.node_alive[i]
                || !self.node_visible[i]
                || self.node_geom_key[i].is_empty()
                || self.node_geom_kind[i] == NodeGeomKind::None
                || self.node_geom_kind[i] == NodeGeomKind::Glb
                || skip_glb_ids.contains(&self.node_ids[i])
            {
                continue;
            }
            let rad = self.node_radius[i] * self.node_scale[i].abs();
            // Keep huge ground planes from being falsely sphere-culled when camera sits near them.
            if rad < 20.0 && !frustum.intersects_sphere(self.node_pos[i], rad) {
                culled += 1;
                continue;
            }
            let model = self.node_motor[i].to_mat4_cols(self.node_scale[i]);
            let key = format!("{}|{}", self.node_geom_key[i], self.node_mat_id[i]);
            if let Some(&bi) = batch_idx.get(&key) {
                batches[bi].model_mats.push(model);
            } else {
                let bi = batches.len();
                batch_idx.insert(key, bi);
                batches.push(InstancedBatch {
                    geom_key: self.node_geom_key[i].clone(),
                    geom_kind: self.node_geom_kind[i],
                    geom_dims: self.node_geom_dims[i].clone(),
                    mat_id: self.node_mat_id[i].clone(),
                    model_mats: vec![model],
                });
            }
            instances += 1;
        }
        (batches, instances, culled)
    }
}

pub fn canonical_geom_key(geom: &str, dims: &[f32], fallback_id: &str) -> String {
    if geom == "buffer" {
        return format!("buf:{fallback_id}");
    }
    if geom == "glb" {
        return format!("glb:{fallback_id}");
    }
    let parts: Vec<String> = dims
        .iter()
        .map(|&v| format!("{}", (v * 1000.0).round() as i64))
        .collect();
    format!("{geom}:{}", parts.join(","))
}

fn primitive_radius(kind: NodeGeomKind, dims: &[f32]) -> f32 {
    let d0 = dims.first().copied().unwrap_or(1.0).abs();
    let d1 = dims.get(1).copied().unwrap_or(d0).abs();
    let d2 = dims.get(2).copied().unwrap_or(d0).abs();
    match kind {
        NodeGeomKind::Box => {
            let (hx, hy, hz) = (d0 * 0.5, d1 * 0.5, d2 * 0.5);
            (hx * hx + hy * hy + hz * hz).sqrt()
        }
        NodeGeomKind::Sphere => d0,
        NodeGeomKind::Plane => ((d0 * 0.5).powi(2) + (d1 * 0.5).powi(2)).sqrt(),
        NodeGeomKind::Capsule => (d0 * d0 + (d1 * 0.5 + d0).powi(2)).sqrt(),
        NodeGeomKind::Cylinder => (d0 * d0 + (d1 * 0.5).powi(2)).sqrt(),
        _ => 0.5,
    }
}

/// Compute area-weighted smooth vertex normals from positions and triangle indices.
pub fn compute_smooth_normals(pos: &[[f32; 3]], idx: &[u32]) -> Vec<[f32; 3]> {
    let mut acc = vec![[0.0f32; 3]; pos.len()];
    for tri in idx.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= pos.len() || b >= pos.len() || c >= pos.len() {
            continue;
        }
        let u = [
            pos[b][0] - pos[a][0],
            pos[b][1] - pos[a][1],
            pos[b][2] - pos[a][2],
        ];
        let v = [
            pos[c][0] - pos[a][0],
            pos[c][1] - pos[a][1],
            pos[c][2] - pos[a][2],
        ];
        let n = cross3(u, v);
        for &vi in &[a, b, c] {
            acc[vi][0] += n[0];
            acc[vi][1] += n[1];
            acc[vi][2] += n[2];
        }
    }
    acc.into_iter().map(normalize3).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify scene3d.native.cmd-waist]
    #[test]
    fn scenecmd_twelve_variants_round_trip_and_batch_collapse() {
        let cmds = vec![
            SceneCmd::Reset,
            SceneCmd::Sky {
                color: "#233c66".into(),
            },
            SceneCmd::Fog {
                color: "#967d8a".into(),
                near: 20.0,
                far: 120.0,
            },
            SceneCmd::Light {
                id: "sun".into(),
                light: "sun".into(),
                color: "#ffdba2".into(),
                ground: "#352832".into(),
                intensity: 2.8,
                x: 24.0,
                y: 36.0,
                z: 18.0,
            },
            SceneCmd::Material {
                id: "wet-asphalt".into(),
                color: "#1e222b".into(),
                rough: 0.58,
                metal: 0.06,
                emissive: "#000000".into(),
                vertex_colors: false,
                opacity: 1.0,
                wire: false,
            },
            SceneCmd::Mesh {
                id: "box-a".into(),
                geom: "box".into(),
                dims: vec![1.0, 1.0, 1.0],
                mat: "wet-asphalt".into(),
            },
            SceneCmd::Mesh {
                id: "box-b".into(),
                geom: "box".into(),
                dims: vec![1.0, 1.0, 1.0],
                mat: "wet-asphalt".into(),
            },
            SceneCmd::Buffer {
                id: "tri".into(),
                pos: vec![0.0, 0.0, -5.0, 1.0, 0.0, -5.0, 0.0, 1.0, -5.0],
                norm: vec![],
                col: vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                idx: vec![0, 1, 2],
                mat: "wet-asphalt".into(),
            },
            SceneCmd::Xf {
                id: "box-a".into(),
                x: -1.0,
                y: 0.5,
                z: -6.0,
                yaw: 0.25,
                pitch: 0.0,
                roll: 0.0,
                s: 1.0,
            },
            SceneCmd::Xf {
                id: "box-b".into(),
                x: 1.0,
                y: 0.5,
                z: -6.0,
                yaw: -0.25,
                pitch: 0.0,
                roll: 0.0,
                s: 1.0,
            },
            SceneCmd::Camera {
                x: 0.0,
                y: 1.6,
                z: 2.0,
                yaw: 0.0,
                pitch: -0.1,
                fov: 60.0,
            },
            SceneCmd::Post {
                preset: "bloom".into(),
                amount: 2.5,
            },
            SceneCmd::Hud { on: true },
            SceneCmd::Despawn { id: "tri".into() },
        ];

        let encoded = encode_scene_frame(&cmds).expect("encode SC3D frame");
        let decoded = decode_scene_frame(&encoded).expect("decode SC3D frame");
        assert_eq!(decoded, cmds);

        let mut graph = SceneGraph::new();
        graph.apply_cmds(&decoded).expect("apply all 12 variants");
        assert_eq!(graph.alive_node_count(), 2);
        assert!(graph.materials["wet-asphalt"].wetness > 0.8);
        assert_eq!(graph.post.preset, PostPreset::Bloom);

        let (batches, instances, culled) =
            graph.plan_batches(16.0 / 9.0, &std::collections::HashSet::new());
        assert_eq!(
            batches.len(),
            1,
            "identical boxes must collapse into 1 batch"
        );
        assert_eq!(instances, 2);
        assert_eq!(culled, 0);
    }

    // r[verify scene3d.native.cmd-waist]
    #[test]
    fn malformed_frames_and_non_finite_commands_return_typed_errors() {
        assert!(matches!(
            decode_scene_frame(&[]),
            Err(SceneError::MalformedFrame { .. })
        ));
        assert!(matches!(
            decode_scene_frame(b"NOPE12345678"),
            Err(SceneError::MalformedFrame { .. })
        ));
        // Truncated SC3D envelope
        let mut bad_hdr = Vec::from(SCENE_FRAME_MAGIC);
        bad_hdr.extend_from_slice(&SCENE_FRAME_VERSION.to_le_bytes());
        bad_hdr.extend_from_slice(&0u16.to_le_bytes());
        bad_hdr.extend_from_slice(&999u32.to_le_bytes());
        assert!(matches!(
            decode_scene_frame(&bad_hdr),
            Err(SceneError::MalformedFrame { .. })
        ));
        // Non-finite Xf coordinate
        let bad_xf = SceneCmd::Xf {
            id: "car".into(),
            x: f64::NAN,
            y: 0.0,
            z: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            s: 1.0,
        };
        assert!(matches!(
            validate_scene_cmd(0, &bad_xf),
            Err(SceneError::InvalidCommand { .. })
        ));
        // Out-of-bounds buffer index
        let bad_buf = SceneCmd::Buffer {
            id: "mesh".into(),
            pos: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            norm: vec![],
            col: vec![],
            idx: vec![0, 1, 9],
            mat: "".into(),
        };
        assert!(matches!(
            validate_scene_cmd(0, &bad_buf),
            Err(SceneError::InvalidCommand { .. })
        ));
    }

    // r[verify scene3d.native.glb-wheels]
    #[test]
    fn wheel_kinematics_match_scene3d_graph_kit_and_reject_invalid_inputs() {
        let s1 = step_wheel_spin(0.0, 7.0, 0.35, 0.5).expect("valid wheel spin");
        assert!((s1 - 10.0).abs() < 1e-5);
        assert!(matches!(
            step_wheel_spin(0.0, 7.0, 0.0, 0.5),
            Err(SceneError::InvalidKinematics { .. })
        ));
        assert!(matches!(
            step_wheel_spin(0.0, 7.0, 0.35, -0.01),
            Err(SceneError::InvalidKinematics { .. })
        ));
        assert_eq!(clamp_steer_yaw(0.8, 0.5, true).unwrap(), 0.5);
        assert_eq!(clamp_steer_yaw(0.8, 0.5, false).unwrap(), 0.0);
        assert!(is_wheel_node_name("Wheel_FL"));
        assert!(is_front_wheel_name("Wheel_FR"));
        assert!(is_wheel_node_name("Wheel_RR"));
        assert!(!is_front_wheel_name("Wheel_RR"));
    }
}
