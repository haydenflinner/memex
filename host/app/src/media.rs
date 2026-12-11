//! Decode dropped or pasted pictures. PDF is rasterized on macOS via Preview.

use std::io::Cursor;
use std::path::Path;
use std::process::Command;

#[derive(Clone)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Raster {
    pub fn blank() -> Self {
        Self {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.rgba.is_empty()
    }
}

/// Isolated mask composites as opaque grayscale. Selection reads alpha.
pub fn luma_to_alpha(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        px[3] = px[0];
        px[0] = 255;
        px[1] = 255;
        px[2] = 255;
    }
}

/// Drop fully transparent edges so a canvas-sized snapshot stores the ink.
pub fn trim_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<(u32, u32, i32, i32, Vec<u8>)> {
    if width == 0 || height == 0 {
        return None;
    }
    let w = width as usize;
    let h = height as usize;
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    for y in 0..h {
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x > max_x {
        return None;
    }
    let tw = max_x - min_x + 1;
    let th = max_y - min_y + 1;
    let mut out = vec![0u8; tw * th * 4];
    for y in 0..th {
        let src = ((min_y + y) * w + min_x) * 4;
        let dst = y * tw * 4;
        out[dst..dst + tw * 4].copy_from_slice(&rgba[src..src + tw * 4]);
    }
    Some((tw as u32, th as u32, min_x as i32, min_y as i32, out))
}

pub fn load_path(path: &Path) -> Result<Raster, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "tif" | "tiff" | "bmp" => load_image(path),
        "pdf" => load_pdf(path),
        _ => Err(format!("not a picture ({ext})")),
    }
}

pub fn load_image(path: &Path) -> Result<Raster, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    decode_bytes(&bytes)
}

pub fn decode_bytes(bytes: &[u8]) -> Result<Raster, String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let rgba = img.to_rgba8();
    Ok(Raster {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

pub fn decode_raw(width: u32, height: u32, bytes: &[u8]) -> Result<Raster, String> {
    let need = width as usize * height as usize * 4;
    if bytes.len() < need {
        return Err("clipboard image was truncated".into());
    }
    Ok(Raster {
        width,
        height,
        rgba: bytes[..need].to_vec(),
    })
}

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| "rgba did not match width×height".to_string())?;
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

/// Bilinear resample to `w`×`h`. Media clips keep their source blob and a
/// display size; loading resamples when a resize changed them apart.
pub fn resize_raster(src: &Raster, w: u32, h: u32) -> Raster {
    let Some(img) = image::RgbaImage::from_raw(src.width, src.height, src.rgba.clone()) else {
        return Raster::blank();
    };
    let out = image::imageops::resize(
        &img,
        w.max(1),
        h.max(1),
        image::imageops::FilterType::Triangle,
    );
    Raster {
        width: out.width(),
        height: out.height(),
        rgba: out.into_raw(),
    }
}

fn load_pdf(path: &Path) -> Result<Raster, String> {
    #[cfg(target_os = "macos")]
    {
        return load_pdf_preview(path);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Err("PDF paste needs Preview (macOS) for now — drop a PNG of the page".into())
    }
}

#[cfg(target_os = "macos")]
fn load_pdf_preview(path: &Path) -> Result<Raster, String> {
    let dir = std::env::temp_dir().join(format!("lit-pdf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let status = Command::new("qlmanage")
        .args(["-t", "-s", "1600", "-o"])
        .arg(&dir)
        .arg(path)
        .status()
        .map_err(|e| format!("qlmanage: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err("Preview could not rasterize this PDF".into());
    }
    let stem = path.file_name().and_then(|s| s.to_str()).unwrap_or("page");
    let png = dir.join(format!("{stem}.png"));
    let raster = load_image(&png);
    let _ = std::fs::remove_dir_all(&dir);
    raster
}

pub fn is_picture(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "tif" | "tiff" | "bmp" | "pdf"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_magic_is_a_picture() {
        assert!(is_picture("png"));
        assert!(is_picture("pdf"));
        assert!(!is_picture("loro"));
    }

    #[test]
    fn encode_png_round_trips() {
        let rgba = [255u8, 128, 0, 255];
        let png = encode_png(1, 1, &rgba).unwrap();
        let back = decode_bytes(&png).unwrap();
        assert_eq!(back.width, 1);
        assert_eq!(back.height, 1);
        assert_eq!(back.rgba, rgba);
    }

    #[test]
    fn trim_drops_empty_edges() {
        let mut rgba = vec![0u8; 4 * 4 * 4];
        rgba[4 * 5 + 3] = 200;
        rgba[4 * 5] = 10;
        let (w, h, x, y, out) = trim_rgba(4, 4, &rgba).unwrap();
        assert_eq!((w, h, x, y), (1, 1, 1, 1));
        assert_eq!(out[3], 200);
        luma_to_alpha(&mut rgba[4 * 5..4 * 6]);
        assert_eq!(rgba[4 * 5 + 3], 10);
    }
}
