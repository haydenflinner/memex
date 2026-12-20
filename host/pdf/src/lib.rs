//! literate-pdf — a Nina page as one PDF file.
//!
//! The PDF is both the document and the container (r[impl pdf.export]): a
//! reader sees the page's name as a heading and each card's text as a
//! readable block, and the same file carries a machine-readable
//! `nina-page.json` payload under the document catalog's
//! `/Names` → `/EmbeddedFiles` (r[impl pdf.embed]) — the mechanism PDF/A-3
//! uses for machine-readable attachments. `import` reads the payload back
//! and recovers the page's own source byte for byte.
//!
//! The payload carries only what the export's budget tier paid for
//! (r[impl pdf.tiers]): `text` is the own source alone, `cards` adds each
//! card's `{id, kind, text}`, `media` adds the bytes of every `blob:` the
//! page names (r[impl pdf.cards], r[impl pdf.media]), and `deps` adds the
//! source of every page the program `use`s, recursively
//! (r[impl pdf.deps]). A future `all` tier that bundles the interpreter
//! would add an `interp` section beside these — the `version` field is
//! where an incompatible payload change would land.

use lopdf::{Document, Object, Stream, dictionary};
use serde_json::{Value, json};
use thiserror::Error;

pub mod acroform;
pub mod signing;

/// The name the payload rides under in `/Names` → `/EmbeddedFiles`.
pub const PAYLOAD_NAME: &str = "nina-page.json";
/// The payload's `kind` tag.
pub const PAYLOAD_KIND: &str = "nina-page";
/// The payload schema version this build writes and accepts.
pub const PAYLOAD_VERSION: u64 = 1;

#[derive(Debug, Error)]
pub enum Error {
    #[error("pdf: {0}")]
    Pdf(#[from] lopdf::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Msg(String),
}

pub type Result<T> = std::result::Result<T, Error>;

fn msg(e: impl std::fmt::Display) -> Error {
    Error::Msg(e.to_string())
}

/// How much of the page the embedded payload carries. The tiers are
/// cumulative budgets — each is the previous plus one section more.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Tier {
    /// Just the own source — smallest.
    Text,
    /// + each card's `{id, kind, text}`.
    Cards,
    /// + the bytes of every `blob:` the page names.
    Media,
    /// + the own source of every page the program `use`s, recursively.
    Deps,
    // `All` is the designed ceiling: payload sections plus an `interp`
    // one bundling the interpreter so the document runs standalone. Not
    // built — the enum's ordering is where it would land.
}

impl Tier {
    pub fn from_name(s: &str) -> Option<Tier> {
        match s {
            "text" => Some(Tier::Text),
            "cards" => Some(Tier::Cards),
            "media" => Some(Tier::Media),
            "deps" => Some(Tier::Deps),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Tier::Text => "text",
            Tier::Cards => "cards",
            Tier::Media => "media",
            Tier::Deps => "deps",
        }
    }
    /// The highest section this tier pays for.
    fn reaches(self, t: Tier) -> bool {
        self >= t
    }
}

/// One card's printable record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    pub kind: String,
    pub text: String,
}

/// One media blob the page names, keyed by its `blob:` hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaBlob {
    pub hash: String,
    pub bytes: Vec<u8>,
}

/// A `use`d page's source and its own includes, depth-first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dep {
    pub name: String,
    pub source: String,
    pub deps: Vec<Dep>,
}

/// Everything an export can know about a page. Fields beyond `name` and
/// `source` fill only when the export's tier asks for them.
#[derive(Clone, Debug, Default)]
pub struct Bundle {
    pub name: String,
    /// The page's own source — the program, verbatim.
    pub source: String,
    pub cards: Vec<Card>,
    pub media: Vec<MediaBlob>,
    pub deps: Vec<Dep>,
    /// `use` names no resolver could satisfy, kept so the PDF doesn't
    /// silently claim a closure it doesn't hold.
    pub missing: Vec<String>,
}

// ── payload ─────────────────────────────────────────────────────

/// The bundle as the `nina-page.json` object this tier pays for
/// (r[impl pdf.embed]).
pub fn payload(b: &Bundle, tier: Tier) -> Value {
    let mut v = json!({
        "kind": PAYLOAD_KIND,
        "version": PAYLOAD_VERSION,
        "name": b.name,
        "source": b.source,
    });
    if tier.reaches(Tier::Cards) {
        v["cards"] = Value::Array(
            b.cards
                .iter()
                .map(|c| json!({"id": c.id, "kind": c.kind, "text": c.text}))
                .collect(),
        );
    }
    if tier.reaches(Tier::Media) {
        v["media"] = Value::Array(
            b.media
                .iter()
                .map(|m| json!({"hash": m.hash, "data": data_encoding::BASE64.encode(&m.bytes)}))
                .collect(),
        );
    }
    if tier.reaches(Tier::Deps) {
        v["deps"] = Value::Array(b.deps.iter().map(dep_json).collect());
    }
    if !b.missing.is_empty() {
        v["missing"] = Value::Array(b.missing.iter().map(|m| json!(m)).collect());
    }
    v
}

fn dep_json(d: &Dep) -> Value {
    json!({"name": d.name, "source": d.source,
           "deps": d.deps.iter().map(dep_json).collect::<Vec<_>>()})
}

/// The embedded object back into a bundle. `kind`/`version` are checked;
/// sections the payload doesn't carry stay empty (r[impl pdf.export]).
pub fn bundle_from_payload(v: &Value) -> Result<Bundle> {
    if v.get("kind").and_then(Value::as_str) != Some(PAYLOAD_KIND) {
        return Err(msg("not a nina-page payload"));
    }
    let version = v.get("version").and_then(Value::as_u64).unwrap_or(0);
    if version != PAYLOAD_VERSION {
        return Err(msg(format!("nina-page version {version}, expected {PAYLOAD_VERSION}")));
    }
    let mut b = Bundle {
        name: v.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
        source: v.get("source").and_then(Value::as_str).unwrap_or_default().to_string(),
        ..Bundle::default()
    };
    if let Some(cards) = v.get("cards").and_then(Value::as_array) {
        for c in cards {
            b.cards.push(Card {
                id: c.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                kind: c.get("kind").and_then(Value::as_str).unwrap_or("code").to_string(),
                text: c.get("text").and_then(Value::as_str).unwrap_or_default().to_string(),
            });
        }
    }
    if let Some(media) = v.get("media").and_then(Value::as_array) {
        for m in media {
            let data = m.get("data").and_then(Value::as_str).unwrap_or_default();
            let bytes = data_encoding::BASE64
                .decode(data.as_bytes())
                .map_err(|e| msg(format!("media blob: {e}")))?;
            b.media.push(MediaBlob {
                hash: m.get("hash").and_then(Value::as_str).unwrap_or_default().to_string(),
                bytes,
            });
        }
    }
    if let Some(deps) = v.get("deps").and_then(Value::as_array) {
        b.deps = deps.iter().map(dep_from_json).collect();
    }
    if let Some(missing) = v.get("missing").and_then(Value::as_array) {
        b.missing = missing
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
    }
    Ok(b)
}

fn dep_from_json(v: &Value) -> Dep {
    Dep {
        name: v.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
        source: v.get("source").and_then(Value::as_str).unwrap_or_default().to_string(),
        deps: v
            .get("deps")
            .and_then(Value::as_array)
            .map(|ds| ds.iter().map(dep_from_json).collect())
            .unwrap_or_default(),
    }
}

// ── the readable layout ─────────────────────────────────────────

/// Letter page, one-inch margins.
const PAGE_W: f32 = 612.0;
const PAGE_H: f32 = 792.0;
const MARGIN: f32 = 54.0;
/// Body monospace metrics: Courier 9pt, ~92 chars across the measure.
const BODY_SIZE: f32 = 9.0;
const BODY_LEAD: f32 = 11.0;
const BODY_COLS: usize = 92;
const HEAD_SIZE: f32 = 16.0;
const HEAD_LEAD: f32 = 22.0;
const META_SIZE: f32 = 8.0;
const META_LEAD: f32 = 12.0;

/// A line of print: `(font_tag, size, leading, text)`. `F1` is the
/// heading face, `F2` the body face.
type Line = (u8, f32, f32, String);

/// The bundle as the lines a reader sees — card blocks in program order,
/// then the sections this tier paid for, each announced.
fn layout(b: &Bundle, tier: Tier) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    out.push((1, HEAD_SIZE, HEAD_LEAD, b.name.clone()));
    out.push((
        1,
        META_SIZE,
        META_LEAD,
        format!(
            "nina-page · embed {} · {} card{} · {}",
            tier.name(),
            b.cards.len(),
            if b.cards.len() == 1 { "" } else { "s" },
            if b.media.is_empty() {
                "no media".to_string()
            } else {
                format!("{} media blob{}", b.media.len(), if b.media.len() == 1 { "" } else { "s" })
            }
        ),
    ));
    out.push((2, BODY_SIZE, BODY_LEAD, String::new()));
    if b.cards.is_empty() {
        for l in wrap_block(&b.source) {
            out.push((2, BODY_SIZE, BODY_LEAD, l));
        }
    } else {
        for (i, c) in b.cards.iter().enumerate() {
            out.push((1, META_SIZE, META_LEAD, format!("── card {} · {} · {} ──", i, c.id, c.kind)));
            for l in wrap_block(&c.text) {
                out.push((2, BODY_SIZE, BODY_LEAD, l));
            }
            out.push((2, BODY_SIZE, BODY_LEAD, String::new()));
        }
    }
    if !b.deps.is_empty() {
        out.push((1, META_SIZE, META_LEAD, "── deps ──".to_string()));
        let mut flat = Vec::new();
        flatten_deps(&b.deps, &mut flat);
        for d in flat {
            out.push((1, META_SIZE, META_LEAD, format!("── page {} ──", d.name)));
            for l in wrap_block(&d.source) {
                out.push((2, BODY_SIZE, BODY_LEAD, l));
            }
            out.push((2, BODY_SIZE, BODY_LEAD, String::new()));
        }
    }
    if !b.media.is_empty() {
        out.push((1, META_SIZE, META_LEAD, "── media ──".to_string()));
        for m in &b.media {
            out.push((
                2,
                BODY_SIZE,
                BODY_LEAD,
                format!("blob:{} — {} bytes (embedded in nina-page.json)", m.hash, m.bytes.len()),
            ));
        }
    }
    if !b.missing.is_empty() {
        out.push((1, META_SIZE, META_LEAD, "── unresolved use ──".to_string()));
        for m in &b.missing {
            out.push((2, BODY_SIZE, BODY_LEAD, format!("use \"{m}\"; — not found")));
        }
    }
    out
}

fn flatten_deps<'a>(deps: &'a [Dep], out: &mut Vec<&'a Dep>) {
    for d in deps {
        flatten_deps(&d.deps, out);
        out.push(d);
    }
}

/// `text` as display lines, long runs folded at the body measure.
fn wrap_block(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.chars().count() <= BODY_COLS {
            out.push(line.to_string());
            continue;
        }
        // Fold long lines hard at the measure — source blocks are code,
        // a mid-word break beats losing the tail off the page edge.
        let mut rest = line;
        while rest.chars().count() > BODY_COLS {
            let cut = rest.char_indices().nth(BODY_COLS).map(|(i, _)| i).unwrap_or(rest.len());
            out.push(rest[..cut].to_string());
            rest = &rest[cut..];
        }
        out.push(format!("↪ {rest}"));
    }
    out
}

/// `text` as a PDF literal-string body: `(`/`)`/`\` escaped, bytes
/// outside ASCII drawn as octal when they fit a single byte and `?`
/// when they don't (the payload is authoritative; the print is for
/// readers).
pub(crate) fn pdf_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\{:03o}", c as u32));
            }
            c if (c as u32) < 0x80 => out.push(c),
            c if (c as u32) <= 0xff => out.push_str(&format!("\\{:03o}", c as u32)),
            _ => out.push('?'),
        }
    }
    out
}

/// A page's worth of lines as one content stream: one `BT … Tj ET` block
/// per line at its own y — verbose and greppable on purpose.
fn page_stream(lines: &[Line], top: f32) -> Vec<u8> {
    let mut s = String::new();
    let mut y = top;
    for (font, size, lead, text) in lines {
        y -= lead;
        s.push_str(&format!(
            "BT /F{font} {size} Tf {MARGIN} {y:.1} Td ({}) Tj ET\n",
            pdf_string(text)
        ));
    }
    s.into_bytes()
}

// ── write ───────────────────────────────────────────────────────

/// The bundle as a finished PDF: the print layout for readers plus the
/// embedded payload for machines (r[impl pdf.export], r[impl pdf.embed]).
pub fn write_pdf(b: &Bundle, tier: Tier) -> Result<Vec<u8>> {
    let payload_bytes = serde_json::to_vec(&payload(b, tier))?;
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let head_font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica-Bold",
    });
    let body_font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Courier",
    });

    let lines = layout(b, tier);
    let top = PAGE_H - MARGIN;
    // Greedy pagination: a line that would cross the bottom margin
    // starts the next page.
    let mut pages: Vec<Vec<Line>> = Vec::new();
    let mut cur: Vec<Line> = Vec::new();
    let mut y = top;
    for line in lines {
        if y - line.2 < MARGIN && !cur.is_empty() {
            pages.push(std::mem::take(&mut cur));
            y = top;
        }
        y -= line.2;
        cur.push(line);
    }
    if !cur.is_empty() {
        pages.push(cur);
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }

    let mut kids = Vec::with_capacity(pages.len());
    for page_lines in &pages {
        let content = page_stream(page_lines, top);
        let content_id = doc.add_object(Stream::new(dictionary! {}, content));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(PAGE_W), Object::Real(PAGE_H)],
            "Resources" => dictionary! {
                "Font" => dictionary! { "F1" => head_font, "F2" => body_font },
            },
            "Contents" => content_id,
        });
        kids.push(page_id.into());
    }
    let count = kids.len() as i64;
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => count,
        }),
    );

    // The machine half: the payload as an EmbeddedFile the catalog's
    // name tree and AF array both point at.
    let ef_id = doc.add_object(Stream::new(
        dictionary! { "Type" => "EmbeddedFile" },
        payload_bytes,
    ));
    let spec_id = doc.add_object(dictionary! {
        "Type" => "Filespec",
        "F" => Object::string_literal(PAYLOAD_NAME),
        "UF" => Object::string_literal(PAYLOAD_NAME),
        "Desc" => Object::string_literal("Nina page — nina-page JSON payload"),
        "AFRelationship" => "Data",
        "EF" => dictionary! { "F" => ef_id },
    });
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
        "Names" => dictionary! {
            "EmbeddedFiles" => dictionary! {
                "Names" => vec![Object::string_literal(PAYLOAD_NAME), spec_id.into()],
            },
        },
        "AF" => vec![spec_id.into()],
    });
    doc.trailer.set("Root", catalog_id);

    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(msg)?;
    Ok(out)
}

// ── read ────────────────────────────────────────────────────────

/// Follow `obj` to the value behind any references.
fn deref<'a>(doc: &'a Document, obj: &'a Object) -> Result<&'a Object> {
    doc.dereference(obj).map(|(_, o)| o).map_err(Error::Pdf)
}

fn dict_at<'a>(doc: &'a Document, obj: &'a Object) -> Result<&'a lopdf::Dictionary> {
    deref(doc, obj)?.as_dict().map_err(Error::Pdf)
}

/// The `nina-page.json` bytes out of a PDF's `/EmbeddedFiles`
/// (r[impl pdf.export]). Returns `Err` when the document embeds nothing
/// under that name — importing a PDF that wasn't exported here is an
/// error, never a silent guess.
pub fn payload_bytes(bytes: &[u8]) -> Result<Vec<u8>> {
    let doc = Document::load_mem(bytes).map_err(Error::Pdf)?;
    let catalog = doc.catalog().map_err(Error::Pdf)?;
    let names = catalog.get(b"Names").map_err(Error::Pdf)?;
    let ef = dict_at(&doc, names)?.get(b"EmbeddedFiles").map_err(Error::Pdf)?;
    let entries = dict_at(&doc, ef)?
        .get(b"Names")
        .map_err(Error::Pdf)?
        .as_array()
        .map_err(Error::Pdf)?;
    let mut filespec: Option<&Object> = None;
    for pair in entries.chunks(2) {
        if let [name, spec] = pair {
            if deref(&doc, name)?.as_str().map_err(Error::Pdf)? == PAYLOAD_NAME.as_bytes() {
                filespec = Some(spec);
                break;
            }
        }
    }
    let spec = filespec.ok_or_else(|| msg(format!("no embedded '{PAYLOAD_NAME}'")))?;
    let ef_dict = dict_at(&doc, spec)?.get(b"EF").map_err(Error::Pdf)?;
    let stream_ref = dict_at(&doc, ef_dict)?.get(b"F").map_err(Error::Pdf)?;
    let (_, stream_obj) = doc.dereference(stream_ref).map_err(Error::Pdf)?;
    let stream = stream_obj.as_stream().map_err(Error::Pdf)?;
    Ok(stream
        .get_plain_content()
        .map_err(Error::Pdf)?
        .to_vec())
}

/// The embedded `nina-page` payload, parsed.
pub fn read_payload(bytes: &[u8]) -> Result<Value> {
    Ok(serde_json::from_slice(&payload_bytes(bytes)?)?)
}

/// The embedded payload as a [`Bundle`] — the import half of the
/// round trip (r[impl pdf.export]).
pub fn read_bundle(bytes: &[u8]) -> Result<Bundle> {
    bundle_from_payload(&read_payload(bytes)?)
}

// ── page-side helpers ───────────────────────────────────────────

/// `blob:` tokens a text names — `blob:` followed by 64 lowercase hex,
/// the page crate's own reference shape (`host/page/src/blobs.rs`).
pub fn blob_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while let Some(at) = text[i..].find("blob:").map(|p| i + p) {
        let start = at + 5;
        let end = (start + 64).min(b.len());
        if end - start == 64 && b[start..end].iter().all(|c| c.is_ascii_hexdigit()) {
            let tok = format!("blob:{}", &text[start..end].to_ascii_lowercase());
            if !out.contains(&tok) {
                out.push(tok);
            }
        }
        i = end.max(start);
        // guard: `find` couldn't progress (empty tail)
        if i >= b.len() {
            break;
        }
    }
    out
}

/// The blob bytes a Loro-exported page holds for each token its texts
/// name (r[impl pdf.media]). Token order, deduped; a token the doc
/// doesn't hold is skipped — the payload only claims bytes it has.
pub fn media_from_loro(loro: &[u8], texts: &[String]) -> Result<Vec<MediaBlob>> {
    let page = literate_page::Page::load(loro).map_err(|e| msg(format!("loro load: {e}")))?;
    let mut named = Vec::new();
    for t in texts {
        for tok in blob_tokens(t) {
            if !named.contains(&tok) {
                named.push(tok);
            }
        }
    }
    let mut out = Vec::new();
    for tok in named {
        if let Some(bytes) = page.blob(&tok) {
            out.push(MediaBlob {
                hash: tok.trim_start_matches("blob:").to_string(),
                bytes,
            });
        }
    }
    Ok(out)
}

/// Page names `src` pulls in — `use "name";` and `embed "name";` lines
/// (an embedded page is a dep too), the same rule the
/// host's `includeNames` and eval's `include_names` enforce: a trailing
/// `// …` comment is fine, more code makes it not an include, and a
/// `use` inside a ```` ``` ```` prose island is island text
/// (r[impl pdf.deps]).
pub fn include_names(src: &str) -> Vec<String> {
    literate_page::directives::include_lines(src)
        .into_iter()
        .map(|i| i.name)
        .collect()
}

/// The `use` closure of `src` as nested [`Dep`]s, depth-first over a
/// `resolve` that maps a page name to its source (r[impl pdf.deps]).
/// Unresolvable names land in `missing`; cycles cut at the revisit.
/// Caps mirror eval's include walk: 512 pages, 8 MiB spliced.
pub fn dep_tree(
    src: &str,
    self_name: &str,
    resolve: &mut dyn FnMut(&str) -> Option<String>,
    missing: &mut Vec<String>,
) -> Vec<Dep> {
    const MAX_PAGES: usize = 512;
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    struct Walk<'r> {
        resolve: &'r mut dyn FnMut(&str) -> Option<String>,
        seen: std::collections::HashSet<String>,
        missing: &'r mut Vec<String>,
        bytes: usize,
        capped: bool,
    }
    impl Walk<'_> {
        fn visit(&mut self, name: &str) -> Option<Dep> {
            if self.capped || !self.seen.insert(name.to_lowercase()) {
                return None;
            }
            if self.seen.len() > MAX_PAGES {
                self.missing.push(format!("(dep limit reached: {MAX_PAGES} pages)"));
                self.capped = true;
                return None;
            }
            let inc = (self.resolve)(name);
            let Some(inc) = inc else {
                self.missing.push(name.to_string());
                return None;
            };
            if self.bytes + inc.len() > MAX_BYTES {
                self.missing
                    .push(format!("(dep size limit reached: {MAX_BYTES} bytes)"));
                self.capped = true;
                return None;
            }
            self.bytes += inc.len();
            let deps = include_names(&inc)
                .iter()
                .filter_map(|n| self.visit(n))
                .collect();
            Some(Dep { name: name.to_string(), source: inc, deps })
        }
    }
    let mut w = Walk {
        resolve,
        seen: [self_name.to_lowercase()].into_iter().collect(),
        missing,
        bytes: src.len(),
        capped: false,
    };
    include_names(src).iter().filter_map(|n| w.visit(n)).collect()
}
