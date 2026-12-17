//! The `widget` card's spec line and the `let`s a page's widget cards
//! compile to: one implementation for every host (r[impl page.directives]).
//! The thin's check run calls [`widget_lets`]; the web reaches
//! [`widget_spec`] and [`widget_lets`] through wasm
//! (`directiveWidgetSpec`, `directiveWidgetLets`).
//!
//! ```text
//! status
//! dropdown [open, doing, done] = doing
//! ```
//!
//! Line 1 is the binding name, line 2 the spec: `dropdown|radio|multi
//! [a, b] = v`, `number lo..hi step s = v`, `date|text|area|check = v`,
//! an optional `required` before the `=`, or `form → target` with
//! `  name: kind … = v` field lines.

/// One control.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetField {
    /// The form field name; `""` on a scalar widget (its name is line 1).
    pub name: String,
    pub kind: String,
    /// The text after `=`, unquoted. Concurrent identical ticks count once.
    pub value: String,
    /// dropdown/radio/multi's `[a, b, c]`.
    pub options: Vec<String>,
    pub required: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    /// The card-text line (0-based) whose `= v` tail is this value.
    pub line: usize,
}

/// A widget card's spec.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetSpec {
    pub name: String,
    /// A field kind, or `form`.
    pub kind: String,
    pub field: Option<WidgetField>,
    pub fields: Vec<WidgetField>,
    pub target: Option<String>,
}

pub const KINDS: [&str; 8] = ["dropdown", "radio", "multi", "date", "number", "text", "area", "check"];

fn unquote(s: &str) -> &str {
    let b = s.as_bytes();
    if s.len() >= 2 && b[0] == b[s.len() - 1] && (b[0] == b'"' || b[0] == b'\'') {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// `[A-Za-z_]\w*`
pub fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `-?\d+(\.\d+)?([eE][+-]?\d+)?`
pub fn is_numlit(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (mant, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    };
    let (int, frac) = match mant.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (mant, None),
    };
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    digits(int) && frac.is_none_or(digits) && exp.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)))
}

/// A leading `-?\d+(\.\d+)?` of `s`, and the rest.
fn number(s: &str) -> Option<(f64, &str)> {
    let neg = s.starts_with('-') as usize;
    let int = s[neg..].find(|c: char| !c.is_ascii_digit()).map_or(s.len(), |i| i + neg);
    if int == neg {
        return None;
    }
    let mut end = int;
    if s[int..].starts_with('.') {
        let frac = s[int + 1..].find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len() - int - 1);
        if frac > 0 {
            end = int + 1 + frac;
        }
    }
    Some((s[..end].parse().ok()?, &s[end..]))
}

/// `lo..hi( step s)?` at the start of `rest`, and what follows it.
fn range(rest: &str) -> Option<(f64, f64, Option<f64>, &str)> {
    let (lo, r) = number(rest)?;
    let r = r.strip_prefix("..")?;
    let (hi, r) = number(r)?;
    let trimmed = r.trim_start();
    if trimmed.len() != r.len() {
        if let Some(after) = trimmed.strip_prefix("step") {
            if after.starts_with(char::is_whitespace) {
                if let Some((st, r2)) = number(after.trim_start()) {
                    return Some((lo, hi, Some(st), r2.trim_start()));
                }
            }
        }
    }
    Some((lo, hi, None, trimmed))
}

/// One `kind …opts = value` spec; `None` when the head word is not a
/// widget kind.
fn parse_field(s: &str, name: &str, line: usize) -> Option<WidgetField> {
    let kind: String = s.chars().take_while(|c| c.is_ascii_lowercase()).collect();
    if !KINDS.contains(&kind.as_str()) {
        return None;
    }
    let after = &s[kind.len()..];
    // `\b`: the kind word must end there
    if after.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let mut rest = after.trim_start();
    let mut options = Vec::new();
    let (mut min, mut max, mut step) = (None, None, None);
    if matches!(kind.as_str(), "dropdown" | "radio" | "multi") {
        if let Some(inner) = rest.strip_prefix('[') {
            if let Some(close) = inner.find(']') {
                options = inner[..close]
                    .split(',')
                    .map(|o| unquote(o.trim()).to_string())
                    .filter(|o| !o.is_empty())
                    .collect();
                rest = inner[close + 1..].trim_start();
            }
        }
    } else if kind == "number" {
        if let Some((lo, hi, st, r)) = range(rest) {
            (min, max, step) = (Some(lo), Some(hi), st);
            rest = r;
        }
    }
    let mut required = false;
    if let Some(r) = rest.strip_prefix("required") {
        if !r.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            required = true;
            rest = r.trim_start();
        }
    }
    let mut value = match rest.find('=') {
        Some(i) => unquote(rest[i + 1..].trim()).to_string(),
        None => String::new(),
    };
    // A narrow splice from false to true keeps the final 'e'. Concurrent
    // peers each insert "tru" before it. Decode that shared intent here so
    // the checkbox, submitted form and compiled binding agree. Leave the
    // source intact so future splices still use the document's offsets.
    if kind == "check" {
        if let Some(stem) = value.strip_suffix('e') {
            for part in ["tru", "fals"] {
                if stem.len() > part.len() && stem.trim_start_matches(part).is_empty() {
                    value = format!("{part}e");
                    break;
                }
            }
        }
    }
    Some(WidgetField { name: name.to_string(), kind, value, options, required, min, max, step, line })
}

/// A widget card's spec, or `None` when line 2 does not start with a
/// known kind (the card then shows a hint, not a control).
pub fn widget_spec(text: &str) -> Option<WidgetSpec> {
    let lines: Vec<&str> = text.split('\n').collect();
    let name = lines.first().map_or("", |l| l.trim()).to_string();
    let head = lines.get(1).map_or("", |l| l.trim());
    if let Some(after) = head.strip_prefix("form") {
        let a = after.trim();
        let target = if a.is_empty() {
            Some(None)
        } else {
            a.strip_prefix('→').and_then(|t| {
                let t = t.trim();
                (!t.is_empty() && !t.contains(char::is_whitespace)).then(|| Some(t.to_string()))
            })
        };
        let boundary = !after.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if let (Some(target), true) = (target, boundary) {
            let mut fields = Vec::new();
            for (i, l) in lines.iter().enumerate().skip(2) {
                if let Some((n, spec)) = l.trim_start().split_once(':') {
                    let n = n.trim_end();
                    if is_ident(n) {
                        if let Some(f) = parse_field(spec.trim(), n, i) {
                            fields.push(f);
                        }
                    }
                }
            }
            return Some(WidgetSpec { name, kind: "form".into(), field: None, fields, target });
        }
    }
    let field = parse_field(head, "", 1)?;
    Some(WidgetSpec { name, kind: field.kind.clone(), field: Some(field), fields: Vec::new(), target: None })
}

/// A Mimas string literal: `\`, `"` and newlines escaped (the web's
/// `MIM_STR`).
pub fn mim_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

/// `\n` and `\\` escapes in an `area` value, one at a time.
pub fn unesc_area(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' && matches!(it.peek(), Some('n') | Some('\\')) {
            out.push(if it.next() == Some('n') { '\n' } else { '\\' });
        } else {
            out.push(c);
        }
    }
    out
}

fn mim_lit(f: &WidgetField) -> String {
    match f.kind.as_str() {
        "check" => (if f.value == "true" { "true" } else { "false" }).into(),
        "number" => {
            if is_numlit(&f.value) {
                f.value.clone()
            } else {
                "null".into()
            }
        }
        "area" => mim_str(&unesc_area(&f.value)),
        "multi" => format!(
            "[{}]",
            f.value.split(',').map(str::trim).filter(|v| !v.is_empty()).map(mim_str).collect::<Vec<_>>().join(", ")
        ),
        _ => mim_str(&f.value),
    }
}

fn mim_type(f: &WidgetField) -> &'static str {
    match f.kind.as_str() {
        "check" => "bool",
        "multi" => "[str]",
        "number" if is_numlit(&f.value) => {
            if f.value.contains(['.', 'e', 'E']) {
                "float"
            } else {
                "int"
            }
        }
        "number" => "int?",
        _ => "str",
    }
}

/// Does `own` bind `name` with `let`, `const` or `fn`?
/// (`\b(let|const|fn)\s+name\b`)
pub fn binds(own: &str, name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for kw in ["let", "const", "fn"] {
        let mut from = 0;
        while let Some(i) = own[from..].find(kw) {
            let at = from + i;
            from = at + kw.len();
            if own[..at].chars().next_back().is_some_and(word) {
                continue;
            }
            let after = &own[at + kw.len()..];
            let trimmed = after.trim_start();
            if trimmed.len() == after.len() {
                continue;
            }
            if let Some(tail) = trimmed.strip_prefix(name) {
                if !tail.chars().next().is_some_and(word) {
                    return true;
                }
            }
        }
    }
    false
}

/// The `let` block for a page's widget cards (`(kind, text)` pairs, in
/// card order), `""` when there are none. A name the page already binds
/// (`let`/`const`/`fn`), an earlier widget, or the generated `data`
/// accessors win.
// r[impl program.assembly]
pub fn widget_lets<'a>(cards: impl IntoIterator<Item = (&'a str, &'a str)>, own: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for (kind, text) in cards {
        if kind != "widget" {
            continue;
        }
        let Some(s) = widget_spec(text) else { continue };
        if !is_ident(&s.name)
            || seen.contains(&s.name)
            || matches!(s.name.as_str(), "data" | "__card_data" | "__card_data_text")
            || binds(own, &s.name)
        {
            continue;
        }
        seen.push(s.name.clone());
        if s.kind == "form" {
            let fields: Vec<&WidgetField> = s.fields.iter().filter(|f| is_ident(&f.name)).collect();
            let tn = format!("__wgt_{}", s.name);
            out.push(format!(
                "struct {tn} {{ {} }}",
                fields.iter().map(|f| format!("{}: {}", f.name, mim_type(f))).collect::<Vec<_>>().join(", ")
            ));
            out.push(format!(
                "let {} = {tn} {{ {} }}",
                s.name,
                fields.iter().map(|f| format!("{} = {}", f.name, mim_lit(f))).collect::<Vec<_>>().join(", ")
            ));
        } else if s.kind == "multi" {
            out.push(format!("let {}: [str] = {}", s.name, mim_lit(s.field.as_ref().unwrap())));
        } else {
            out.push(format!("let {} = {}", s.name, mim_lit(s.field.as_ref().unwrap())));
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_specs() {
        let s = widget_spec("status\ndropdown [open, doing, done] = doing").unwrap();
        let f = s.field.unwrap();
        assert_eq!((s.kind.as_str(), f.value.as_str(), f.options.len()), ("dropdown", "doing", 3));
        let s = widget_spec("rate\nnumber 0..1 step 0.1 = 0.5").unwrap();
        let f = s.field.unwrap();
        assert_eq!((f.min, f.max, f.step, f.value.as_str()), (Some(0.0), Some(1.0), Some(0.1), "0.5"));
        let s = widget_spec("name\ntext required = \"pen\"").unwrap().field.unwrap();
        assert!(s.required);
        assert_eq!(s.value, "pen");
        assert!(widget_spec("x\nnumberx = 1").is_none());
        assert!(widget_spec("x\nnot a widget").is_none());
    }

    #[test]
    fn forms() {
        let s = widget_spec("draft\nform → orders\n  item: text = \"pen\"\n  qty: number 1..20 = 5").unwrap();
        assert_eq!(s.kind, "form");
        assert_eq!(s.target.as_deref(), Some("orders"));
        assert_eq!(s.fields.len(), 2);
        assert_eq!((s.fields[1].name.as_str(), s.fields[1].line, s.fields[1].max), ("qty", 3, Some(20.0)));
        assert_eq!(widget_spec("d\nform").unwrap().target, None);
        assert!(widget_spec("d\nformal = 1").is_none());
    }

    #[test]
    fn lets() {
        let cards = [
            ("widget", "a10\nnumber 50..550 = 141"),
            ("widget", "tags\nmulti [a, b, c] = a, c"),
            ("widget", "note\narea = \"one\\ntwo\""),
            ("widget", "draft\nform → orders\n  item: text = \"pen\"\n  qty: number = 5"),
            ("widget", "a10\nnumber 0..9 = 1"),
            ("widget", "taken\nnumber 0..9 = 1"),
            ("widget", "data\nnumber = 1"),
        ];
        let got = widget_lets(cards, "let taken = 2");
        assert_eq!(
            got,
            "let a10 = 141\nlet tags: [str] = [\"a\", \"c\"]\nlet note = \"one\\ntwo\"\nstruct __wgt_draft { item: str, qty: int }\nlet draft = __wgt_draft { item = \"pen\", qty = 5 }"
        );
    }
}
