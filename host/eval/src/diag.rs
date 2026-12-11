//! Program diagnostics a host renders: the grades pass's lint warnings
//! (`Vm::warnings`) as positioned JSON plus the program's effect
//! footprint (`Vm::script_fx`). Positions are `<compile>`-space. The same
//! concat convention `markCompileError` already parses for errors.

use serde::Serialize;
use shared::Fx;

/// One lint warning with its position in the compiled source. `file` is
/// the named source the diagnostic fired in. `<compile>` for the joined
/// program text a page card produces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgDiag {
    pub file: String,
    pub line: usize,
    pub col: usize,
    /// Byte length of the first labeled span, the underline extent.
    pub len: usize,
    /// `error` | `warning` | `advice`, everything in `Vm::warnings` is a
    /// warning today; kept typed so error-severity diagnostics ride the
    /// same channel later.
    pub severity: &'static str,
    /// The full rendered diagnostic, the hover/pinned text.
    pub text: String,
    /// The diagnostic's stable code (`shadowed_builtin`) when it has one,
    /// what a page's `allow` property names to hide it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// The warnings a `Vm` carried out of compile, positioned for the host.
pub fn warnings_of(vm: &lina::Vm) -> Vec<ProgDiag> {
    vm.warnings().iter().map(diag_of).collect()
}

pub(crate) fn diag_of(report: &miette::Report) -> ProgDiag {
    let text = format!("{report:?}");
    let (file, line, col) = first_marker(&text);
    let len = report
        .labels()
        .and_then(|mut l| l.next())
        .map(|l| l.len().max(1))
        .unwrap_or(1);
    let severity = match report.severity() {
        Some(miette::Severity::Error) => "error",
        Some(miette::Severity::Advice) => "advice",
        _ => "warning",
    };
    ProgDiag {
        file,
        line,
        col,
        len,
        severity,
        text,
        code: report.code().map(|c| c.to_string()),
    }
}

/// `╭─[file:line:col]`. The banner miette draws over its first label;
/// the same position convention every other rendered diagnostic uses.
/// Falls back to `<compile>:1:1` when the report carries no span.
fn first_marker(text: &str) -> (String, usize, usize) {
    let Some(inner) = text.split("╭─[").nth(1).and_then(|s| s.split(']').next()) else {
        return ("<compile>".to_string(), 1, 1);
    };
    // `file` may itself contain `:` never, page names can't.
    let mut parts = inner.rsplitn(3, ':');
    let col = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
    let line = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
    let file = parts.next().unwrap_or("<compile>").to_string();
    (file, line, col)
}

/// Flag names for the JSON surface: `["doc", "net", …]`. `UNAUDITED`
/// renders as the literal `"…"` sentinel, matching `Fx`'s own Display.
pub fn fx_names(fx: Fx) -> Vec<&'static str> {
    [
        (Fx::DOC, "doc"),
        (Fx::NET, "net"),
        (Fx::RNG, "rng"),
        (Fx::YIELD, "yield"),
        (Fx::IO, "io"),
        (Fx::TIME, "time"),
        (Fx::UNAUDITED, "…"),
    ]
    .into_iter()
    .filter(|(bit, _)| fx.contains(*bit))
    .map(|(_, name)| name)
    .collect()
}

/// The program's whole footprint — the union of every file's inferred
/// top-level `Fx` (a single `<compile>` entry on the usual one-file path).
pub fn fx_of(vm: &lina::Vm) -> Vec<&'static str> {
    let mut all = Fx::empty();
    for (_, fx) in vm.script_fx() {
        all |= *fx;
    }
    fx_names(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm_of(src: &str) -> lina::Vm {
        lina::Vm::compile(src, |api| {
            lina::library::std(api);
        })
        .unwrap()
    }

    #[test]
    fn unused_binding_surfaces_as_progdiag() {
        // Script top-level decs are the env interface (no lint there) so
        // the unused binding lives inside a fn body.
        let vm = vm_of("fn f() { let x = 41; }");
        let diags = warnings_of(&vm);
        assert_eq!(diags.len(), 1, "{diags:?}");
        let d = &diags[0];
        assert_eq!(d.file, "<compile>");
        assert_eq!(d.severity, "warning");
        assert!(d.text.contains("unused variable `x`"), "{d:?}");
        assert_eq!((d.line, d.col), (1, 14));
    }

    #[test]
    fn fx_of_reports_the_footprint() {
        let vm = vm_of("let x = 1; x;");
        assert_eq!(fx_of(&vm), Vec::<&'static str>::new());
        let vm = vm_of("print(\"hi\");");
        assert_eq!(fx_of(&vm), vec!["io"]);
    }
}
