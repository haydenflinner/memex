//! Stroke operation input and exported image result types.

#[derive(Debug, Clone, Copy)]
pub enum StrokeOp {
    BrushStroke {
        x: f32,
        y: f32,
        pressure: f32,
        x_tilt: f32,
        y_tilt: f32,
        rotation: f32,
        tangential_pressure: f32,
        time_ms: f64,
    },
}

/// Straight RGBA8 image returned by `PaintEngine::poll_export_result`.
#[derive(Debug, Clone)]
pub struct ExportImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
