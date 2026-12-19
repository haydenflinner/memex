//! The Vulkan pick variant: a fragment shader that writes a 24-bit ID as
//! RGB, for hit tests on Android, Linux and Quest.
//!
//! The host draws the pick pass into an RGBA8 target and reads one pixel
//! under the pointer. Red holds bits 0 to 7 of the ID, green bits 8 to 15
//! and blue bits 16 to 23. ID 0 means "nothing": the shader discards it.
//! A draw item can carry an ID twin texture, which holds the IDs of its
//! children in the same encoding. The shader reads the twin at the
//! fragment and at its four neighbours, in a fixed order, and takes the
//! first ID that is not 0. The neighbours make a thin child (a one-pixel
//! line) easy to hit.
//!
//! The design follows `platform/shader/src/shader_ir_pick.rs` of Makepad
//! (MIT License, Copyright (c) 2023 Makepad B.V.): coverage and discard,
//! 24-bit IDs, sampled ID twins and the five neighbouring texels.

use crate::ir::{BinOp, BlockKind, Expr, Function, Io, IoKind, Module, Scalar, Stage, Stmt, Ty};
use crate::lower::{lower_entry, LowerError};

/// The width of a pick ID.
pub const PICK_ID_BITS: u32 = 24;
/// The largest pick ID.
pub const PICK_ID_MAX: u32 = (1 << PICK_ID_BITS) - 1;
/// The fragment and its four neighbours, in the order the shader reads
/// them.
pub const NEIGHBOR_OFFSETS: [[i32; 2]; 5] = [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]];
/// A fragment whose coverage is below this value is not a hit.
pub const COVERAGE_THRESHOLD: f32 = 0.1;

// r[impl shokado.spirv.pick-id]
/// The RGB bytes of an ID, red first. `None` for an ID wider than 24 bits.
pub fn encode_rgb(id: u32) -> Option<[u8; 3]> {
    if id > PICK_ID_MAX {
        return None;
    }
    Some([
        (id & 0xff) as u8,
        ((id >> 8) & 0xff) as u8,
        ((id >> 16) & 0xff) as u8,
    ])
}

/// The ID of three RGB bytes.
pub fn decode_rgb(rgb: [u8; 3]) -> u32 {
    rgb[0] as u32 | (rgb[1] as u32) << 8 | (rgb[2] as u32) << 16
}

/// The colour that the shader writes for an ID: each byte over 255, and
/// alpha 1.
pub fn encode_unorm(id: u32) -> Option<[f32; 4]> {
    let [r, g, b] = encode_rgb(id)?;
    Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0])
}

/// The ID that the shader reads back from a texel: each lane times 255,
/// plus one half, to an integer, masked to a byte.
pub fn decode_unorm(c: [f32; 4]) -> u32 {
    let byte = |v: f32| ((v * 255.0 + 0.5).clamp(0.0, 4_294_967_040.0) as u32) & 0xff;
    byte(c[0]) | byte(c[1]) << 8 | byte(c[2]) << 16
}

// r[impl shokado.spirv.pick-variant]
/// The first ID that is not 0 at `(x, y)` and its neighbours, with each
/// coordinate clamped into the `width` by `height` twin texture.
pub fn first_hit(read: impl Fn(i32, i32) -> u32, x: i32, y: i32, width: i32, height: i32) -> u32 {
    for [dx, dy] in NEIGHBOR_OFFSETS {
        let cx = (x + dx).clamp(0, (width - 1).max(0));
        let cy = (y + dy).clamp(0, (height - 1).max(0));
        let id = read(cx, cy);
        if id != 0 {
            return id;
        }
    }
    0
}

/// What the pick shader writes, as a CPU model: `None` when it discards.
/// A child ID from the twin wins over the draw ID when the mask is not 0.
pub fn pick_reference(draw_id: u32, mask: u32, coverage: f32, child: u32) -> Option<[f32; 4]> {
    let id = (if mask != 0 && child != 0 {
        child
    } else {
        draw_id
    }) & PICK_ID_MAX;
    if coverage < COVERAGE_THRESHOLD || id == 0 {
        return None;
    }
    encode_unorm(id)
}

/// The pick fragment shader as IR.
///
/// - Uniform block `PickParams` at `binding`: `draw_id`, `mask`,
///   `size_x`, `size_y`.
/// - The ID twin texture at `binding + 1`.
/// - Input 0: the fragment coordinate. Input 1: the coverage of the
///   colour pass at location 0.
/// - Output 0: the encoded ID at location 0.
pub fn pick_module(binding: u32) -> Module {
    let mut m = Module::new();
    let params = m.add_uniform(
        "PickParams",
        binding,
        BlockKind::Uniform,
        vec![
            ("draw_id".to_string(), Ty::U32),
            ("mask".to_string(), Ty::U32),
            ("size_x".to_string(), Ty::I32),
            ("size_y".to_string(), Ty::I32),
        ],
    );
    let twin = m.add_texture("pick_twin", binding + 1);
    let mut f = Function::entry("pick_main", Stage::Fragment);
    if let Some(e) = f.entry.as_mut() {
        e.inputs.push(Io {
            name: "frag_coord".to_string(),
            kind: IoKind::FragCoord,
            ty: Ty::VEC4,
        });
        e.inputs.push(Io {
            name: "coverage".to_string(),
            kind: IoKind::Location(0),
            ty: Ty::F32,
        });
        e.outputs.push(Io {
            name: "pick_rgba".to_string(),
            kind: IoKind::Location(0),
            ty: Ty::VEC4,
        });
    }
    let slot = f.local(Ty::U32);
    let zero_u = f.u32(0);
    f.body.push(Stmt::Store {
        local: slot,
        value: zero_u,
    });

    // The twin: the fragment and its neighbours, first ID that is not 0.
    let mask = f.push(
        Expr::UniformField {
            block: params,
            field: 1,
        },
        Ty::U32,
    );
    let has_twin = f.bin(BinOp::Neq, mask, zero_u);
    let frag = f.push(Expr::Input(0), Ty::VEC4);
    let fx = f.extract(frag, 0);
    let fy = f.extract(frag, 1);
    let x = f.convert(fx, Scalar::I32);
    let y = f.convert(fy, Scalar::I32);
    let size_x = f.push(
        Expr::UniformField {
            block: params,
            field: 2,
        },
        Ty::I32,
    );
    let size_y = f.push(
        Expr::UniformField {
            block: params,
            field: 3,
        },
        Ty::I32,
    );
    let one = f.i32(1);
    let zero_i = f.i32(0);
    let high_x = f.bin(BinOp::Sub, size_x, one);
    let high_y = f.bin(BinOp::Sub, size_y, one);
    // Pin the coordinates once, before the five branches that read them.
    let mut sample = vec![
        Stmt::Eval(x),
        Stmt::Eval(y),
        Stmt::Eval(high_x),
        Stmt::Eval(high_y),
    ];
    for [dx, dy] in NEIGHBOR_OFFSETS {
        let ddx = f.i32(dx);
        let ddy = f.i32(dy);
        let ax = f.bin(BinOp::Add, x, ddx);
        let ay = f.bin(BinOp::Add, y, ddy);
        let cx = f.push(Expr::Clamp(ax, zero_i, high_x), Ty::I32);
        let cy = f.push(Expr::Clamp(ay, zero_i, high_y), Ty::I32);
        let texel = f.push(
            Expr::TexelFetch {
                texture: twin,
                x: cx,
                y: cy,
            },
            Ty::VEC4,
        );
        let mut id = f.u32(0);
        for lane in 0..3u32 {
            let c = f.extract(texel, lane);
            let scale = f.f32(255.0);
            let half = f.f32(0.5);
            let scaled = f.bin(BinOp::Mul, c, scale);
            let rounded = f.bin(BinOp::Add, scaled, half);
            let byte = f.convert(rounded, Scalar::U32);
            let low = f.u32(0xff);
            let byte = f.bin(BinOp::BitAnd, byte, low);
            let shift = f.u32(lane * 8);
            let shifted = f.bin(BinOp::Shl, byte, shift);
            id = f.bin(BinOp::BitOr, id, shifted);
        }
        let current = f.load(slot);
        let empty = f.bin(BinOp::Eq, current, zero_u);
        sample.push(Stmt::If {
            cond: empty,
            then: vec![Stmt::Store {
                local: slot,
                value: id,
            }],
            els: Vec::new(),
        });
    }
    f.body.push(Stmt::If {
        cond: has_twin,
        then: sample,
        els: Vec::new(),
    });

    // The ID: a child from the twin, else the draw's own.
    let child = f.load(slot);
    let draw = f.push(
        Expr::UniformField {
            block: params,
            field: 0,
        },
        Ty::U32,
    );
    let found = f.bin(BinOp::Neq, child, zero_u);
    let chosen = f.select(found, child, draw);
    let id_mask = f.u32(PICK_ID_MAX);
    let pid = f.bin(BinOp::BitAnd, chosen, id_mask);

    // Discard a fragment with low coverage or no ID.
    let coverage = f.push(Expr::Input(1), Ty::F32);
    let threshold = f.f32(COVERAGE_THRESHOLD);
    let thin = f.bin(BinOp::Lt, coverage, threshold);
    let none = f.bin(BinOp::Eq, pid, zero_u);
    let drop = f.bin(BinOp::LogicOr, thin, none);
    f.body.push(Stmt::If {
        cond: drop,
        then: vec![Stmt::Discard],
        els: Vec::new(),
    });

    // Red, green, blue: one byte each, over 255.
    let mut lanes = Vec::new();
    for k in 0..3u32 {
        let shift = f.u32(k * 8);
        let shifted = f.bin(BinOp::Shr, pid, shift);
        let low = f.u32(0xff);
        let byte = f.bin(BinOp::BitAnd, shifted, low);
        let value = f.convert(byte, Scalar::F32);
        let scale = f.f32(255.0);
        lanes.push(f.bin(BinOp::Div, value, scale));
    }
    lanes.push(f.f32(1.0));
    let color = f.construct(lanes);
    f.body.push(Stmt::Output {
        index: 0,
        value: color,
    });
    f.body.push(Stmt::Return(None));
    m.add_function(f);
    m
}

/// The SPIR-V 1.3 words of the pick fragment shader.
pub fn pick_spirv(binding: u32) -> Result<Vec<u32>, LowerError> {
    let m = pick_module(binding);
    lower_entry(&m, 0)
}
