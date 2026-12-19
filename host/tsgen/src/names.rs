//! Names. A Nina function, parameter or local is `snake_case`, and its
//! TypeScript name is `camelCase`. Types, struct fields, enum variants
//! and dict keys keep their spelling: they name data, and data crosses
//! files and wires.

/// Casing strategy for `@ts(string_union, ...)` payload-free enums.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseStyle {
    Pascal,
    Camel,
    Snake,
    Dash,
    AllCaps,
}

impl CaseStyle {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pascal_case" | "PascalCase" | "pascal" => Some(Self::Pascal),
            "camel_case" | "camelCase" | "camel" => Some(Self::Camel),
            "snake_case" | "snake" => Some(Self::Snake),
            "dash_case" | "dash-case" | "kebab_case" | "kebab-case" | "dash" | "kebab" => Some(Self::Dash),
            "all_caps" | "ALL_CAPS" | "screaming_snake" => Some(Self::AllCaps),
            _ => None,
        }
    }
}

/// Format a PascalCase Mimas enum variant name under `style`.
pub fn format_variant(variant: &str, style: CaseStyle) -> String {
    let words = split_words(variant);
    match style {
        CaseStyle::Pascal => words.iter().map(|w| cap_first(w)).collect(),
        CaseStyle::Camel => words
            .iter()
            .enumerate()
            .map(|(i, w)| if i == 0 { w.to_ascii_lowercase() } else { cap_first(w) })
            .collect(),
        CaseStyle::Snake => words.iter().map(|w| w.to_ascii_lowercase()).collect::<Vec<_>>().join("_"),
        CaseStyle::Dash => words.iter().map(|w| w.to_ascii_lowercase()).collect::<Vec<_>>().join("-"),
        CaseStyle::AllCaps => words.iter().map(|w| w.to_ascii_uppercase()).collect::<Vec<_>>().join("_"),
    }
}

fn split_words(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '-' {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let prev_lower = i > 0 && chars[i - 1].is_ascii_lowercase();
        let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
        if c.is_ascii_uppercase() && !cur.is_empty() && (prev_lower || next_lower) {
            words.push(std::mem::take(&mut cur));
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn cap_first(w: &str) -> String {
    let mut chars = w.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_ascii_uppercase().to_string() + &chars.as_str().to_ascii_lowercase(),
    }
}

/// `terms_wire` to `termsWire`. An underscore between a letter or digit
/// and a lowercase letter goes, and the letter after it goes up. Every
/// other underscore stays (`_unused`, `MAX_LEN`, `x_1`).
pub fn camel(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len());
    let mut i = 0;
    while i < chars.len() {
        let joins = chars[i] == '_'
            && i > 0
            && chars[i - 1].is_ascii_alphanumeric()
            && chars.get(i + 1).is_some_and(|c| c.is_ascii_lowercase());
        if joins {
            out.push(chars[i + 1].to_ascii_uppercase());
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Whether `name` is a plain ASCII identifier. Nina also takes dashes,
/// glyphs and emoji in names. Those are refused.
pub fn is_ident(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `.name` can read a property: an ASCII identifier name, where
/// `$` counts as a letter and reserved words are allowed.
pub fn is_member_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

// r[impl tsgen.js.prop-key]
/// The text after an object that reads the property `name`: `.name` when
/// that is valid TypeScript, else `['name']`. With `optional`, `?.name` or
/// `?.['name']`.
pub fn member(name: &str, optional: bool) -> String {
    match (is_member_name(name), optional) {
        (true, false) => format!(".{name}"),
        (true, true) => format!("?.{name}"),
        (false, false) => format!("[{}]", quote(name)),
        (false, true) => format!("?.[{}]", quote(name)),
    }
}

/// Words a TypeScript binding cannot take.
pub fn is_reserved(name: &str) -> bool {
    const WORDS: &[&str] = &[
        "arguments", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete",
        "do", "else", "enum", "eval", "export", "extends", "false", "finally", "for", "function", "if", "implements",
        "import", "in", "instanceof", "interface", "let", "new", "null", "package", "private", "protected", "public",
        "return", "static", "super", "switch", "this", "throw", "true", "try", "typeof", "undefined", "var", "void",
        "while", "with", "yield",
    ];
    WORDS.contains(&name)
}

/// A single-quoted TypeScript string literal.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// The literal part of a template literal.
pub fn template_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('`', "\\`").replace("${", "\\${")
}

/// An object key: bare when it is an identifier, quoted when it is not.
pub fn key(name: &str) -> String {
    if is_ident(name) { name.to_string() } else { quote(name) }
}

/// The parts of a path as written, with `.` dropped and each `..`
/// taking back the part before it: `a/./b/../c` is `["a", "c"]`. A `..`
/// past the start stays. Backslashes normalize to `/` so Windows paths
/// never leak into import specifiers.
pub fn normalize(p: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in p.replace('\\', "/").split('/') {
        match part {
            "" | "." => {}
            ".." if out.last().is_some_and(|l| l != "..") => drop(out.pop()),
            part => out.push(part.to_string()),
        }
    }
    out
}

/// The import specifier that reaches `to` from the file `from`. Both
/// are paths as written, relative to one directory. `test/a.gen.test.ts`
/// and `src/a.gen.ts` give `../src/a.gen.ts`. Backslashes normalize to `/`
/// so emitted JS/TS imports always use POSIX separators.
pub fn relative_import(from: &str, to: &str) -> String {
    let (mut from, to) = (normalize(from), normalize(to));
    from.pop();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let ups = from.len() - shared;
    let mut out: Vec<String> = if ups == 0 { vec![".".into()] } else { vec!["..".into(); ups] };
    out.extend(to[shared..].iter().cloned());
    out.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_names_become_camel_names() {
        assert_eq!(camel("terms_wire"), "termsWire");
        assert_eq!(camel("guest_may_open"), "guestMayOpen");
        assert_eq!(camel("who"), "who");
        assert_eq!(camel("_unused"), "_unused");
        assert_eq!(camel("MAX_LEN"), "MAX_LEN");
        assert_eq!(camel("x_1"), "x_1");
        assert_eq!(camel("a__b"), "a__b");
    }

    #[test]
    fn strings_keep_their_text_and_escape_their_quotes() {
        assert_eq!(quote("The page’s people · it's"), "'The page’s people · it\\'s'");
        assert_eq!(quote("a\nb\\"), "'a\\nb\\\\'");
        assert_eq!(template_text("a`b${c}"), "a\\`b\\${c}");
    }

    #[test]
    fn a_key_that_is_not_a_name_reads_with_brackets() {
        assert_eq!(member("$type", false), ".$type");
        assert_eq!(member("default", false), ".default");
        assert_eq!(
            member("https://plc.directory/", false),
            "['https://plc.directory/']"
        );
        assert_eq!(member("a-b", true), "?.['a-b']");
        assert_eq!(member("2x", false), "['2x']");
        assert_eq!(member("has space", false), "['has space']");
        assert_eq!(member("", false), "['']");
        assert_eq!(member("x", true), "?.x");
    }

    #[test]
    fn a_path_normalizes_its_dots() {
        assert_eq!(
            normalize("host/web/components/../memex/./venti"),
            ["host", "web", "memex", "venti"]
        );
        assert_eq!(normalize("./a/b"), ["a", "b"]);
        assert_eq!(normalize("../x"), ["..", "x"]);
    }

    #[test]
    fn an_import_path_is_relative_to_the_importing_file() {
        assert_eq!(relative_import("host/web/test/terms.gen.test.ts", "host/web/src/terms.gen.ts"), "../src/terms.gen.ts");
        assert_eq!(relative_import("a.gen.test.ts", "a.gen.ts"), "./a.gen.ts");
        assert_eq!(relative_import("t/x/a.test.ts", "./t/a.gen.ts"), "../a.gen.ts");
        assert_eq!(relative_import("src/a.gen.ts", "src\\kit-a.gen.ts"), "./kit-a.gen.ts");
        assert_eq!(relative_import("host\\web\\test\\a.gen.test.ts", "host\\web\\src\\kit-a.gen.ts"), "../src/kit-a.gen.ts");
    }
}
