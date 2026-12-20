//! Tests for fillable AcroForms, visual ink signature stamps, and
//! cryptographic Ed25519 + SHA-256 PDF signing with tamper detection.

use literate_pdf::acroform::{
    create_acroform_field, fill_forms, inspect_forms, FormFieldKind, NewFormField,
};
use literate_pdf::signing::{
    embed_visual_signature, public_key_from_seed, render_stamp_ops, sign_pdf, verify_pdf,
    verify_pdf_with_pubkey, InkStroke, SignatureMetadata, StrokePoint, VerifyStatus,
    VisualSignature, SIG_SUBFILTER,
};
use literate_pdf::{write_pdf, Bundle, Tier};
use lopdf::Document;
use std::collections::BTreeMap;

fn base_pdf() -> Vec<u8> {
    let bundle = Bundle {
        name: "contract-draft".into(),
        source: "let amount = 1200\nlet approved = true\n".into(),
        ..Bundle::default()
    };
    write_pdf(&bundle, Tier::Text).unwrap()
}

fn pdf_with_forms() -> Vec<u8> {
    let mut doc = Document::load_mem(&base_pdf()).unwrap();
    create_acroform_field(
        &mut doc,
        1,
        &NewFormField {
            name: "signer_name".into(),
            kind: FormFieldKind::Text,
            rect: [72.0, 620.0, 320.0, 644.0],
            value: String::new(),
            required: true,
            read_only: false,
        },
    )
    .unwrap();
    create_acroform_field(
        &mut doc,
        1,
        &NewFormField {
            name: "agree_terms".into(),
            kind: FormFieldKind::Checkbox,
            rect: [72.0, 580.0, 92.0, 600.0],
            value: "Off".into(),
            required: true,
            read_only: false,
        },
    )
    .unwrap();
    create_acroform_field(
        &mut doc,
        1,
        &NewFormField {
            name: "doc_id".into(),
            kind: FormFieldKind::Text,
            rect: [340.0, 620.0, 520.0, 644.0],
            value: "REF-2026-01".into(),
            required: false,
            read_only: true,
        },
    )
    .unwrap();
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn sample_visual_signature() -> VisualSignature {
    VisualSignature {
        page: 1,
        rect: [72.0, 440.0, 300.0, 510.0],
        signer_name: "Ada Lovelace".into(),
        reason: "Approved final terms".into(),
        timestamp: "2026-12-19T22:00:00Z".into(),
        border_rgb: [0.15, 0.25, 0.45],
        strokes: vec![InkStroke {
            base_width: 1.8,
            color_rgb: [0.05, 0.12, 0.35],
            points: vec![
                StrokePoint {
                    x: 90.0,
                    y: 472.0,
                    pressure: 0.4,
                },
                StrokePoint {
                    x: 130.0,
                    y: 492.0,
                    pressure: 1.0,
                },
                StrokePoint {
                    x: 195.0,
                    y: 474.0,
                    pressure: 0.7,
                },
            ],
        }],
    }
}

fn sample_metadata() -> SignatureMetadata {
    SignatureMetadata {
        signer_name: "Ada Lovelace".into(),
        reason: "Approved final terms".into(),
        timestamp: "2026-12-19T22:00:00Z".into(),
        page: 1,
        rect: [72.0, 440.0, 300.0, 510.0],
    }
}

// r[verify pdf.signing.acroform]
#[test]
fn acroform_inspect_and_fill_roundtrip() {
    let pdf = pdf_with_forms();
    let fields = inspect_forms(&pdf).unwrap();
    assert_eq!(fields.len(), 3);
    assert_eq!(fields[0].name, "signer_name");
    assert_eq!(fields[0].kind, FormFieldKind::Text);
    assert!(fields[0].required);
    assert_eq!(fields[0].page, Some(1));
    assert_eq!(fields[1].name, "agree_terms");
    assert_eq!(fields[1].kind, FormFieldKind::Checkbox);
    assert_eq!(fields[1].value, "Off");
    assert_eq!(fields[2].name, "doc_id");
    assert!(fields[2].read_only);

    let mut values = BTreeMap::new();
    values.insert("signer_name".into(), "Ada Lovelace".into());
    values.insert("agree_terms".into(), "true".into());
    let filled = fill_forms(&pdf, &values).unwrap();
    let after = inspect_forms(&filled).unwrap();
    assert_eq!(after[0].value, "Ada Lovelace");
    assert_eq!(after[1].value, "Yes");
    assert_eq!(after[2].value, "REF-2026-01");
}

// r[verify pdf.signing.acroform]
#[test]
fn acroform_refuses_read_only_and_missing_fields() {
    let pdf = pdf_with_forms();
    let mut ro = BTreeMap::new();
    ro.insert("doc_id".into(), "OVERWRITE".into());
    assert!(fill_forms(&pdf, &ro)
        .unwrap_err()
        .to_string()
        .contains("read-only"));

    let mut missing = BTreeMap::new();
    missing.insert("nonexistent".into(), "x".into());
    assert!(fill_forms(&pdf, &missing)
        .unwrap_err()
        .to_string()
        .contains("not found"));
}

// r[verify pdf.signing.stamp]
#[test]
fn visual_signature_embeds_ink_strokes_and_caption() {
    let sig = sample_visual_signature();
    let ops = String::from_utf8(render_stamp_ops(&sig).unwrap()).unwrap();
    assert!(ops.contains("re W n"));
    assert!(ops.contains("1 J 1 j"));
    assert!(ops.contains("Signed by Ada Lovelace"));
    assert!(ops.contains("l S"));

    let stamped = embed_visual_signature(&base_pdf(), &sig).unwrap();
    let doc = Document::load_mem(&stamped).unwrap();
    let page_id = *doc.get_pages().get(&1).unwrap();
    let content = String::from_utf8_lossy(&doc.get_page_content(page_id)).into_owned();
    assert!(content.contains("Signed by Ada Lovelace"));
    let annots = doc.get_page_annotations(page_id).unwrap();
    assert!(annots
        .iter()
        .any(|a| a.get(b"Subtype").and_then(|o| o.as_name()).ok() == Some(b"Stamp")));
}

// r[verify pdf.signing.stamp]
#[test]
fn visual_signature_rejects_degenerate_rect_and_non_finite_stroke() {
    let mut bad_rect = sample_visual_signature();
    bad_rect.rect = [100.0, 100.0, 100.0, 120.0];
    assert!(render_stamp_ops(&bad_rect).is_err());

    let mut bad_pt = sample_visual_signature();
    bad_pt.strokes[0].points[0].x = f32::NAN;
    assert!(render_stamp_ops(&bad_pt).is_err());
}

// r[verify pdf.signing.crypto]
#[test]
fn cryptographic_sign_and_verify_roundtrip() {
    let seed = [0x42u8; 32];
    let expected_pk = public_key_from_seed(&seed);
    let stamped = embed_visual_signature(&pdf_with_forms(), &sample_visual_signature()).unwrap();
    let signed = sign_pdf(&stamped, &seed, &sample_metadata()).unwrap();

    let report = verify_pdf(&signed);
    assert_eq!(report.status, VerifyStatus::Valid, "{}", report.message);
    let info = report.info.unwrap();
    assert_eq!(info.subfilter, SIG_SUBFILTER);
    assert_eq!(info.signer_name, "Ada Lovelace");
    assert_eq!(info.digest_hex.len(), 64);
    assert_eq!(info.pubkey_hex.len(), 64);
    assert_eq!(info.signature_hex.len(), 128);

    let pk_report = verify_pdf_with_pubkey(&signed, &expected_pk);
    assert_eq!(pk_report.status, VerifyStatus::Valid);

    let wrong_pk = public_key_from_seed(&[0x99u8; 32]);
    let wrong_report = verify_pdf_with_pubkey(&signed, &wrong_pk);
    assert_eq!(wrong_report.status, VerifyStatus::SignatureInvalid);
}

// r[verify pdf.signing.crypto]
#[test]
fn unsigned_pdf_reports_unsigned() {
    let report = verify_pdf(&base_pdf());
    assert_eq!(report.status, VerifyStatus::Unsigned);
}

// r[verify pdf.signing.crypto]
#[test]
fn tamper_detection_catches_body_and_envelope_modification() {
    let seed = [0x17u8; 32];
    let signed = sign_pdf(&base_pdf(), &seed, &sample_metadata()).unwrap();
    assert_eq!(verify_pdf(&signed).status, VerifyStatus::Valid);

    // Flip a byte inside the signed document body (outside /Contents).
    let mut body_tampered = signed.clone();
    let body_pos = body_tampered
        .windows(12)
        .position(|w| w == b"contract-dra")
        .unwrap_or(20);
    body_tampered[body_pos] ^= 0x01;
    let body_report = verify_pdf(&body_tampered);
    assert!(
        matches!(
            body_report.status,
            VerifyStatus::DigestMismatch | VerifyStatus::Malformed(_)
        ),
        "expected tamper failure, got {:?}",
        body_report.status
    );

    // Flip a byte inside the Ed25519 signature bytes inside /Contents <...>.
    let report = verify_pdf(&signed);
    let [_, start1, _, _] = report.info.unwrap().byte_range;
    let mut sig_tampered = signed.clone();
    // Signature occupies the last 64 bytes (128 hex chars) before '>'.
    let flip_idx = start1 + 1 + 288 - 4;
    sig_tampered[flip_idx] = if sig_tampered[flip_idx] == b'0' {
        b'1'
    } else {
        b'0'
    };
    let sig_report = verify_pdf(&sig_tampered);
    assert_eq!(sig_report.status, VerifyStatus::SignatureInvalid);
}
