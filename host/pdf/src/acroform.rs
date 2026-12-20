//! Fillable AcroForm inspection, creation, and value filling.
//!
//! Walks `/Catalog -> /AcroForm -> /Fields` recursively across `/Kids`,
//! preserving inherited `/FT`, `/Ff`, `/V`, and `/DV` entries and resolving
//! widget `/P` references to 1-indexed page numbers.

// r[impl pdf.signing.acroform]

use crate::{msg, Error, Result};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId};
use std::collections::{BTreeMap, HashMap};

/// Field type codes from the PDF `/FT` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormFieldKind {
    Text,
    Checkbox,
    Choice,
    Signature,
    Unknown(String),
}

impl FormFieldKind {
    fn from_ft(ft: &[u8]) -> Self {
        match ft {
            b"Tx" => Self::Text,
            b"Btn" => Self::Checkbox,
            b"Ch" => Self::Choice,
            b"Sig" => Self::Signature,
            other => Self::Unknown(String::from_utf8_lossy(other).into_owned()),
        }
    }

    fn as_ft(&self) -> &[u8] {
        match self {
            Self::Text => b"Tx",
            Self::Checkbox => b"Btn",
            Self::Choice => b"Ch",
            Self::Signature => b"Sig",
            Self::Unknown(s) => s.as_bytes(),
        }
    }
}

/// Inspected state of one terminal AcroForm field.
#[derive(Clone, Debug, PartialEq)]
pub struct FormField {
    pub name: String,
    pub kind: FormFieldKind,
    pub value: String,
    pub default_value: String,
    pub read_only: bool,
    pub required: bool,
    pub page: Option<u32>,
    pub rect: Option<[f32; 4]>,
}

/// Parameters for inserting a new fillable AcroForm widget field onto a page.
#[derive(Clone, Debug, PartialEq)]
pub struct NewFormField {
    pub name: String,
    pub kind: FormFieldKind,
    pub rect: [f32; 4],
    pub value: String,
    pub required: bool,
    pub read_only: bool,
}

const FLAG_READ_ONLY: i64 = 1;
const FLAG_REQUIRED: i64 = 1 << 1;

/// Inspect all terminal AcroForm fields in raw PDF bytes.
pub fn inspect_forms(pdf_bytes: &[u8]) -> Result<Vec<FormField>> {
    let doc = Document::load_mem(pdf_bytes).map_err(Error::Pdf)?;
    inspect_forms_doc(&doc)
}

/// Inspect all terminal AcroForm fields in a loaded [`Document`].
///
/// Returns an empty list when the catalog carries no `/AcroForm` dictionary.
pub fn inspect_forms_doc(doc: &Document) -> Result<Vec<FormField>> {
    let page_map: HashMap<ObjectId, u32> =
        doc.get_pages().into_iter().map(|(n, id)| (id, n)).collect();
    let Some(acro_dict) = catalog_acroform(doc)? else {
        return Ok(Vec::new());
    };
    let Ok(fields_obj) = acro_dict.get(b"Fields") else {
        return Ok(Vec::new());
    };
    let (_, fields_val) = doc.dereference(fields_obj).map_err(Error::Pdf)?;
    let fields = fields_val.as_array().map_err(Error::Pdf)?;
    let mut out = Vec::new();
    for entry in fields {
        walk_field(doc, entry, "", None, 0, None, None, &page_map, &mut out)?;
    }
    Ok(out)
}

/// Fill matching AcroForm fields by fully qualified name and return the
/// updated PDF bytes. Returns an error if a target field is read-only or
/// does not exist.
pub fn fill_forms(pdf_bytes: &[u8], values: &BTreeMap<String, String>) -> Result<Vec<u8>> {
    let mut doc = Document::load_mem(pdf_bytes).map_err(Error::Pdf)?;
    fill_forms_doc(&mut doc, values)?;
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(msg)?;
    Ok(out)
}

/// Fill matching AcroForm fields on a mutable [`Document`].
///
/// Sets `/NeedAppearances true` on `/AcroForm` so viewers regenerate text
/// appearances, and updates `/AS` alongside `/V` for checkbox fields.
pub fn fill_forms_doc(doc: &mut Document, values: &BTreeMap<String, String>) -> Result<usize> {
    if values.is_empty() {
        return Ok(0);
    }
    let targets = collect_terminal_targets(doc)?;
    let mut by_name: HashMap<String, (ObjectId, FormFieldKind, bool)> = HashMap::new();
    for target in targets {
        by_name.insert(target.name, (target.id, target.kind, target.read_only));
    }

    let mut updates: Vec<(ObjectId, FormFieldKind, String)> = Vec::with_capacity(values.len());
    for (name, val) in values {
        let Some((id, kind, read_only)) = by_name.get(name) else {
            return Err(msg(format!("acroform field '{name}' not found")));
        };
        if *read_only {
            return Err(msg(format!("acroform field '{name}' is read-only")));
        }
        updates.push((*id, kind.clone(), val.clone()));
    }

    for (id, kind, val) in &updates {
        let dict = doc.get_dictionary_mut(*id).map_err(Error::Pdf)?;
        match kind {
            FormFieldKind::Checkbox => {
                let state = normalize_checkbox_value(val);
                dict.set("V", Object::Name(state.as_bytes().to_vec()));
                dict.set("AS", Object::Name(state.as_bytes().to_vec()));
            }
            FormFieldKind::Text | FormFieldKind::Choice | FormFieldKind::Unknown(_) => {
                dict.set("V", Object::string_literal(val.as_bytes().to_vec()));
                dict.remove(b"AP");
            }
            FormFieldKind::Signature => {
                return Err(msg(
                    "cannot fill a signature field as text; use signing::sign_pdf",
                ));
            }
        }
    }

    let acro_ref = ensure_acroform_id(doc)?;
    let acro_dict = doc.get_dictionary_mut(acro_ref).map_err(Error::Pdf)?;
    acro_dict.set("NeedAppearances", Object::Boolean(true));
    Ok(updates.len())
}

/// Add a new fillable AcroForm widget field to the specified 1-indexed page.
pub fn create_acroform_field(
    doc: &mut Document,
    page_num: u32,
    field: &NewFormField,
) -> Result<ObjectId> {
    if field.name.trim().is_empty() {
        return Err(msg("acroform field name cannot be empty"));
    }
    let pages = doc.get_pages();
    let Some(&page_id) = pages.get(&page_num) else {
        return Err(msg(format!("page {page_num} does not exist")));
    };
    let [llx, lly, urx, ury] = field.rect;
    if !(llx.is_finite() && lly.is_finite() && urx.is_finite() && ury.is_finite())
        || urx <= llx
        || ury <= lly
    {
        return Err(msg(
            "acroform field rect must be finite with urx > llx and ury > lly",
        ));
    }

    let mut flags: i64 = 0;
    if field.read_only {
        flags |= FLAG_READ_ONLY;
    }
    if field.required {
        flags |= FLAG_REQUIRED;
    }

    let mut widget = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => Object::Name(field.kind.as_ft().to_vec()),
        "T" => Object::string_literal(field.name.as_bytes().to_vec()),
        "Ff" => flags,
        "Rect" => vec![
            Object::Real(llx),
            Object::Real(lly),
            Object::Real(urx),
            Object::Real(ury),
        ],
        "P" => page_id,
    };
    match field.kind {
        FormFieldKind::Checkbox => {
            let state = normalize_checkbox_value(&field.value);
            widget.set("V", Object::Name(state.as_bytes().to_vec()));
            widget.set("AS", Object::Name(state.as_bytes().to_vec()));
            widget.set("DV", Object::Name(b"Off".to_vec()));
        }
        FormFieldKind::Signature => {
            // Signature dictionaries are attached by `signing::sign_pdf`.
        }
        _ => {
            widget.set("V", Object::string_literal(field.value.as_bytes().to_vec()));
            widget.set("DV", Object::string_literal(Vec::<u8>::new()));
            widget.set("DA", Object::string_literal("/Helv 10 Tf 0 g"));
        }
    }
    let widget_id = doc.add_object(widget);

    attach_annot_to_page(doc, page_id, widget_id)?;
    let acro_id = ensure_acroform_id(doc)?;
    push_acroform_field(doc, acro_id, widget_id)?;
    Ok(widget_id)
}

/// Ensure `/Catalog -> /AcroForm` exists as an indirect dictionary object and
/// return its [`ObjectId`].
pub(crate) fn ensure_acroform_id(doc: &mut Document) -> Result<ObjectId> {
    let existing = {
        let catalog = doc.catalog().map_err(Error::Pdf)?;
        catalog.get(b"AcroForm").ok().cloned()
    };
    match existing {
        Some(Object::Reference(id)) => Ok(id),
        Some(Object::Dictionary(d)) => {
            let id = doc.add_object(d);
            doc.catalog_mut().map_err(Error::Pdf)?.set("AcroForm", id);
            Ok(id)
        }
        Some(other) => Err(msg(format!(
            "unexpected /AcroForm type: {}",
            other.enum_variant()
        ))),
        None => {
            let id = doc.add_object(dictionary! {
                "Fields" => Vec::<Object>::new(),
                "NeedAppearances" => true,
            });
            doc.catalog_mut().map_err(Error::Pdf)?.set("AcroForm", id);
            Ok(id)
        }
    }
}

/// Append a field reference to `/AcroForm -> /Fields`, materializing `/Fields`
/// if it is absent or inline.
pub(crate) fn push_acroform_field(
    doc: &mut Document,
    acro_id: ObjectId,
    field_id: ObjectId,
) -> Result<()> {
    let fields_ref = {
        let acro = doc.get_dictionary(acro_id).map_err(Error::Pdf)?;
        match acro.get(b"Fields") {
            Ok(Object::Reference(id)) => Some(*id),
            _ => None,
        }
    };
    if let Some(id) = fields_ref {
        let arr = doc
            .get_object_mut(id)
            .map_err(Error::Pdf)?
            .as_array_mut()
            .map_err(Error::Pdf)?;
        arr.push(field_id.into());
        return Ok(());
    }
    let acro = doc.get_dictionary_mut(acro_id).map_err(Error::Pdf)?;
    if let Ok(arr_obj) = acro.get_mut(b"Fields") {
        arr_obj
            .as_array_mut()
            .map_err(Error::Pdf)?
            .push(field_id.into());
    } else {
        acro.set("Fields", vec![Object::Reference(field_id)]);
    }
    Ok(())
}

/// Append an annotation reference to a page's `/Annots` array, creating or
/// resolving it if necessary.
pub(crate) fn attach_annot_to_page(
    doc: &mut Document,
    page_id: ObjectId,
    annot_id: ObjectId,
) -> Result<()> {
    let annots_ref = {
        let page = doc.get_dictionary(page_id).map_err(Error::Pdf)?;
        match page.get(b"Annots") {
            Ok(Object::Reference(id)) => Some(*id),
            _ => None,
        }
    };
    if let Some(id) = annots_ref {
        let arr = doc
            .get_object_mut(id)
            .map_err(Error::Pdf)?
            .as_array_mut()
            .map_err(Error::Pdf)?;
        arr.push(annot_id.into());
        return Ok(());
    }
    let page = doc.get_dictionary_mut(page_id).map_err(Error::Pdf)?;
    if let Ok(arr_obj) = page.get_mut(b"Annots") {
        arr_obj
            .as_array_mut()
            .map_err(Error::Pdf)?
            .push(annot_id.into());
    } else {
        page.set("Annots", vec![Object::Reference(annot_id)]);
    }
    Ok(())
}

struct FieldTarget {
    id: ObjectId,
    name: String,
    kind: FormFieldKind,
    read_only: bool,
}

fn collect_terminal_targets(doc: &Document) -> Result<Vec<FieldTarget>> {
    let Some(acro_dict) = catalog_acroform(doc)? else {
        return Ok(Vec::new());
    };
    let Ok(fields_obj) = acro_dict.get(b"Fields") else {
        return Ok(Vec::new());
    };
    let (_, fields_val) = doc.dereference(fields_obj).map_err(Error::Pdf)?;
    let fields = fields_val.as_array().map_err(Error::Pdf)?;
    let mut out = Vec::new();
    for entry in fields {
        walk_targets(doc, entry, "", None, 0, &mut out)?;
    }
    Ok(out)
}

fn walk_targets(
    doc: &Document,
    entry: &Object,
    prefix: &str,
    inherited_ft: Option<FormFieldKind>,
    inherited_ff: i64,
    out: &mut Vec<FieldTarget>,
) -> Result<()> {
    let (id_opt, obj) = doc.dereference(entry).map_err(Error::Pdf)?;
    let dict = obj.as_dict().map_err(Error::Pdf)?;
    let full_name = join_field_name(prefix, decode_dict_text(doc, dict, b"T"));
    let ft = dict
        .get(b"FT")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_name().ok())
        .map(FormFieldKind::from_ft)
        .or(inherited_ft);
    let ff = dict
        .get(b"Ff")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_i64().ok())
        .unwrap_or(inherited_ff);

    if let Ok(kids_obj) = dict.get(b"Kids") {
        let (_, kids_val) = doc.dereference(kids_obj).map_err(Error::Pdf)?;
        if let Ok(kids) = kids_val.as_array() {
            if !kids.is_empty() && has_named_child(doc, kids) {
                for kid in kids {
                    walk_targets(doc, kid, &full_name, ft.clone(), ff, out)?;
                }
                return Ok(());
            }
        }
    }

    if let Some(id) = id_opt {
        out.push(FieldTarget {
            id,
            name: full_name,
            kind: ft.unwrap_or_else(|| FormFieldKind::Unknown(String::new())),
            read_only: (ff & FLAG_READ_ONLY) != 0,
        });
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn walk_field(
    doc: &Document,
    entry: &Object,
    prefix: &str,
    inherited_ft: Option<FormFieldKind>,
    inherited_ff: i64,
    inherited_v: Option<String>,
    inherited_dv: Option<String>,
    page_map: &HashMap<ObjectId, u32>,
    out: &mut Vec<FormField>,
) -> Result<()> {
    let (_, obj) = doc.dereference(entry).map_err(Error::Pdf)?;
    let dict = obj.as_dict().map_err(Error::Pdf)?;
    let full_name = join_field_name(prefix, decode_dict_text(doc, dict, b"T"));
    let ft = dict
        .get(b"FT")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_name().ok())
        .map(FormFieldKind::from_ft)
        .or(inherited_ft);
    let ff = dict
        .get(b"Ff")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_i64().ok())
        .unwrap_or(inherited_ff);
    let v = decode_dict_value(doc, dict, b"V").or(inherited_v);
    let dv = decode_dict_value(doc, dict, b"DV").or(inherited_dv);

    if let Ok(kids_obj) = dict.get(b"Kids") {
        let (_, kids_val) = doc.dereference(kids_obj).map_err(Error::Pdf)?;
        if let Ok(kids) = kids_val.as_array() {
            if !kids.is_empty() && has_named_child(doc, kids) {
                for kid in kids {
                    walk_field(
                        doc,
                        kid,
                        &full_name,
                        ft.clone(),
                        ff,
                        v.clone(),
                        dv.clone(),
                        page_map,
                        out,
                    )?;
                }
                return Ok(());
            }
        }
    }

    let page = dict
        .get(b"P")
        .ok()
        .and_then(|o| o.as_reference().ok())
        .and_then(|id| page_map.get(&id).copied());
    let rect = decode_rect(doc, dict);

    out.push(FormField {
        name: full_name,
        kind: ft.unwrap_or_else(|| FormFieldKind::Unknown(String::new())),
        value: v.unwrap_or_default(),
        default_value: dv.unwrap_or_default(),
        read_only: (ff & FLAG_READ_ONLY) != 0,
        required: (ff & FLAG_REQUIRED) != 0,
        page,
        rect,
    });
    Ok(())
}

fn has_named_child(doc: &Document, kids: &[Object]) -> bool {
    kids.iter().any(|kid| {
        doc.dereference(kid)
            .ok()
            .and_then(|(_, o)| o.as_dict().ok())
            .map(|d| d.has(b"T"))
            .unwrap_or(false)
    })
}

fn catalog_acroform(doc: &Document) -> Result<Option<&Dictionary>> {
    let catalog = doc.catalog().map_err(Error::Pdf)?;
    let Ok(acro_obj) = catalog.get(b"AcroForm") else {
        return Ok(None);
    };
    let (_, val) = doc.dereference(acro_obj).map_err(Error::Pdf)?;
    Ok(Some(val.as_dict().map_err(Error::Pdf)?))
}

fn join_field_name(prefix: &str, partial: Option<String>) -> String {
    match (prefix.is_empty(), partial) {
        (true, Some(p)) => p,
        (true, None) => String::new(),
        (false, Some(p)) if !p.is_empty() => format!("{prefix}.{p}"),
        (false, _) => prefix.to_string(),
    }
}

fn decode_dict_text(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<String> {
    let obj = dict.get(key).ok()?;
    let (_, val) = doc.dereference(obj).ok()?;
    val.as_str().ok().map(decode_pdf_text_bytes)
}

fn decode_dict_value(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<String> {
    let obj = dict.get(key).ok()?;
    let (_, val) = doc.dereference(obj).ok()?;
    match val {
        Object::String(bytes, _) => Some(decode_pdf_text_bytes(bytes)),
        Object::Name(name) => Some(String::from_utf8_lossy(name).into_owned()),
        _ => None,
    }
}

fn decode_pdf_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn decode_rect(doc: &Document, dict: &Dictionary) -> Option<[f32; 4]> {
    let obj = dict.get(b"Rect").ok()?;
    let (_, val) = doc.dereference(obj).ok()?;
    let arr = val.as_array().ok()?;
    if arr.len() != 4 {
        return None;
    }
    Some([
        doc.dereference(&arr[0]).ok()?.1.as_float().ok()?,
        doc.dereference(&arr[1]).ok()?.1.as_float().ok()?,
        doc.dereference(&arr[2]).ok()?.1.as_float().ok()?,
        doc.dereference(&arr[3]).ok()?.1.as_float().ok()?,
    ])
}

fn normalize_checkbox_value(raw: &str) -> &str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "off" | "false" | "0" | "no" => "Off",
        "yes" | "on" | "true" | "1" => "Yes",
        _ => raw.trim(),
    }
}
