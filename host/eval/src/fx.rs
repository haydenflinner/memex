//! Load-time effect verification for `use "page"` code. The host half of
//! Stage 3. A peer page's inferred `Fx` is checked *before* anything runs:
//! `audit_includes` reports per-page footprints for cap admission and review
//! surfaces, `compile_gated` refuses to build the program when one page's
//! effects exceed the host's grant.
//!
//! Includes eval by textual splice (see `splice_includes`), so per-page
//! attribution can't come from separate files: `splice_marked` produces the
//! same spliced bytes plus each page's byte range, and the solver's
//! per-statement `script_segments` fold back onto those ranges.

use shared::Fx;

use crate::{include_order, page_mark};

/// `splice_includes` with provenance: returns the same spliced source plus
/// `(page_name, start, end)` byte ranges, `own` first in the list (it
/// owns the text's suffix, after every include), then each include at
/// the range its text occupies. Solving the spliced file attributes
/// every top-level statement to the page that wrote it. Same traversal,
/// dedup, and caps as `splice_includes` (`include_order`); unresolved
/// names and cap breaches come back in `Err`.
pub fn splice_marked(
    own_name: &str,
    own: &str,
    resolve: impl FnMut(&str) -> Option<String>,
) -> Result<(String, Vec<(String, usize, usize)>), Vec<String>> {
    let order = include_order(own, resolve)?;
    let mut src = String::new();
    let mut incs = Vec::new();
    for (name, inc) in order.iter() {
        src.push_str(&page_mark(name));
        let start = src.len();
        src.push_str(inc);
        incs.push((name.clone(), start, src.len()));
        src.push_str("\n\n");
    }
    if !order.is_empty() {
        src.push_str(&page_mark(""));
    }
    let mut ranges = vec![(own_name.to_string(), src.len(), src.len() + own.len())];
    src.push_str(own);
    ranges.extend(incs);
    Ok((src, ranges))
}

/// One `use`-closure's effect audit: what each page's top-level code can do
/// plus the lint warnings the grades pass emitted. Nothing has run (or even
/// reached codegen) when a host holds this.
pub struct IncludeAudit {
    /// `(page_name, inferred top-level effect set)` in include order; `own`
    /// first. `UNAUDITED`-flagged sets contain calls the inference couldn't
    /// grade, treat as "could do anything" when granting.
    pub effects: Vec<(String, Fx)>,
    /// `(page_name, byte_start, byte_end, fx)` for every top-level
    /// statement, the per-line attribution behind the per-page union in
    /// `effects`. Offsets are page-local: each indexes its own page's text
    /// (`own` directly, wherever the splice placed it).
    pub segments: Vec<(String, usize, usize, Fx)>,
    /// Lint diagnostics (unused bindings/params, dead stores), prefixed with
    /// the page the flagged statement splices from.
    pub warnings: Vec<String>,
    /// The same diagnostics structured: `file` is the attributed page name,
    /// positions are spliced-file `<compile>` space.
    pub diags: Vec<crate::diag::ProgDiag>,
}

impl IncludeAudit {
    /// Every page whose effect set escapes `allowed`, the gate verdict.
    /// `fits` is deliberate about `UNAUDITED`: ungraded code fits only when
    /// the grant also carries the flag.
    pub fn violations(&self, allowed: Fx) -> Vec<(&str, Fx)> {
        self.effects
            .iter()
            .filter(|(_, fx)| !fx.fits(allowed))
            .map(|(name, fx)| (name.as_str(), *fx))
            .collect()
    }
}

/// The library every eval-path compile installs. Std + `game` + `sim`, the
/// same set `compile_page` uses so the audit sees the same natives (and the
/// same `#[effects]` metadata) the run would.
pub(crate) fn install_eval_lib<'gc>(api: &mut lina::vm::api::Api<'_, 'gc>) {
    crate::runtime::install(api, crate::runtime::Runtime::Notebook);
}

/// The page a byte offset splices from. Anything outside every recorded
/// range (impossible today, ranges cover the file contiguously) reports as
/// `own_name`.
fn page_of<'a>(ranges: &'a [(String, usize, usize)], byte: usize, own_name: &'a str) -> &'a str {
    ranges
        .iter()
        .find(|(_, start, end)| byte >= *start && byte < *end)
        .map(|(name, _, _)| name.as_str())
        .unwrap_or(own_name)
}

/// Solve `src` once and fold its per-statement `script_segments` back onto
/// `ranges`. Per-page effect unions plus the warnings, attributed by byte
/// offset of the statement they flag.
pub(crate) fn audit_source(
    own_name: &str,
    src: &str,
    ranges: &[(String, usize, usize)],
) -> Result<IncludeAudit, String> {
    let audit = lina::vm::Vm::audit_files(&[(own_name, src)], install_eval_lib)
        .map_err(|e| e.to_string())?;
    let mut effects: Vec<(String, Fx)> = ranges
        .iter()
        .map(|(name, _, _)| (name.clone(), Fx::empty()))
        .collect();
    let mut segments = Vec::with_capacity(audit.script_segments.len());
    for (_, site, fx) in &audit.script_segments {
        let page = page_of(ranges, site.span.start, own_name);
        if let Some((_, acc)) = effects.iter_mut().find(|(n, _)| n == page) {
            *acc |= *fx;
        }
        // page-local: offsets index that page's own text
        let base = ranges.iter().find(|(n, _, _)| n == page).map_or(0, |r| r.1);
        segments.push((
            page.to_string(),
            site.span.start.saturating_sub(base),
            site.span.end.saturating_sub(base),
            *fx,
        ));
    }
    let warnings = audit
        .warnings
        .iter()
        .map(|w| {
            // the first labeled span is where the lint fired
            let byte = w
                .labels()
                .and_then(|mut l| l.next())
                .map(|l| l.offset())
                .unwrap_or(0);
            format!("{}: {w:?}", page_of(ranges, byte, own_name))
        })
        .collect();
    let diags = audit
        .warnings
        .iter()
        .map(|w| {
            let byte = w
                .labels()
                .and_then(|mut l| l.next())
                .map(|l| l.offset())
                .unwrap_or(0);
            let page = page_of(ranges, byte, own_name);
            let mut d = crate::diag::diag_of(w);
            // Re-anchor the diagnostic to the page it fired in: `file`
            // carries the page name, the banner's own `[name:line:` marker
            // is rewritten to match, and the line is made page-local (the
            // miette render numbers the concat source).
            d.file = page.to_string();
            if let Some((_, start, _)) = ranges.iter().find(|(n, _, _)| n == page) {
                let base = src[..*start].matches('\n').count();
                let local = d.line.saturating_sub(base).max(1);
                d.text = d.text.replacen(
                    &format!("[{own_name}:{}:", d.line),
                    &format!("[{page}:{local}:"),
                    1,
                );
                d.line = local;
            }
            d
        })
        .collect();
    Ok(IncludeAudit {
        effects,
        segments,
        warnings,
        diags,
    })
}

/// Audit `own` and its `use` pages without running anything: per-page effect
/// sets plus lint warnings. This is the report a review surface renders and
/// the host's cap-admission input, signature verification (who vouches for
/// the `Fx`) composes on top, not instead.
pub fn audit_includes(
    own_name: &str,
    own: &str,
    resolve: impl FnMut(&str) -> Option<String>,
) -> Result<IncludeAudit, String> {
    let (src, ranges) = splice_marked(own_name, own, resolve)
        .map_err(|missing| format!("unresolved includes: {}", missing.join(", ")))?;
    audit_source(own_name, &src, &ranges)
}

/// Compile the `use`-closure under an effect grant: every page's inferred
/// top-level `Fx` must fit `allowed` or the whole program refuses to build,
/// peer code never reaches a frame. `Fx::UNAUDITED` in the grant is the
/// host's explicit opt-in to ungraded calls.
///
/// The Vm builds from the same spliced source the audit checked, and mimas's
/// own gate re-verifies the union before codegen, the refusal lives inside
/// the compile path, not beside it.
pub fn compile_gated(
    own_name: &str,
    own: &str,
    allowed: Fx,
    resolve: impl FnMut(&str) -> Option<String>,
) -> Result<lina::Vm, String> {
    let (src, ranges) = splice_marked(own_name, own, resolve)
        .map_err(|missing| format!("unresolved includes: {}", missing.join(", ")))?;
    let audit = audit_source(own_name, &src, &ranges)?;
    let bad: Vec<String> = audit
        .violations(allowed)
        .iter()
        .map(|(name, fx)| format!("`{name}` needs {fx}"))
        .collect();
    if !bad.is_empty() {
        return Err(format!(
            "refused: {} — beyond the granted {allowed}",
            bad.join(", ")
        ));
    }
    let vm = lina::vm::Vm::compile_files_gated(
        &[(own_name, src.as_str())],
        install_eval_lib,
        Some(allowed),
    )
    .map_err(|e| e.to_string())?;
    // peer pages `sim::new` pulls in at runtime are held to the same grant
    crate::sim::SimHost::set_grant(&vm, allowed);
    Ok(vm)
}
