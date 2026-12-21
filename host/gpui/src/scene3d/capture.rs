//! Lossless RGBA8 PNG writer and JSON frame-time telemetry serializer for
//! headless native Shokado 3D captures.

use crate::scene3d::renderer::FrameTelemetry;
use crate::scene3d::SceneError;
use std::fs;
use std::path::Path;

/// Encode tightly packed RGBA8 pixels (`width * height * 4` bytes) into a PNG buffer.
// r[impl scene3d.native.headless-capture]
pub fn encode_rgba8_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, SceneError> {
    if width == 0 || height == 0 {
        return Err(SceneError::Readback {
            detail: format!("invalid PNG dimensions {width}x{height}"),
        });
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| SceneError::Readback {
            detail: "PNG pixel byte length overflow".into(),
        })?;
    if rgba.len() != expected {
        return Err(SceneError::Readback {
            detail: format!(
                "RGBA8 buffer length mismatch: got {} B, expected {expected} B for {width}x{height}",
                rgba.len()
            ),
        });
    }

    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| SceneError::Io {
            detail: format!("png header: {e}"),
        })?;
        writer.write_image_data(rgba).map_err(|e| SceneError::Io {
            detail: format!("png write_image_data: {e}"),
        })?;
    }
    Ok(out)
}

/// Write tightly packed RGBA8 pixels to `path` as a PNG file.
pub fn write_png_file(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), SceneError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| SceneError::Io {
                detail: format!("create_dir_all {}: {e}", parent.display()),
            })?;
        }
    }
    let bytes = encode_rgba8_png(width, height, rgba)?;
    fs::write(path, bytes).map_err(|e| SceneError::Io {
        detail: format!("write {}: {e}", path.display()),
    })
}

/// Write a pretty-printed JSON [`FrameTelemetry`] report to `path`.
// r[impl scene3d.native.headless-capture]
pub fn write_telemetry_json(path: &Path, telemetry: &FrameTelemetry) -> Result<(), SceneError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| SceneError::Io {
                detail: format!("create_dir_all {}: {e}", parent.display()),
            })?;
        }
    }
    let json = serde_json::to_string_pretty(telemetry).map_err(|e| SceneError::Io {
        detail: format!("serialize telemetry: {e}"),
    })?;
    fs::write(path, json).map_err(|e| SceneError::Io {
        detail: format!("write {}: {e}", path.display()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify scene3d.native.headless-capture]
    #[test]
    fn png_encoder_writes_valid_png_signature_and_rejects_mismatched_buffer() {
        let rgba = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let png_bytes = encode_rgba8_png(2, 2, &rgba).expect("encode 2x2 PNG");
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(matches!(
            encode_rgba8_png(2, 2, &[0u8; 4]),
            Err(SceneError::Readback { .. })
        ));
    }
}
