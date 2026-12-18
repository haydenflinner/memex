//! MIT/Apache-2.0 native paint engine (`paint-core`).
//!
//! Shares the preflight-verified Shokado/Bento WGSL compute shaders from
//! `host/web/memex/paint/shaders_baked.lina` (compiled to Apple Metal AIR on macOS/iOS,
//! Vulkan/DX12 elsewhere) alongside a bit-compatible CPU rasterizer fallback.

pub mod blend;
pub mod brush;
pub mod coord;
pub mod document;
pub mod engine;
pub mod feather;
pub mod filters;
pub mod flood;
pub mod gpu;
pub mod io;
pub mod layer;
pub mod layout_cache;
pub mod slug;
pub mod tiles;
pub mod transform;

pub use blend::BlendMode;
pub use brush::{BrushMode, BrushPreset, BrushState, DabStamp, SymmetryMode};
pub use coord::{CanvasRect, Point2i, MAX_CANVAS_DIM};
pub use document::MoveTarget;
pub use engine::types::{ExportImage, StrokeOp};
pub use engine::PaintEngine;
pub use filters::{FilterKind, VeilKind};
pub use flood::SelectionMode;
pub use gpu::context::GpuContext;
pub use gpu::overlay::OverlayPrimitive;
pub use layer::{
    LayerId, ObjectId, ObjectSource, TextObjectInfo, TextProps, TextStyle, VectorObject,
};
pub use transform::Transform;
