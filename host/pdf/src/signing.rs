//! Visual signature stamp / Apple Pencil ink stroke embedding and
//! cryptographic PDF signing with Ed25519 + SHA-256 ByteRange verification.
//!
//! Uses a standard PDF `/Sig` dictionary attached to `/AcroForm -> /Fields`
//! with a fixed-width `/ByteRange` and hex-encoded `/Contents` envelope so
//! xref offsets stay byte-exact after signing and any single-byte tamper is
//! detected on verification.

// r[impl pdf.signing.stamp]
// r[impl pdf.signing.crypto]

use crate::acroform::{attach_annot_to_page, ensure_acroform_id, push_acroform_field};
use crate::{msg, pdf_string, Error, Result};
use data_encoding::HEXLOWER;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use lopdf::{dictionary, Document, Object, ObjectId, Stream, StringFormat};
use sha2::{Digest, Sha256};

/// PDF `/SubFilter` identifying the Ed25519 + SHA-256 envelope format.
pub const SIG_SUBFILTER: &str = "vannevar.ed25519.sha256";
/// Domain-separated magic header inside the `/Contents` binary envelope.
const ENVELOPE_MAGIC: &[u8; 12] = b"VPDFED25519\0";
const ENVELOPE_VERSION: u8 = 1;
/// `magic(12) + version(1) + reserved(3) + sha256(32) + pubkey(32) + sig(64)`.
const ENVELOPE_LEN: usize = 144;
/// Hex length of the serialized envelope inside `/Contents <...>`.
const ENVELOPE_HEX_LEN: usize = ENVELOPE_LEN * 2;
/// Domain separation prefix signed by Ed25519 over the 32-byte SHA-256 digest.
const SIG_DOMAIN_PREFIX: &[u8] = b"vannevar-pdf-sig-v1\0";
/// Fixed-width `/ByteRange` placeholder string replaced in place after saving.
const BR_PLACEHOLDER: &[u8] = b"[0 999999999 999999999 999999999]";
const BR_PLACEHOLDER_NUM: i64 = 999_999_999;
/// Non-colliding placeholder byte pattern used to locate `/Contents <...>`.
const CONTENTS_PLACEHOLDER_BYTE: u8 = 0xA5;
/// Font resource name added to stamped pages.
const STAMP_FONT_KEY: &str = "SigF1";

/// One pressure-sensitive stroke sample in PDF user-space coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokePoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

/// One freehand or Apple Pencil ink stroke rendered as vector PDF paths.
#[derive(Clone, Debug, PartialEq)]
pub struct InkStroke {
    pub points: Vec<StrokePoint>,
    pub base_width: f32,
    pub color_rgb: [f32; 3],
}

/// Visual signature stamp placed onto a target PDF page rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct VisualSignature {
    /// 1-indexed target page number.
    pub page: u32,
    /// Bounding box `[llx, lly, urx, ury]` in PDF points.
    pub rect: [f32; 4],
    pub signer_name: String,
    pub reason: String,
    pub timestamp: String,
    pub strokes: Vec<InkStroke>,
    pub border_rgb: [f32; 3],
}

/// Metadata written into a cryptographic PDF `/Sig` dictionary.
#[derive(Clone, Debug, PartialEq)]
pub struct SignatureMetadata {
    pub signer_name: String,
    pub reason: String,
    pub timestamp: String,
    /// 1-indexed page where the invisible/visible `/Sig` widget attaches.
    pub page: u32,
    pub rect: [f32; 4],
}

/// Parsed fields of a cryptographic PDF signature dictionary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfSignatureInfo {
    pub signer_name: String,
    pub reason: String,
    pub timestamp: String,
    pub subfilter: String,
    pub byte_range: [usize; 4],
    pub digest_hex: String,
    pub pubkey_hex: String,
    pub signature_hex: String,
}

/// Verification outcome for a PDF document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyStatus {
    Valid,
    Unsigned,
    DigestMismatch,
    SignatureInvalid,
    ByteRangeInvalid,
    Malformed(String),
}

/// Verification report returned by [`verify_pdf`] and [`verify_pdf_with_pubkey`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyReport {
    pub status: VerifyStatus,
    pub info: Option<PdfSignatureInfo>,
    pub message: String,
}

/// Derive the 32-byte Ed25519 verifying key bytes for a 32-byte signing seed.
pub fn public_key_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

/// Render a [`VisualSignature`] as PDF content stream vector operators.
pub fn render_stamp_ops(sig: &VisualSignature) -> Result<Vec<u8>> {
    let [llx, lly, urx, ury] = validate_rect(sig.rect)?;
    let width = urx - llx;
    let height = ury - lly;
    let [br, bg, bb] = clamp_rgb(sig.border_rgb);

    let mut ops = String::new();
    ops.push_str("q\n");
    // Background fill and border stroke.
    ops.push_str("0.98 0.99 1.00 rg\n");
    ops.push_str(&format!("{llx:.2} {lly:.2} {width:.2} {height:.2} re f\n"));
    ops.push_str(&format!("{br:.3} {bg:.3} {bb:.3} RG 0.8 w\n"));
    ops.push_str(&format!("{llx:.2} {lly:.2} {width:.2} {height:.2} re S\n"));

    // Baseline rule above the caption strip.
    let base_y = lly + (height * 0.28).min(20.0);
    ops.push_str("0.75 0.78 0.82 RG 0.5 w\n");
    ops.push_str(&format!(
        "{:.2} {base_y:.2} m {:.2} {base_y:.2} l S\n",
        llx + 6.0,
        urx - 6.0
    ));

    // Clip strokes strictly inside the stamp box.
    ops.push_str("q\n");
    ops.push_str(&format!(
        "{llx:.2} {lly:.2} {width:.2} {height:.2} re W n\n"
    ));
    ops.push_str("1 J 1 j\n");
    for stroke in &sig.strokes {
        append_stroke_ops(&mut ops, stroke)?;
    }
    ops.push_str("Q\n");

    // Signer caption metadata along the bottom margin.
    let caption = format_caption(&sig.signer_name, &sig.reason, &sig.timestamp);
    ops.push_str("0.18 0.22 0.28 rg\n");
    ops.push_str(&format!(
        "BT /{STAMP_FONT_KEY} 6.5 Tf {:.2} {:.2} Td ({}) Tj ET\n",
        llx + 6.0,
        lly + 5.0,
        pdf_string(&caption)
    ));
    ops.push_str("Q\n");
    Ok(ops.into_bytes())
}

/// Embed a visual signature stamp and ink strokes onto a PDF page and return
/// the updated PDF bytes.
pub fn embed_visual_signature(pdf_bytes: &[u8], sig: &VisualSignature) -> Result<Vec<u8>> {
    let mut doc = Document::load_mem(pdf_bytes).map_err(Error::Pdf)?;
    embed_visual_signature_doc(&mut doc, sig)?;
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(msg)?;
    Ok(out)
}

/// Embed a visual signature stamp onto a mutable [`Document`].
pub fn embed_visual_signature_doc(doc: &mut Document, sig: &VisualSignature) -> Result<()> {
    let pages = doc.get_pages();
    let Some(&page_id) = pages.get(&sig.page) else {
        return Err(msg(format!("page {} does not exist", sig.page)));
    };
    let ops = render_stamp_ops(sig)?;
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    ensure_page_font(doc, page_id, STAMP_FONT_KEY, font_id)?;

    let stream_id = doc.add_object(Stream::new(dictionary! {}, ops));
    append_page_content(doc, page_id, stream_id)?;

    let [llx, lly, urx, ury] = sig.rect;
    let annot_id = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Stamp",
        "Name" => "Signed",
        "Rect" => vec![
            Object::Real(llx),
            Object::Real(lly),
            Object::Real(urx),
            Object::Real(ury),
        ],
        "T" => Object::string_literal(sig.signer_name.as_bytes().to_vec()),
        "Contents" => Object::string_literal(
            format_caption(&sig.signer_name, &sig.reason, &sig.timestamp).into_bytes(),
        ),
        "P" => page_id,
    });
    attach_annot_to_page(doc, page_id, annot_id)?;
    Ok(())
}

/// Sign PDF bytes with an Ed25519 signing seed, attaching a `/Sig` dictionary
/// and `/ByteRange`-covered SHA-256 digest + signature envelope.
pub fn sign_pdf(pdf_bytes: &[u8], seed: &[u8; 32], meta: &SignatureMetadata) -> Result<Vec<u8>> {
    let mut doc = Document::load_mem(pdf_bytes).map_err(Error::Pdf)?;
    let pages = doc.get_pages();
    let Some(&page_id) = pages.get(&meta.page) else {
        return Err(msg(format!("page {} does not exist", meta.page)));
    };
    let [llx, lly, urx, ury] = validate_rect(meta.rect)?;

    let sig_id = doc.add_object(dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => SIG_SUBFILTER,
        "Name" => Object::string_literal(meta.signer_name.as_bytes().to_vec()),
        "Reason" => Object::string_literal(meta.reason.as_bytes().to_vec()),
        "M" => Object::string_literal(meta.timestamp.as_bytes().to_vec()),
        "ByteRange" => vec![
            Object::Integer(0),
            Object::Integer(BR_PLACEHOLDER_NUM),
            Object::Integer(BR_PLACEHOLDER_NUM),
            Object::Integer(BR_PLACEHOLDER_NUM),
        ],
        "Contents" => Object::String(
            vec![CONTENTS_PLACEHOLDER_BYTE; ENVELOPE_LEN],
            StringFormat::Hexadecimal,
        ),
    });

    let field_name = format!("Signature_{}", sig_id.0);
    let widget_id = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Sig",
        "T" => Object::string_literal(field_name.into_bytes()),
        "V" => sig_id,
        "Rect" => vec![
            Object::Real(llx),
            Object::Real(lly),
            Object::Real(urx),
            Object::Real(ury),
        ],
        "P" => page_id,
    });
    attach_annot_to_page(&mut doc, page_id, widget_id)?;
    let acro_id = ensure_acroform_id(&mut doc)?;
    push_acroform_field(&mut doc, acro_id, widget_id)?;
    doc.get_dictionary_mut(acro_id)
        .map_err(Error::Pdf)?
        .set("SigFlags", Object::Integer(3));

    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(msg)?;

    let placeholder_hex = build_contents_placeholder_hex();
    let lt_pos = find_unique_subslice(&out, placeholder_hex.as_bytes())
        .ok_or_else(|| msg("failed to locate signature /Contents placeholder"))?;
    let gt_pos = lt_pos + 1 + ENVELOPE_HEX_LEN;
    let start1 = lt_pos;
    let start2 = gt_pos + 1;
    let len2 = out.len() - start2;

    let br_pos = find_unique_subslice(&out, BR_PLACEHOLDER)
        .ok_or_else(|| msg("failed to locate signature /ByteRange placeholder"))?;
    let br_text = format!("[0 {start1} {start2} {len2}");
    if br_text.len() + 1 > BR_PLACEHOLDER.len() {
        return Err(msg(
            "serialized /ByteRange exceeded fixed placeholder width",
        ));
    }
    let mut br_patched = vec![b' '; BR_PLACEHOLDER.len()];
    br_patched[..br_text.len()].copy_from_slice(br_text.as_bytes());
    br_patched[BR_PLACEHOLDER.len() - 1] = b']';
    out[br_pos..br_pos + BR_PLACEHOLDER.len()].copy_from_slice(&br_patched);

    let digest = compute_byterange_digest(&out, start1, start2, len2);
    let signing_key = SigningKey::from_bytes(seed);
    let pubkey = signing_key.verifying_key().to_bytes();
    let signature = signing_key.sign(&signing_message(&digest)).to_bytes();

    let envelope = encode_envelope(&digest, &pubkey, &signature);
    let hex_upper = HEXLOWER.encode(&envelope).to_ascii_uppercase();
    debug_assert_eq!(hex_upper.len(), ENVELOPE_HEX_LEN);
    out[lt_pos + 1..gt_pos].copy_from_slice(hex_upper.as_bytes());

    Ok(out)
}

/// Verify the cryptographic signature embedded in PDF bytes.
pub fn verify_pdf(pdf_bytes: &[u8]) -> VerifyReport {
    verify_pdf_inner(pdf_bytes, None)
}

/// Verify the cryptographic signature embedded in PDF bytes and require it to
/// match `expected_pubkey`.
pub fn verify_pdf_with_pubkey(pdf_bytes: &[u8], expected_pubkey: &[u8; 32]) -> VerifyReport {
    verify_pdf_inner(pdf_bytes, Some(expected_pubkey))
}

fn verify_pdf_inner(pdf_bytes: &[u8], expected_pubkey: Option<&[u8; 32]>) -> VerifyReport {
    let doc = match Document::load_mem(pdf_bytes) {
        Ok(d) => d,
        Err(e) => {
            return report(
                VerifyStatus::Malformed(e.to_string()),
                None,
                format!("invalid pdf: {e}"),
            );
        }
    };
    let sig_dict = match find_sig_dict(&doc) {
        Ok(Some(d)) => d,
        Ok(None) => return report(VerifyStatus::Unsigned, None, "no /Sig dictionary present"),
        Err(e) => {
            return report(VerifyStatus::Malformed(e.to_string()), None, e.to_string());
        }
    };

    let subfilter = sig_dict
        .get(b"SubFilter")
        .ok()
        .and_then(|o| o.as_name().ok())
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .unwrap_or_default();
    if subfilter != SIG_SUBFILTER {
        return report(
            VerifyStatus::Malformed(format!("unsupported /SubFilter '{subfilter}'")),
            None,
            format!("unsupported /SubFilter '{subfilter}'"),
        );
    }

    let signer_name = sig_string(sig_dict, b"Name");
    let reason = sig_string(sig_dict, b"Reason");
    let timestamp = sig_string(sig_dict, b"M");

    let byte_range = match parse_byte_range(sig_dict) {
        Ok(br) => br,
        Err(e) => return report(VerifyStatus::ByteRangeInvalid, None, e.to_string()),
    };
    let [start0, start1, start2, len2] = byte_range;
    if start0 != 0
        || start1 >= start2
        || start2.checked_add(len2) != Some(pdf_bytes.len())
        || pdf_bytes.get(start1) != Some(&b'<')
        || pdf_bytes.get(start2.saturating_sub(1)) != Some(&b'>')
    {
        return report(
            VerifyStatus::ByteRangeInvalid,
            None,
            "byte range does not tightly exclude /Contents hex literal",
        );
    }

    let gap = &pdf_bytes[start1 + 1..start2 - 1];
    let gap_decoded = match HEXLOWER.decode(&gap.to_ascii_lowercase()) {
        Ok(b) => b,
        Err(e) => {
            return report(
                VerifyStatus::Malformed(format!("bad /Contents hex: {e}")),
                None,
                format!("bad /Contents hex: {e}"),
            );
        }
    };
    let dict_contents = match sig_dict.get(b"Contents").and_then(Object::as_str) {
        Ok(b) => b,
        Err(e) => {
            return report(
                VerifyStatus::Malformed(format!("missing /Contents: {e}")),
                None,
                format!("missing /Contents: {e}"),
            );
        }
    };
    if gap_decoded != dict_contents {
        return report(
            VerifyStatus::ByteRangeInvalid,
            None,
            "/Contents dictionary value diverges from /ByteRange gap",
        );
    }

    let (digest, pubkey, sig_bytes) = match decode_envelope(&gap_decoded) {
        Ok(parts) => parts,
        Err(e) => return report(VerifyStatus::Malformed(e.to_string()), None, e.to_string()),
    };

    let info = PdfSignatureInfo {
        signer_name,
        reason,
        timestamp,
        subfilter,
        byte_range,
        digest_hex: HEXLOWER.encode(&digest),
        pubkey_hex: HEXLOWER.encode(&pubkey),
        signature_hex: HEXLOWER.encode(&sig_bytes),
    };

    let actual_digest = compute_byterange_digest(pdf_bytes, start1, start2, len2);
    if actual_digest != digest {
        return report(
            VerifyStatus::DigestMismatch,
            Some(info),
            "SHA-256 digest mismatch — document bytes changed after signing",
        );
    }

    if let Some(expected) = expected_pubkey {
        if &pubkey != expected {
            return report(
                VerifyStatus::SignatureInvalid,
                Some(info),
                "signing public key does not match expected key",
            );
        }
    }

    let Ok(vk) = VerifyingKey::from_bytes(&pubkey) else {
        return report(
            VerifyStatus::SignatureInvalid,
            Some(info),
            "invalid Ed25519 public key bytes",
        );
    };
    let signature = Signature::from_bytes(&sig_bytes);
    if vk
        .verify_strict(&signing_message(&digest), &signature)
        .is_err()
    {
        return report(
            VerifyStatus::SignatureInvalid,
            Some(info),
            "Ed25519 signature verification failed",
        );
    }

    report(
        VerifyStatus::Valid,
        Some(info),
        "signature and SHA-256 digest verified",
    )
}

fn report(
    status: VerifyStatus,
    info: Option<PdfSignatureInfo>,
    message: impl Into<String>,
) -> VerifyReport {
    VerifyReport {
        status,
        info,
        message: message.into(),
    }
}

fn sig_string(dict: &lopdf::Dictionary, key: &[u8]) -> String {
    dict.get(key)
        .ok()
        .and_then(|o| o.as_str().ok())
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default()
}

fn find_sig_dict(doc: &Document) -> Result<Option<&lopdf::Dictionary>> {
    let catalog = doc.catalog().map_err(Error::Pdf)?;
    let Ok(acro_obj) = catalog.get(b"AcroForm") else {
        return Ok(None);
    };
    let (_, acro_val) = doc.dereference(acro_obj).map_err(Error::Pdf)?;
    let acro = acro_val.as_dict().map_err(Error::Pdf)?;
    let Ok(fields_obj) = acro.get(b"Fields") else {
        return Ok(None);
    };
    let (_, fields_val) = doc.dereference(fields_obj).map_err(Error::Pdf)?;
    let fields = fields_val.as_array().map_err(Error::Pdf)?;
    for entry in fields {
        let (_, field_val) = doc.dereference(entry).map_err(Error::Pdf)?;
        let Ok(field_dict) = field_val.as_dict() else {
            continue;
        };
        let is_sig = field_dict
            .get(b"FT")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_name().ok())
            == Some(b"Sig");
        if !is_sig {
            continue;
        }
        if let Ok(v_obj) = field_dict.get(b"V") {
            let (_, v_val) = doc.dereference(v_obj).map_err(Error::Pdf)?;
            return Ok(Some(v_val.as_dict().map_err(Error::Pdf)?));
        }
    }
    Ok(None)
}

fn parse_byte_range(sig_dict: &lopdf::Dictionary) -> Result<[usize; 4]> {
    let arr = sig_dict
        .get(b"ByteRange")
        .map_err(Error::Pdf)?
        .as_array()
        .map_err(Error::Pdf)?;
    if arr.len() != 4 {
        return Err(msg("/ByteRange must contain 4 integers"));
    }
    let mut out = [0usize; 4];
    for (idx, item) in arr.iter().enumerate() {
        let v = item.as_i64().map_err(Error::Pdf)?;
        out[idx] = usize::try_from(v).map_err(|_| msg("/ByteRange entry must be non-negative"))?;
    }
    Ok(out)
}

fn compute_byterange_digest(pdf: &[u8], start1: usize, start2: usize, len2: usize) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(&pdf[..start1]);
    hasher.update(&pdf[start2..start2 + len2]);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn signing_message(digest: &[u8; 32]) -> Vec<u8> {
    let mut msg_bytes = Vec::with_capacity(SIG_DOMAIN_PREFIX.len() + digest.len());
    msg_bytes.extend_from_slice(SIG_DOMAIN_PREFIX);
    msg_bytes.extend_from_slice(digest);
    msg_bytes
}

fn encode_envelope(digest: &[u8; 32], pubkey: &[u8; 32], sig: &[u8; 64]) -> [u8; ENVELOPE_LEN] {
    let mut buf = [0u8; ENVELOPE_LEN];
    buf[0..12].copy_from_slice(ENVELOPE_MAGIC);
    buf[12] = ENVELOPE_VERSION;
    buf[16..48].copy_from_slice(digest);
    buf[48..80].copy_from_slice(pubkey);
    buf[80..144].copy_from_slice(sig);
    buf
}

fn decode_envelope(raw: &[u8]) -> Result<([u8; 32], [u8; 32], [u8; 64])> {
    if raw.len() != ENVELOPE_LEN {
        return Err(msg(format!(
            "signature envelope length {}, expected {ENVELOPE_LEN}",
            raw.len()
        )));
    }
    if &raw[0..12] != ENVELOPE_MAGIC {
        return Err(msg("signature envelope magic mismatch"));
    }
    if raw[12] != ENVELOPE_VERSION {
        return Err(msg(format!(
            "unsupported signature envelope version {}",
            raw[12]
        )));
    }
    let mut digest = [0u8; 32];
    let mut pubkey = [0u8; 32];
    let mut sig = [0u8; 64];
    digest.copy_from_slice(&raw[16..48]);
    pubkey.copy_from_slice(&raw[48..80]);
    sig.copy_from_slice(&raw[80..144]);
    Ok((digest, pubkey, sig))
}

fn build_contents_placeholder_hex() -> String {
    let raw = vec![CONTENTS_PLACEHOLDER_BYTE; ENVELOPE_LEN];
    format!("<{}>", HEXLOWER.encode(&raw).to_ascii_uppercase())
}

fn find_unique_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let mut found = None;
    let mut i = 0;
    while i + needle.len() <= haystack.len() {
        if &haystack[i..i + needle.len()] == needle {
            if found.is_some() {
                return None;
            }
            found = Some(i);
            i += needle.len();
        } else {
            i += 1;
        }
    }
    found
}

fn validate_rect(rect: [f32; 4]) -> Result<[f32; 4]> {
    let [llx, lly, urx, ury] = rect;
    if !(llx.is_finite() && lly.is_finite() && urx.is_finite() && ury.is_finite()) {
        return Err(msg("signature rect coordinates must be finite"));
    }
    if urx <= llx || ury <= lly {
        return Err(msg("signature rect must have urx > llx and ury > lly"));
    }
    Ok(rect)
}

fn clamp_rgb(rgb: [f32; 3]) -> [f32; 3] {
    [
        rgb[0].clamp(0.0, 1.0),
        rgb[1].clamp(0.0, 1.0),
        rgb[2].clamp(0.0, 1.0),
    ]
}

fn append_stroke_ops(ops: &mut String, stroke: &InkStroke) -> Result<()> {
    if stroke.points.is_empty() {
        return Ok(());
    }
    let [r, g, b] = clamp_rgb(stroke.color_rgb);
    let base_w = if stroke.base_width.is_finite() && stroke.base_width > 0.0 {
        stroke.base_width
    } else {
        1.5
    };
    ops.push_str(&format!("{r:.3} {g:.3} {b:.3} RG\n"));
    if stroke.points.len() == 1 {
        let p = stroke.points[0];
        if !(p.x.is_finite() && p.y.is_finite() && p.pressure.is_finite()) {
            return Err(msg("ink stroke point must be finite"));
        }
        let w = base_w * p.pressure.clamp(0.1, 2.0);
        ops.push_str(&format!(
            "{w:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n",
            p.x, p.y, p.x, p.y
        ));
        return Ok(());
    }
    for pair in stroke.points.windows(2) {
        let a = pair[0];
        let c = pair[1];
        if !(a.x.is_finite()
            && a.y.is_finite()
            && a.pressure.is_finite()
            && c.x.is_finite()
            && c.y.is_finite()
            && c.pressure.is_finite())
        {
            return Err(msg("ink stroke point must be finite"));
        }
        let pressure = ((a.pressure + c.pressure) * 0.5).clamp(0.1, 2.0);
        let w = (base_w * pressure).max(0.25);
        ops.push_str(&format!(
            "{w:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n",
            a.x, a.y, c.x, c.y
        ));
    }
    Ok(())
}

fn format_caption(signer: &str, reason: &str, timestamp: &str) -> String {
    if reason.is_empty() && timestamp.is_empty() {
        format!("Signed by {signer}")
    } else if reason.is_empty() {
        format!("Signed by {signer} | {timestamp}")
    } else if timestamp.is_empty() {
        format!("Signed by {signer} | {reason}")
    } else {
        format!("Signed by {signer} | {reason} | {timestamp}")
    }
}

fn ensure_page_font(
    doc: &mut Document,
    page_id: ObjectId,
    font_key: &str,
    font_id: ObjectId,
) -> Result<()> {
    let res_ref = {
        let page = doc.get_dictionary(page_id).map_err(Error::Pdf)?;
        match page.get(b"Resources") {
            Ok(Object::Reference(id)) => Some(*id),
            _ => None,
        }
    };
    let font_ref = if let Some(id) = res_ref {
        let res = doc.get_dictionary(id).map_err(Error::Pdf)?;
        match res.get(b"Font") {
            Ok(Object::Reference(fid)) => Some(*fid),
            _ => None,
        }
    } else {
        let page = doc.get_dictionary(page_id).map_err(Error::Pdf)?;
        match page.get(b"Resources").and_then(Object::as_dict) {
            Ok(res) => match res.get(b"Font") {
                Ok(Object::Reference(fid)) => Some(*fid),
                _ => None,
            },
            Err(_) => None,
        }
    };
    if let Some(fid) = font_ref {
        doc.get_dictionary_mut(fid)
            .map_err(Error::Pdf)?
            .set(font_key, font_id);
        return Ok(());
    }
    let res_dict = if let Some(id) = res_ref {
        doc.get_dictionary_mut(id).map_err(Error::Pdf)?
    } else {
        let page = doc.get_dictionary_mut(page_id).map_err(Error::Pdf)?;
        if !page.has(b"Resources") {
            page.set("Resources", dictionary! {});
        }
        page.get_mut(b"Resources")
            .map_err(Error::Pdf)?
            .as_dict_mut()
            .map_err(Error::Pdf)?
    };
    if !res_dict.has(b"Font") {
        res_dict.set("Font", dictionary! {});
    }
    res_dict
        .get_mut(b"Font")
        .map_err(Error::Pdf)?
        .as_dict_mut()
        .map_err(Error::Pdf)?
        .set(font_key, font_id);
    Ok(())
}

fn append_page_content(doc: &mut Document, page_id: ObjectId, stream_id: ObjectId) -> Result<()> {
    let existing = {
        let page = doc.get_dictionary(page_id).map_err(Error::Pdf)?;
        page.get(b"Contents").ok().cloned()
    };
    let updated = match existing {
        None => Object::Reference(stream_id),
        Some(Object::Reference(prev)) => Object::Array(vec![prev.into(), stream_id.into()]),
        Some(Object::Array(mut arr)) => {
            arr.push(stream_id.into());
            Object::Array(arr)
        }
        Some(other) => {
            return Err(msg(format!(
                "unexpected page /Contents: {}",
                other.enum_variant()
            )))
        }
    };
    doc.get_dictionary_mut(page_id)
        .map_err(Error::Pdf)?
        .set("Contents", updated);
    Ok(())
}
