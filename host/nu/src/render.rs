//! Pipeline value → display text. Lists and records go through
//! nushell's own `nu-table` (the `table` command's renderer, ANSI
//! stripped, the log is plain text); everything else falls back to
//! `to_expanded_string`.

use nu_color_config::StyleComputer;
use nu_protocol::engine::{EngineState, Stack};
use nu_protocol::{Config, Span, Value};
use nu_table::{JustTable, TableOpts};

/// Table width when `$env.COLUMNS` isn't set.
const DEFAULT_COLUMNS: usize = 120;

pub fn render(val: &Value, engine: &EngineState, stack: &Stack) -> String {
    let config = engine.get_config();
    let table = match val {
        Value::List { vals, .. } if !vals.is_empty() => JustTable::table(
            vals.clone().into_owned(),
            table_opts(engine, stack, &config, val.span()),
        ),
        Value::Record { val: rec, .. } if !rec.is_empty() => JustTable::kv_table(
            rec.clone().into_owned(),
            table_opts(engine, stack, &config, val.span()),
        ),
        _ => Ok(None),
    };
    match (table, val) {
        (Ok(Some(t)), _) => t,
        (_, Value::Nothing { .. }) => String::new(),
        (_, Value::List { vals, .. }) => vals
            .iter()
            .map(|v| inline(v, &config))
            .collect::<Vec<_>>()
            .join("\n"),
        (_, v) => v.to_expanded_string("", &config),
    }
}

fn table_opts<'a>(
    engine: &'a EngineState,
    stack: &'a Stack,
    config: &'a Config,
    span: Span,
) -> TableOpts<'a> {
    let width = stack
        .get_env_var(engine, "COLUMNS")
        .and_then(|v| v.coerce_str().ok()?.trim().parse().ok())
        .unwrap_or(DEFAULT_COLUMNS);
    TableOpts::new(
        config,
        StyleComputer::from_config(engine, stack),
        engine.signals(),
        span,
        width,
        config.table.mode,
        0,
        false,
        Vec::new(),
    )
}

/// Render a parse/eval error with the offending line and a caret under
/// the span, `base` is the engine-span offset `src` was parsed at, so a
/// span inside this input maps back to `src` coordinates. Errors with no
/// label in range render as the bare message.
pub fn render_err(err: &dyn miette::Diagnostic, src: &str, base: usize) -> String {
    let msg = err.to_string();
    let mut labels: Vec<miette::LabeledSpan> =
        err.labels().map(|l| l.collect()).unwrap_or_default();
    labels.retain(|l| {
        let off = l.inner().offset();
        off >= base && off < base + src.len()
    });
    let Some(label) = labels.first() else {
        return msg;
    };
    let span = label.inner();
    render_span(
        &msg,
        src,
        span.offset() - base,
        span.len(),
        label.label().unwrap_or(""),
    )
}

/// Render an error whose labels may point into any file the working
/// set read — a `use`d `std/` module's parse or eval error does not
/// map onto the input line. Input spans render as before; anything
/// else draws its caret in the owning file's source.
pub fn render_ws_err(
    err: &dyn miette::Diagnostic,
    ws: &nu_protocol::engine::StateWorkingSet,
    src: &str,
    base: usize,
) -> String {
    let in_range = err
        .labels()
        .map(|mut labels| {
            labels.any(|l| {
                let off = l.inner().offset();
                off >= base && off < base + src.len()
            })
        })
        .unwrap_or(false);
    if in_range {
        render_err(err, src, base)
    } else {
        render_compile_err(err, ws)
    }
}

/// Render a compile error. Its span points into whatever file the
/// parser read — often a `std/` module, not the input — so the caret
/// is drawn in the owning file's source, not `src`. Falls back to the
/// bare message when the label's span covers no known file.
pub fn render_compile_err(
    err: &dyn miette::Diagnostic,
    ws: &nu_protocol::engine::StateWorkingSet,
) -> String {
    let msg = err.to_string();
    let Some(label) = err.labels().and_then(|mut l| l.next()) else {
        return msg;
    };
    let span = nu_protocol::Span::new(label.inner().offset(), label.inner().offset() + label.inner().len());
    let Some(file) = ws.find_file_by_span(span) else {
        return msg;
    };
    let src = String::from_utf8_lossy(&file.content);
    render_span(
        &format!("{msg}\nin {}", file.name),
        &src,
        span.start - file.covered_span.start,
        span.end - span.start,
        label.label().unwrap_or(""),
    )
}

/// `msg`, the source line holding `off`, then `^^^^ label` under it.
pub fn render_span(msg: &str, src: &str, off: usize, len: usize, label: &str) -> String {
    let off = off.min(src.len());
    let line_start = src[..off].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = src[off..].find('\n').map(|i| off + i).unwrap_or(src.len());
    let line = &src[line_start..line_end];
    // Caret column counts CHARS, the log renders monospace.
    let col = src[line_start..off].chars().count();
    let w = len
        .max(1)
        .min(line.chars().count().saturating_sub(col))
        .max(1);
    let mut out = String::with_capacity(msg.len() + line.len() + col + w + 8);
    out.push_str(msg);
    out.push('\n');
    out.push_str(line);
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', col));
    out.extend(std::iter::repeat_n('^', w));
    if !label.is_empty() {
        out.push(' ');
        out.push_str(label);
    }
    out
}

/// Single-line form for table cells and plain lists.
fn inline(val: &Value, config: &Config) -> String {
    match val {
        Value::String { val, .. } => val.clone(),
        Value::Nothing { .. } => String::new(),
        _ => val.to_abbreviated_string(config),
    }
}
