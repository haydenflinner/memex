//! Read the Typst prose of a `.memex` page with no file written to disk.
//!
//! A `.memex` page mixes Typst prose with card fences: code, data and other
//! cards. The typesetter sets the prose only. `prose_of` replaces each line
//! of a card with a Typst comment, so line N of the result is line N of the
//! page and a diagnostic names the line the author sees.
//!
//! The caller owns the list of card kinds. `tools/memex-spec/trace.lina`
//! holds that list (`card_fence_kinds`) and its `extract_prose_typ_checked`
//! is the reference for this function. Keep the two in step.

/// The fence tag `prose`: its body is Typst and stays in the output.
const PROSE: &str = "prose";
/// The fence tag `markdown`: its body can hold inner fences.
const MARKDOWN: &str = "markdown";

/// Text after the three backticks of a fence line, or `None` for other lines.
fn fence_tag(line: &str) -> Option<&str> {
    line.strip_prefix("```").map(str::trim)
}

fn is_fence_close(line: &str) -> bool {
    fence_tag(line) == Some("")
}

fn is_layout_directive(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("---- lines") || t.starts_with("---- width")
}

/// Return `(typst, unclosed)` for the page text `src`.
///
/// `typst` has one line for each line of `src`. `unclosed` is the kind of a
/// card fence that the page leaves open, or the empty string.
pub fn prose_of(src: &str, kinds: &[String]) -> (String, String) {
    let mut out = String::with_capacity(src.len());
    let mut in_block = "";
    let mut md_inner = false;

    for (n, line) in src.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        if in_block.is_empty() {
            let kind = fence_tag(line).filter(|tag| kinds.iter().any(|k| k == tag));
            if let Some(kind) = kind {
                in_block = kind;
                out.push_str("// [nina:");
                out.push_str(kind);
                out.push(']');
            } else if is_layout_directive(line) {
                out.push_str("// [nina:directive]");
            } else {
                out.push_str(line);
            }
        } else if in_block == PROSE {
            if is_fence_close(line) {
                in_block = "";
                out.push_str("// [/nina:prose]");
            } else if is_layout_directive(line) {
                out.push_str("// [nina:directive]");
            } else {
                out.push_str(line);
            }
        } else {
            if in_block == MARKDOWN {
                let open = matches!(fence_tag(line), Some(tag) if !tag.is_empty());
                if md_inner && is_fence_close(line) {
                    md_inner = false;
                } else if !md_inner && open {
                    md_inner = true;
                } else if !md_inner && is_fence_close(line) {
                    in_block = "";
                }
            } else if is_fence_close(line) {
                in_block = "";
            }
            out.push_str("//");
        }
    }

    (out, in_block.to_string())
}

/// True if `path` names a `.memex` page.
pub fn is_memex_path(path: &str) -> bool {
    path.ends_with(".memex")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds() -> Vec<String> {
        ["lina", "data", "markdown", "prose"]
            .iter()
            .map(|k| k.to_string())
            .collect()
    }

    fn prose(src: &str) -> String {
        prose_of(src, &kinds()).0
    }

    #[test]
    fn keeps_prose_and_blanks_cards() {
        let src = "= Title\n```lina\nlet x = 1;\n```\nAfter.";
        assert_eq!(prose(src), "= Title\n// [nina:lina]\n//\n//\nAfter.");
    }

    #[test]
    fn keeps_one_line_for_each_line() {
        let src = "a\n```data\nx,y\n1,2\n```\n\n---- lines\nb\n";
        let out = prose(src);
        assert_eq!(out.split('\n').count(), src.split('\n').count());
        assert_eq!(
            out,
            "a\n// [nina:data]\n//\n//\n//\n\n// [nina:directive]\nb\n"
        );
    }

    #[test]
    fn keeps_the_body_of_a_prose_fence() {
        let src = "```prose\n#let k = 1\n---- width 40\n```\nend";
        let want = "// [nina:prose]\n#let k = 1\n// [nina:directive]\n// [/nina:prose]\nend";
        assert_eq!(prose(src), want);
    }

    #[test]
    fn leaves_a_fence_of_an_unknown_kind_alone() {
        let src = "```rust\nfn main() {}\n```";
        assert_eq!(prose(src), src);
    }

    #[test]
    fn follows_inner_fences_of_a_markdown_card() {
        let src = "```markdown\n```js\nx\n```\nstill card\n```\nout";
        assert_eq!(prose(src), "// [nina:markdown]\n//\n//\n//\n//\n//\nout");
    }

    #[test]
    fn reports_a_card_that_stays_open() {
        let (out, unclosed) = prose_of("a\n```lina\nlet x = 1;", &kinds());
        assert_eq!(out, "a\n// [nina:lina]\n//");
        assert_eq!(unclosed, "lina");
        assert_eq!(prose_of("a\n```lina\n```", &kinds()).1, "");
    }

    #[test]
    fn knows_a_memex_path() {
        assert!(is_memex_path("/chapters/00-vocabulary.memex"));
        assert!(!is_memex_path("/main.typ"));
    }
}
