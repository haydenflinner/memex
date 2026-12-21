//! Real `SceneCmd` frame builders for Memex 3D games and headless capture runner.
//!
//! Drives the exact same scene layouts, materials, lighting, articulated wheels,
//! and camera framing as `derby.memex`, `surf3d.memex`, `voxelroyale.memex`,
//! and `blender-live-game.memex` over `ShokadoViewport` + `shokado-ring` +
//! `WgpuSceneRenderer`.

use crate::scene3d::capture::{write_png_file, write_telemetry_json};
use crate::scene3d::cmd::{aim_yaw_pitch, encode_scene_frame, SceneCmd};
use crate::scene3d::renderer::FrameTelemetry;
use crate::scene3d::SceneError;
use crate::shokado_view::ShokadoViewport;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use std::fs;
use std::path::PathBuf;

/// Built-in 3D showcase scenes matching `host/web/lessons/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScenePreset {
    Derby,
    Surf3d,
    VoxelRoyale,
    BlenderLiveGame,
}

impl ScenePreset {
    pub fn parse(name: &str) -> Result<Self, SceneError> {
        match name.trim().to_ascii_lowercase().as_str() {
            "derby" => Ok(Self::Derby),
            "surf3d" => Ok(Self::Surf3d),
            "voxelroyale" | "voxel-royale" => Ok(Self::VoxelRoyale),
            "blender-live-game" | "blender_live_game" | "blender" => Ok(Self::BlenderLiveGame),
            other => Err(SceneError::InvalidCommand {
                index: 0,
                reason: format!(
                    "unknown capture scene '{other}' (expected derby, surf3d, voxelroyale, or blender-live-game)"
                ),
            }),
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Derby => "derby",
            Self::Surf3d => "surf3d",
            Self::VoxelRoyale => "voxelroyale",
            Self::BlenderLiveGame => "blender-live-game",
        }
    }
}

/// Configuration for headless `--capture-scene` PNG + telemetry capture.
#[derive(Clone, Debug)]
pub struct CaptureConfig {
    pub scene: ScenePreset,
    pub out_dir: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub glb_paths: Vec<PathBuf>,
    pub post_override: Option<String>,
    pub save_all_frames: bool,
}

/// Summary written to stdout and `<scene>-report.json` by [`run_headless_capture`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CaptureReport {
    pub scene: String,
    pub frames_rendered: u32,
    pub png_path: String,
    pub telemetry_path: String,
    pub glb_swaps_applied: usize,
    pub glb_wheel_parts: usize,
    pub telemetry: FrameTelemetry,
}

fn look_at_cmd(ex: f64, ey: f64, ez: f64, tx: f64, ty: f64, tz: f64, fov: f64) -> SceneCmd {
    let (yaw, pitch) = aim_yaw_pitch((tx - ex) as f32, (ty - ey) as f32, (tz - ez) as f32);
    SceneCmd::Camera {
        x: ex,
        y: ey,
        z: ez,
        yaw: yaw as f64,
        pitch: pitch as f64,
        fov,
    }
}

fn mat_cmd(
    id: &str,
    color: &str,
    rough: f64,
    metal: f64,
    emissive: &str,
    vertex_colors: bool,
    opacity: f64,
) -> SceneCmd {
    SceneCmd::Material {
        id: id.to_owned(),
        color: color.to_owned(),
        rough,
        metal,
        emissive: emissive.to_owned(),
        vertex_colors,
        opacity,
        wire: false,
    }
}

fn mesh_cmd(id: &str, geom: &str, dims: &[f64], mat: &str) -> SceneCmd {
    SceneCmd::Mesh {
        id: id.to_owned(),
        geom: geom.to_owned(),
        dims: dims.to_vec(),
        mat: mat.to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
fn xf_cmd(id: &str, x: f64, y: f64, z: f64, yaw: f64, pitch: f64, roll: f64, s: f64) -> SceneCmd {
    SceneCmd::Xf {
        id: id.to_owned(),
        x,
        y,
        z,
        yaw,
        pitch,
        roll,
        s,
    }
}

/// Generate one deterministic frame of `SceneCmd`s for `preset`.
///
/// Advancing `frame_index` smoothly moves vehicles and integrates wheel spin
/// and front steering angles proportionally to linear travel.
pub fn build_scene_frame(
    preset: ScenePreset,
    frame_index: u32,
    glb_mode: bool,
    post_override: Option<&str>,
) -> Vec<SceneCmd> {
    let mut cmds = match preset {
        ScenePreset::Derby => build_derby_frame(frame_index),
        ScenePreset::Surf3d => build_surf3d_frame(frame_index),
        ScenePreset::VoxelRoyale => build_voxelroyale_frame(frame_index),
        ScenePreset::BlenderLiveGame => build_blender_live_frame(frame_index, glb_mode),
    };
    if let Some(p) = post_override {
        cmds.push(SceneCmd::Post {
            preset: p.to_owned(),
            amount: if p == "comic" || p == "halftone" {
                5.0
            } else {
                2.6
            },
        });
    }
    cmds
}

fn build_derby_frame(frame_index: u32) -> Vec<SceneCmd> {
    let arena = 22.0f64;
    let t = (frame_index as f64) * 0.25;
    let wheel_r = 0.38f64;
    let car_speed = 9.0f64;
    let car_z = 9.5 - t * 2.2;
    let car_x = (t * 0.6).sin() * 2.4;
    let car_yaw = -(t * 0.6).cos() * 0.24;
    let wheel_spin = (car_speed * t) / wheel_r;
    let steer = (t * 0.8).sin() * 0.32;

    let mut cmds = Vec::new();
    if frame_index == 0 {
        cmds.push(SceneCmd::Reset);
        cmds.push(SceneCmd::Sky {
            color: "#34598c".into(),
        });
        cmds.push(SceneCmd::Fog {
            color: "#8ba6c4".into(),
            near: 42.0,
            far: 128.0,
        });
        cmds.push(SceneCmd::Light {
            id: "sky".into(),
            light: "hemi".into(),
            color: "#cfe4ff".into(),
            ground: "#3a3538".into(),
            intensity: 1.25,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        });
        cmds.push(SceneCmd::Light {
            id: "sun".into(),
            light: "sun".into(),
            color: "#ffebc4".into(),
            ground: "#444444".into(),
            intensity: 2.85,
            x: 24.0,
            y: 36.0,
            z: 18.0,
        });
        cmds.push(mat_cmd(
            "wet-asphalt",
            "#22262e",
            0.58,
            0.06,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "lane-mark",
            "#d8c78a",
            0.42,
            0.05,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "wall", "#3d4656", 0.68, 0.12, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd(
            "ramp", "#926c48", 0.46, 0.14, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd(
            "crate", "#c99038", 0.64, 0.06, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd("car", "#c81410", 0.16, 0.84, "#000000", false, 1.0));
        cmds.push(mat_cmd(
            "car-glass",
            "#0d1422",
            0.08,
            0.35,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd("rim", "#e2e8f2", 0.16, 0.92, "#000000", false, 1.0));
        cmds.push(mat_cmd(
            "headlight",
            "#fff9e0",
            0.14,
            0.0,
            "#fff0b0",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "brakelight",
            "#ff4028",
            0.14,
            0.0,
            "#ff2214",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "tyre", "#16171b", 0.88, 0.02, "#000000", false, 1.0,
        ));
        cmds.push(SceneCmd::Post {
            preset: "bloom".into(),
            amount: 2.6,
        });

        // Wet reflective asphalt floor + lane stripes
        cmds.push(mesh_cmd(
            "floor",
            "box",
            &[arena * 2.0, 1.0, arena * 2.0],
            "wet-asphalt",
        ));
        cmds.push(xf_cmd("floor", 0.0, -0.5, 0.0, 0.0, 0.0, 0.0, 1.0));
        for m in 0..4 {
            let id = format!("mark-{m}");
            let mz = -12.0 + (m as f64) * 8.0;
            cmds.push(mesh_cmd(&id, "box", &[0.45, 0.02, 4.2], "lane-mark"));
            cmds.push(xf_cmd(&id, 0.0, 0.01, mz, 0.0, 0.0, 0.0, 1.0));
        }

        // Four perimeter walls
        for (id, x, z, w, d) in [
            ("wall-n", 0.0, -arena, arena * 2.0, 1.0),
            ("wall-s", 0.0, arena, arena * 2.0, 1.0),
            ("wall-w", -arena, 0.0, 1.0, arena * 2.0),
            ("wall-e", arena, 0.0, 1.0, arena * 2.0),
        ] {
            cmds.push(mesh_cmd(id, "box", &[w, 2.0, d], "wall"));
            cmds.push(xf_cmd(id, x, 1.0, z, 0.0, 0.0, 0.0, 1.0));
        }

        // Ramp wedge buffer
        let r = [
            [-3.0, 0.0, -6.0],
            [3.0, 0.0, -6.0],
            [-3.0, 0.0, -11.0],
            [3.0, 0.0, -11.0],
            [-3.0, 1.6, -11.0],
            [3.0, 1.6, -11.0],
        ];
        let faces: [&[usize]; 4] = [&[0, 1, 5, 4], &[2, 4, 5, 3], &[0, 4, 2], &[1, 3, 5]];
        let mut pos = Vec::new();
        let mut idx = Vec::new();
        for f in faces {
            let base = (pos.len() / 3) as i64;
            for &ci in f {
                pos.extend_from_slice(&r[ci]);
            }
            idx.extend_from_slice(&[base, base + 1, base + 2]);
            if f.len() == 4 {
                idx.extend_from_slice(&[base, base + 2, base + 3]);
            }
        }
        cmds.push(SceneCmd::Buffer {
            id: "ramp".into(),
            pos,
            norm: vec![],
            col: vec![],
            idx,
            mat: "ramp".into(),
        });

        // Stack of crates
        for i in 0..6 {
            let id = format!("crate-{i}");
            cmds.push(mesh_cmd(&id, "box", &[1.0, 1.0, 1.0], "crate"));
            cmds.push(xf_cmd(
                &id,
                9.0 + ((i % 3) as f64) * 1.05,
                0.5 + ((i / 3) as f64) * 1.02,
                -12.0,
                0.0,
                0.0,
                0.0,
                1.0,
            ));
        }

        // Six jellies in a ring
        let jcols = [
            "#e0567c", "#f0a03c", "#62c46a", "#4aa8e0", "#a072e0", "#e0d040",
        ];
        for (i, col) in jcols.iter().enumerate() {
            let mid = format!("jelly-m-{i}");
            cmds.push(mat_cmd(&mid, col, 0.25, 0.08, "#000000", false, 1.0));
            let a = (i as f64) * 2.0 * PI / 6.0;
            let jx = 9.0 * a.cos();
            let jz = 9.0 * a.sin();
            let cid = format!("j{i}-c");
            cmds.push(mesh_cmd(&cid, "sphere", &[0.52], &mid));
            cmds.push(xf_cmd(&cid, jx, 0.85, jz, 0.0, 0.0, 0.0, 1.0));
            for (k, (ox, oy, oz)) in [
                (0.55, 0.0, 0.0),
                (-0.55, 0.0, 0.0),
                (0.0, 0.55, 0.0),
                (0.0, 0.0, 0.55),
                (0.0, 0.0, -0.55),
            ]
            .iter()
            .enumerate()
            {
                let bid = format!("j{i}-b{k}");
                cmds.push(mesh_cmd(&bid, "sphere", &[0.32], &mid));
                cmds.push(xf_cmd(
                    &bid,
                    jx + ox,
                    0.85 + oy,
                    jz + oz,
                    0.0,
                    0.0,
                    0.0,
                    1.0,
                ));
            }
        }

        // Car body + cabin + lights + 4 articulated 6-spoke wheels
        cmds.push(mesh_cmd("car", "box", &[1.8, 0.6, 3.6], "car"));
        cmds.push(mesh_cmd(
            "car-cabin",
            "box",
            &[1.37, 0.48, 1.66],
            "car-glass",
        ));
        for side in 0..2 {
            cmds.push(mesh_cmd(
                &format!("car-hl{side}"),
                "sphere",
                &[0.12],
                "headlight",
            ));
            cmds.push(mesh_cmd(
                &format!("car-tl{side}"),
                "sphere",
                &[0.10],
                "brakelight",
            ));
        }
        for wn in ["Wheel_FL", "Wheel_FR", "Wheel_RL", "Wheel_RR"] {
            cmds.push(mesh_cmd(wn, "cylinder", &[wheel_r, 0.28], "tyre"));
            cmds.push(mesh_cmd(
                &format!("{wn}-hub"),
                "cylinder",
                &[wheel_r * 0.62, 0.30],
                "rim",
            ));
            for k in 0..3 {
                cmds.push(mesh_cmd(
                    &format!("{wn}-sp{k}"),
                    "box",
                    &[0.32, wheel_r * 1.18, 0.055],
                    "rim",
                ));
            }
        }
    }

    let (sy, cy) = car_yaw.sin_cos();
    let to_world = |lx: f64, ly: f64, lz: f64| -> (f64, f64, f64) {
        (car_x + lx * cy + lz * sy, ly, car_z - lx * sy + lz * cy)
    };
    cmds.push(xf_cmd("car", car_x, 0.72, car_z, car_yaw, 0.0, 0.0, 1.0));
    let (cx, cy0, cz) = to_world(0.0, 1.26, 0.22);
    cmds.push(xf_cmd("car-cabin", cx, cy0, cz, car_yaw, 0.0, 0.0, 1.0));
    for side in 0..2 {
        let sx = if side == 0 { -0.58 } else { 0.58 };
        let (hx, hy, hz) = to_world(sx, 0.80, -1.84);
        let (tx, ty, tz) = to_world(sx, 0.82, 1.84);
        cmds.push(xf_cmd(
            &format!("car-hl{side}"),
            hx,
            hy,
            hz,
            0.0,
            0.0,
            0.0,
            1.0,
        ));
        cmds.push(xf_cmd(
            &format!("car-tl{side}"),
            tx,
            ty,
            tz,
            0.0,
            0.0,
            0.0,
            1.0,
        ));
    }

    let mounts = [
        ("Wheel_FL", -0.82, 0.38, -1.30, true),
        ("Wheel_FR", 0.82, 0.38, -1.30, true),
        ("Wheel_RL", -0.82, 0.38, 1.30, false),
        ("Wheel_RR", 0.82, 0.38, 1.30, false),
    ];
    for (wn, mx, my, mz, is_front) in mounts {
        let (wx, wy, wz) = to_world(mx, my, mz);
        let wyaw = car_yaw + if is_front { steer } else { 0.0 };
        cmds.push(xf_cmd(wn, wx, wy, wz, wyaw, -wheel_spin, PI * 0.5, 1.0));
        cmds.push(xf_cmd(
            &format!("{wn}-hub"),
            wx,
            wy,
            wz,
            wyaw,
            -wheel_spin,
            PI * 0.5,
            1.0,
        ));
        for k in 0..3 {
            let sang = -wheel_spin + (k as f64) * (PI / 3.0);
            cmds.push(xf_cmd(
                &format!("{wn}-sp{k}"),
                wx,
                wy,
                wz,
                wyaw,
                sang,
                0.0,
                1.0,
            ));
        }
    }

    let cam_ang = car_yaw + 0.42;
    let cam_x = car_x + cam_ang.sin() * 8.2;
    let cam_z = car_z + cam_ang.cos() * 8.2;
    cmds.push(look_at_cmd(cam_x, 3.1, cam_z, car_x, 0.85, car_z, 58.0));
    cmds
}

fn build_surf3d_frame(frame_index: u32) -> Vec<SceneCmd> {
    let s = 1.0 / 32.0;
    let mut cmds = Vec::new();
    if frame_index == 0 {
        cmds.push(SceneCmd::Reset);
        cmds.push(SceneCmd::Sky {
            color: "#2d528a".into(),
        });
        cmds.push(SceneCmd::Fog {
            color: "#d69a70".into(),
            near: 42.0,
            far: 185.0,
        });
        cmds.push(SceneCmd::Light {
            id: "sky".into(),
            light: "hemi".into(),
            color: "#a6c8ff".into(),
            ground: "#3d2f3a".into(),
            intensity: 1.18,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        });
        cmds.push(SceneCmd::Light {
            id: "sun".into(),
            light: "sun".into(),
            color: "#ffdba0".into(),
            ground: "#444444".into(),
            intensity: 2.9,
            x: 36.0,
            y: 46.0,
            z: 26.0,
        });
        cmds.push(mat_cmd(
            "ball", "#eef4ff", 0.14, 0.85, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd(
            "shadow", "#181a24", 1.0, 0.0, "#000000", false, 0.42,
        ));
        cmds.push(mat_cmd(
            "boost", "#48e2ff", 0.25, 0.1, "#24a8ff", false, 0.65,
        ));
        cmds.push(SceneCmd::Post {
            preset: "bloom".into(),
            amount: 2.4,
        });

        let planes: [([f64; 3], [f64; 3], [f64; 3], &str); 8] = [
            (
                [-250.0, 0.0, 50.0],
                [500.0, 0.0, 0.0],
                [0.0, 0.0, -400.0],
                "#2da866",
            ),
            (
                [-160.0, -140.0, -2400.0],
                [0.0, 0.0, 2000.0],
                [500.0, -600.0, 0.0],
                "#3c6e9c",
            ),
            (
                [550.0, -560.0, -2400.0],
                [0.0, 0.0, 2000.0],
                [-500.0, -600.0, 0.0],
                "#b56b43",
            ),
            (
                [-550.0, -1160.0, -2400.0],
                [0.0, 0.0, 2000.0],
                [500.0, -600.0, 0.0],
                "#3c6e9c",
            ),
            (
                [550.0, -1820.0, -2400.0],
                [0.0, 0.0, 2000.0],
                [-500.0, -600.0, 0.0],
                "#b56b43",
            ),
            (
                [-550.0, -2420.0, -2400.0],
                [0.0, 0.0, 2000.0],
                [500.0, -600.0, 0.0],
                "#3c6e9c",
            ),
            (
                [550.0, -3020.0, -2400.0],
                [0.0, 0.0, 2000.0],
                [-500.0, -600.0, 0.0],
                "#b56b43",
            ),
            (
                [-400.0, -4000.0, -3400.0],
                [0.0, 0.0, 1300.0],
                [700.0, 0.0, 0.0],
                "#e0b636",
            ),
        ];
        for (i, (o, u, v, col)) in planes.iter().enumerate() {
            let a = *o;
            let b = [o[0] + u[0], o[1] + u[1], o[2] + u[2]];
            let c = [o[0] + u[0] + v[0], o[1] + u[1] + v[1], o[2] + u[2] + v[2]];
            let d = [o[0] + v[0], o[1] + v[1], o[2] + v[2]];
            let nx = u[1] * v[2] - u[2] * v[1];
            let ny = u[2] * v[0] - u[0] * v[2];
            let nz = u[0] * v[1] - u[1] * v[0];
            let nl = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
            let (nx, ny, nz) = (nx / nl, ny / nl, nz / nl);
            let mut pos = Vec::new();
            let mut norm = Vec::new();
            for side in [1.0, -1.0] {
                for corner in [a, b, c, d] {
                    pos.extend_from_slice(&[corner[0] * s, corner[1] * s, corner[2] * s]);
                    norm.extend_from_slice(&[nx * side, ny * side, nz * side]);
                }
            }
            let mid = format!("pl{i}");
            let (rough, metal, em) = if i == 0 {
                (0.22, 0.26, "#000000")
            } else if i == 7 {
                (0.24, 0.55, "#4f3d08")
            } else {
                (0.28, 0.30, "#000000")
            };
            cmds.push(mat_cmd(&mid, col, rough, metal, em, false, 1.0));
            cmds.push(SceneCmd::Buffer {
                id: mid.clone(),
                pos,
                norm,
                col: vec![],
                idx: vec![0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6],
                mat: mid,
            });
        }

        cmds.push(mesh_cmd(
            "boost-0",
            "box",
            &[600.0 * s, 0.25, 950.0 * s],
            "boost",
        ));
        cmds.push(xf_cmd(
            "boost-0",
            0.0,
            -3765.0 * s,
            -2825.0 * s,
            0.0,
            0.0,
            0.0,
            1.0,
        ));
        cmds.push(mesh_cmd("ball", "sphere", &[12.0 * s], "ball"));
        cmds.push(mesh_cmd("shadow", "cylinder", &[10.8 * s, 0.02], "shadow"));
    }

    let z_u = -80.0 - (frame_index as f64) * 55.0;
    let bx = 0.0;
    let by = 24.0 * s;
    let bz = z_u * s;
    cmds.push(xf_cmd("ball", bx, by, bz, 0.0, 0.0, 0.0, 1.0));
    cmds.push(xf_cmd("shadow", bx, 0.03, bz, 0.0, 0.0, 0.0, 1.0));
    cmds.push(look_at_cmd(
        bx + 1.4,
        by + 2.2,
        bz + 4.8,
        bx,
        by - 0.8,
        bz - 16.0,
        74.0,
    ));
    cmds
}

fn build_voxelroyale_frame(frame_index: u32) -> Vec<SceneCmd> {
    let mut cmds = Vec::new();
    if frame_index == 0 {
        cmds.push(SceneCmd::Reset);
        cmds.push(SceneCmd::Sky {
            color: "#5fa3de".into(),
        });
        cmds.push(SceneCmd::Fog {
            color: "#a0cae9".into(),
            near: 36.0,
            far: 140.0,
        });
        cmds.push(SceneCmd::Light {
            id: "sky".into(),
            light: "hemi".into(),
            color: "#d8ecff".into(),
            ground: "#684e36".into(),
            intensity: 1.12,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        });
        cmds.push(SceneCmd::Light {
            id: "sun".into(),
            light: "sun".into(),
            color: "#ffe0a8".into(),
            ground: "#444444".into(),
            intensity: 2.15,
            x: 42.0,
            y: 58.0,
            z: 24.0,
        });
        cmds.push(mat_cmd(
            "ground", "#ffffff", 0.84, 0.04, "#000000", true, 1.0,
        ));
        cmds.push(mat_cmd(
            "stone", "#78808a", 0.56, 0.14, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd(
            "water", "#196ea8", 0.06, 0.42, "#08243a", false, 0.82,
        ));
        cmds.push(mat_cmd(
            "seabed", "#2f5f64", 1.0, 0.0, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd("cloud", "#eef5fc", 1.0, 0.0, "#aebfd0", false, 1.0));
        cmds.push(mat_cmd(
            "lantern", "#fff0a8", 0.16, 0.0, "#ffbe3b", false, 1.0,
        ));
        cmds.push(mat_cmd(
            "bot-red", "#e85c4f", 0.38, 0.20, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd(
            "bot-cyan", "#478ce8", 0.38, 0.20, "#000000", false, 1.0,
        ));
        cmds.push(SceneCmd::Post {
            preset: "bloom".into(),
            amount: 2.0,
        });

        cmds.push(mesh_cmd("sea", "plane", &[320.0, 320.0], "water"));
        cmds.push(xf_cmd("sea", 32.0, 3.0, 32.0, 0.0, 0.0, 0.0, 1.0));
        cmds.push(mesh_cmd("seabed", "plane", &[320.0, 320.0], "seabed"));
        cmds.push(xf_cmd("seabed", 32.0, 1.0, 32.0, 0.0, 0.0, 0.0, 1.0));

        // Terraced voxel island mesh with per-vertex grass/sand/plaza coloring
        let mut pos = Vec::new();
        let mut col = Vec::new();
        let mut idx = Vec::new();
        let grid = 24usize;
        for iz in 0..=grid {
            for ix in 0..=grid {
                let wx = 12.0 + (ix as f64) * (40.0 / grid as f64);
                let wz = 12.0 + (iz as f64) * (40.0 / grid as f64);
                let dist = (wx - 32.0).hypot(wz - 32.0);
                let h = if dist < 8.5 {
                    8.0
                } else if dist < 17.5 {
                    let u = (dist - 8.5) / 9.0;
                    (8.0 - u * 4.5 + ((wx * 0.4).sin() * (wz * 0.4).cos()) * 0.8).floor()
                } else {
                    2.0
                };
                pos.extend_from_slice(&[wx, h, wz]);
                let rgb = if dist < 8.5 {
                    [0.72, 0.70, 0.65]
                } else if h >= 5.0 {
                    [0.32, 0.64, 0.28]
                } else {
                    [0.84, 0.76, 0.54]
                };
                col.extend_from_slice(&rgb);
            }
        }
        let stride = (grid + 1) as i64;
        for iz in 0..grid as i64 {
            for ix in 0..grid as i64 {
                let a = iz * stride + ix;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                idx.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        cmds.push(SceneCmd::Buffer {
            id: "island-chunk".into(),
            pos,
            norm: vec![],
            col,
            idx,
            mat: "ground".into(),
        });

        // Standing stone henge pillars + glowing lanterns seated directly on top
        for i in 0..6 {
            let a = (i as f64) * PI / 3.0;
            let px = 32.0 + a.cos() * 6.8;
            let pz = 32.0 + a.sin() * 6.8;
            let pid = format!("pillar-{i}");
            cmds.push(mesh_cmd(&pid, "box", &[1.3, 4.2, 1.3], "stone"));
            cmds.push(xf_cmd(&pid, px, 10.1, pz, -a, 0.0, 0.0, 1.0));
            let lid = format!("lantern-{i}");
            cmds.push(mesh_cmd(&lid, "sphere", &[0.34], "lantern"));
            cmds.push(xf_cmd(&lid, px, 12.55, pz, 0.0, 0.0, 0.0, 1.0));
        }

        // Bots standing around the plaza
        for i in 0..4 {
            let a = (i as f64) * PI * 0.5 + 0.4;
            let bx = 32.0 + a.cos() * 4.0;
            let bz = 32.0 + a.sin() * 4.0;
            let bid = format!("bot-{i}");
            cmds.push(mesh_cmd(
                &bid,
                "capsule",
                &[0.38, 1.1],
                if i % 2 == 0 { "bot-red" } else { "bot-cyan" },
            ));
            cmds.push(xf_cmd(&bid, bx, 8.95, bz, a + PI, 0.0, 0.0, 1.0));
        }

        // Drifting clouds
        for i in 0..6 {
            let cid = format!("cloud-{i}");
            cmds.push(mesh_cmd(&cid, "box", &[12.0, 1.6, 8.0], "cloud"));
            cmds.push(xf_cmd(
                &cid,
                14.0 + (i as f64) * 14.0,
                34.0 + ((i % 3) as f64) * 3.0,
                16.0 + ((i % 2) as f64) * 26.0,
                0.0,
                0.0,
                0.0,
                1.0,
            ));
        }
    }

    let ang = 0.45 + (frame_index as f64) * 0.12;
    let ex = 32.0 + ang.cos() * 19.5;
    let ez = 32.0 + ang.sin() * 19.5;
    cmds.push(look_at_cmd(ex, 15.2, ez, 32.0, 9.6, 32.0, 66.0));
    cmds
}

fn build_blender_live_frame(frame_index: u32, glb_mode: bool) -> Vec<SceneCmd> {
    let track_r = 11.5f64;
    let wheel_r = 0.35f64;
    let speed = 7.2f64;
    let dt = 0.12f64;
    let t = (frame_index as f64) * dt;
    let angle = (speed / track_r) * t;
    let wheel_spin = (speed * t) / wheel_r;
    let steer = 0.18f64;

    let kx = angle.cos() * track_r;
    let kz = -angle.sin() * track_r;
    let kyaw = angle;
    let (sy, cy) = kyaw.sin_cos();
    let to_world = |lx: f64, ly: f64, lz: f64| -> (f64, f64, f64) {
        (kx + lx * cy + lz * sy, ly, kz - lx * sy + lz * cy)
    };

    let mut cmds = Vec::new();
    if frame_index == 0 {
        cmds.push(SceneCmd::Reset);
        cmds.push(SceneCmd::Sky {
            color: "#233c66".into(),
        });
        cmds.push(SceneCmd::Fog {
            color: "#967d8a".into(),
            near: 34.0,
            far: 120.0,
        });
        cmds.push(SceneCmd::Light {
            id: "sky".into(),
            light: "hemi".into(),
            color: "#a8cbff".into(),
            ground: "#352832".into(),
            intensity: 1.22,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        });
        cmds.push(SceneCmd::Light {
            id: "sun".into(),
            light: "sun".into(),
            color: "#ffdba2".into(),
            ground: "#444444".into(),
            intensity: 2.95,
            x: 22.0,
            y: 34.0,
            z: 18.0,
        });
        cmds.push(mat_cmd(
            "wet-asphalt",
            "#1e222b",
            0.58,
            0.06,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "curb-red", "#c42422", 0.34, 0.14, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd(
            "curb-white",
            "#dde2ec",
            0.34,
            0.10,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-paint",
            "#084a8a",
            0.16,
            0.85,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-trim",
            "#12151c",
            0.62,
            0.12,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-aero",
            "#c21018",
            0.18,
            0.78,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-gold",
            "#c79e3d",
            0.24,
            0.92,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-exhaust",
            "#ff6b14",
            0.20,
            0.60,
            "#ff6810",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-helmet",
            "#e6eef8",
            0.12,
            0.25,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-visor",
            "#0a101f",
            0.05,
            0.65,
            "#000000",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-headlight",
            "#fff6dc",
            0.12,
            0.0,
            "#ffeaad",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "kart-brake",
            "#ff261c",
            0.16,
            0.0,
            "#ff2218",
            false,
            1.0,
        ));
        cmds.push(mat_cmd(
            "tyre", "#121317", 0.88, 0.02, "#000000", false, 1.0,
        ));
        cmds.push(mat_cmd("rim", "#dce3f0", 0.12, 0.96, "#000000", false, 1.0));
        cmds.push(SceneCmd::Post {
            preset: "bloom".into(),
            amount: 2.8,
        });

        cmds.push(mesh_cmd(
            "arena-floor",
            "box",
            &[44.0, 1.0, 44.0],
            "wet-asphalt",
        ));
        cmds.push(xf_cmd("arena-floor", 0.0, -0.5, 0.0, 0.0, 0.0, 0.0, 1.0));
        for i in 0..16 {
            let a = (i as f64) * 0.3926990817;
            let mat = if i % 2 == 0 { "curb-red" } else { "curb-white" };
            let cid = format!("curb-{i}");
            cmds.push(mesh_cmd(&cid, "box", &[0.8, 0.22, 3.6], mat));
            cmds.push(xf_cmd(
                &cid,
                a.cos() * 14.8,
                0.11,
                -a.sin() * 14.8,
                a,
                0.0,
                0.0,
                1.0,
            ));
        }

        if !glb_mode {
            cmds.push(mesh_cmd(
                "kart-body",
                "box",
                &[1.32, 0.34, 2.55],
                "kart-paint",
            ));
            cmds.push(mesh_cmd(
                "kart-floor",
                "box",
                &[1.40, 0.10, 2.66],
                "kart-trim",
            ));
            cmds.push(mesh_cmd("kart-helmet", "sphere", &[0.21], "kart-helmet"));
            cmds.push(mesh_cmd(
                "kart-visor",
                "box",
                &[0.30, 0.12, 0.08],
                "kart-visor",
            ));
            cmds.push(mesh_cmd(
                "kart-spoiler",
                "box",
                &[1.56, 0.08, 0.36],
                "kart-aero",
            ));
            cmds.push(mesh_cmd(
                "kart-splitter",
                "box",
                &[1.54, 0.07, 0.36],
                "kart-aero",
            ));
            for side in 0..2 {
                cmds.push(mesh_cmd(
                    &format!("kart-hl-{side}"),
                    "sphere",
                    &[0.11],
                    "kart-headlight",
                ));
                cmds.push(mesh_cmd(
                    &format!("kart-bl-{side}"),
                    "sphere",
                    &[0.10],
                    "kart-brake",
                ));
                cmds.push(mesh_cmd(
                    &format!("kart-pylon-{side}"),
                    "box",
                    &[0.06, 0.46, 0.16],
                    "kart-aero",
                ));
                cmds.push(mesh_cmd(
                    &format!("kart-pod-{side}"),
                    "box",
                    &[0.36, 0.30, 1.46],
                    "kart-gold",
                ));
                cmds.push(mesh_cmd(
                    &format!("kart-ex-{side}"),
                    "cylinder",
                    &[0.08, 0.32],
                    "kart-exhaust",
                ));
            }
            for wn in ["Wheel_FL", "Wheel_FR", "Wheel_RL", "Wheel_RR"] {
                cmds.push(mesh_cmd(wn, "cylinder", &[wheel_r, 0.26], "tyre"));
                cmds.push(mesh_cmd(
                    &format!("{wn}-hub"),
                    "cylinder",
                    &[wheel_r * 0.62, 0.28],
                    "rim",
                ));
                for k in 0..3 {
                    cmds.push(mesh_cmd(
                        &format!("{wn}-sp{k}"),
                        "box",
                        &[0.30, wheel_r * 1.16, 0.055],
                        "rim",
                    ));
                }
            }
        }
    }

    // Anchor node driven every frame for GLB hot-swap vehicle kinematics
    if !glb_mode && frame_index == 0 {
        cmds.push(mesh_cmd(
            "hero-kart",
            "box",
            &[0.02, 0.02, 0.02],
            "kart-trim",
        ));
    }
    cmds.push(xf_cmd("hero-kart", kx, 0.0, kz, kyaw, 0.0, 0.0, 1.0));

    if !glb_mode {
        let (bx, by, bz) = to_world(0.0, 0.44, 0.0);
        cmds.push(xf_cmd("kart-body", bx, by, bz, kyaw, 0.0, 0.0, 1.0));
        let (fx, fy, fz) = to_world(0.0, 0.24, 0.0);
        cmds.push(xf_cmd("kart-floor", fx, fy, fz, kyaw, 0.0, 0.0, 1.0));
        let (hx, hy, hz) = to_world(0.0, 1.02, 0.14);
        cmds.push(xf_cmd("kart-helmet", hx, hy, hz, kyaw, 0.0, 0.0, 1.0));
        let (vx, vy, vz) = to_world(0.0, 1.04, -0.05);
        cmds.push(xf_cmd("kart-visor", vx, vy, vz, kyaw, 0.0, 0.0, 1.0));
        let (sx, sy0, sz) = to_world(0.0, 1.04, 1.18);
        cmds.push(xf_cmd("kart-spoiler", sx, sy0, sz, kyaw, 0.0, 0.0, 1.0));
        let (spx, spy, spz) = to_world(0.0, 0.22, -1.42);
        cmds.push(xf_cmd("kart-splitter", spx, spy, spz, kyaw, 0.0, 0.0, 1.0));
        for side in 0..2 {
            let ox = if side == 0 { -0.44 } else { 0.44 };
            let (lx, ly, lz) = to_world(ox, 0.48, -1.29);
            cmds.push(xf_cmd(
                &format!("kart-hl-{side}"),
                lx,
                ly,
                lz,
                0.0,
                0.0,
                0.0,
                1.0,
            ));
            let (blx, bly, blz) = to_world(ox, 0.52, 1.29);
            cmds.push(xf_cmd(
                &format!("kart-bl-{side}"),
                blx,
                bly,
                blz,
                0.0,
                0.0,
                0.0,
                1.0,
            ));
            let (pyx, pyy, pyz) = to_world(ox, 0.78, 1.14);
            cmds.push(xf_cmd(
                &format!("kart-pylon-{side}"),
                pyx,
                pyy,
                pyz,
                kyaw,
                0.0,
                0.0,
                1.0,
            ));
            let pod_x = if side == 0 { -0.84 } else { 0.84 };
            let (px, py, pz) = to_world(pod_x, 0.44, 0.02);
            cmds.push(xf_cmd(
                &format!("kart-pod-{side}"),
                px,
                py,
                pz,
                kyaw,
                0.0,
                0.0,
                1.0,
            ));
            let ex_x = if side == 0 { -0.26 } else { 0.26 };
            let (ex, ey, ez) = to_world(ex_x, 0.42, 1.42);
            cmds.push(xf_cmd(
                &format!("kart-ex-{side}"),
                ex,
                ey,
                ez,
                kyaw,
                PI * 0.5,
                0.0,
                1.0,
            ));
        }
        let wmounts = [
            ("Wheel_FL", -0.82, 0.35, -1.08, true),
            ("Wheel_FR", 0.82, 0.35, -1.08, true),
            ("Wheel_RL", -0.86, 0.36, 1.04, false),
            ("Wheel_RR", 0.86, 0.36, 1.04, false),
        ];
        for (wn, mx, my, mz, is_front) in wmounts {
            let (wx, wy, wz) = to_world(mx, my, mz);
            let wyaw = kyaw + if is_front { steer } else { 0.0 };
            cmds.push(xf_cmd(wn, wx, wy, wz, wyaw, -wheel_spin, PI * 0.5, 1.0));
            cmds.push(xf_cmd(
                &format!("{wn}-hub"),
                wx,
                wy,
                wz,
                wyaw,
                -wheel_spin,
                PI * 0.5,
                1.0,
            ));
            for k in 0..3 {
                let sp_ang = -wheel_spin + (k as f64) * (PI / 3.0);
                cmds.push(xf_cmd(
                    &format!("{wn}-sp{k}"),
                    wx,
                    wy,
                    wz,
                    wyaw,
                    sp_ang,
                    0.0,
                    1.0,
                ));
            }
        }
    }

    let (cam_x, cam_y, cam_z) = to_world(-3.5, 1.95, 4.3);
    cmds.push(look_at_cmd(cam_x, cam_y, cam_z, kx, 0.60, kz, 52.0));
    cmds
}

/// Execute headless scene rendering over `ShokadoViewport` + `shokado-ring` +
/// `WgpuSceneRenderer`, writing PNG(s) and JSON telemetry into `cfg.out_dir`.
// r[impl scene3d.native.headless-capture]
pub fn run_headless_capture(cfg: &CaptureConfig) -> Result<CaptureReport, SceneError> {
    let frames = cfg.frames.max(1);
    let mut vp = ShokadoViewport::new(cfg.width.max(64), cfg.height.max(64));
    vp.attach_wgpu_renderer()?;

    let glb_mode = !cfg.glb_paths.is_empty();
    let mut glb_swaps_applied = 0usize;
    let mut glb_wheel_parts = 0usize;

    fs::create_dir_all(&cfg.out_dir).map_err(|e| SceneError::Io {
        detail: format!("create_dir_all {}: {e}", cfg.out_dir.display()),
    })?;

    let mut final_rgba = Vec::new();
    let mut final_telemetry: Option<FrameTelemetry> = None;

    for fi in 0..frames {
        let cmds = build_scene_frame(cfg.scene, fi, glb_mode, cfg.post_override.as_deref());
        let encoded = encode_scene_frame(&cmds)?;
        let commit = vp.ingest_scene_frame(&encoded)?;

        // Apply `.glb` hot-swaps on frame 0 (and sequentially across subsequent frames if multiple GLBs are given).
        if !cfg.glb_paths.is_empty() {
            let swap_idx = if fi == 0 {
                Some(0usize)
            } else if (fi as usize) < cfg.glb_paths.len() {
                Some(fi as usize)
            } else {
                None
            };
            if let Some(si) = swap_idx {
                let path = &cfg.glb_paths[si];
                let bytes = fs::read(path).map_err(|e| SceneError::Io {
                    detail: format!("read GLB {}: {e}", path.display()),
                })?;
                let outcome = vp.hot_swap_glb("hero-kart", &bytes, (si + 1) as u64)?;
                glb_swaps_applied += 1;
                glb_wheel_parts = outcome.wheel_part_count;
            }
        }

        let is_last = fi + 1 == frames;
        if is_last || cfg.save_all_frames {
            let (rgba, tel) = vp.capture_offscreen_rgba8()?;
            if cfg.save_all_frames {
                let frame_png = cfg
                    .out_dir
                    .join(format!("{}-frame-{fi:03}.png", cfg.scene.slug()));
                write_png_file(&frame_png, tel.width, tel.height, &rgba)?;
            }
            if is_last {
                final_rgba = rgba;
                final_telemetry = Some(tel);
            }
        } else {
            let _ = vp.render_live_frame()?;
        }
        vp.complete_fence(commit.frame.fence)?;
    }

    let telemetry = final_telemetry.ok_or_else(|| SceneError::Readback {
        detail: "no frame rendered during headless capture".into(),
    })?;

    let png_path = cfg.out_dir.join(format!("{}.png", cfg.scene.slug()));
    let telemetry_path = cfg
        .out_dir
        .join(format!("{}-telemetry.json", cfg.scene.slug()));
    write_png_file(&png_path, telemetry.width, telemetry.height, &final_rgba)?;
    write_telemetry_json(&telemetry_path, &telemetry)?;

    Ok(CaptureReport {
        scene: cfg.scene.slug().to_owned(),
        frames_rendered: frames,
        png_path: png_path.display().to_string(),
        telemetry_path: telemetry_path.display().to_string(),
        glb_swaps_applied,
        glb_wheel_parts,
        telemetry,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene3d::cmd::SceneGraph;

    // r[verify scene3d.native.headless-capture]
    #[test]
    fn all_four_scene_presets_build_valid_frames_and_advance_wheel_spin() {
        for preset in [
            ScenePreset::Derby,
            ScenePreset::Surf3d,
            ScenePreset::VoxelRoyale,
            ScenePreset::BlenderLiveGame,
        ] {
            let mut graph = SceneGraph::new();
            for fi in 0..4u32 {
                let cmds = build_scene_frame(preset, fi, false, None);
                assert!(!cmds.is_empty(), "preset {:?} frame {fi} empty", preset);
                let frame = encode_scene_frame(&cmds).expect("encode frame");
                let decoded =
                    crate::scene3d::cmd::decode_scene_frame(&frame).expect("decode frame");
                graph.apply_cmds(&decoded).expect("apply frame");
            }
            assert!(graph.alive_node_count() >= 5);
            if matches!(preset, ScenePreset::Derby | ScenePreset::BlenderLiveGame) {
                assert!(
                    graph.xf_wheel_spin_rad > 0.5,
                    "wheel spin must advance across frames for {:?}",
                    preset
                );
            }
        }
    }

    #[test]
    fn unknown_scene_preset_rejected_with_typed_error() {
        assert!(matches!(
            ScenePreset::parse("not-a-scene"),
            Err(SceneError::InvalidCommand { .. })
        ));
    }
}
