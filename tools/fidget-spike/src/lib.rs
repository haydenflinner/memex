//! Thinnest fidget binding: a shape arrives as fidget's SSA text format
//! (the `.vm` files), leaves as numbers or RGBA bytes. Single thread, VM only.
use fidget::{
    context::Context,
    raster::voxel,
    render::{CancelToken, VoxelSize},
    shape::BoundShape,
    vm::VmShape,
};
use wasm_bindgen::prelude::*;

fn shape(text: &str) -> Result<VmShape, String> {
    let (ctx, root) =
        Context::from_text(text.as_bytes()).map_err(|e| format!("{e}"))?;
    VmShape::new(&ctx, root).map_err(|e| format!("{e}"))
}

/// Number of tape instructions after parse + compile (sanity check).
#[wasm_bindgen]
pub fn tape_len(text: &str) -> Result<usize, String> {
    Ok(shape(text)?.size())
}

/// Brute force: evaluate an n x n grid on z = 0 over [-1, 1]^2 with the float
/// slice evaluator. No interval pruning. Returns the distances.
#[wasm_bindgen]
pub fn eval_grid(text: &str, n: usize) -> Result<Vec<f32>, String> {
    let s = shape(text)?;
    let tape = s.float_slice_tape(Default::default());
    let mut eval = VmShape::new_float_slice_eval();
    let mut xs = Vec::with_capacity(n * n);
    let mut ys = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            xs.push(-1.0 + 2.0 * (i as f32 + 0.5) / n as f32);
            ys.push(1.0 - 2.0 * (j as f32 + 0.5) / n as f32);
        }
    }
    let zs = vec![0.0f32; n * n];
    let mut out = Vec::with_capacity(n * n);
    // fidget's VM evaluates slices of at most 256 points per call
    for k in (0..n * n).step_by(256) {
        let e = (k + 256).min(n * n);
        let r = eval
            .eval(&tape, &xs[k..e], &ys[k..e], &zs[k..e])
            .map_err(|e| format!("{e}"))?;
        out.extend_from_slice(r);
    }
    Ok(out)
}

/// fidget's own 3D renderer (interval pruning + tape simplification),
/// single thread. Returns size*size RGBA: normal-shaded, black background.
#[wasm_bindgen]
pub fn render_normals(text: &str, size: u32) -> Result<Vec<u8>, String> {
    let s = shape(text)?;
    let cfg = voxel::RenderConfig::from_size(VoxelSize::from(size));
    let eval = voxel::EvalConfig {
        tile_sizes: None,
        threads: None,
        cancel: CancelToken::new(),
    };
    let b = BoundShape::try_from(s).map_err(|e| format!("{e}"))?;
    let img = voxel::render(b, &cfg, &eval).ok_or("cancelled")?;
    Ok(img
        .into_iter()
        .flat_map(|p| {
            let [r, g, b] = if p.depth > 0 { p.to_color() } else { [0; 3] };
            [r, g, b, 255]
        })
        .collect())
}

/// Depth-only variant of `render_normals`: one byte per pixel.
#[wasm_bindgen]
pub fn render_depth(text: &str, size: u32) -> Result<Vec<u8>, String> {
    let s = shape(text)?;
    let cfg = voxel::RenderConfig::from_size(VoxelSize::from(size));
    let eval = voxel::EvalConfig {
        tile_sizes: None,
        threads: None,
        cancel: CancelToken::new(),
    };
    let b = BoundShape::try_from(s).map_err(|e| format!("{e}"))?;
    let img = voxel::render(b, &cfg, &eval).ok_or("cancelled")?;
    Ok(img
        .into_iter()
        .map(|p| (p.depth as u64 * 255 / size as u64) as u8)
        .collect())
}
