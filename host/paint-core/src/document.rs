//! Document layer tree structures and layer ordering targets.

use crate::blend::BlendMode;
use crate::layer::{LayerId, VectorObject};
use crate::tiles::TileStore;

/// Layer reorder target relative to another layer in z-order (bottom → top).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveTarget {
    /// Place immediately below `target` (renders before `target`).
    Before(LayerId),
    /// Place immediately above `target` (renders after `target`).
    After(LayerId),
    /// Place inside a group layer (appended to top of group).
    Into(LayerId),
}

#[derive(Debug, Clone)]
pub struct MaskData {
    pub id: LayerId,
    pub host: LayerId,
    pub name: String,
    pub visible: bool,
    pub tiles: TileStore,
}

#[derive(Debug, Clone)]
pub enum LayerContent {
    Raster(TileStore),
    Vector(Vec<VectorObject>),
    Group,
}

#[derive(Debug, Clone)]
pub struct LayerNode {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub mask_id: Option<LayerId>,
    pub content: LayerContent,
}

impl LayerNode {
    pub fn new_raster(id: LayerId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            mask_id: None,
            content: LayerContent::Raster(TileStore::new_rgba()),
        }
    }

    pub fn new_vector(id: LayerId, name: impl Into<String>, objects: Vec<VectorObject>) -> Self {
        Self {
            id,
            name: name.into(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            mask_id: None,
            content: LayerContent::Vector(objects),
        }
    }
}
