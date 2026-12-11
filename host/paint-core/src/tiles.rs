//! Sparse 256×256 tile storage for infinite-plane RGBA8 (premultiplied) and R8 layers,
//! plus dirty-tile diff snapshots for bounded undo/redo history.

use std::collections::HashMap;

use crate::coord::CanvasRect;
use crate::layer::LayerId;

pub const TILE_SIZE: usize = 256;
pub const TILE_PIXELS: usize = TILE_SIZE * TILE_SIZE;

#[inline]
pub fn tile_coord(world: i32) -> (i32, usize) {
    let ts = TILE_SIZE as i32;
    let tx = world.div_euclid(ts);
    let lx = world.rem_euclid(ts) as usize;
    (tx, lx)
}

/// Sparse 256×256 tile map supporting 4-bpp premultiplied RGBA8 or 1-bpp R8 masks.
#[derive(Debug, Clone)]
pub struct TileStore {
    pub bpp: usize,
    /// Default fill value for unallocated tiles (0 for transparent/black, 255 for opaque mask).
    pub default_byte: u8,
    tiles: HashMap<(i32, i32), Vec<u8>>,
}

impl TileStore {
    pub fn new_rgba() -> Self {
        Self {
            bpp: 4,
            default_byte: 0,
            tiles: HashMap::new(),
        }
    }

    pub fn new_mask(default_byte: u8) -> Self {
        Self {
            bpp: 1,
            default_byte,
            tiles: HashMap::new(),
        }
    }

    pub fn tile_bytes(&self) -> usize {
        TILE_PIXELS * self.bpp
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn clear(&mut self) {
        self.tiles.clear();
    }

    pub fn tile_keys(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.tiles.keys().copied()
    }

    pub fn get_tile(&self, tx: i32, ty: i32) -> Option<&[u8]> {
        self.tiles.get(&(tx, ty)).map(Vec::as_slice)
    }

    pub fn get_tile_mut(&mut self, tx: i32, ty: i32) -> &mut [u8] {
        let len = self.tile_bytes();
        let def = self.default_byte;
        self.tiles
            .entry((tx, ty))
            .or_insert_with(|| vec![def; len])
            .as_mut_slice()
    }

    pub fn set_tile(&mut self, tx: i32, ty: i32, data: Option<Vec<u8>>) {
        match data {
            Some(buf) => {
                debug_assert_eq!(buf.len(), self.tile_bytes());
                self.tiles.insert((tx, ty), buf);
            }
            None => {
                self.tiles.remove(&(tx, ty));
            }
        }
    }

    #[inline]
    pub fn get_pixel_rgba(&self, wx: i32, wy: i32) -> [u8; 4] {
        debug_assert_eq!(self.bpp, 4);
        let (tx, lx) = tile_coord(wx);
        let (ty, ly) = tile_coord(wy);
        if let Some(tile) = self.tiles.get(&(tx, ty)) {
            let off = (ly * TILE_SIZE + lx) * 4;
            [tile[off], tile[off + 1], tile[off + 2], tile[off + 3]]
        } else {
            [self.default_byte; 4]
        }
    }

    #[inline]
    pub fn set_pixel_rgba(&mut self, wx: i32, wy: i32, px: [u8; 4]) {
        debug_assert_eq!(self.bpp, 4);
        let (tx, lx) = tile_coord(wx);
        let (ty, ly) = tile_coord(wy);
        let tile = self.get_tile_mut(tx, ty);
        let off = (ly * TILE_SIZE + lx) * 4;
        tile[off..off + 4].copy_from_slice(&px);
    }

    #[inline]
    pub fn get_mask(&self, wx: i32, wy: i32) -> u8 {
        debug_assert_eq!(self.bpp, 1);
        let (tx, lx) = tile_coord(wx);
        let (ty, ly) = tile_coord(wy);
        if let Some(tile) = self.tiles.get(&(tx, ty)) {
            tile[ly * TILE_SIZE + lx]
        } else {
            self.default_byte
        }
    }

    #[inline]
    pub fn set_mask(&mut self, wx: i32, wy: i32, v: u8) {
        debug_assert_eq!(self.bpp, 1);
        let (tx, lx) = tile_coord(wx);
        let (ty, ly) = tile_coord(wy);
        let tile = self.get_tile_mut(tx, ty);
        tile[ly * TILE_SIZE + lx] = v;
    }

    /// Read a contiguous rectangle `(ox, oy, w, h)` into a flat buffer.
    pub fn read_rect(&self, ox: i32, oy: i32, w: u32, h: u32) -> Vec<u8> {
        let wi = w as usize;
        let hi = h as usize;
        let mut out = vec![self.default_byte; wi * hi * self.bpp];
        if wi == 0 || hi == 0 || self.tiles.is_empty() {
            return out;
        }
        let ts = TILE_SIZE as i32;
        let tx0 = ox.div_euclid(ts);
        let ty0 = oy.div_euclid(ts);
        let tx1 = (ox + w as i32 - 1).div_euclid(ts);
        let ty1 = (oy + h as i32 - 1).div_euclid(ts);
        let bpp = self.bpp;

        for ty in ty0..=ty1 {
            let tile_y0 = ty * ts;
            let y_start = oy.max(tile_y0);
            let y_end = (oy + h as i32).min(tile_y0 + ts);
            for tx in tx0..=tx1 {
                let Some(tile) = self.tiles.get(&(tx, ty)) else {
                    continue;
                };
                let tile_x0 = tx * ts;
                let x_start = ox.max(tile_x0);
                let x_end = (ox + w as i32).min(tile_x0 + ts);
                let row_px = (x_end - x_start) as usize;
                let row_bytes = row_px * bpp;
                let src_lx = (x_start - tile_x0) as usize;
                let dst_lx = (x_start - ox) as usize;
                for wy in y_start..y_end {
                    let sly = (wy - tile_y0) as usize;
                    let dly = (wy - oy) as usize;
                    let soff = (sly * TILE_SIZE + src_lx) * bpp;
                    let doff = (dly * wi + dst_lx) * bpp;
                    out[doff..doff + row_bytes].copy_from_slice(&tile[soff..soff + row_bytes]);
                }
            }
        }
        out
    }

    /// Write a flat buffer into rectangle `(ox, oy, w, h)`.
    pub fn write_rect(&mut self, ox: i32, oy: i32, w: u32, h: u32, src: &[u8]) {
        let wi = w as usize;
        let hi = h as usize;
        if wi == 0 || hi == 0 {
            return;
        }
        debug_assert!(src.len() >= wi * hi * self.bpp);
        let ts = TILE_SIZE as i32;
        let tx0 = ox.div_euclid(ts);
        let ty0 = oy.div_euclid(ts);
        let tx1 = (ox + w as i32 - 1).div_euclid(ts);
        let ty1 = (oy + h as i32 - 1).div_euclid(ts);
        let bpp = self.bpp;

        for ty in ty0..=ty1 {
            let tile_y0 = ty * ts;
            let y_start = oy.max(tile_y0);
            let y_end = (oy + h as i32).min(tile_y0 + ts);
            for tx in tx0..=tx1 {
                let tile_x0 = tx * ts;
                let x_start = ox.max(tile_x0);
                let x_end = (ox + w as i32).min(tile_x0 + ts);
                let row_px = (x_end - x_start) as usize;
                let row_bytes = row_px * bpp;
                let dst_lx = (x_start - tile_x0) as usize;
                let src_lx = (x_start - ox) as usize;
                let tile = self.get_tile_mut(tx, ty);
                for wy in y_start..y_end {
                    let dly = (wy - tile_y0) as usize;
                    let sly = (wy - oy) as usize;
                    let soff = (sly * wi + src_lx) * bpp;
                    let doff = (dly * TILE_SIZE + dst_lx) * bpp;
                    tile[doff..doff + row_bytes].copy_from_slice(&src[soff..soff + row_bytes]);
                }
            }
        }
    }

    /// Fill a rectangle with a single RGBA8 pixel (premultiplied).
    pub fn fill_rect_rgba(&mut self, ox: i32, oy: i32, w: u32, h: u32, px: [u8; 4]) {
        debug_assert_eq!(self.bpp, 4);
        if w == 0 || h == 0 {
            return;
        }
        let mut row = Vec::with_capacity(w as usize * 4);
        for _ in 0..w {
            row.extend_from_slice(&px);
        }
        let ts = TILE_SIZE as i32;
        let tx0 = ox.div_euclid(ts);
        let ty0 = oy.div_euclid(ts);
        let tx1 = (ox + w as i32 - 1).div_euclid(ts);
        let ty1 = (oy + h as i32 - 1).div_euclid(ts);
        for ty in ty0..=ty1 {
            let tile_y0 = ty * ts;
            let y_start = oy.max(tile_y0);
            let y_end = (oy + h as i32).min(tile_y0 + ts);
            for tx in tx0..=tx1 {
                let tile_x0 = tx * ts;
                let x_start = ox.max(tile_x0);
                let x_end = (ox + w as i32).min(tile_x0 + ts);
                let row_bytes = (x_end - x_start) as usize * 4;
                let dst_lx = (x_start - tile_x0) as usize;
                let tile = self.get_tile_mut(tx, ty);
                for wy in y_start..y_end {
                    let dly = (wy - tile_y0) as usize;
                    let doff = (dly * TILE_SIZE + dst_lx) * 4;
                    tile[doff..doff + row_bytes].copy_from_slice(&row[..row_bytes]);
                }
            }
        }
    }

    /// Tight plane-coordinate bounding box of non-transparent pixels (RGBA8) or non-zero bytes (R8).
    pub fn content_bounds(&self) -> Option<CanvasRect> {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let ts = TILE_SIZE as i32;

        for (&(tx, ty), buf) in &self.tiles {
            let base_x = tx * ts;
            let base_y = ty * ts;
            if self.bpp == 4 {
                for ly in 0..TILE_SIZE {
                    let row_off = ly * TILE_SIZE * 4;
                    for lx in 0..TILE_SIZE {
                        if buf[row_off + lx * 4 + 3] > 0 {
                            let wx = base_x + lx as i32;
                            let wy = base_y + ly as i32;
                            min_x = min_x.min(wx);
                            min_y = min_y.min(wy);
                            max_x = max_x.max(wx);
                            max_y = max_y.max(wy);
                        }
                    }
                }
            } else {
                for ly in 0..TILE_SIZE {
                    let row_off = ly * TILE_SIZE;
                    for lx in 0..TILE_SIZE {
                        if buf[row_off + lx] != self.default_byte {
                            let wx = base_x + lx as i32;
                            let wy = base_y + ly as i32;
                            min_x = min_x.min(wx);
                            min_y = min_y.min(wy);
                            max_x = max_x.max(wx);
                            max_y = max_y.max(wy);
                        }
                    }
                }
            }
        }

        if min_x <= max_x && min_y <= max_y {
            Some(CanvasRect::from_xywh(
                min_x,
                min_y,
                (max_x - min_x + 1) as u32,
                (max_y - min_y + 1) as u32,
            ))
        } else {
            None
        }
    }
}

/// Dirty-tile diff entry for undo/redo on a single raster layer or mask.
#[derive(Debug, Clone)]
pub struct TileDiffEntry {
    pub layer_id: LayerId,
    pub is_mask: bool,
    pub before: HashMap<(i32, i32), Option<Vec<u8>>>,
    pub after: HashMap<(i32, i32), Option<Vec<u8>>>,
}

/// Captures pre-edit tiles lazily before mutation so strokes only pay for touched tiles.
#[derive(Debug, Clone)]
pub struct DirtyTileRecorder {
    pub layer_id: LayerId,
    pub is_mask: bool,
    before: HashMap<(i32, i32), Option<Vec<u8>>>,
}

impl DirtyTileRecorder {
    pub fn new(layer_id: LayerId, is_mask: bool) -> Self {
        Self {
            layer_id,
            is_mask,
            before: HashMap::new(),
        }
    }

    pub fn touch_tile(&mut self, store: &TileStore, tx: i32, ty: i32) {
        self.before
            .entry((tx, ty))
            .or_insert_with(|| store.get_tile(tx, ty).map(|s| s.to_vec()));
    }

    pub fn touch_rect(&mut self, store: &TileStore, ox: i32, oy: i32, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        let ts = TILE_SIZE as i32;
        let tx0 = ox.div_euclid(ts);
        let ty0 = oy.div_euclid(ts);
        let tx1 = (ox + w as i32 - 1).div_euclid(ts);
        let ty1 = (oy + h as i32 - 1).div_euclid(ts);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                self.touch_tile(store, tx, ty);
            }
        }
    }

    pub fn finish(self, store: &TileStore) -> Option<TileDiffEntry> {
        if self.before.is_empty() {
            return None;
        }
        let mut after = HashMap::with_capacity(self.before.len());
        for &key in self.before.keys() {
            after.insert(key, store.get_tile(key.0, key.1).map(|s| s.to_vec()));
        }
        Some(TileDiffEntry {
            layer_id: self.layer_id,
            is_mask: self.is_mask,
            before: self.before,
            after,
        })
    }
}

/// Bounded undo/redo stack over dirty-tile diffs.
#[derive(Debug, Default)]
pub struct HistoryStack {
    undo: Vec<TileDiffEntry>,
    redo: Vec<TileDiffEntry>,
    max_entries: usize,
}

impl HistoryStack {
    pub fn new(max_entries: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn push(&mut self, entry: TileDiffEntry) {
        self.redo.clear();
        self.undo.push(entry);
        if self.undo.len() > self.max_entries {
            self.undo.remove(0);
        }
    }

    pub fn pop_undo(&mut self) -> Option<TileDiffEntry> {
        let entry = self.undo.pop()?;
        self.redo.push(entry.clone());
        Some(entry)
    }

    pub fn pop_redo(&mut self) -> Option<TileDiffEntry> {
        let entry = self.redo.pop()?;
        self.undo.push(entry.clone());
        Some(entry)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}
