//! Bundled `Html` runtime and `html_escape` native for `html { ... }` markup.
//!
//! Installed into every Nina runtime by [`crate::runtime::install`] so every
//! page can write `html { <div class="card">...</div> }`, render auto-escaped
//! HTML strings via `.render()`, inspect trees in `check` lines via `.text()`,
//! `.count_tag()`, and `.has_attr()`, or eject components to Svelte 5 via
//! `tsgen --svelte`.

use lina::native;
use lina::vm::api::Api;

/// Shipped Mimas source for `Html`, `HtmlAttr`, `__html_*`, and `.render()`.
pub const HTML_RUNTIME_SRC: &str = include_str!("html.lina");

/// Install `html_escape` and the bundled `<html_runtime>` Mimas definitions.
pub(crate) fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.add(html_escape);
    api.library.add_source("<html_runtime>", HTML_RUNTIME_SRC);
}

#[native]
#[effects()]
/// Escapes `&`, `<`, `>`, `"`, and `'` for safe HTML text and attribute values.
fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::run_source;

    fn assert_all_checks(src: &str, min_checks: usize) {
        let report = run_source(src);
        assert!(
            report.compile_error.is_none(),
            "compile error: {:?}",
            report.compile_error
        );
        assert!(
            report.compile_warnings.is_empty(),
            "warnings: {:?}",
            report.compile_warnings
        );
        assert!(
            report.top_level_error.is_none(),
            "top-level error: {:?}",
            report.top_level_error
        );
        for r in &report.results {
            assert!(
                r.ok,
                "check failed on line {} ({}): {:?}",
                r.check.line, r.check.name, r.message
            );
        }
        assert!(
            report.results.len() >= min_checks,
            "expected at least {min_checks} checks, got {}",
            report.results.len()
        );
    }

    #[test]
    fn html_markup_renders_escapes_and_supports_control_flow() {
        let src = r###"
enum Status { Ready, Busy(str) }

fn noop() {}

fn card(title: str, items: [str], status: Status, active: bool) -> Html {
    html {
        <section class="card" class:active={active} data-testid="demo-card">
            <h1>{title}</h1>
            <input type="email" name="email" required />
            if active {
                <span class="badge">"Live"</span>
            }
            match status {
                Status::Ready => <button class="go" on:click={noop}>"Run"</button>,
                Status::Busy(msg) => <p class="busy">{msg}</p>,
            }
            <ul>
                for item in items by item {
                    <li>{item}</li>
                }
            </ul>
        </section>
    }
}

let rendered = card("A < B & \"C\"", ["one", "two"], Status::Ready, true);
let out = rendered.render();
check out.contains("<section class=\"card active\" data-testid=\"demo-card\">")
check out.contains("<h1>A &lt; B &amp; &quot;C&quot;</h1>")
check out.contains("<input type=\"email\" name=\"email\" required>")
check out.contains("<span class=\"badge\">Live</span>")
check out.contains("<button class=\"go\">Run</button>")
check out.contains("<ul><li>one</li><li>two</li></ul>")
check rendered.count_tag("li") == 2
check rendered.has_attr("data-testid", "demo-card")
check rendered.has_attr("class", "active")
check rendered.text() == "A < B & \"C\"LiveRunonetwo"

let busy = card("Hi", [], Status::Busy("working"), false);
check busy.render().contains("<p class=\"busy\">working</p>")
check !busy.render().contains("active")
check busy.count_tag("button") == 0
check html_document(html { <p>"ok"</p> }) == "<!DOCTYPE html>\n<p>ok</p>"
"###;
        assert_all_checks(src, 14);
    }

    #[test]
    fn style_block_renders_nested_css_and_interpolation() {
        let src = r###"
let gap = "6px";
let sheet = style {
    .pill {
        display: inline-flex;
        gap: $gap;
        color: #701c27;
        &.offline {
            border-color: var(--dim);
        }
        &:focus-visible {
            outline: 2px solid var(--focus);
        }
    }
    @media (max-width: 640px) {
        .pill {
            left: 8px;
        }
    }
};
let css = sheet.render();
check css.contains(".pill {\n    display: inline-flex;\n    gap: 6px;\n    color: #701c27;\n}")
check css.contains(".pill.offline {\n    border-color: var(--dim);\n}")
check css.contains(".pill:focus-visible {\n    outline: 2px solid var(--focus);\n}")
check css.contains("@media (max-width: 640px) {\n    .pill {\n        left: 8px;\n    }\n}")
check sheet.to_html().render().starts_with("<style>\n")
"###;
        assert_all_checks(src, 5);
    }

    #[test]
    fn web_rules_and_components_pass_in_nina_vm() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let strip_use = |src: &str| {
            src.lines()
                .filter(|l| !l.trim_start().starts_with("use \""))
                .collect::<Vec<_>>()
                .join("\n")
        };

        let terms = read("host/web/rules/terms.lina");
        assert_all_checks(&terms, 25);

        let audience = read("host/web/rules/audience.lina");
        assert_all_checks(&audience, 14);

        let arrivals_src = format!("{}\n\n{}", strip_use(&audience), strip_use(&read("host/web/rules/arrivals.lina")));
        assert_all_checks(&arrivals_src, 26);

        let guest_bar_src = format!("{}\n\n{}", strip_use(&terms), strip_use(&read("host/web/components/GuestBar.lina")));
        assert_all_checks(&guest_bar_src, 30);
    }
}
