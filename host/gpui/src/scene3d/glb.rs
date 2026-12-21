//! Native glTF 2.0 binary (`.glb`) PBR loader, articulated wheel kinematics,
//! and monotonic generation-guarded hot-swap disposal tracker.
//!
//! Zero external glTF crate dependencies; matches `host/web/memex/shokado_scene.lina`
//! on chunk validation, PBR + `KHR_materials_clearcoat` + `KHR_materials_emissive_strength`
//! extraction, `Wheel_FL/FR/RL/RR` / `wheel_*` node detection, and root-motion wheel spin.

use crate::scene3d::cmd::{
    compute_smooth_normals, is_front_wheel_name, is_wheel_node_name, mat4_identity, mat4_mul,
    normalize3, step_wheel_spin, Motor3,
};
use crate::scene3d::SceneError;
use serde_json::Value;
use std::collections::HashMap;
use std::f32::consts::PI;

pub const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
pub const GLB_VERSION: u32 = 2;
pub const GLB_CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
pub const GLB_CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"
pub const MAX_GLB_BYTES: usize = 64 * 1024 * 1024;

/// PBR material extracted from a glTF 2.0 material definition.
#[derive(Clone, Debug, PartialEq)]
pub struct GlbMaterial {
    pub name: String,
    pub base_color: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
    pub emissive: [f32; 3],
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub wetness: f32,
    pub vertex_colors: bool,
}

impl Default for GlbMaterial {
    fn default() -> Self {
        Self {
            name: String::new(),
            base_color: [0.72, 0.74, 0.78, 1.0],
            roughness: 0.45,
            metallic: 0.1,
            emissive: [0.0, 0.0, 0.0],
            clearcoat: 0.0,
            clearcoat_roughness: 0.06,
            wetness: 0.0,
            vertex_colors: false,
        }
    }
}

/// Transform metadata for an articulated wheel sub-node (`Wheel_FL/FR/RL/RR`).
#[derive(Clone, Debug, PartialEq)]
pub struct GlbWheelInfo {
    pub name: String,
    pub is_front: bool,
    pub parent_mat: [[f32; 4]; 4],
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub sub_mat: [[f32; 4]; 4],
}

/// One decoded triangle primitive inside a `.glb` asset.
#[derive(Clone, Debug, PartialEq)]
pub struct GlbPart {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub texcoords: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub radius: f32,
    pub wheel_radius: f32,
    pub material: GlbMaterial,
    pub world_mat: [[f32; 4]; 4],
    pub wheel: Option<GlbWheelInfo>,
}

impl GlbPart {
    /// Compute this part's world transform given the vehicle root matrix and
    /// current wheel `spin_rad` (`-X` axle) + `steer_rad` (`+Y` front wheels).
    // r[impl scene3d.native.glb-wheels]
    pub fn compute_world_mat(
        &self,
        root_mat: [[f32; 4]; 4],
        spin_rad: f32,
        steer_rad: f32,
    ) -> [[f32; 4]; 4] {
        if let Some(ref wi) = self.wheel {
            let syaw = if wi.is_front { steer_rad } else { 0.0 };
            let rot_motor = Motor3::from_trs_yxz(
                wi.translation[0],
                wi.translation[1],
                wi.translation[2],
                syaw,
                -spin_rad,
                0.0,
            );
            let wheel_rot = rot_motor.to_mat4_cols(1.0);
            let wheel_loc = quat_trs_mat4([0.0, 0.0, 0.0], wi.rotation, wi.scale);
            let sub = mat4_mul(mat4_mul(wheel_rot, wheel_loc), wi.sub_mat);
            let par = mat4_mul(wi.parent_mat, sub);
            mat4_mul(root_mat, par)
        } else {
            mat4_mul(root_mat, self.world_mat)
        }
    }
}

/// Full decoded glTF 2.0 binary scene ready for GPU upload.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedGlb {
    pub parts: Vec<GlbPart>,
    pub wheel_part_count: usize,
    pub radius: f32,
}

/// Outcome of a generation-guarded GLB hot-swap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlbSwapOutcome {
    pub id: String,
    pub generation: u64,
    pub part_count: usize,
    pub wheel_part_count: usize,
    pub disposed_buffers: usize,
}

/// Monotonic generation guard & GPU disposal tracker for hot-swapped GLB slots.
///
/// Rejects stale/duplicate generations with [`SceneError::StaleGlbGeneration`]
/// and preserves vehicle wheel kinematics across swaps.
#[derive(Clone, Debug, Default)]
pub struct GlbGenerationGuard {
    generations: HashMap<String, u64>,
    live_part_counts: HashMap<String, usize>,
    pub total_swaps: u64,
    pub total_disposed_buffers: u64,
    pub stale_rejections: u64,
}

impl GlbGenerationGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current_generation(&self, id: &str) -> u64 {
        self.generations.get(id).copied().unwrap_or(0)
    }

    /// Validate a candidate swap generation, returning `(next_gen, disposed_buffers)`
    /// or `Err(SceneError::StaleGlbGeneration)` if `requested > 0 && requested <= current`.
    // r[impl scene3d.native.glb-wheels]
    pub fn accept_swap(
        &mut self,
        id: &str,
        requested_gen: u64,
        new_part_count: usize,
    ) -> Result<(u64, usize), SceneError> {
        if id.trim().is_empty() {
            return Err(SceneError::GlbParse {
                reason: "GLB target node id must be non-empty".into(),
            });
        }
        let prev = self.current_generation(id);
        let next = if requested_gen == 0 {
            prev + 1
        } else if requested_gen <= prev {
            self.stale_rejections += 1;
            return Err(SceneError::StaleGlbGeneration {
                id: id.to_owned(),
                requested: requested_gen,
                current: prev,
            });
        } else {
            requested_gen
        };
        let prev_parts = self
            .live_part_counts
            .insert(id.to_owned(), new_part_count)
            .unwrap_or(0);
        // Each GLB part owns vertex + index buffers (2 GPU buffers per part).
        let disposed = prev_parts * 2;
        self.generations.insert(id.to_owned(), next);
        self.total_swaps += 1;
        self.total_disposed_buffers += disposed as u64;
        Ok((next, disposed))
    }

    pub fn remove_slot(&mut self, id: &str) -> usize {
        self.generations.remove(id);
        let prev = self.live_part_counts.remove(id).unwrap_or(0);
        let disposed = prev * 2;
        self.total_disposed_buffers += disposed as u64;
        disposed
    }

    pub fn reset(&mut self) {
        let mut disposed = 0usize;
        for (_, parts) in self.live_part_counts.drain() {
            disposed += parts * 2;
        }
        self.generations.clear();
        self.total_disposed_buffers += disposed as u64;
    }
}

/// Runtime wheel-spin & steering tracker for an active GLB vehicle node.
#[derive(Clone, Debug, Default)]
pub struct GlbVehicleKinematics {
    pub spin_rad: f32,
    pub steer_rad: f32,
    pub has_prev: bool,
    pub prev_x: f32,
    pub prev_z: f32,
    pub prev_yaw: f32,
}

impl GlbVehicleKinematics {
    /// Update `spin_rad` and `steer_rad` from root vehicle displacement.
    // r[impl scene3d.native.glb-wheels]
    pub fn update_from_root_pose(
        &mut self,
        x: f32,
        z: f32,
        yaw: f32,
        wheel_radius: f32,
    ) -> Result<(), SceneError> {
        if !x.is_finite() || !z.is_finite() || !yaw.is_finite() {
            return Err(SceneError::InvalidKinematics {
                reason: "vehicle root pose contains non-finite coordinate".into(),
            });
        }
        if self.has_prev {
            let dx = x - self.prev_x;
            let dz = z - self.prev_z;
            let step_dist = dx.hypot(dz);
            if step_dist > 1e-5 {
                let hfx = -yaw.sin();
                let hfz = -yaw.cos();
                let signed_dist = dx * hfx + dz * hfz;
                let r = wheel_radius.max(0.12);
                self.spin_rad = step_wheel_spin(self.spin_rad, signed_dist, r, 1.0)?;
                let mut dyaw = yaw - self.prev_yaw;
                while dyaw > PI {
                    dyaw -= 2.0 * PI;
                }
                while dyaw < -PI {
                    dyaw += 2.0 * PI;
                }
                let target_steer = (dyaw * 6.0).clamp(-0.52, 0.52);
                self.steer_rad += (target_steer - self.steer_rad) * 0.35;
            } else {
                self.steer_rad *= 0.88;
            }
        }
        self.prev_x = x;
        self.prev_z = z;
        self.prev_yaw = yaw;
        self.has_prev = true;
        Ok(())
    }
}

/// Strictly decode a binary glTF 2.0 (`.glb`) payload into meshes, PBR materials,
/// and articulated wheel sub-node hierarchy.
// r[impl scene3d.native.glb-wheels]
pub fn decode_glb_bytes(bytes: &[u8]) -> Result<DecodedGlb, SceneError> {
    if bytes.len() < 12 {
        return Err(SceneError::GlbParse {
            reason: format!("GLB buffer shorter than 12-byte header ({} B)", bytes.len()),
        });
    }
    if bytes.len() > MAX_GLB_BYTES {
        return Err(SceneError::GlbParse {
            reason: format!(
                "GLB payload {} B exceeds {} B limit",
                bytes.len(),
                MAX_GLB_BYTES
            ),
        });
    }
    let magic = read_u32_le(bytes, 0)?;
    let version = read_u32_le(bytes, 4)?;
    let total_len = read_u32_le(bytes, 8)? as usize;
    if magic != GLB_MAGIC {
        return Err(SceneError::GlbParse {
            reason: format!("invalid GLB magic 0x{magic:08x}"),
        });
    }
    if version != GLB_VERSION {
        return Err(SceneError::GlbParse {
            reason: format!("unsupported GLB version {version}"),
        });
    }
    if total_len < 12 || total_len > bytes.len() {
        return Err(SceneError::GlbParse {
            reason: format!(
                "truncated GLB payload: header declares {total_len} B, got {} B",
                bytes.len()
            ),
        });
    }

    let mut off = 12usize;
    let mut json_root: Option<Value> = None;
    let mut bin_slice: Option<&[u8]> = None;
    let mut chunk_idx = 0usize;
    while off + 8 <= total_len {
        let clen = read_u32_le(bytes, off)? as usize;
        let ctype = read_u32_le(bytes, off + 4)?;
        let data_start = off + 8;
        let data_end = data_start
            .checked_add(clen)
            .ok_or_else(|| SceneError::GlbParse {
                reason: "GLB chunk length overflow".into(),
            })?;
        if data_end > total_len {
            return Err(SceneError::GlbParse {
                reason: format!("GLB chunk {chunk_idx} exceeds payload bounds"),
            });
        }
        if chunk_idx == 0 && ctype != GLB_CHUNK_JSON {
            return Err(SceneError::GlbParse {
                reason: "first GLB chunk must be JSON".into(),
            });
        }
        match ctype {
            GLB_CHUNK_JSON => {
                let text = std::str::from_utf8(&bytes[data_start..data_end]).map_err(|e| {
                    SceneError::GlbParse {
                        reason: format!("invalid UTF-8 in GLB JSON chunk: {e}"),
                    }
                })?;
                let parsed: Value =
                    serde_json::from_str(text).map_err(|e| SceneError::GlbParse {
                        reason: format!("invalid JSON in GLB chunk: {e}"),
                    })?;
                json_root = Some(parsed);
            }
            GLB_CHUNK_BIN => {
                bin_slice = Some(&bytes[data_start..data_end]);
            }
            _ => {}
        }
        off = data_end;
        chunk_idx += 1;
    }

    let gltf = json_root.ok_or_else(|| SceneError::GlbParse {
        reason: "GLB missing JSON chunk".into(),
    })?;
    let bin = bin_slice.unwrap_or(&[]);

    let mut parts = Vec::new();
    let root_mat = mat4_identity();
    let mut scene_nodes: Vec<usize> = Vec::new();
    if let Some(scenes) = gltf.get("scenes").and_then(Value::as_array) {
        if !scenes.is_empty() {
            let sidx = gltf.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
            let sc = scenes.get(sidx).unwrap_or(&scenes[0]);
            if let Some(arr) = sc.get("nodes").and_then(Value::as_array) {
                for v in arr {
                    if let Some(n) = v.as_u64() {
                        scene_nodes.push(n as usize);
                    }
                }
            }
        }
    }
    if scene_nodes.is_empty() {
        if let Some(nodes) = gltf.get("nodes").and_then(Value::as_array) {
            for ni in 0..nodes.len() {
                scene_nodes.push(ni);
            }
        }
    }

    let mut visited = vec![
        false;
        gltf.get("nodes")
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    ];
    for ni in scene_nodes {
        walk_node(&gltf, bin, ni, root_mat, None, &mut visited, &mut parts)?;
    }

    let wheel_part_count = parts.iter().filter(|p| p.wheel.is_some()).count();
    let radius = parts.iter().map(|p| p.radius).fold(1.0f32, f32::max);

    Ok(DecodedGlb {
        parts,
        wheel_part_count,
        radius,
    })
}

fn read_u32_le(bytes: &[u8], off: usize) -> Result<u32, SceneError> {
    let slice = bytes
        .get(off..off + 4)
        .ok_or_else(|| SceneError::GlbParse {
            reason: format!("unexpected EOF reading u32 at offset {off}"),
        })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_f32_le(bytes: &[u8], off: usize) -> Result<f32, SceneError> {
    let slice = bytes
        .get(off..off + 4)
        .ok_or_else(|| SceneError::GlbParse {
            reason: format!("unexpected EOF reading f32 at offset {off}"),
        })?;
    let v = f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
    if !v.is_finite() {
        return Err(SceneError::GlbParse {
            reason: format!("non-finite float in GLB BIN chunk at offset {off}"),
        });
    }
    Ok(v)
}

fn read_component(
    bin: &[u8],
    off: usize,
    comp_type: u64,
    normalized: bool,
) -> Result<f32, SceneError> {
    match comp_type {
        5126 => read_f32_le(bin, off),
        5121 => {
            let b = *bin.get(off).ok_or_else(|| SceneError::GlbParse {
                reason: format!("OOB u8 at {off}"),
            })?;
            Ok(if normalized {
                b as f32 / 255.0
            } else {
                b as f32
            })
        }
        5120 => {
            let b = *bin.get(off).ok_or_else(|| SceneError::GlbParse {
                reason: format!("OOB i8 at {off}"),
            })? as i8;
            Ok(if normalized {
                (b as f32 / 127.0).max(-1.0)
            } else {
                b as f32
            })
        }
        5123 => {
            let s = bin.get(off..off + 2).ok_or_else(|| SceneError::GlbParse {
                reason: format!("OOB u16 at {off}"),
            })?;
            let v = u16::from_le_bytes([s[0], s[1]]);
            Ok(if normalized {
                v as f32 / 65535.0
            } else {
                v as f32
            })
        }
        5122 => {
            let s = bin.get(off..off + 2).ok_or_else(|| SceneError::GlbParse {
                reason: format!("OOB i16 at {off}"),
            })?;
            let v = i16::from_le_bytes([s[0], s[1]]);
            Ok(if normalized {
                (v as f32 / 32767.0).max(-1.0)
            } else {
                v as f32
            })
        }
        5125 => Ok(read_u32_le(bin, off)? as f32),
        other => Err(SceneError::GlbParse {
            reason: format!("unsupported glTF componentType {other}"),
        }),
    }
}

fn comp_byte_size(comp_type: u64) -> Result<usize, SceneError> {
    match comp_type {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5125 | 5126 => Ok(4),
        other => Err(SceneError::GlbParse {
            reason: format!("unsupported glTF componentType {other}"),
        }),
    }
}

fn accessor_num_comps(ty: &str) -> Result<usize, SceneError> {
    match ty {
        "SCALAR" => Ok(1),
        "VEC2" => Ok(2),
        "VEC3" => Ok(3),
        "VEC4" => Ok(4),
        "MAT4" => Ok(16),
        other => Err(SceneError::GlbParse {
            reason: format!("unsupported glTF accessor type '{other}'"),
        }),
    }
}

fn read_accessor_f32(
    gltf: &Value,
    bin: &[u8],
    acc_idx: usize,
    want_comps: usize,
) -> Result<Vec<f32>, SceneError> {
    let acc = gltf
        .get("accessors")
        .and_then(Value::as_array)
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| SceneError::GlbParse {
            reason: format!("accessor {acc_idx} out of bounds"),
        })?;
    let bv_idx = acc
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(|| SceneError::GlbParse {
            reason: format!("accessor {acc_idx} missing bufferView"),
        })? as usize;
    let bv = gltf
        .get("bufferViews")
        .and_then(Value::as_array)
        .and_then(|b| b.get(bv_idx))
        .ok_or_else(|| SceneError::GlbParse {
            reason: format!("bufferView {bv_idx} out of bounds"),
        })?;

    let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    let src_comps = accessor_num_comps(acc.get("type").and_then(Value::as_str).unwrap_or("VEC3"))?;
    let comp_type = acc
        .get("componentType")
        .and_then(Value::as_u64)
        .unwrap_or(5126);
    let comp_size = comp_byte_size(comp_type)?;
    let default_stride = src_comps * comp_size;
    let stride = bv
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize)
        .unwrap_or(default_stride);
    if stride < default_stride {
        return Err(SceneError::GlbParse {
            reason: format!(
                "bufferView {bv_idx} byteStride {stride} < element size {default_stride}"
            ),
        });
    }
    let bv_off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let acc_off = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let base_off = bv_off
        .checked_add(acc_off)
        .ok_or_else(|| SceneError::GlbParse {
            reason: "accessor byteOffset overflow".into(),
        })?;
    let normalized = acc
        .get("normalized")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if count > 0 {
        let last_end = base_off
            .checked_add((count - 1) * stride + default_stride)
            .ok_or_else(|| SceneError::GlbParse {
                reason: "accessor span overflow".into(),
            })?;
        if last_end > bin.len() {
            return Err(SceneError::GlbParse {
                reason: format!(
                    "accessor {acc_idx} reads up to {last_end} B, BIN chunk has {} B",
                    bin.len()
                ),
            });
        }
    }

    let mut out = Vec::with_capacity(count * want_comps);
    for i in 0..count {
        let row_off = base_off + i * stride;
        for c in 0..want_comps {
            if c < src_comps {
                out.push(read_component(
                    bin,
                    row_off + c * comp_size,
                    comp_type,
                    normalized,
                )?);
            } else {
                out.push(if c == 3 { 1.0 } else { 0.0 });
            }
        }
    }
    Ok(out)
}

fn read_indices_u32(
    gltf: &Value,
    bin: &[u8],
    acc_idx: usize,
    vertex_count: usize,
) -> Result<Vec<u32>, SceneError> {
    let acc = gltf
        .get("accessors")
        .and_then(Value::as_array)
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| SceneError::GlbParse {
            reason: format!("index accessor {acc_idx} out of bounds"),
        })?;
    let bv_idx = acc
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(|| SceneError::GlbParse {
            reason: format!("index accessor {acc_idx} missing bufferView"),
        })? as usize;
    let bv = gltf
        .get("bufferViews")
        .and_then(Value::as_array)
        .and_then(|b| b.get(bv_idx))
        .ok_or_else(|| SceneError::GlbParse {
            reason: format!("index bufferView {bv_idx} out of bounds"),
        })?;
    let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    let comp_type = acc
        .get("componentType")
        .and_then(Value::as_u64)
        .unwrap_or(5123);
    let comp_size = comp_byte_size(comp_type)?;
    let stride = bv
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize)
        .unwrap_or(comp_size);
    let base_off = (bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize)
        .checked_add(acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize)
        .ok_or_else(|| SceneError::GlbParse {
            reason: "index offset overflow".into(),
        })?;

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = base_off + i * stride;
        let idx = match comp_type {
            5121 => *bin.get(off).ok_or_else(|| SceneError::GlbParse {
                reason: format!("OOB u8 index at {off}"),
            })? as u32,
            5123 => {
                let s = bin.get(off..off + 2).ok_or_else(|| SceneError::GlbParse {
                    reason: format!("OOB u16 index at {off}"),
                })?;
                u16::from_le_bytes([s[0], s[1]]) as u32
            }
            5125 => read_u32_le(bin, off)?,
            other => {
                return Err(SceneError::GlbParse {
                    reason: format!("invalid index componentType {other}"),
                });
            }
        };
        if (idx as usize) >= vertex_count {
            return Err(SceneError::GlbParse {
                reason: format!("index {idx} out of bounds for {vertex_count} vertices"),
            });
        }
        out.push(idx);
    }
    Ok(out)
}

fn extract_material(gltf: &Value, mat_idx: Option<usize>) -> GlbMaterial {
    let Some(idx) = mat_idx else {
        return GlbMaterial::default();
    };
    let Some(gm) = gltf
        .get("materials")
        .and_then(Value::as_array)
        .and_then(|arr| arr.get(idx))
    else {
        return GlbMaterial::default();
    };
    let name = gm
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let pbr = gm.get("pbrMetallicRoughness");
    let bcf = pbr
        .and_then(|p| p.get("baseColorFactor"))
        .and_then(Value::as_array);
    let base_color = [
        bcf.and_then(|a| a.first())
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32,
        bcf.and_then(|a| a.get(1))
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32,
        bcf.and_then(|a| a.get(2))
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32,
        bcf.and_then(|a| a.get(3))
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32,
    ];
    let roughness = pbr
        .and_then(|p| p.get("roughnessFactor"))
        .and_then(Value::as_f64)
        .unwrap_or(0.5) as f32;
    let metallic = pbr
        .and_then(|p| p.get("metallicFactor"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as f32;

    let ef = gm.get("emissiveFactor").and_then(Value::as_array);
    let e0 = ef
        .and_then(|a| a.first())
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as f32;
    let e1 = ef
        .and_then(|a| a.get(1))
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as f32;
    let e2 = ef
        .and_then(|a| a.get(2))
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as f32;

    let ext = gm.get("extensions");
    let cc_ext = ext.and_then(|e| e.get("KHR_materials_clearcoat"));
    let em_ext = ext.and_then(|e| e.get("KHR_materials_emissive_strength"));
    let mut em_gain = em_ext
        .and_then(|e| e.get("emissiveStrength"))
        .and_then(Value::as_f64)
        .unwrap_or(1.0) as f32;
    if e0 + e1 + e2 > 0.01 && em_gain <= 1.0 {
        em_gain = 2.0;
    }

    let lname = name.to_ascii_lowercase();
    let mut clearcoat = cc_ext
        .and_then(|c| c.get("clearcoatFactor"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as f32;
    let mut clearcoat_roughness = cc_ext
        .and_then(|c| c.get("clearcoatRoughnessFactor"))
        .and_then(Value::as_f64)
        .unwrap_or(0.06) as f32;
    if clearcoat <= 0.001
        && (lname.contains("paint")
            || lname.contains("clearcoat")
            || lname.contains("spoiler")
            || lname.contains("helmet"))
    {
        clearcoat = 0.92;
        clearcoat_roughness = 0.05;
    }
    let wetness = if lname.contains("asphalt") || lname.contains("wet") || lname.contains("puddle")
    {
        0.88
    } else {
        0.0
    };

    GlbMaterial {
        name,
        base_color,
        roughness: roughness.clamp(0.04, 1.0),
        metallic: metallic.clamp(0.0, 1.0),
        emissive: [e0 * em_gain, e1 * em_gain, e2 * em_gain],
        clearcoat: clearcoat.clamp(0.0, 1.0),
        clearcoat_roughness: clearcoat_roughness.clamp(0.03, 0.28),
        wetness,
        vertex_colors: false,
    }
}

fn quat_trs_mat4(t: [f32; 3], q: [f32; 4], s: [f32; 3]) -> [[f32; 4]; 4] {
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
    [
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
        [t[0], t[1], t[2], 1.0],
    ]
}

fn node_local_transform(node: &Value) -> ([[f32; 4]; 4], [f32; 3], [f32; 4], [f32; 3]) {
    let mut t = [0.0f32; 3];
    let mut q = [0.0f32, 0.0, 0.0, 1.0];
    let mut s = [1.0f32; 3];
    if let Some(mat_arr) = node.get("matrix").and_then(Value::as_array) {
        if mat_arr.len() == 16 {
            let mut m = mat4_identity();
            for col in 0..4 {
                for row in 0..4 {
                    m[col][row] = mat_arr[col * 4 + row].as_f64().unwrap_or(0.0) as f32;
                }
            }
            t = [m[3][0], m[3][1], m[3][2]];
            return (m, t, q, s);
        }
    }
    if let Some(arr) = node.get("translation").and_then(Value::as_array) {
        for i in 0..3 {
            t[i] = arr.get(i).and_then(Value::as_f64).unwrap_or(0.0) as f32;
        }
    }
    if let Some(arr) = node.get("rotation").and_then(Value::as_array) {
        for i in 0..4 {
            q[i] = arr
                .get(i)
                .and_then(Value::as_f64)
                .unwrap_or(if i == 3 { 1.0 } else { 0.0 }) as f32;
        }
    }
    if let Some(arr) = node.get("scale").and_then(Value::as_array) {
        for i in 0..3 {
            s[i] = arr.get(i).and_then(Value::as_f64).unwrap_or(1.0) as f32;
        }
    }
    (quat_trs_mat4(t, q, s), t, q, s)
}

fn walk_node(
    gltf: &Value,
    bin: &[u8],
    node_idx: usize,
    parent_mat: [[f32; 4]; 4],
    inherited_wheel: Option<GlbWheelInfo>,
    visited: &mut [bool],
    out_parts: &mut Vec<GlbPart>,
) -> Result<(), SceneError> {
    let nodes = match gltf.get("nodes").and_then(Value::as_array) {
        Some(n) => n,
        None => return Ok(()),
    };
    let Some(node) = nodes.get(node_idx) else {
        return Err(SceneError::GlbParse {
            reason: format!("node index {node_idx} out of bounds"),
        });
    };
    if visited.get(node_idx).copied().unwrap_or(false) {
        return Err(SceneError::GlbParse {
            reason: format!("cycle detected at glTF node {node_idx}"),
        });
    }
    visited[node_idx] = true;

    let nname = node
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("node_{node_idx}"));
    let (local_mat, t, q, s) = node_local_transform(node);
    let world_mat = mat4_mul(parent_mat, local_mat);

    let wheel_info = match inherited_wheel {
        None if is_wheel_node_name(&nname) => Some(GlbWheelInfo {
            name: nname.clone(),
            is_front: is_front_wheel_name(&nname),
            parent_mat,
            translation: t,
            rotation: q,
            scale: s,
            sub_mat: mat4_identity(),
        }),
        Some(mut wi) => {
            wi.sub_mat = mat4_mul(wi.sub_mat, local_mat);
            Some(wi)
        }
        None => None,
    };

    if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64).map(|m| m as usize) {
        let mesh = gltf
            .get("meshes")
            .and_then(Value::as_array)
            .and_then(|m| m.get(mesh_idx))
            .ok_or_else(|| SceneError::GlbParse {
                reason: format!("mesh index {mesh_idx} out of bounds"),
            })?;
        if let Some(prims) = mesh.get("primitives").and_then(Value::as_array) {
            for prim in prims {
                let Some(attrs) = prim.get("attributes") else {
                    continue;
                };
                let Some(pos_acc) = attrs.get("POSITION").and_then(Value::as_u64) else {
                    continue;
                };
                let raw_pos = read_accessor_f32(gltf, bin, pos_acc as usize, 3)?;
                let vcount = raw_pos.len() / 3;
                let mut positions = Vec::with_capacity(vcount);
                let mut max_r = 0.25f32;
                let mut max_yz = 0.28f32;
                for i in 0..vcount {
                    let p = [raw_pos[i * 3], raw_pos[i * 3 + 1], raw_pos[i * 3 + 2]];
                    let d = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                    if d > max_r {
                        max_r = d;
                    }
                    let ryz = p[1].hypot(p[2]);
                    if ryz > max_yz {
                        max_yz = ryz;
                    }
                    positions.push(p);
                }

                let indices = if let Some(idx_acc) = prim.get("indices").and_then(Value::as_u64) {
                    read_indices_u32(gltf, bin, idx_acc as usize, vcount)?
                } else {
                    (0..vcount as u32).collect()
                };

                let normals = if let Some(n_acc) = attrs.get("NORMAL").and_then(Value::as_u64) {
                    let raw_n = read_accessor_f32(gltf, bin, n_acc as usize, 3)?;
                    (0..vcount)
                        .map(|i| normalize3([raw_n[i * 3], raw_n[i * 3 + 1], raw_n[i * 3 + 2]]))
                        .collect()
                } else {
                    compute_smooth_normals(&positions, &indices)
                };

                let texcoords =
                    if let Some(uv_acc) = attrs.get("TEXCOORD_0").and_then(Value::as_u64) {
                        let raw_uv = read_accessor_f32(gltf, bin, uv_acc as usize, 2)?;
                        (0..vcount)
                            .map(|i| [raw_uv[i * 2], raw_uv[i * 2 + 1]])
                            .collect()
                    } else {
                        Vec::new()
                    };

                let colors = if let Some(c_acc) = attrs.get("COLOR_0").and_then(Value::as_u64) {
                    let raw_c = read_accessor_f32(gltf, bin, c_acc as usize, 3)?;
                    (0..vcount)
                        .map(|i| [raw_c[i * 3], raw_c[i * 3 + 1], raw_c[i * 3 + 2]])
                        .collect()
                } else {
                    Vec::new()
                };

                let mut material = extract_material(
                    gltf,
                    prim.get("material")
                        .and_then(Value::as_u64)
                        .map(|v| v as usize),
                );
                if !colors.is_empty() {
                    material.vertex_colors = true;
                }

                out_parts.push(GlbPart {
                    name: nname.clone(),
                    positions,
                    normals,
                    texcoords,
                    colors,
                    indices,
                    radius: max_r,
                    wheel_radius: max_yz.max(0.18),
                    material,
                    world_mat,
                    wheel: wheel_info.clone(),
                });
            }
        }
    }

    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for ch in children {
            if let Some(ci) = ch.as_u64() {
                walk_node(
                    gltf,
                    bin,
                    ci as usize,
                    world_mat,
                    wheel_info.clone(),
                    visited,
                    out_parts,
                )?;
            }
        }
    }

    visited[node_idx] = false;
    Ok(())
}

/// Build a valid synthetic glTF 2.0 `.glb` payload in memory (used by tests).
pub fn build_synthetic_glb(json_str: &str, bin_bytes: &[u8]) -> Vec<u8> {
    let mut json_padded = json_str.as_bytes().to_vec();
    while json_padded.len() % 4 != 0 {
        json_padded.push(b' ');
    }
    let mut bin_padded = bin_bytes.to_vec();
    while bin_padded.len() % 4 != 0 {
        bin_padded.push(0);
    }
    let total_len = 12
        + 8
        + json_padded.len()
        + if bin_padded.is_empty() {
            0
        } else {
            8 + bin_padded.len()
        };
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&GLB_VERSION.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_padded.len() as u32).to_le_bytes());
    out.extend_from_slice(&GLB_CHUNK_JSON.to_le_bytes());
    out.extend_from_slice(&json_padded);
    if !bin_padded.is_empty() {
        out.extend_from_slice(&(bin_padded.len() as u32).to_le_bytes());
        out.extend_from_slice(&GLB_CHUNK_BIN.to_le_bytes());
        out.extend_from_slice(&bin_padded);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_kart_glb() -> Vec<u8> {
        // 3 vertices (POSITION: 36B, NORMAL: 36B, TEXCOORD_0: 24B, indices u16: 6B + 2B pad = 104B)
        let mut bin = Vec::new();
        for p in [[0.0f32, 0.0, 0.0], [0.4, 0.0, 0.0], [0.0, 0.35, 0.35]] {
            for v in p {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        for n in [[0.0f32, 1.0, 0.0]; 3] {
            for v in n {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        for uv in [[0.0f32, 0.0], [1.0, 0.0], [0.5, 1.0]] {
            for v in uv {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        for idx in [0u16, 1, 2] {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        bin.extend_from_slice(&[0u8, 0u8]);

        let json = r#"{
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [
                {"name": "HeroKart", "mesh": 0, "children": [1, 2]},
                {"name": "Wheel_FL", "mesh": 0, "translation": [-0.8, 0.35, -1.1]},
                {"name": "Wheel_RR", "mesh": 0, "translation": [0.8, 0.35, 1.1]}
            ],
            "materials": [{
                "name": "SapphireClearcoat",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.05, 0.25, 0.72, 1.0],
                    "metallicFactor": 0.85,
                    "roughnessFactor": 0.16
                },
                "emissiveFactor": [0.0, 0.0, 0.0],
                "extensions": {
                    "KHR_materials_clearcoat": {
                        "clearcoatFactor": 0.95,
                        "clearcoatRoughnessFactor": 0.04
                    }
                }
            }],
            "meshes": [{
                "primitives": [{
                    "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                    "indices": 3,
                    "material": 0
                }]
            }],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 36},
                {"buffer": 0, "byteOffset": 72, "byteLength": 24},
                {"buffer": 0, "byteOffset": 96, "byteLength": 6}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
                {"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ]
        }"#;
        build_synthetic_glb(json, &bin)
    }

    // r[verify scene3d.native.glb-wheels]
    #[test]
    fn synthetic_glb_extracts_clearcoat_and_articulated_wheels() {
        let glb = make_synthetic_kart_glb();
        let decoded = decode_glb_bytes(&glb).expect("decode synthetic kart GLB");
        assert_eq!(decoded.parts.len(), 3);
        assert_eq!(decoded.wheel_part_count, 2);

        let body = &decoded.parts[0];
        assert!(body.wheel.is_none());
        assert!((body.material.clearcoat - 0.95).abs() < 1e-5);
        assert!((body.material.clearcoat_roughness - 0.04).abs() < 1e-5);
        assert!((body.material.metallic - 0.85).abs() < 1e-5);
        assert_eq!(body.texcoords.len(), 3);

        let fl = &decoded.parts[1];
        let rr = &decoded.parts[2];
        assert!(fl.wheel.as_ref().unwrap().is_front);
        assert!(!rr.wheel.as_ref().unwrap().is_front);

        // Front wheel matrix changes under steer + spin; rear wheel ignores steer.
        let m_fl_0 = fl.compute_world_mat(mat4_identity(), 0.0, 0.0);
        let m_fl_1 = fl.compute_world_mat(mat4_identity(), 1.2, 0.35);
        assert_ne!(m_fl_0, m_fl_1);

        let m_rr_steer0 = rr.compute_world_mat(mat4_identity(), 1.2, 0.0);
        let m_rr_steer1 = rr.compute_world_mat(mat4_identity(), 1.2, 0.45);
        assert_eq!(m_rr_steer0, m_rr_steer1, "rear wheel must not steer");
    }

    // r[verify scene3d.native.glb-wheels]
    #[test]
    fn truncated_and_invalid_glb_rejected_with_typed_error() {
        assert!(matches!(
            decode_glb_bytes(&[0, 1, 2]),
            Err(SceneError::GlbParse { .. })
        ));
        let mut bad_magic = make_synthetic_kart_glb();
        bad_magic[0] = b'X';
        assert!(matches!(
            decode_glb_bytes(&bad_magic),
            Err(SceneError::GlbParse { .. })
        ));
        let good = make_synthetic_kart_glb();
        assert!(matches!(
            decode_glb_bytes(&good[..good.len() - 10]),
            Err(SceneError::GlbParse { .. })
        ));
    }

    // r[verify scene3d.native.glb-wheels]
    #[test]
    fn generation_guard_enforces_monotonic_swaps_and_disposal_counts() {
        let mut guard = GlbGenerationGuard::new();
        let (g1, d1) = guard.accept_swap("hero-kart", 1, 5).expect("gen 1");
        assert_eq!((g1, d1), (1, 0));
        assert!(matches!(
            guard.accept_swap("hero-kart", 1, 5),
            Err(SceneError::StaleGlbGeneration {
                requested: 1,
                current: 1,
                ..
            })
        ));
        let (g2, d2) = guard.accept_swap("hero-kart", 2, 7).expect("gen 2");
        assert_eq!((g2, d2), (2, 10));
        assert_eq!(guard.total_disposed_buffers, 10);
        assert_eq!(guard.stale_rejections, 1);
    }
}
