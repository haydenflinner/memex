//! Vulkan uniform and push-constant layouts: std140 and std430.
//!
//! A uniform buffer uses std140. Push constants and storage buffers use
//! std430. The two differ in one rule: under std140 an array element, a
//! matrix column and a struct round their alignment up to 16 bytes. All
//! scalars here are 4 bytes (`u32`, `i32`, `f32`, and `bool` stored as a
//! 32-bit word).
//!
//! [`SlotPacking::place`] is the slot cursor of Makepad's
//! `platform/shader/src/uniform_packing.rs` (MIT License, Copyright (c)
//! 2023 Makepad B.V.). It counts 4-byte slots for the uniform blocks that
//! host code fills.

use crate::ir::{Scalar, Ty};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    Std140,
    Std430,
}

/// The type of one member of a block.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FieldTy {
    /// A 4-byte scalar.
    Scalar,
    /// A vector of 2, 3 or 4 scalars.
    Vec(u32),
    /// A column-major float matrix: `cols` columns of `rows` floats.
    Mat {
        cols: u32,
        rows: u32,
    },
    Array(Box<FieldTy>, u32),
    Struct(Vec<FieldTy>),
}

/// The size, alignment and element stride of a type. The stride is 0 for
/// a type that is not an array or a matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    pub size: u32,
    pub align: u32,
    pub stride: u32,
}

/// The offsets of the members of a block, its size and its alignment.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockLayout {
    pub offsets: Vec<u32>,
    pub size: u32,
    pub align: u32,
}

/// `x` rounded up to a multiple of `a`. An `a` of 0 or 1 leaves `x`.
pub fn round_up(x: u32, a: u32) -> u32 {
    if a <= 1 {
        x
    } else {
        x.div_ceil(a) * a
    }
}

/// The shape of a type under a layout.
pub fn shape(t: &FieldTy, layout: Layout) -> Shape {
    match t {
        FieldTy::Scalar => Shape {
            size: 4,
            align: 4,
            stride: 0,
        },
        FieldTy::Vec(n) => match n {
            0 | 1 => shape(&FieldTy::Scalar, layout),
            2 => Shape {
                size: 8,
                align: 8,
                stride: 0,
            },
            3 => Shape {
                size: 12,
                align: 16,
                stride: 0,
            },
            _ => Shape {
                size: 16,
                align: 16,
                stride: 0,
            },
        },
        FieldTy::Mat { cols, rows } => array_shape(&FieldTy::Vec(*rows), *cols, layout),
        FieldTy::Array(elem, len) => array_shape(elem, *len, layout),
        FieldTy::Struct(fields) => {
            let block = pack_block(fields, layout);
            Shape {
                size: block.size,
                align: block.align,
                stride: 0,
            }
        }
    }
}

/// `len` elements in a row. Under std140 the element alignment rounds up
/// to 16 bytes, so `float[3]` takes 48 bytes there and 12 under std430.
fn array_shape(elem: &FieldTy, len: u32, layout: Layout) -> Shape {
    let e = shape(elem, layout);
    let align = match layout {
        Layout::Std140 => round_up(e.align, 16),
        Layout::Std430 => e.align,
    };
    let stride = round_up(e.size, align);
    Shape {
        size: stride * len,
        align,
        stride,
    }
}

/// Places each member at the next multiple of its alignment. The block's
/// alignment is that of its widest member, rounded up to 16 under std140,
/// and its size is rounded up to that alignment.
pub fn pack_block(fields: &[FieldTy], layout: Layout) -> BlockLayout {
    let mut offsets = Vec::with_capacity(fields.len());
    let mut offset = 0;
    let mut align = 4;
    for f in fields {
        let s = shape(f, layout);
        offset = round_up(offset, s.align);
        offsets.push(offset);
        offset += s.size;
        align = align.max(s.align);
    }
    if layout == Layout::Std140 {
        align = round_up(align, 16);
    }
    BlockLayout {
        offsets,
        size: round_up(offset, align),
        align,
    }
}

/// The block member type of an IR type: a scalar or a vector.
pub fn field_ty_of(ty: Ty) -> Option<FieldTy> {
    if ty.scalar == Scalar::Void {
        return None;
    }
    Some(if ty.lanes <= 1 {
        FieldTy::Scalar
    } else {
        FieldTy::Vec(ty.lanes as u32)
    })
}

/// Makepad's slot placement for the uniform blocks that host code fills.
/// One slot is 4 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotPacking {
    Tight,
    Std140,
    Hlsl,
    Metal,
}

impl SlotPacking {
    /// Places one field of `slots` slots and moves the cursor past it.
    /// Returns the slot offset of the field.
    pub fn place(self, cursor: &mut usize, slots: usize) -> usize {
        let size = if matches!(self, SlotPacking::Metal) && slots == 3 {
            4
        } else {
            slots
        };
        let align = match self {
            SlotPacking::Tight => 1,
            SlotPacking::Hlsl => {
                if slots > 4 || (*cursor & 3) + slots > 4 {
                    4
                } else {
                    1
                }
            }
            SlotPacking::Std140 | SlotPacking::Metal => match size {
                1 => 1,
                2 => 2,
                _ => 4,
            },
        };
        if *cursor % align != 0 {
            *cursor += align - (*cursor % align);
        }
        let offset = *cursor;
        *cursor += size;
        offset
    }
}
