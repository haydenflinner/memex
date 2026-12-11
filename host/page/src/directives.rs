//! The page directives the hosts read from source text before anything
//! compiles. One parser for every host (r[impl page.directives]): eval, the thin body, the pdf
//! printer and (through wasm) the web app read these functions instead
//! of keeping twins.
//!
//! - `use "name";`: an import. A trailing `// comment` may follow the
//!   `;`. `use "name" as k;` imports the page as the module `k`: its
//!   items are `k::item`, and only its `pub` items reach the page
//!   (`lina.use.page.as`). A `granting { rng, net }` clause may sit between the quoted
//!   name and the `;` (`mimas.use.page.granting`); the line stays in the
//!   page's text, so the compiler reads the clause itself.
//! - `embed "name";`: an embed, the same line with the other word. The
//!   splice ([`crate::splice`]) puts the whole page at that spot, where
//!   an import brings only definitions, ahead of the page.
//! - A ```` ``` ```` prose island: lines inside it are prose, never
//!   directives.

/// One `use "…";` or `embed "…";` line: the page it names, when it
/// carries one the text inside its `granting { … }` braces, and which
/// word it starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeLine {
    pub name: String,
    /// `use "name" as k;`: the module name the page's items sit under.
    pub alias: Option<String>,
    pub granting: Option<String>,
    /// `embed "…";`: the page's content at this spot, not an import.
    pub embed: bool,
}

/// Whether a raw source line sits inside a ```` ``` ```` prose island:
/// true on the fence lines and every line they hold. `in_island` carries
/// the state across a whole-text scan. A line whose content opens with
/// ```` ``` ```` enters one; once inside, only a line whose whole content
/// is ```` ``` ```` leaves. The lexer's `line_in_island` and the web's
/// `lineInIsland` follow the same rule.
pub fn line_in_island(line: &str, in_island: &mut bool) -> bool {
    if *in_island {
        if line.trim() == "```" {
            *in_island = false;
        }
        true
    } else {
        *in_island = line.trim_start().starts_with("```");
        *in_island
    }
}

/// The include a line declares, if it is exactly a `use "name";` or an
/// `embed "name";` line (with an optional `granting { … }` clause before
/// the `;` and an optional `//` comment after it). Any other text on the
/// line makes it not an include.
// r[impl include.syntax]
// r[impl include.embed.syntax]
pub fn include_line(line: &str) -> Option<IncludeLine> {
    let t = line.trim();
    let (embed, rest) = match t.strip_prefix("use") {
        Some(rest) => (false, rest),
        None => (true, t.strip_prefix("embed")?),
    };
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let quoted = rest.trim_start().strip_prefix('"')?;
    let (name, tail) = quoted.split_once('"')?;
    if name.contains('\n') {
        return None;
    }
    let mut tail = tail.trim_start_matches([' ', '\t']);
    // `use "kit" as k;` (r[impl lina.use.page.as]); an embed has no alias
    let mut alias = None;
    if let Some(after) = tail.strip_prefix("as").filter(|a| a.starts_with([' ', '\t'])) {
        if embed {
            return None;
        }
        let after = after.trim_start_matches([' ', '\t']);
        let end = after
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let k = &after[..end];
        if k.is_empty() || k.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        alias = Some(k.to_string());
        tail = after[end..].trim_start_matches([' ', '\t']);
    }
    let mut granting = None;
    if let Some(after) = tail.strip_prefix("granting") {
        if !after.starts_with([' ', '\t', '{']) {
            return None;
        }
        let inner = after.trim_start_matches([' ', '\t']).strip_prefix('{')?;
        let (body, after) = inner.split_once('}')?;
        granting = Some(body.trim().to_string());
        tail = after.trim_start_matches([' ', '\t']);
    }
    let tail = tail.strip_prefix(';')?.trim();
    if !(tail.is_empty() || tail.starts_with("//")) {
        return None;
    }
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some(IncludeLine {
        name: name.to_string(),
        alias,
        granting,
        embed,
    })
}

/// Every include `src` declares, in order, skipping prose islands.
pub fn include_lines(src: &str) -> Vec<IncludeLine> {
    let mut in_island = false;
    src.lines()
        .filter(|l| !line_in_island(l, &mut in_island))
        .filter_map(include_line)
        .collect()
}

/// An include line of a page: where it sits, and whether it imports
/// (`use`, spliced ahead of the page wherever the line sits) or embeds
/// (`embed`, spliced in place).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeSite {
    pub name: String,
    /// `use "name" as k;`: the module name (see [`IncludeLine::alias`]).
    pub alias: Option<String>,
    /// Byte offset where the line starts.
    pub start: usize,
    /// Byte offset past the line's newline (or the end of the text).
    pub end: usize,
    /// A `use` line: an import, hoisted ahead of the page. Always
    /// `!embed`; the field keeps the name the hosts read.
    pub head: bool,
    /// An `embed` line: the page's content lands at this spot.
    pub embed: bool,
}

/// The include sites of `src`. The first `from` bytes are a generated
/// card block (widget, table and `page` lets): lines there are not
/// sites. Where a `use` line sits does not matter: every import is
/// hoisted (`include.import.hoist`).
// r[impl include.import.hoist]
// r[impl program.assembly.head]
pub fn include_sites(src: &str, from: usize) -> Vec<IncludeSite> {
    let mut out = Vec::new();
    let mut in_island = false;
    let mut at = 0;
    for line in src.split_inclusive('\n') {
        let in_is = line_in_island(line, &mut in_island);
        let start = at;
        at += line.len();
        if start < from || in_is {
            continue;
        }
        if let Some(inc) = include_line(line) {
            out.push(IncludeSite {
                name: inc.name,
                alias: inc.alias,
                start,
                end: at,
                head: !inc.embed,
                embed: inc.embed,
            });
        }
    }
    out
}

/// One `[[name]]` or `[[name|label]]` link in a text: byte offsets of the
/// whole link, the name and the label as written (not trimmed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageLink {
    pub start: usize,
    pub end: usize,
    pub name: String,
    pub label: Option<String>,
}

/// Every `[[link]]` in `text`, in order. A name has no `[`, `]` or `|`
/// and is not empty; a label has no `[` or `]`. Links are navigation
/// only: code dependencies come from `use` lines.
// r[impl page.directives]
pub fn page_links(text: &str) -> Vec<PageLink> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("[[") {
        let start = from + i;
        let body = &text[start + 2..];
        let name_len = body.find(['[', ']', '|']).unwrap_or(body.len());
        let name = &body[..name_len];
        let after = &body[name_len..];
        let (label, rest) = if let Some(l) = after.strip_prefix('|') {
            let ll = l.find(['[', ']']).unwrap_or(l.len());
            (Some(&l[..ll]), &l[ll..])
        } else {
            (None, after)
        };
        if !name.is_empty() && rest.starts_with("]]") {
            let end = text.len() - rest.len() + 2;
            out.push(PageLink { start, end, name: name.to_string(), label: label.map(str::to_string) });
            from = end;
        } else {
            from = start + 1;
        }
    }
    out
}

/// A byte offset of `src` as a UTF-16 index, the unit JavaScript strings
/// count in. The wasm bindings hand offsets to the web through this.
pub fn utf16_index(src: &str, byte: usize) -> usize {
    src[..byte.min(src.len())].encode_utf16().count()
}

/// A UTF-16 index of `src` as a byte offset (the inverse of
/// [`utf16_index`]; an index inside a surrogate pair rounds up).
pub fn byte_index(src: &str, utf16: usize) -> usize {
    let mut n = 0;
    for (b, c) in src.char_indices() {
        if n >= utf16 {
            return b;
        }
        n += c.len_utf16();
    }
    src.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(l: &str) -> Option<String> {
        include_line(l).map(|i| i.name)
    }

    #[test]
    fn plain_includes() {
        assert_eq!(name("use \"img\";"), Some("img".into()));
        assert_eq!(name("  use \"img\";   // the scene vocabulary"), Some("img".into()));
        assert_eq!(name("use \"game-kit\";//tight"), Some("game-kit".into()));
        assert_eq!(name("use \" img \";"), Some("img".into()));
        assert_eq!(name("use \"nope\"; extra()"), None);
        assert_eq!(name("use game;"), None);
        assert_eq!(name("fn f() { use \"img\"; }"), None);
        assert_eq!(name("use \"\";"), None);
    }

    // r[verify include.syntax]
    #[test]
    fn a_granting_clause_is_still_an_include() {
        assert_eq!(
            include_line("use \"kit\" granting { rng, net };"),
            Some(IncludeLine { name: "kit".into(), alias: None, granting: Some("rng, net".into()), embed: false })
        );
        assert_eq!(
            include_line("use \"kit\" granting {};  // pure"),
            Some(IncludeLine { name: "kit".into(), alias: None, granting: Some(String::new()), embed: false })
        );
        assert_eq!(name("use \"kit@latest\" granting{rng};"), Some("kit@latest".into()));
        assert_eq!(name("use \"kit\" granting rng;"), None);
        assert_eq!(name("use \"kit\" grantingx { rng };"), None);
        assert_eq!(name("use \"kit\" granting { rng }; more()"), None);
    }

    #[test]
    fn islands_hold_prose() {
        let src = "```\ndoc block\n    use \"phantom\";\n```\nuse \"real\";";
        let names: Vec<String> = include_lines(src).into_iter().map(|i| i.name).collect();
        assert_eq!(names, ["real"]);
    }

    // r[verify include.import.hoist]
    #[test]
    fn sites_and_the_card_block() {
        let own = "// a submission\nuse \"kit\";\nconst WHO = \"fay\";\nuse \"more\";\nembed \"run\";\n";
        let sites = include_sites(own, 0);
        let got: Vec<(&str, bool, bool)> =
            sites.iter().map(|s| (s.name.as_str(), s.head, s.embed)).collect();
        assert_eq!(
            got,
            [("kit", true, false), ("more", true, false), ("run", false, true)],
            "a use after code still imports; only embed lands in place"
        );
        assert_eq!(&own[sites[0].start..sites[0].end], "use \"kit\";\n");
        let text = format!("use \"x\";\n\n{own}");
        let sites = include_sites(&text, "use \"x\";\n\n".len());
        assert_eq!(sites[0].name, "kit", "lines in the card block are not sites");
    }

    // r[verify lina.use.page.as]
    #[test]
    fn an_as_clause_names_the_module() {
        let l = include_line("use \"kit-a\" as a;").unwrap();
        assert_eq!((l.name.as_str(), l.alias.as_deref()), ("kit-a", Some("a")));
        let l = include_line("use \"kit\" as k granting { rng };  // the kit").unwrap();
        assert_eq!((l.alias.as_deref(), l.granting.as_deref()), (Some("k"), Some("rng")));
        assert_eq!(include_line("use \"kit\";").unwrap().alias, None);
        assert_eq!(name("use \"kit\" as ;"), None);
        assert_eq!(name("use \"kit\" as 9k;"), None);
        assert_eq!(name("use \"kit\" as k j;"), None);
        assert_eq!(name("use \"kit\" asx;"), None);
        assert_eq!(name("embed \"run\" as r;"), None, "an embed lands in place: no module");
        let sites = include_sites("use \"kit-a\" as a;\nuse \"kit-b\";\n", 0);
        assert_eq!(sites[0].alias.as_deref(), Some("a"));
        assert_eq!(sites[1].alias, None);
    }

    // r[verify include.embed.syntax]
    #[test]
    fn an_embed_line() {
        assert_eq!(
            include_line("embed \"slide-2\" granting { rng };  // the demo"),
            Some(IncludeLine { name: "slide-2".into(), alias: None, granting: Some("rng".into()), embed: true })
        );
        assert_eq!(name("  embed \"run\";"), Some("run".into()));
        assert_eq!(name("embed(\"run\");"), None);
        assert_eq!(name("embedded \"run\";"), None);
        assert_eq!(name("embed run;"), None);
        assert_eq!(include_line("use \"kit\";").map(|i| i.embed), Some(false));
    }

    // r[verify page.directives]
    #[test]
    fn utf16_round_trips() {
        let s = "a↔b😀c";
        for (b, _) in s.char_indices() {
            assert_eq!(byte_index(s, utf16_index(s, b)), b);
        }
        assert_eq!(utf16_index(s, s.len()), 6);
    }

    #[test]
    fn links() {
        let l = page_links("go [[adv-hall]] or [[adv-door|step outside]], not [[a]b]] or [[]] [[x|y");
        let got: Vec<(&str, Option<&str>)> = l.iter().map(|k| (k.name.as_str(), k.label.as_deref())).collect();
        assert_eq!(got, [("adv-hall", None), ("adv-door", Some("step outside"))]);
        let t = "x [[a|b]] y";
        assert_eq!(&t[l_of(t).start..l_of(t).end], "[[a|b]]");
        assert_eq!(page_links("[[[x]]]").iter().map(|k| k.name.as_str()).collect::<Vec<_>>(), ["x"]);
    }

    fn l_of(t: &str) -> PageLink {
        page_links(t).remove(0)
    }
}
