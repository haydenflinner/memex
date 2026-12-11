//! PNG encode/decode and ZIP/JSON layer archive I/O (MIT OR Apache-2.0).
//! Uses `png`, `flate2`, `crc32fast`, and `serde_json` — zero AGPL provenance.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};

use crate::blend::{premul_rgba8, unpremul_rgba8, BlendMode};
use crate::coord::CanvasRect;

/// Encode straight RGBA8 pixels to PNG bytes.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("cannot encode zero-sized PNG".into());
    }
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() < expected {
        return Err(format!(
            "RGBA buffer too small: got {}, need {expected}",
            rgba.len()
        ));
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png header: {e}"))?;
        writer
            .write_image_data(&rgba[..expected])
            .map_err(|e| format!("png write: {e}"))?;
    }
    Ok(out)
}

/// Decode PNG bytes to `(width, height, straight_rgba8)`.
pub fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("png info: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("png frame: {e}"))?;
    let raw = &buf[..info.buffer_size()];
    let px = (info.width as usize) * (info.height as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(px * 4);
            for c in raw.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(px * 4);
            for c in raw.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(px * 4);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return Err("unexpected indexed PNG after EXPAND".into()),
    };
    Ok((info.width, info.height, rgba))
}

// ---- PKZIP Store + Deflate writer & reader ------------------------------

struct ZipEntryMeta {
    name: Vec<u8>,
    method: u16,
    crc: u32,
    comp_size: u32,
    uncomp_size: u32,
    local_offset: u32,
}

/// Write a standard PKZIP archive from `(path, bytes)` entries using DEFLATE compression.
pub fn write_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut metas = Vec::with_capacity(entries.len());

    for &(name, data) in entries {
        let local_offset = out.len() as u32;
        let crc = crc32fast::hash(data);
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data)
            .map_err(|e| format!("zip deflate {name}: {e}"))?;
        let compressed = enc
            .finish()
            .map_err(|e| format!("zip deflate finish {name}: {e}"))?;
        let (method, payload) = if compressed.len() < data.len() {
            (8u16, compressed.as_slice())
        } else {
            (0u16, data)
        };
        let name_bytes = name.as_bytes();

        // Local file header (PK\x03\x04)
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        metas.push(ZipEntryMeta {
            name: name_bytes.to_vec(),
            method,
            crc,
            comp_size: payload.len() as u32,
            uncomp_size: data.len() as u32,
            local_offset,
        });
    }

    let cd_offset = out.len() as u32;
    for m in &metas {
        // Central directory header (PK\x01\x02)
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&m.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&m.crc.to_le_bytes());
        out.extend_from_slice(&m.comp_size.to_le_bytes());
        out.extend_from_slice(&m.uncomp_size.to_le_bytes());
        out.extend_from_slice(&(m.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out.extend_from_slice(&0u16.to_le_bytes()); // disk number
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&m.local_offset.to_le_bytes());
        out.extend_from_slice(&m.name);
    }
    let cd_size = out.len() as u32 - cd_offset;

    // End of central directory record (PK\x05\x06)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(metas.len() as u16).to_le_bytes());
    out.extend_from_slice(&(metas.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

fn read_u16_le(b: &[u8], off: usize) -> Result<u16, String> {
    let s: [u8; 2] = b
        .get(off..off + 2)
        .ok_or_else(|| "truncated zip".to_string())?
        .try_into()
        .unwrap();
    Ok(u16::from_le_bytes(s))
}

fn read_u32_le(b: &[u8], off: usize) -> Result<u32, String> {
    let s: [u8; 4] = b
        .get(off..off + 4)
        .ok_or_else(|| "truncated zip".to_string())?
        .try_into()
        .unwrap();
    Ok(u32::from_le_bytes(s))
}

/// Read all entries from a PKZIP archive (supports Store and Deflate).
pub fn read_zip(bytes: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    if bytes.len() < 22 {
        return Err("zip too short".into());
    }
    // Locate EOCD scanning backwards up to 65557 bytes
    let min_pos = bytes.len().saturating_sub(65557);
    let mut eocd = None;
    for pos in (min_pos..=bytes.len() - 22).rev() {
        if read_u32_le(bytes, pos)? == 0x0605_4b50 {
            eocd = Some(pos);
            break;
        }
    }
    let eocd = eocd.ok_or_else(|| "missing ZIP EOCD signature".to_string())?;
    let entry_count = read_u16_le(bytes, eocd + 10)? as usize;
    let cd_offset = read_u32_le(bytes, eocd + 16)? as usize;

    let mut out = HashMap::with_capacity(entry_count);
    let mut pos = cd_offset;
    for _ in 0..entry_count {
        if read_u32_le(bytes, pos)? != 0x0201_4b50 {
            return Err("invalid ZIP central directory entry".into());
        }
        let method = read_u16_le(bytes, pos + 10)?;
        let expected_crc = read_u32_le(bytes, pos + 16)?;
        let comp_size = read_u32_le(bytes, pos + 20)? as usize;
        let name_len = read_u16_le(bytes, pos + 28)? as usize;
        let extra_len = read_u16_le(bytes, pos + 30)? as usize;
        let comment_len = read_u16_le(bytes, pos + 32)? as usize;
        let local_offset = read_u32_le(bytes, pos + 42)? as usize;

        let name = std::str::from_utf8(
            bytes
                .get(pos + 46..pos + 46 + name_len)
                .ok_or_else(|| "truncated ZIP entry name".to_string())?,
        )
        .map_err(|e| format!("utf8 zip name: {e}"))?
        .to_string();
        pos += 46 + name_len + extra_len + comment_len;

        if read_u32_le(bytes, local_offset)? != 0x0403_4b50 {
            return Err(format!("invalid local header for {name}"));
        }
        let l_name_len = read_u16_le(bytes, local_offset + 26)? as usize;
        let l_extra_len = read_u16_le(bytes, local_offset + 28)? as usize;
        let data_start = local_offset + 30 + l_name_len + l_extra_len;
        let raw = bytes
            .get(data_start..data_start + comp_size)
            .ok_or_else(|| format!("truncated payload for {name}"))?;

        let decoded = match method {
            0 => raw.to_vec(),
            8 => {
                let mut dec = DeflateDecoder::new(raw);
                let mut buf = Vec::new();
                dec.read_to_end(&mut buf)
                    .map_err(|e| format!("zip inflate {name}: {e}"))?;
                buf
            }
            other => return Err(format!("unsupported ZIP compression method {other}")),
        };
        if crc32fast::hash(&decoded) != expected_crc {
            return Err(format!("ZIP CRC mismatch for {name}"));
        }
        out.insert(name, decoded);
    }

    Ok(out)
}

// ---- Project Archive Manifest (JSON + raw RGBA8/R8 ZIP) -----------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivePixelRef {
    pub bounds: ArchiveBounds,
    pub format: String,
    pub pixels: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveLayerEntry {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: String,
    pub pixels: ArchivePixelRef,
    #[serde(default)]
    pub mask_pixels: Option<ArchivePixelRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveManifest {
    pub version: u32,
    pub canvas: ArchiveBounds,
    pub layers: Vec<ArchiveLayerEntry>,
}

pub struct DecodedLayer {
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub bounds: CanvasRect,
    /// Premultiplied RGBA8 pixels for `bounds`.
    pub premul_rgba: Vec<u8>,
    pub mask: Option<(CanvasRect, Vec<u8>)>,
}

pub struct DecodedArchive {
    pub canvas: CanvasRect,
    pub layers: Vec<DecodedLayer>,
}

/// Convert premultiplied RGBA8 to straight RGBA8 for portable archive/PNG export.
pub fn straight_from_premul(premul: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; premul.len()];
    for (src, dst) in premul.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        dst.copy_from_slice(&unpremul_rgba8([src[0], src[1], src[2], src[3]]));
    }
    out
}

/// Convert straight RGBA8 to premultiplied RGBA8 for internal tile storage.
pub fn premul_from_straight(straight: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; straight.len()];
    for (src, dst) in straight.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        dst.copy_from_slice(&premul_rgba8([src[0], src[1], src[2], src[3]]));
    }
    out
}

/// Pack layers + composite preview into a portable ZIP archive (`manifest.json`, `preview.png`, `pixels/*.raw`).
pub fn pack_archive(
    canvas: CanvasRect,
    layers: &[(u64, String, bool, f32, BlendMode, Vec<u8>, Option<Vec<u8>>)],
    composite_straight_rgba: &[u8],
) -> Result<Vec<u8>, String> {
    let mut manifest_layers = Vec::with_capacity(layers.len());
    let mut blobs: Vec<(String, Vec<u8>)> = Vec::new();

    for (id, name, visible, opacity, blend_mode, premul_rgba, mask_opt) in layers {
        let path = format!("pixels/layer_{id}.raw");
        let straight = straight_from_premul(premul_rgba);
        blobs.push((path.clone(), straight));

        let mask_pixels = if let Some(mask_bytes) = mask_opt {
            let mpath = format!("pixels/mask_{id}.raw");
            blobs.push((mpath.clone(), mask_bytes.clone()));
            Some(ArchivePixelRef {
                bounds: ArchiveBounds {
                    x: canvas.x0(),
                    y: canvas.y0(),
                    width: canvas.width,
                    height: canvas.height,
                },
                format: "r8unorm".into(),
                pixels: mpath,
            })
        } else {
            None
        };

        manifest_layers.push(ArchiveLayerEntry {
            id: *id,
            name: name.clone(),
            visible: *visible,
            opacity: *opacity,
            blend_mode: blend_mode.as_name().to_string(),
            pixels: ArchivePixelRef {
                bounds: ArchiveBounds {
                    x: canvas.x0(),
                    y: canvas.y0(),
                    width: canvas.width,
                    height: canvas.height,
                },
                format: "rgba8unorm".into(),
                pixels: path,
            },
            mask_pixels,
        });
    }

    let manifest = ArchiveManifest {
        version: 1,
        canvas: ArchiveBounds {
            x: canvas.x0(),
            y: canvas.y0(),
            width: canvas.width,
            height: canvas.height,
        },
        layers: manifest_layers,
    };
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| format!("manifest json: {e}"))?;
    let preview_png = encode_png(canvas.width, canvas.height, composite_straight_rgba)?;

    let mut entries: Vec<(&str, &[u8])> = Vec::with_capacity(blobs.len() + 2);
    entries.push(("manifest.json", &manifest_bytes));
    entries.push(("preview.png", &preview_png));
    for (p, data) in &blobs {
        entries.push((p.as_str(), data.as_slice()));
    }
    write_zip(&entries)
}

/// Unpack a ZIP layer archive (supports both our `paint-core` manifest and legacy ZIP/JSON manifests).
pub fn unpack_archive(zip_bytes: &[u8]) -> Result<DecodedArchive, String> {
    let files = read_zip(zip_bytes)?;
    let manifest_raw = files
        .get("manifest.json")
        .ok_or_else(|| "archive missing manifest.json".to_string())?;

    if let Ok(manifest) = serde_json::from_slice::<ArchiveManifest>(manifest_raw) {
        let canvas = CanvasRect::from_xywh(
            manifest.canvas.x,
            manifest.canvas.y,
            manifest.canvas.width,
            manifest.canvas.height,
        );
        let mut layers = Vec::with_capacity(manifest.layers.len());
        for entry in manifest.layers {
            let raw = files
                .get(&entry.pixels.pixels)
                .ok_or_else(|| format!("missing layer pixel blob {}", entry.pixels.pixels))?;
            let bounds = CanvasRect::from_xywh(
                entry.pixels.bounds.x,
                entry.pixels.bounds.y,
                entry.pixels.bounds.width,
                entry.pixels.bounds.height,
            );
            let mask = if let Some(mref) = entry.mask_pixels {
                let mraw = files
                    .get(&mref.pixels)
                    .ok_or_else(|| format!("missing mask blob {}", mref.pixels))?;
                Some((
                    CanvasRect::from_xywh(
                        mref.bounds.x,
                        mref.bounds.y,
                        mref.bounds.width,
                        mref.bounds.height,
                    ),
                    mraw.clone(),
                ))
            } else {
                None
            };
            layers.push(DecodedLayer {
                name: entry.name,
                visible: entry.visible,
                opacity: entry.opacity,
                blend_mode: BlendMode::from_name(&entry.blend_mode),
                bounds,
                premul_rgba: premul_from_straight(raw),
                mask,
            });
        }
        return Ok(DecodedArchive { canvas, layers });
    }

    // Legacy ZIP/JSON document compatibility: parse `{ canvas, nodes, modifiers }`
    let v: serde_json::Value =
        serde_json::from_slice(manifest_raw).map_err(|e| format!("manifest json: {e}"))?;
    let cw = v
        .pointer("/canvas/width")
        .and_then(|x| x.as_u64())
        .unwrap_or(1024) as u32;
    let ch = v
        .pointer("/canvas/height")
        .and_then(|x| x.as_u64())
        .unwrap_or(768) as u32;
    let cx = v.pointer("/canvas/x").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
    let cy = v.pointer("/canvas/y").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
    let canvas = CanvasRect::from_xywh(cx, cy, cw, ch);

    let mut layers = Vec::new();
    if let Some(nodes) = v.get("nodes").and_then(|n| n.as_array()) {
        for node in nodes {
            if node.get("type").and_then(|t| t.as_str()) != Some("raster") {
                continue;
            }
            let body = node.get("body").unwrap_or(node);
            let Some(px_path) = body.pointer("/pixels/pixels").and_then(|s| s.as_str()) else {
                continue;
            };
            let Some(raw) = files.get(px_path) else {
                continue;
            };
            let bx = body.pointer("/pixels/bounds/x").and_then(|x| x.as_i64()).unwrap_or(cx as i64) as i32;
            let by = body.pointer("/pixels/bounds/y").and_then(|x| x.as_i64()).unwrap_or(cy as i64) as i32;
            let bw = body.pointer("/pixels/bounds/width").and_then(|x| x.as_u64()).unwrap_or(cw as u64) as u32;
            let bh = body.pointer("/pixels/bounds/height").and_then(|x| x.as_u64()).unwrap_or(ch as u64) as u32;
            layers.push(DecodedLayer {
                name: body
                    .get("name")
                    .and_then(|s| s.as_str())
                    .unwrap_or("Layer")
                    .to_string(),
                visible: body.get("visible").and_then(|b| b.as_bool()).unwrap_or(true),
                opacity: body.get("opacity").and_then(|f| f.as_f64()).unwrap_or(1.0) as f32,
                blend_mode: BlendMode::from_name(
                    body.get("blend_mode")
                        .and_then(|s| s.as_str())
                        .unwrap_or("normal"),
                ),
                bounds: CanvasRect::from_xywh(bx, by, bw, bh),
                premul_rgba: premul_from_straight(raw),
                mask: None,
            });
        }
    }

    Ok(DecodedArchive { canvas, layers })
}
