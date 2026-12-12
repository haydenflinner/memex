//! Host-side view of the page's `check` lines.
//!
//! Mimas parses `check <expr>` natively (each line lowers to a `#[tests]`
//! case named by its source snippet) so this module only *finds* checks
//! for line-mapped overlays and name filters. Nothing is rewritten or
//! synthesized before compile.
//!
//! Recognized: `check` at the start of a (trimmed, comment-stripped) line
//! followed by whitespace and an expr. `,`/`;` chain more checks on the
//! same line. The retired `check:` / `check { }` list forms aren't found
//! here. The compiler flags them itself.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub line: usize,
    /// The check text split at its top-level `==`, `left`/`right` are
    /// display halves for overlays and reports; a check with no `==`
    /// shows as `expr` vs `true`.
    pub left: String,
    pub right: String,
    /// The name the check was registered under, its expr's source
    /// snippet, exactly as `mimas-parse` slices it.
    pub name: String,
}

impl Check {
    /// The name `Vm::tests()`/`call_fn_result` knows this check by.
    pub fn test_name(&self) -> &str {
        &self.name
    }

    pub fn mentions(&self, name: &str) -> bool {
        self.name.contains(&format!("{name}("))
    }

    pub fn overlay_line(&self) -> String {
        format!("L{}  {}", self.line, self.name)
    }

    pub fn counts_overlay(&self) -> String {
        format!("line      {}\nexpr      {}", self.line, self.name)
    }
}

/// One check statement that opens on line `i`: the line it ends on and
/// the expr text, `None` when line `i` opens no check. Shared by
/// `parse` (which keeps the names) and `strip` (which cuts the lines).
fn check_stmt_at(lines: &[&str], page: &Page, i: usize) -> Option<(usize, String)> {
    let code = strip_comment(lines[i]).trim();
    let rest = code.strip_prefix("check");
    // Mirror `check_intro`: `check` opens a check only when a same-line
    // expr follows, `check(x)`/`check[0]`/`check-1` touching the word
    // are expressions on an ordinary `check` name, while a blank after
    // the word opens a check before `(`, `[`, `-` and `{` as it does
    // before a name (`check (a * b).same(c)`, `check [1 2] == xs`).
    // `check {` opens a check whose expr is a block
    // (`check { let a = 2; a * 3 } == 6`), `check:` is a retired form the
    // compiler flags itself, and `check` alone on a line is an ident.
    // r[impl check.spaced]
    let is_check = rest.is_some_and(|r| {
        r.starts_with(|c: char| c.is_whitespace())
            && r.trim_start().chars().next().is_some_and(|c| {
                c.is_alphabetic()
                    || c == '_'
                    || c == '"'
                    || c == '!'
                    || c.is_ascii_digit()
                    || matches!(c, '(' | '[' | '-' | '~' | '{')
            })
    });
    if !is_check {
        return None;
    }
    // The check's expr follows the grammar's own continuation rules: a
    // line break inside a bracket group, after a dangling infix/word
    // operator, or before a `.`/`::`/`?`/`,`/`;`-leading line does
    // not end it. Blank and comment-only lines are transparent to the
    // lexer, so they are transparent here too.
    let mut code = rest.unwrap().to_string();
    let mut end = i;
    while let Some(next) = continuation(lines, end, &code, page) {
        code.push('\n');
        code.push_str(strip_comment(lines[next]));
        end = next;
    }
    Some((end, code))
}

/// Whether line `i` starts a ``` prose island; callers advance past the
/// island's closing ``` line themselves.
fn opens_island(lines: &[&str], i: usize) -> bool {
    lines[i].trim_start().starts_with("```")
}

pub fn parse(source: &str) -> Vec<Check> {
    let lines: Vec<&str> = source.lines().collect();
    let page = Page::of(source, &lines);
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        // A ``` prose island is text, not code: the lexer skips it from
        // a line that starts with ``` to the next line that is only ```,
        // so a sentence in it that starts with "check" is no check.
        if opens_island(&lines, i) {
            i += 1;
            while i < lines.len() && lines[i].trim() != "```" {
                i += 1;
            }
            i += 1;
            continue;
        }
        let Some((end, code)) = check_stmt_at(&lines, &page, i) else {
            i += 1;
            continue;
        };
        // The registered name is the source slice, so the comments and blank
        // lines inside a wrapped check are part of it; only the last line's
        // trailing comment falls outside.
        let text = if end == i {
            code
        } else {
            let first = lines[i]
                .trim_start()
                .strip_prefix("check")
                .unwrap_or_default();
            let mut text = first.to_string();
            for line in &lines[i + 1..end] {
                text.push('\n');
                text.push_str(line);
            }
            text.push('\n');
            text.push_str(strip_comment(lines[end]));
            text
        };
        for piece in split_checks(&text) {
            if let Some(c) = parse_check_line(i + 1, piece) {
                out.push(c);
            }
        }
        i = end + 1;
    }
    out
}

/// The physical line index a check's accumulated `text` continues onto,
/// `None` when the check ends at `at`. Matches `infix_binds`/
/// `chain_accesses` in mimas-parse: an expr reaches past its line break
/// when brackets are still open, when the last token is an infix
/// operator (it bound on its own line), or when the next real line opens
/// with a postfix chain (`::`, `.`, `?`) or a chain separator (`,`/`;`).
fn continuation(lines: &[&str], at: usize, text: &str, page: &Page) -> Option<usize> {
    let mut next = at + 1;
    // Blank/comment-only lines are invisible to the lexer, skip them when
    // looking for a continuation trigger, and absorb them when one lands.
    while next < lines.len() && strip_comment(lines[next]).trim().is_empty() {
        next += 1;
    }
    if next >= lines.len() {
        return None;
    }
    if unclosed_depth(text) > 0 || dangles(text) {
        return Some(next);
    }
    let lead = strip_comment(lines[next]).trim_start();
    if page.leads_with_infix(lead, text, next) {
        return Some(next);
    }
    (lead.starts_with("::")
        || lead.starts_with('.')
        || lead.starts_with('?')
        || lead.starts_with(',')
        || lead.starts_with(';'))
    .then_some(next)
}

/// The glyphs `mimas-parse`'s lexer reads as infix operators. The other math
/// glyphs open statements (`∑`, `¬`, `‖`, `⊗`, the arrows) or are name chars.
const INFIX_GLYPHS: &str = "±÷⊕⊻⍲⍱∧∨⋅·×∘⊠⊞⊟⊡∩∪⊖⊎⋈≈≠≤≥∈∉";

/// What a page's own declarations change about how its lines lex: the glyphs
/// it declares as operators (`infix ⊛ = combine;`, `declare_glyphs` in
/// mimas-parse) and the word operators a `fn and`/`fn or` turns back into
/// names, per `//# page:` region and through its `use`s (the mimas lexer's
/// own `shadow_table`).
struct Page {
    glyphs: Vec<String>,
    shadow: Vec<(usize, [bool; 3])>,
    line_starts: Vec<usize>,
}

impl Page {
    fn of(source: &str, lines: &[&str]) -> Self {
        let mut page = Page {
            glyphs: Vec::new(),
            shadow: parse::lex::shadow_table(source),
            line_starts: source
                .split_inclusive('\n')
                .scan(0, |at, line| Some(std::mem::replace(at, *at + line.len())))
                .collect(),
        };
        let mut in_island = false;
        for line in lines {
            if in_island {
                in_island = line.trim() != "```";
                continue;
            }
            if line.trim_start().starts_with("```") {
                in_island = true;
                continue;
            }
            let code = strip_comment(line);
            for (at, _) in code.match_indices("infix") {
                if code[..at].ends_with(is_ident_char) {
                    continue;
                }
                if let Some(glyph) = code[at + "infix".len()..]
                    .strip_prefix(char::is_whitespace)
                    .and_then(|r| r.trim_start().split_once(char::is_whitespace))
                    .filter(|(_, r)| r.trim_start().starts_with('='))
                    .map(|(g, _)| g)
                {
                    page.glyphs.push(glyph.to_string());
                }
            }
        }
        page
    }

    /// Whether `and`/`or` are names rather than operators on line `line`,
    /// in `SHADOWABLE_WORDS` order.
    fn shadowed(&self, line: usize) -> [bool; 3] {
        let at = self.line_starts.get(line).copied().unwrap_or(usize::MAX);
        parse::lex::shadow_at(&self.shadow, at)
    }

    /// `lead` opens with an infix operator that continues the expression
    /// above, as `infix_continues` in mimas-parse reads it: any operator that
    /// cannot open a statement, `||`/`or` unless a closure body or return type
    /// follows, `+`/`-` only after a token that can end an expression, and an
    /// `else` that carries on an `if`. `!`, `&`, `|`, `~`, `..`, `not`, a name
    /// (`mod`, `xor`, `or-foo`, a shadowed `and`) and a `/*` comment open a
    /// statement of their own.
    // r[impl lina.line.infix]
    fn leads_with_infix(&self, lead: &str, text: &str, line: usize) -> bool {
        let word = |w: &str| ends_word(lead, w);
        let [and_shadowed, or_shadowed, _] = self.shadowed(line);
        let or = lead.strip_prefix("||").or(lead
            .strip_prefix("or")
            .filter(|_| !or_shadowed && word("or")));
        if let Some(rest) = or {
            let rest = rest.trim_start();
            return !(rest.starts_with('{') || rest.starts_with("->"));
        }
        if lead.starts_with(['+', '-']) && !lead.starts_with("->") {
            return text.trim_end().ends_with(|c: char| {
                c.is_alphanumeric() || matches!(c, '_' | ')' | ']' | '"' | '!' | '?')
            });
        }
        if lead.starts_with("/*") {
            return false;
        }
        // `!in` is the operator whenever no name char follows it: the lexer
        // reads `!in-foo` as `!in` `-foo`
        let not_in = lead
            .strip_prefix("!in")
            .is_some_and(|r| !r.starts_with(is_ident_char));
        not_in
            || [
                "&&", "!=", "==", "??", "~/", "~=", "*", "/", "<", ">", "%", "^",
            ]
            .iter()
            .any(|op| lead.starts_with(op))
            || lead.starts_with(|c: char| INFIX_GLYPHS.contains(c))
            || self.glyphs.iter().any(|g| lead.starts_with(g.as_str()))
            || (word("and") && !and_shadowed)
            || ["in", "absolve", "else"].into_iter().any(word)
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `s` starts with the whole word `w`: no name char follows it, and no
/// `-name` either, which the lexer folds into one kebab-case name
/// (`or-foo`, `in-range`).
fn ends_word(s: &str, w: &str) -> bool {
    s.strip_prefix(w).is_some_and(|r| {
        let mut rest = r.chars();
        match rest.next() {
            Some(c) if is_ident_char(c) => false,
            Some('-') => !rest.next().is_some_and(is_ident_char),
            _ => true,
        }
    })
}

/// `(`/`[`/`{` balance of `s`, strings skipped, positive means the expr
/// is mid-group and the next line is inside it.
fn unclosed_depth(s: &str) -> i32 {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut prev = '\0';
    for c in s.chars() {
        match c {
            '"' if prev != '\\' => in_string = !in_string,
            _ if in_string => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        prev = c;
    }
    depth
}

/// `s` ends with a binary operator, so the next line is its right
/// operand. Symbolic ops end the line in an operator char; `mod`/`xor`/
/// `in`/`!in` are the word spellings (`?`/`!`/`%`/`.`/`,`/`;` are absent
///, postfix or chain separators, the line's expr is already complete).
fn dangles(s: &str) -> bool {
    let mut last = '\0';
    let mut in_string = false;
    let mut prev = '\0';
    // The last word so `mod`/`xor`/`in` can be matched on word boundary.
    let mut word = String::new();
    for c in s.chars() {
        match c {
            '"' if prev != '\\' => in_string = !in_string,
            _ => {}
        }
        if in_string {
            prev = c;
            continue;
        }
        if c.is_whitespace() {
            word.clear();
        } else {
            last = c;
            // a `-` inside a word is part of a kebab name (`has-else`)
            if is_ident_char(c) || (c == '-' && !word.is_empty()) {
                word.push(c);
            } else {
                word.clear();
            }
        }
        prev = c;
    }
    if matches!(word.as_str(), "mod" | "xor" | "in" | "else") {
        return true;
    }
    matches!(
        last,
        '+' | '-' | '*' | '/' | '=' | '<' | '>' | '&' | '|' | '^' | '~' | '±' | ':'
    )
}

pub fn count(source: &str) -> usize {
    parse(source).len()
}

/// The source with every top-level `check` statement's lines removed —
/// the module form of a page's program, for an import that should not
/// carry the page's own test noise. A check that shares its line with
/// nothing else costs the line; blank runs it leaves are kept (the
/// splice is text).
// r[impl lina.use.memex.module]
pub fn strip(source: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let page = Page::of(source, &lines);
    let mut cut = vec![false; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if opens_island(&lines, i) {
            i += 1;
            while i < lines.len() && lines[i].trim() != "```" {
                i += 1;
            }
            i += 1;
            continue;
        }
        match check_stmt_at(&lines, &page, i) {
            Some((end, _)) => {
                for line in cut.iter_mut().take(end + 1).skip(i) {
                    *line = true;
                }
                i = end + 1;
            }
            None => i += 1,
        }
    }
    let kept: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !cut[*i])
        .map(|(_, l)| *l)
        .collect();
    let mut out = kept.join("\n");
    if source.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

pub fn for_name(source: &str, only_name: Option<&str>) -> Vec<Check> {
    matching(source, None, only_name)
}

pub fn matching(source: &str, only_line: Option<usize>, only_name: Option<&str>) -> Vec<Check> {
    parse(source)
        .into_iter()
        .filter(|e| only_line.is_none_or(|line| e.line == line))
        .filter(|e| only_name.is_none_or(|n| e.mentions(n)))
        .collect()
}

/// The law checks the compiler registered (`law <Pact> for <T>: <law>`, from
/// a pact's `check |x| …` lines -- `mimas.pact.law`), each placed on the line
/// of its `impl <Pact> for <T>`. `registered` is the compiled program's test
/// names; a law whose impl isn't in `source` (an include's) sits on line 1.
// r[impl lina.pact.law.impl]
pub fn laws(source: &str, registered: &[String]) -> Vec<Check> {
    registered
        .iter()
        .filter_map(|name| {
            let rest = name.strip_prefix("law ")?;
            let (head, law) = rest.split_once(": ")?;
            let (pact, ty) = head.split_once(" for ")?;
            let line = source
                .lines()
                .position(|l| {
                    let words: Vec<&str> = strip_comment(l).split_whitespace().collect();
                    words.windows(4).any(|w| {
                        w[0] == "impl"
                            && w[1] == pact
                            && w[2] == "for"
                            && w[3].trim_end_matches('{') == ty
                    })
                })
                .map_or(1, |i| i + 1);
            Some(Check {
                line,
                left: law.to_string(),
                right: "true".into(),
                name: name.clone(),
            })
        })
        .collect()
}

/// Checks on the page, optionally only those that mention `name(`.
pub fn list_overlay(source: &str, only_name: Option<&str>) -> String {
    let list = for_name(source, only_name);
    if list.is_empty() {
        return "checks: (none)".into();
    }
    let mut lines = vec![format!("checks ({})", list.len())];
    for e in list {
        lines.push(format!("  {}", e.overlay_line()));
    }
    lines.join("\n")
}

/// `line` without a trailing `// comment` (a `//` inside a string stays).
fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut prev = '\0';
    for (i, c) in line.char_indices() {
        match c {
            '"' if prev != '\\' => in_string = !in_string,
            '/' if !in_string && prev == '/' => return &line[..i - 1],
            _ => {}
        }
        prev = c;
    }
    line
}

/// `s` with every `//` and `/* */` comment blanked to spaces, byte for byte,
/// so a structural scan over it can slice `s` at the same offsets and a
/// comma, quote, bracket or `==` inside a comment is never read as code.
fn mask_comments(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let mut in_string = false;
    while i < b.len() {
        let c = b[i];
        if in_string {
            out.push(c);
            if c == b'\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 1;
            } else if c == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        let end = match (c, b.get(i + 1)) {
            (b'/', Some(b'/')) => b[i..]
                .iter()
                .position(|&c| c == b'\n')
                .map_or(b.len(), |n| i + n),
            (b'/', Some(b'*')) => s[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2),
            _ => {
                in_string = c == b'"';
                out.push(c);
                i += 1;
                continue;
            }
        };
        out.extend(b[i..end].iter().map(|&c| if c == b'\n' { c } else { b' ' }));
        i = end;
    }
    String::from_utf8(out).expect("only whole comments are blanked")
}

/// One check fragment → a `Check`. `left == right` when the expr has a
/// top-level `==`, otherwise the whole expr is a bare-expr check
/// (`expr == true`, display-wise). The registered name is the fragment
/// itself, matching the snippet `mimas-parse` slices.
fn parse_check_line(line: usize, raw: &str) -> Option<Check> {
    let name = raw.trim().trim_end_matches([';', ',']).trim();
    if name.is_empty() {
        return None;
    }
    let (left, right) = top_eq(name)
        .map(|(l, r)| (l.to_string(), r.to_string()))
        .unwrap_or_else(|| (name.to_string(), "true".into()));
    Some(Check {
        line,
        left,
        right,
        name: name.to_string(),
    })
}

/// The last `==` at bracket depth 0, strings skipped, the check's
/// comparison. `a == b == c` is left-associative, so the last `==` is
/// the outermost split.
fn top_eq(expr: &str) -> Option<(&str, &str)> {
    let masked = mask_comments(expr);
    let bytes = masked.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut at = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => in_string = !in_string,
            _ if in_string => {}
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 && bytes.get(i + 1) == Some(&b'=') => {
                at = Some(i);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    at.map(|i| (expr[..i].trim(), expr[i + 2..].trim()))
}

/// Whether the comma at `i` groups a number's digits (`1,000`), as the
/// mimas lexer reads it (`mimas.num.groups`): a number that starts with a
/// digit, then the comma and exactly three digits.
fn group_comma(line: &str, i: usize) -> bool {
    let b = line.as_bytes();
    let digit = |j: usize| j < b.len() && b[j].is_ascii_digit();
    if !(digit(i + 1) && digit(i + 2) && digit(i + 3) && !digit(i + 4)) {
        return false;
    }
    // back over the digits, underscores and earlier groups to the number's start
    let mut j = i;
    while j > 0 && (b[j - 1].is_ascii_digit() || b[j - 1] == b'_' || b[j - 1] == b',') {
        j -= 1;
    }
    j < i
        && b[j].is_ascii_digit()
        && (j == 0 || !(b[j - 1].is_ascii_alphanumeric() || b[j - 1] == b'.'))
}

/// Split a check line into checks on top-level `,`/`;`, `f(a, b) == c`
/// keeps its argument comma because the split tracks bracket depth and
/// string literals.
fn split_checks(line: &str) -> Vec<&str> {
    let masked = mask_comments(line);
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut start = 0;
    for (i, c) in masked.char_indices() {
        match c {
            '"' if !in_string => in_string = true,
            '"' => in_string = false,
            _ if in_string => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 && group_comma(line, i) => {}
            ',' | ';' if depth == 0 => {
                out.push(&line[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&line[start..]);
    out.into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify lina.num.groups]
    #[test]
    fn a_digit_group_comma_does_not_split_a_check() {
        assert_eq!(split_checks("1,000 * 2 == 2,000"), ["1,000 * 2 == 2,000"]);
        assert_eq!(split_checks("a == 1, b == 2"), ["a == 1", "b == 2"]);
        assert_eq!(split_checks("x1,234 == y"), ["x1", "234 == y"]);
        assert_eq!(
            split_checks("f(1,234) == 3, g == 4"),
            ["f(1,234) == 3", "g == 4"]
        );
    }

    #[test]
    fn parses_check_lines() {
        let src =
            "fn square(n: int) -> int { n * n }\ncheck square(4) == 16\ncheck square(0) == 0\n";
        let xs = parse(src);
        assert_eq!(xs.len(), 2);
        assert_eq!(count(src), 2);
        assert_eq!(xs[0].line, 2);
        assert_eq!(xs[0].left, "square(4)");
        assert_eq!(xs[0].right, "16");
        assert_eq!(xs[0].test_name(), "square(4) == 16");
        assert!(
            xs[0].counts_overlay().contains("line      2"),
            "{}",
            xs[0].counts_overlay()
        );
        let listed = list_overlay(src, None);
        assert!(listed.contains("L2"), "{listed}");
        assert!(listed.contains("square(4)"), "{listed}");
        assert!(list_overlay(src, Some("twice")).contains("none"));
    }

    #[test]
    fn ignores_comments_and_lookalikes() {
        assert!(parse("// just a comment\nfn x() {}\n").is_empty());
        // `check` is an ordinary name without whitespace + expr
        assert!(parse("check(x)\nlet check = 5\ncheck.foo()\n").is_empty());
        // a `check` inside a comment stays a comment
        assert!(parse("// check x == 1\n").is_empty());
    }

    // r[verify lina.line.infix]
    #[test]
    fn a_leading_infix_continues_a_check() {
        let xs = parse("check total(1)\n  + total(2)\n  == 3\nlet y = 1\n");
        assert_eq!(xs.len(), 1);
        assert_eq!(xs[0].left, "total(1)\n  + total(2)");
        assert_eq!(xs[0].right, "3");
        // the name is the source slice, comments and blank lines included
        let xs = parse("check a // first\n\n  // why\n  && b // last\ncheck c\n");
        assert_eq!(xs.len(), 2);
        assert_eq!(xs[0].test_name(), "a // first\n\n  // why\n  && b");
        // a closure or a prefix operator opens a statement of its own
        assert_eq!(parse("check a\n|| { 1 }\n!b\n").len(), 1);
        assert_eq!(parse("check a\n!b\n")[0].test_name(), "a");
    }

    #[test]
    fn every_infix_spelling_continues_a_check() {
        for op in [
            "!in", "in", "∈", "∉", "≠", "≤", "⊕", "∩", "∪", "×", "and", "or", "~/", "<<",
        ] {
            let xs = parse(&format!("check a\n  {op} b == c\ncheck d\n"));
            assert_eq!(xs.len(), 2, "{op}");
            assert_eq!(xs[0].left, format!("a\n  {op} b"), "{op}");
            assert_eq!(xs[0].right, "c", "{op}");
        }
        assert_eq!(parse("check a\nin[0]\n")[0].test_name(), "a\nin[0]");
        // names, prefix glyphs and closures keep their own line
        for lead in [
            "xor(b)", "mod(b)", "inside", "!inside", "not b", "¬b", "∑ xs", "‖b‖", "or { 1 }", "~b",
        ] {
            assert_eq!(
                parse(&format!("check a\n{lead}\n"))[0].test_name(),
                "a",
                "{lead}"
            );
        }
    }

    #[test]
    fn a_block_comment_between_checks_ends_the_first() {
        let xs = parse("check a\n/* why */\ncheck b\n");
        assert_eq!(xs.len(), 2);
        assert_eq!(xs[0].test_name(), "a");
        assert_eq!(xs[1].test_name(), "b");
    }

    #[test]
    fn comment_punctuation_is_not_code() {
        for note in [
            "why; split",
            "why, split",
            "a \"quote",
            "an (open [bracket",
            "x == y",
        ] {
            let xs = parse(&format!("check a // {note}\n  && b == c\ncheck d\n"));
            assert_eq!(xs.len(), 2, "{note}: {xs:?}");
            assert_eq!(
                xs[0].test_name(),
                format!("a // {note}\n  && b == c"),
                "{note}"
            );
            assert_eq!(xs[0].right, "c", "{note}");
        }
        let xs = parse("check a /* x, y == z */ == b\n");
        assert_eq!(xs.len(), 1, "{xs:?}");
        assert_eq!(xs[0].right, "b");
    }

    #[test]
    fn kebab_names_and_shadowed_words_keep_their_line() {
        for lead in [
            "or-foo(1)",
            "and-foo(1)",
            "in-foo(1)",
            "absolve-foo(1)",
            "else-x",
        ] {
            assert_eq!(
                parse(&format!("check a\n{lead}\n"))[0].test_name(),
                "a",
                "{lead}"
            );
        }
        assert_eq!(parse("check a\n!in-foo\n")[0].test_name(), "a\n!in-foo");
        // a page that defines `fn and`/`fn or` calls them, as the lexer reads it
        let src = "fn and(x: bool) -> bool { x }\ncheck a\nand(b)\n";
        assert_eq!(parse(src)[0].test_name(), "a");
        let src = "fn or(x: bool) -> bool { x }\ncheck a\nor(b)\n";
        assert_eq!(parse(src)[0].test_name(), "a");
        assert_eq!(parse("check a\nand(b)\n")[0].test_name(), "a\nand(b)");
        // only the page that declares it, and the pages that `use` it
        let src = "//# page: custom\nfn and(a: bool, b: bool) -> bool { a }\n//# page: plain\ncheck a\n  and b\n";
        assert_eq!(parse(src)[0].test_name(), "a\n  and b");
        let src = "//# page: custom\nfn and(a: bool, b: bool) -> bool { a }\n//# page: user\nuse \"custom\"\ncheck a\nand(b)\n";
        assert_eq!(parse(src)[0].test_name(), "a");
    }

    #[test]
    fn a_page_declared_glyph_continues_a_check() {
        let xs = parse("infix ⊛ = combine;\ncheck a\n  ⊛ b == c\ncheck d\n");
        assert_eq!(xs.len(), 2, "{xs:?}");
        assert_eq!(xs[0].left, "a\n  ⊛ b");
        assert_eq!(parse("check a\n  ⊛ b == c\n")[0].test_name(), "a");
        // a declaration in a prose island declares nothing
        let xs = parse("```\ninfix ⊛ = combine;\n```\ncheck a\n  ⊛ b\n");
        assert_eq!(xs[0].test_name(), "a");
        // `declare_glyphs` reads a declaration anywhere on a line
        let xs = parse("let k = 1; infix ⊛ = combine;\ncheck a\n  ⊛ b == c\n");
        assert_eq!(xs[0].test_name(), "a\n  ⊛ b == c");
    }

    #[test]
    fn an_else_line_carries_on_the_if() {
        let xs = parse("check if c\n  -1\nelse\n  2 == -1\ncheck d\n");
        assert_eq!(xs.len(), 2, "{xs:?}");
        assert_eq!(xs[0].test_name(), "if c\n  -1\nelse\n  2 == -1");
        // a kebab name ending in a keyword is still a name
        for word in ["else", "in", "mod", "xor"] {
            let xs = parse(&format!("check has-{word}\ncheck d\n"));
            assert_eq!(xs.len(), 2, "{word}: {xs:?}");
        }
    }

    #[test]
    fn parses_commas_and_bare_exprs() {
        let xs = parse("check square(0) == 0, add(1, 2) == 3\ncheck alive()\n");
        assert_eq!(xs.len(), 3);
        assert_eq!(xs[0].test_name(), "square(0) == 0");
        assert_eq!(xs[1].test_name(), "add(1, 2) == 3");
        assert_eq!(xs[2].test_name(), "alive()");
        assert_eq!(xs[2].right, "true");
    }

    #[test]
    fn struct_literals_keep_their_braces() {
        let xs = parse("check p() == P { a = 1 }\ncheck r() == R { c = 3 }\n");
        let rights: Vec<&str> = xs.iter().map(|e| e.right.as_str()).collect();
        assert_eq!(rights, ["P { a = 1 }", "R { c = 3 }"]);
    }

    #[test]
    fn trailing_comments_are_not_part_of_the_check() {
        let ex = parse("check 7 % 2 == 1   // the remainder, mostly\ncheck \"a//b\".len() == 4\n");
        let names: Vec<&str> = ex.iter().map(|e| e.test_name()).collect();
        assert_eq!(names, ["7 % 2 == 1", "\"a//b\".len() == 4"]);
    }

    #[test]
    fn eq_split_is_top_level() {
        let xs = parse("check !(a == b) == false\ncheck f(x) == g(x) == h\n");
        assert_eq!(xs[0].left, "!(a == b)");
        assert_eq!(xs[0].right, "false");
        // left-assoc: the last `==` is the outermost
        assert_eq!(xs[1].left, "f(x) == g(x)");
        assert_eq!(xs[1].right, "h");
    }

    #[test]
    fn multiline_checks_match_the_grammar() {
        // The compiler's expr continuation rules apply inside `check`:
        // a dangling infix binds the next line, an open bracket does the
        // same, and `.`/`::`/`?`/`,`/`;`/`|>` at a line start attach. The
        // scanner reports the same checks the compiler registers, a
        // wrapped check is one check with a multi-line name, not a
        // truncated one plus an orphan.
        let xs = parse("check sig_of(\"a\") ==\n    sig_of(\"b\")\ncheck done()\n");
        assert_eq!(xs.len(), 2, "{xs:?}");
        assert_eq!(xs[0].line, 1);
        assert_eq!(xs[0].test_name(), "sig_of(\"a\") ==\n    sig_of(\"b\")");
        assert_eq!(xs[0].left, "sig_of(\"a\")");
        assert_eq!(xs[0].right, "sig_of(\"b\")");
        assert_eq!(xs[1].line, 3);

        // Inside brackets.
        let xs = parse("check f(1,\n      2) == 3\nnext()\n");
        assert_eq!(xs.len(), 1);
        assert_eq!(xs[0].right, "3");

        // `.`- and `+`-leading lines attach.
        let xs = parse("check ok()\n    .then(1)\ncheck a\n+ b\ncheck c\n.f(1)\n");
        assert_eq!(xs.len(), 3, "{xs:?}");
        assert_eq!(xs[0].test_name(), "ok()\n    .then(1)");
        assert_eq!(xs[1].test_name(), "a\n+ b");
        assert_eq!(xs[2].test_name(), "c\n.f(1)");

        // `,`-leading line chains a second check; blank/comment lines are
        // transparent to the lexer.
        let xs = parse("check a == 1\n\n// a note\n, b == 2\nz()\n");
        assert_eq!(xs.len(), 2, "{xs:?}");
        assert_eq!(xs[1].test_name(), "b == 2");

        // Word ops dangle too, on a word boundary only.
        let xs = parse("check n in\n    [1, 2]\ncheck x mod\n    2 == 0\ncheck benjamin == 3\n");
        assert_eq!(xs.len(), 3, "{xs:?}");
        assert_eq!(xs[0].test_name(), "n in\n    [1, 2]");
        assert_eq!(xs[1].test_name(), "x mod\n    2 == 0");
        assert_eq!(xs[2].test_name(), "benjamin == 3");
    }

    #[test]
    // r[verify check.spaced]
    fn check_intro_mirror() {
        // A blank after the word opens a check before `(`, `[` and `-` too
        // (mimas `check_intro` agrees), these used to be dropped silently,
        // so `check (-3).abs() == 3` ran as a program with no checks.
        let xs = parse("check (1 == 1)\ncheck -1 < 0\ncheck [true].len() == 1\n");
        assert_eq!(xs.len(), 3, "{xs:?}");
        assert_eq!(xs[0].test_name(), "(1 == 1)");
        assert_eq!(xs[2].test_name(), "[true].len() == 1");
        // Touching the word, they stay a call, an index and a subtraction.
        assert!(parse("check(1 == 1)\ncheck[0]\ncheck-1\n").is_empty());
        // These are: ident, string, `!`-prefix, literal.
        let xs = parse("check f()\ncheck \"s\".len() == 1\ncheck !done\ncheck 1 == 1\n");
        assert_eq!(xs.len(), 4);
        // `check` alone on a line is an ident, the next line is not eaten.
        assert!(parse("check\nf()\n").is_empty());
    }

    #[test]
    fn prose_island_holds_no_checks() {
        // dan/hw3's doc block wraps a sentence onto a line that starts
        // with "check"; it ran as a check the compiler never registered.
        let src = "```\nHis c3\ncheck still passes: remove never ran.)\n```\ncheck 1 == 1\n";
        let xs = parse(src);
        assert_eq!(xs.len(), 1, "{xs:?}");
        assert_eq!(xs[0].line, 5);
    }

    #[test]
    fn matching_by_line_and_name() {
        let src = "fn square(n: int) -> int { n * n }\ncheck square(0) == 0\n";
        let xs = parse(src);
        assert_eq!(xs.len(), 1);
        assert!(xs[0].mentions("square"));
        assert!(!xs[0].mentions("twice"));
        assert_eq!(for_name(src, Some("square")).len(), 1);
        assert!(for_name(src, Some("twice")).is_empty());
        assert_eq!(matching(src, Some(xs[0].line), None).len(), 1);
        assert!(matching(src, Some(999), None).is_empty());
    }

    #[test]
    fn strip_drops_check_lines_and_keeps_the_program() {
        // r[verify lina.use.memex.module]
        let src = "fn f() -> int { 1 }\n\ncheck f() == 1\ncheck f() + 1 ==\n    2\nlet g = f()\ncheck g == 1, f() == 1\n";
        let stripped = strip(src);
        assert_eq!(parse(&stripped).len(), 0, "{stripped}");
        assert!(stripped.contains("fn f()"), "{stripped}");
        assert!(stripped.contains("let g = f()"), "{stripped}");
        // prose islands stay, "check" prose inside them is not code
        let island = "```\nchecks feel like tests.\n```\nlet x = 1\ncheck x == 1\n";
        assert_eq!(strip(island), "```\nchecks feel like tests.\n```\nlet x = 1\n");
        // `check(x)` is an expression on a name, not a check statement
        let expr = "check(1)\n";
        assert_eq!(strip(expr), expr);
        assert_eq!(strip("let a = 1\n"), "let a = 1\n");
    }
}
