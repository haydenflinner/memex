//! The Nina side of the shell: `ls`/`open`/`cards`/`hash`/`go` over the
//! per-eval env snapshot. `go` pushes onto a drained fx list rather than
//! navigating directly. The host decides what to honor.

use nu_engine::command_prelude::*;
use nu_protocol::shell_error::generic::GenericError;

use crate::env;

pub(crate) fn err(msg: impl Into<String>, span: Span) -> ShellError {
    ShellError::Generic(GenericError::new("nina error", msg.into(), span))
}

/// The book's `cookbook/` shorthand. A bare path as a command `cd`s.
/// `session::eval_src` rewrites the input before parsing when the
/// token resolves to a vfs dir under PWD.
pub(crate) fn bare_cd_target(
    engine_state: &EngineState,
    stack: &Stack,
    input: &str,
) -> Option<String> {
    let tok = input.trim();
    if tok.is_empty()
        || tok.contains(|c: char| c.is_whitespace())
        || tok.starts_with(['#', '$', '^', '(', '[', '{', '\'', '"'])
    {
        return None;
    }
    // Bare dot-climbs (`..`, `...`) are always a cd, even to a
    // directory the vfs can't see.
    if tok.bytes().all(|b| b == b'.') && tok.len() >= 2 {
        return Some(resolve_path(engine_state, stack, tok));
    }
    let dir = resolve_path(engine_state, stack, tok.trim_end_matches('/'));
    if dir.is_empty() {
        return None;
    }
    // A trailing-slash path is unambiguously a directory attempt, let
    // `cd` report "directory not found" rather than the parser's
    // "external calls".
    if tok.ends_with('/') {
        return Some(dir);
    }
    let env = env::current();
    let files = env_files(&env);
    let pages = page_names(&env);
    if dir_exists(&files, &pages, &dir) {
        Some(dir)
    } else {
        None
    }
}

/// `env.pages` as owned rows, `get_data_by_key` clones, so slice
/// borrows don't survive.
pub(crate) fn env_list(env: &Value, key: &str) -> Vec<Value> {
    match env.get_data_by_key(key) {
        Some(Value::List { vals, .. }) => vals.into_owned(),
        _ => Vec::new(),
    }
}

/// The env's card rows — the app sends `cards`.
pub(crate) fn env_cards(env: &Value) -> Vec<Value> {
    env_list(env, "cards")
}

/// The session's working directory. `$env.PWD` in the shared page
/// stack, `""` (the vfs root) when unset.
pub(crate) fn pwd_of(engine_state: &EngineState, stack: &Stack) -> String {
    match stack.get_env_var(engine_state, "PWD") {
        Some(Value::String { val, .. }) => val.trim_matches('/').to_string(),
        _ => String::new(),
    }
}

/// Resolve a vfs name against PWD, `a/b` under `editors` →
/// `editors/a/b`, `/abs` → `abs`, `..` and `.` normalized out. The vfs
/// is a flat record of `/`-joined paths, so this is string surgery.
pub(crate) fn resolve_path(engine_state: &EngineState, stack: &Stack, name: &str) -> String {
    let joined = if name.starts_with('/') {
        name.trim_start_matches('/').to_string()
    } else {
        let pwd = pwd_of(engine_state, stack);
        if pwd.is_empty() {
            name.to_string()
        } else {
            format!("{pwd}/{name}")
        }
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            // nu's multi-dot climb: `...` is two parents, `....` three.
            s if s.len() >= 2 && s.bytes().all(|b| b == b'.') => {
                for _ in 1..s.len() {
                    parts.pop();
                }
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// Immediate children of `dir` among vfs paths — `(entry_name, is_dir,
/// size)`. Deeper paths collapse to their first segment as a dir entry.
pub(crate) fn dir_entries(files: &[(String, String)], dir: &str) -> Vec<(String, bool, usize)> {
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let mut seen: Vec<(String, bool, usize)> = Vec::new();
    for (n, t) in files {
        if !prefix.is_empty() && !n.starts_with(&prefix) {
            continue;
        }
        let rel = &n[prefix.len()..];
        if rel.is_empty() {
            continue;
        }
        match rel.find('/') {
            Some(i) => {
                let d = rel[..i].to_string();
                if !seen.iter().any(|(s, _, _)| *s == d) {
                    seen.push((d, true, 0));
                }
            }
            None => seen.push((rel.to_string(), false, t.len())),
        }
    }
    seen
}

/// `env.files`, the page's `vfs` cards as `(name, text)` pairs. A page
/// that seeds one hands its shells a little filesystem: `ls` lists the
/// files instead of pages, `open` reads them. Every vfs also carries a
/// `/tmp` (`tmp/.keep`, the lessons' own dir convention), so `dirs add
/// /tmp` and `cd /tmp` work like a real filesystem.
pub(crate) fn env_files(env: &Value) -> Vec<(String, String)> {
    let mut files = match env.get_data_by_key("files") {
        Some(Value::Record { val, .. }) => val
            .iter()
            .filter_map(|(k, v)| match v {
                Value::String { val: s, .. } => Some((k.clone(), s.clone())),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    // Only when the page has a vfs at all — `ls` reads an empty list
    // as "list pages", and every vfs world still needs its /tmp.
    if !files.is_empty() && !files.iter().any(|(n, _)| n.starts_with("tmp/")) {
        files.push(("tmp/.keep".to_string(), String::new()));
    }
    files
}

/// A record field as a string. "" for absent/non-string.
pub(crate) fn field_str(v: &Value, key: &str) -> String {
    match v.get_data_by_key(key) {
        Some(Value::String { val, .. }) => val,
        _ => String::new(),
    }
}

/// The workspace's page names. Namespaces like `alice/hw1` make pages a
/// filesystem too: `cd alice`, `ls`, `open hw1` climb them.
pub(crate) fn page_names(env: &Value) -> Vec<String> {
    env_list(env, "pages")
        .iter()
        .map(|p| field_str(p, "name"))
        .filter(|n| !n.is_empty())
        .collect()
}

/// Is `dir` a directory, a vfs path prefix, or a page-name prefix
/// (`alice/` when `alice/hw1` exists). The two namespaces share one
/// cwd: `cd` accepts either.
fn dir_exists(files: &[(String, String)], pages: &[String], dir: &str) -> bool {
    let prefix = format!("{dir}/");
    files.iter().any(|(n, _)| n.starts_with(&prefix))
        || pages.iter().any(|n| n.starts_with(&prefix))
}

/// `ls [glob]`, the vfs's files, or pages when the page carries no vfs.
#[derive(Clone)]
pub struct Ls;

impl Command for Ls {
    fn name(&self) -> &str {
        "ls"
    }
    fn signature(&self) -> Signature {
        Signature::build("ls")
            .optional(
                "pattern",
                SyntaxShape::GlobPattern,
                "filter by a glob pattern",
            )
            .switch(
                "pages",
                "list workspace pages even when a vfs is present",
                Some('p'),
            )
            .switch(
                "all",
                "accepted for parity; vfs has no hidden files",
                Some('a'),
            )
            .switch(
                "long",
                "accepted for parity; the vfs listing is already long",
                Some('l'),
            )
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Any)])
    }
    fn description(&self) -> &str {
        "List files — the page's vfs when it has one, else the workspace's pages."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        // `*.md` parses as a Glob value, take it as a Value and pull
        // the pattern text out of either String or Glob.
        let pat: Option<Spanned<Value>> = call.opt(engine_state, stack, 0)?;
        let pat = pat.map(|p| match &p.item {
            Value::Glob { val, .. } => Spanned {
                item: val.clone(),
                span: p.span,
            },
            v => Spanned {
                item: v.as_str().map(|s| s.to_string()).unwrap_or_default(),
                span: p.span,
            },
        });
        let span = call.head;
        let env = env::current();
        let files = env_files(&env);
        let mut out = Vec::new();
        if !files.is_empty() && !call.has_flag(engine_state, stack, "pages")? {
            let pwd = pwd_of(engine_state, stack);
            let prefix = if pwd.is_empty() {
                String::new()
            } else {
                format!("{pwd}/")
            };
            // Choose what to list. `ls dir` shows the dir's children; a
            // pattern containing `/` or `**` matches recursively
            // against every path under PWD; a bare glob matches
            // top-level entries.
            let p = pat.as_ref().map(|p| p.item.as_str());
            let mut rows: Vec<(String, bool, usize)> = Vec::new();
            match p {
                Some(p) if !p.contains(['*', '?', '[']) => {
                    let dir = resolve_path(engine_state, stack, p);
                    if files.iter().any(|(n, _)| n.starts_with(&format!("{dir}/"))) {
                        rows = dir_entries(&files, &dir);
                    } else {
                        rows = dir_entries(&files, &pwd)
                            .into_iter()
                            .filter(|(n, _, _)| n == p)
                            .collect();
                    }
                }
                Some(p) if p.contains('/') || p.starts_with("**") => {
                    for (n, t) in &files {
                        if !prefix.is_empty() && !n.starts_with(&prefix) {
                            continue;
                        }
                        let rel = &n[prefix.len()..];
                        if glob_match(p, rel) {
                            rows.push((rel.to_string(), false, t.len()));
                        }
                    }
                }
                Some(p) => {
                    rows = dir_entries(&files, &pwd)
                        .into_iter()
                        .filter(|(n, _, _)| glob_match(p, n))
                        .collect();
                }
                None => rows = dir_entries(&files, &pwd),
            }
            for (name, is_dir, size) in rows {
                let ty = if is_dir { "dir" } else { "file" };
                out.push(Value::record(
                    record! {
                        "name" => Value::string(name, span),
                        "type" => Value::string(ty, span),
                        "size" => Value::filesize(size as i64, span),
                        "modified" => Value::nothing(span),
                    },
                    span,
                ));
            }
            return Ok(Value::list(out, span).into_pipeline_data());
        }
        // Pages mode: PWD is a page-namespace prefix, strip it so
        // `cd alice; ls` lists `alice/*` as `*`. At the root the full
        // names show, so `ls | where name =~ "hw1"` still works.
        let pwd = pwd_of(engine_state, stack);
        let prefix = if pwd.is_empty() {
            String::new()
        } else {
            format!("{pwd}/")
        };
        for p in env_list(&env, "pages") {
            let name = field_str(&p, "name");
            let src = field_str(&p, "src");
            if !prefix.is_empty() && !name.starts_with(&prefix) {
                continue;
            }
            let name = name[prefix.len()..].to_string();
            if name.is_empty() || (pat.is_some() && !glob_match(&pat.as_ref().unwrap().item, &name))
            {
                continue;
            }
            out.push(Value::record(
                record! {
                    "name" => Value::string(name, span),
                    "size" => Value::int(src.chars().count() as i64, span),
                    "checks" => Value::int(src.lines().filter(|l| l.trim_start().starts_with("check ")).count() as i64, span),
                },
                span,
            ));
        }
        Ok(Value::list(out, span).into_pipeline_data())
    }
}

/// `open <name>`, a vfs file first (parsed by extension, like real nu:
/// `.json`/`.nuon`/`.csv`/`.tsv`/`.ssv` come back structured), else a
/// page's source text. `--raw` always returns the file text.
#[derive(Clone)]
pub struct OpenPage;

impl Command for OpenPage {
    fn name(&self) -> &str {
        "open"
    }
    fn signature(&self) -> Signature {
        Signature::build("open")
            .required("name", SyntaxShape::String, "file or page name")
            .switch("raw", "always return the raw text", Some('r'))
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Any)])
    }
    fn description(&self) -> &str {
        "Open a vfs file (parsed by extension) or a page's source."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let name: Spanned<String> = call.req(engine_state, stack, 0)?;
        let raw = call.has_flag(engine_state, stack, "raw")?;
        let span = call.head;
        let resolved = resolve_path(engine_state, stack, &name.item);
        let env = env::current();
        let files = env_files(&env);
        if let Some((_, text)) = files.iter().find(|(n, _)| *n == resolved) {
            if raw {
                return Ok(Value::string(text.clone(), span).into_pipeline_data());
            }
            // Real `open` dispatches to `from <ext>`, do the same by
            // eval'ing the vendored format command over the file text.
            if let Some(from) = from_cmd(&resolved) {
                return eval_from(
                    engine_state,
                    stack,
                    from,
                    Value::string(text.clone(), span).into_pipeline_data(),
                    span,
                );
            }
            return Ok(Value::string(text.clone(), span).into_pipeline_data());
        }
        // Pages resolve both by full name (`alice/hw1`) and by their
        // path relative to PWD (`hw1` under `cd alice`).
        let pages = env_list(&env, "pages");
        for p in &pages {
            let pname = field_str(p, "name");
            if pname == name.item || pname == resolved {
                return Ok(Value::string(field_str(p, "src"), span).into_pipeline_data());
            }
        }
        // A shipped page answers to its old bare name too (`lphw-43` is
        // `lphw/lphw-43`), as a `use` or a link does, when one page has
        // that last segment.
        if !name.item.contains('/') {
            let tail = format!("/{}", name.item);
            let mut hits = pages.iter().filter(|p| field_str(p, "name").ends_with(&tail));
            if let (Some(p), None) = (hits.next(), hits.next()) {
                return Ok(Value::string(field_str(p, "src"), span).into_pipeline_data());
            }
        }
        Err(err(
            format!("no file or page named `{}`", name.item),
            name.span,
        ))
    }
}

/// Extension → the `from` command real `open` would dispatch to.
fn from_cmd(name: &str) -> Option<&'static str> {
    match name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .as_deref()
        .unwrap_or("")
    {
        "json" => Some("from json"),
        "nuon" => Some("from nuon"),
        "csv" => Some("from csv"),
        "tsv" => Some("from tsv"),
        "ssv" => Some("from ssv"),
        "md" | "markdown" => Some("from md"),
        "toml" => Some("from toml"),
        "yaml" | "yml" => Some("from yaml"),
        "xml" => Some("from xml"),
        "kdl" => Some("from kdl"),
        _ => None,
    }
}

/// Extension → the `to` command real `save` would dispatch to. `txt`
/// maps to `to text` like upstream, a structured value saved to a
/// plain-text name lands as its rendered form.
fn to_cmd(name: &str) -> Option<&'static str> {
    match name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .as_deref()
        .unwrap_or("")
    {
        "json" => Some("to json"),
        "nuon" => Some("to nuon"),
        "csv" => Some("to csv"),
        "tsv" => Some("to tsv"),
        "md" | "markdown" => Some("to md"),
        "toml" => Some("to toml"),
        "yaml" | "yml" => Some("to yaml"),
        "xml" => Some("to xml"),
        "kdl" => Some("to kdl"),
        "txt" => Some("to text"),
        _ => None,
    }
}

/// Eval `src` (a `from …`/`to …` command) over `input`, a nested
/// engine call so the vendored commands' own flag defaults and metadata
/// handling apply untouched.
pub(crate) fn eval_from(
    engine_state: &EngineState,
    stack: &mut Stack,
    src: &str,
    input: PipelineData,
    span: Span,
) -> Result<PipelineData, ShellError> {
    use nu_protocol::debugger::WithoutDebug;
    use nu_protocol::engine::StateWorkingSet;
    let (block, delta) = {
        let mut ws = StateWorkingSet::new(engine_state);
        let block = nu_parser::parse(&mut ws, None, src.as_bytes(), false);
        if let Some(e) = ws.parse_errors.first() {
            return Err(err(format!("{e}"), span));
        }
        (block, ws.render())
    };
    let mut engine = engine_state.clone();
    engine
        .merge_delta(delta)
        .map_err(|e| err(e.to_string(), span))?;
    nu_engine::eval_block::<WithoutDebug>(&engine, stack, &block, input).map(|outcome| outcome.body)
}

/// `save <name>`, write the pipeline input into the page's vfs via a
/// `vfs_save` fx: the host splices it into the page's `vfs` card, so the
/// file persists and every shell on the page sees it next eval. Strings
/// (and string lists) save raw; like real nu, structured data is first
/// serialized through `to <ext>` when the name carries a known
/// extension, `open a.toml | update x.y 1 | save b.toml` round-trips.
#[derive(Clone)]
pub struct Save;

impl Command for Save {
    fn name(&self) -> &str {
        "save"
    }
    fn signature(&self) -> Signature {
        Signature::build("save")
            .required("name", SyntaxShape::String, "vfs filename")
            .switch(
                "force",
                "overwrite an existing file (vfs always does)",
                Some('f'),
            )
            .switch("append", "append to an existing file", Some('a'))
            .switch(
                "raw",
                "accepted for parity; vfs saves are always raw text",
                Some('r'),
            )
            .category(Category::FileSystem)
            .input_output_types(vec![
                (Type::String, Type::Nothing),
                (Type::Any, Type::Nothing),
            ])
    }
    fn description(&self) -> &str {
        "Save the pipeline input to a vfs file (text only)."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let name: Spanned<String> = call.req(engine_state, stack, 0)?;
        let span = call.head;
        let resolved = resolve_path(engine_state, stack, &name.item);
        let v = input.into_value(span)?;
        let text = match v {
            Value::String { val, .. } => val,
            Value::List { vals, .. } if vals.iter().all(|x| matches!(x, Value::String { .. })) => {
                vals.into_iter()
                    .map(|x| x.coerce_into_string().unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            v => {
                // `--raw` skips the serializer like upstream; a known
                // extension runs `to <ext>` over the value first.
                let to = (!call.has_flag(engine_state, stack, "raw")?)
                    .then(|| to_cmd(&resolved))
                    .flatten();
                match to {
                    Some(cmd) => {
                        let out =
                            eval_from(engine_state, stack, cmd, v.into_pipeline_data(), span)?;
                        match out.into_value(span)? {
                            Value::String { val, .. } => val,
                            Value::Binary { val, .. } => String::from_utf8_lossy(&val).into_owned(),
                            other => {
                                return Err(err(
                                    format!("`{cmd}` gave {}, not text", other.get_type()),
                                    span,
                                ));
                            }
                        }
                    }
                    None => {
                        return Err(err(
                            "save writes text — pipe structured data through `to csv`, `to json`, `to nuon`… first, or name the file a known extension",
                            span,
                        ));
                    }
                }
            }
        };
        let env = env::current();
        let files = env_files(&env);
        let text = if call.has_flag(engine_state, stack, "append")? {
            match files.iter().find(|(n, _)| *n == resolved) {
                Some((_, old)) if !old.trim_end().is_empty() => {
                    format!("{}\n{}", old.trim_end_matches('\n'), text)
                }
                _ => text,
            }
        } else {
            text
        };
        env::push_fx(serde_json::json!({"kind": "vfs_save", "name": resolved, "text": text}));
        Ok(PipelineData::empty())
    }
}

/// `pwd`, the session's vfs working directory.
#[derive(Clone)]
pub struct Pwd;

impl Command for Pwd {
    fn name(&self) -> &str {
        "pwd"
    }
    fn signature(&self) -> Signature {
        Signature::build("pwd")
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::String)])
    }
    fn description(&self) -> &str {
        "Print the vfs working directory."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let pwd = pwd_of(engine_state, stack);
        Ok(Value::string(format!("/{pwd}"), call.head).into_pipeline_data())
    }
}

/// `cd [dir]`, move the session's vfs working directory. No arg goes
/// to the root, `..` climbs, `/x` is absolute.
#[derive(Clone)]
pub struct Cd;

impl Command for Cd {
    fn name(&self) -> &str {
        "cd"
    }
    fn signature(&self) -> Signature {
        Signature::build("cd")
            .optional("dir", SyntaxShape::Directory, "vfs directory")
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Change the vfs working directory (root with no arg)."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let dir: Option<Spanned<String>> = call.opt(engine_state, stack, 0)?;
        let resolved = match &dir {
            Some(d) => resolve_path(engine_state, stack, &d.item),
            None => String::new(),
        };
        if !resolved.is_empty() {
            let env = env::current();
            let files = env_files(&env);
            let pages = page_names(&env);
            if !dir_exists(&files, &pages, &resolved) {
                return Err(err(
                    format!("directory not found: {resolved}"),
                    dir.map(|d| d.span).unwrap_or(call.head),
                ));
            }
        }
        stack.add_env_var("PWD".to_string(), Value::string(resolved, call.head));
        Ok(PipelineData::empty())
    }
}

/// `cp <from> <to>` / `mv` / `rm` / `touch` / `mkdir`, vfs file ops,
/// each realized as `vfs_save`/`vfs_delete` fx the host splices into
/// the page's vfs card.
#[derive(Clone)]
pub struct Cp;

impl Command for Cp {
    fn name(&self) -> &str {
        "cp"
    }
    fn signature(&self) -> Signature {
        Signature::build("cp")
            .required("from", SyntaxShape::Filepath, "source vfs file")
            .required("to", SyntaxShape::Filepath, "destination vfs file")
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Copy a vfs file."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let from: Spanned<String> = call.req(engine_state, stack, 0)?;
        let to: Spanned<String> = call.req(engine_state, stack, 1)?;
        let src = resolve_path(engine_state, stack, &from.item);
        let dst = resolve_path(engine_state, stack, &to.item);
        let env = env::current();
        let files = env_files(&env);
        match files.iter().find(|(n, _)| *n == src) {
            Some((_, text)) => {
                env::push_fx(serde_json::json!({"kind": "vfs_save", "name": dst, "text": text}));
                Ok(PipelineData::empty())
            }
            None => Err(err(format!("no vfs file `{src}`"), from.span)),
        }
    }
}

#[derive(Clone)]
pub struct Mv;

impl Command for Mv {
    fn name(&self) -> &str {
        "mv"
    }
    fn signature(&self) -> Signature {
        Signature::build("mv")
            .required("from", SyntaxShape::Filepath, "source vfs file")
            .required("to", SyntaxShape::Filepath, "destination vfs file")
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Move/rename a vfs file."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        Cp.run(engine_state, stack, call, PipelineData::empty())?;
        let from: Spanned<String> = call.req(engine_state, stack, 0)?;
        let src = resolve_path(engine_state, stack, &from.item);
        env::push_fx(serde_json::json!({"kind": "vfs_delete", "name": src}));
        Ok(PipelineData::empty())
    }
}

#[derive(Clone)]
pub struct Rm;

impl Command for Rm {
    fn name(&self) -> &str {
        "rm"
    }
    fn signature(&self) -> Signature {
        Signature::build("rm")
            .rest("names", SyntaxShape::Filepath, "vfs files to delete")
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Delete vfs files."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let names: Vec<Spanned<String>> = call.rest(engine_state, stack, 0)?;
        let env = env::current();
        let files = env_files(&env);
        for n in names {
            let resolved = resolve_path(engine_state, stack, &n.item);
            if !files.iter().any(|(f, _)| *f == resolved) {
                return Err(err(format!("no vfs file `{resolved}`"), n.span));
            }
            env::push_fx(serde_json::json!({"kind": "vfs_delete", "name": resolved}));
        }
        Ok(PipelineData::empty())
    }
}

#[derive(Clone)]
pub struct Touch;

impl Command for Touch {
    fn name(&self) -> &str {
        "touch"
    }
    fn signature(&self) -> Signature {
        Signature::build("touch")
            .required("name", SyntaxShape::Filepath, "vfs file to create")
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Create an empty vfs file if it doesn't exist."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let name: Spanned<String> = call.req(engine_state, stack, 0)?;
        let resolved = resolve_path(engine_state, stack, &name.item);
        let env = env::current();
        let files = env_files(&env);
        if !files.iter().any(|(n, _)| *n == resolved) {
            env::push_fx(serde_json::json!({"kind": "vfs_save", "name": resolved, "text": ""}));
        }
        Ok(PipelineData::empty())
    }
}

#[derive(Clone)]
pub struct Mkdir;

impl Command for Mkdir {
    fn name(&self) -> &str {
        "mkdir"
    }
    fn signature(&self) -> Signature {
        Signature::build("mkdir")
            .rest("dirs", SyntaxShape::Directory, "vfs dirs")
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Create vfs directories — realized as a `.keep` marker file so the dir is real enough to `cd` into and `ls`."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let dirs: Vec<Spanned<String>> = call.rest(engine_state, stack, 0)?;
        for d in dirs {
            let dir = resolve_path(engine_state, stack, &d.item);
            if !dir.is_empty() {
                env::push_fx(serde_json::json!({
                    "kind": "vfs_save",
                    "name": format!("{dir}/.keep"),
                    "text": "",
                }));
            }
        }
        Ok(PipelineData::empty())
    }
}

/// `print [args…]`, write args to output (the real `print` streams to
/// stdout; here it just produces its values as text).
#[derive(Clone)]
pub struct Print;

impl Command for Print {
    fn name(&self) -> &str {
        "print"
    }
    fn signature(&self) -> Signature {
        Signature::build("print")
            .rest("args", SyntaxShape::Any, "values to print")
            .switch(
                "no-newline",
                "Don't append a newline (this shell never emits one anyway).",
                Some('n'),
            )
            .switch(
                "stderr",
                "Print to stderr (this shell has one output stream).",
                Some('e'),
            )
            .category(Category::Strings)
            .input_output_types(vec![(Type::Nothing, Type::String)])
    }
    fn description(&self) -> &str {
        "Print values to output."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let args: Vec<Value> = call.rest(engine_state, stack, 0)?;
        let text = args
            .iter()
            .map(|v| v.to_expanded_string(", ", engine_state.get_config()))
            .collect::<Vec<_>>()
            .join(" ");
        Ok(Value::string(text, call.head).into_pipeline_data())
    }
}

/// `help [command]`, list commands, or one command's signature and
/// description. Not the real `help` (no examples/params detail), just
/// enough to answer "what can I do here" inside a book page.
#[derive(Clone)]
pub struct Help;

impl Command for Help {
    fn name(&self) -> &str {
        "help"
    }
    fn signature(&self) -> Signature {
        Signature::build("help")
            .rest("args", SyntaxShape::Any, "command path to describe")
            .named(
                "find",
                SyntaxShape::String,
                "Search help for a string (`std/help` uses it).",
                Some('f'),
            )
            .category(Category::Core)
            .input_output_types(vec![(Type::Nothing, Type::Any)])
    }
    fn description(&self) -> &str {
        "Show available commands, or one command's signature and description."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let span = call.head;
        let find: Option<Spanned<String>> = call.opt(engine_state, stack, 0)?;
        if let Some(want) = find {
            for (name, id) in engine_state.get_decls_sorted(false) {
                if String::from_utf8_lossy(&name) != want.item {
                    continue;
                }
                let decl = engine_state.get_decl(id);
                let text = format!(
                    "{}\n\nusage: {}\n\n{}",
                    want.item,
                    decl.signature().call_signature(),
                    decl.description()
                );
                return Ok(Value::string(text, span).into_pipeline_data());
            }
            return Err(err(format!("no command named `{}`", want.item), want.span));
        }
        let rows = engine_state
            .get_decls_sorted(false)
            .into_iter()
            .map(|(name, id)| {
                Value::record(
                    record! {
                        "name" => Value::string(String::from_utf8_lossy(&name), span),
                        "description" => Value::string(engine_state.get_decl(id).description(), span),
                    },
                    span,
                )
            })
            .collect();
        Ok(Value::list(rows, span).into_pipeline_data())
    }
}

/// `cards`, the open page's cards as a table.
#[derive(Clone)]
pub struct Cards;

impl Command for Cards {
    fn name(&self) -> &str {
        "cards"
    }
    fn signature(&self) -> Signature {
        Signature::build("cards")
            .category(Category::Default)
            .input_output_types(vec![(Type::Nothing, Type::Any)])
    }
    fn description(&self) -> &str {
        "List the open page's cards."
    }
    fn run(
        &self,
        _engine_state: &EngineState,
        _stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let span = call.head;
        let env = env::current();
        Ok(Value::list(env_cards(&env), span).into_pipeline_data())
    }
}

/// `hash`, blake3 hex of the input's text, matching `host::hash`.
#[derive(Clone)]
pub struct Hash;

impl Command for Hash {
    fn name(&self) -> &str {
        "hash"
    }
    fn signature(&self) -> Signature {
        Signature::build("hash")
            .category(Category::Default)
            .input_output_types(vec![(Type::Any, Type::String)])
    }
    fn description(&self) -> &str {
        "blake3 hash of a string (or any value's text form)."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        _stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let v = input.into_value(call.head)?;
        let text = match &v {
            Value::String { val, .. } => val.clone(),
            _ => v.to_expanded_string("", engine_state.get_config()),
        };
        let digest = blake3::hash(text.as_bytes()).to_hex().to_string();
        Ok(Value::string(digest, call.head).into_pipeline_data())
    }
}

/// `go <name>`, request navigation; drained as an fx by the host.
#[derive(Clone)]
pub struct Go;

impl Command for Go {
    fn name(&self) -> &str {
        "go"
    }
    fn signature(&self) -> Signature {
        Signature::build("go")
            .required("page", SyntaxShape::String, "page name")
            .category(Category::Default)
    }
    fn description(&self) -> &str {
        "Navigate to a page."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let name: Spanned<String> = call.req(engine_state, stack, 0)?;
        env::push_fx(serde_json::json!({"kind": "go", "name": name.item}));
        Ok(PipelineData::empty())
    }
}

/// `present [name]`, materialize the pipeline value as a page card: a
/// list of records becomes a `data` card (`name` line + csv body), a
/// string a `prose` card. `--as` forces the kind. The host places the
/// card beside the shell that emitted it, `ls | where checks > 0 |
/// present grades` grows a live gradebook.
#[derive(Clone)]
pub struct Present;

impl Command for Present {
    fn name(&self) -> &str {
        "present"
    }
    fn signature(&self) -> Signature {
        Signature::build("present")
            .optional(
                "name",
                SyntaxShape::String,
                "card name (a data card's header line)",
            )
            .named(
                "as",
                SyntaxShape::String,
                "card kind: data | prose | markdown",
                Some('a'),
            )
            .category(Category::Default)
            .input_output_types(vec![(Type::Any, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Materialize the pipeline value as a page card (records → data table, text → prose)."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let span = call.head;
        let name: Option<String> = call.opt(engine_state, stack, 0)?;
        let force: Option<String> = call.get_flag(engine_state, stack, "as")?;
        let v = input.into_value(span)?;
        // Rows → csv for a `data` card; anything else renders as text
        // for `prose`/`markdown`.
        let rows: Option<Vec<Value>> = match &v {
            Value::List { vals, .. } => Some(vals.to_vec()),
            Value::Record { .. } => Some(vec![v.clone()]),
            _ => None,
        };
        let (kind, text) = match (force.as_deref(), &rows) {
            (Some("data"), _) | (None, Some(_)) => {
                let recs: Vec<Value> = match &rows {
                    Some(vals) => vals
                        .iter()
                        .map(|x| match x {
                            Value::Record { .. } => x.clone(),
                            other => Value::record(record! { "value" => other.clone() }, span),
                        })
                        .collect(),
                    // A scalar asked to be a table gets a `value` column.
                    None => vec![Value::record(record! { "value" => v.clone() }, span)],
                };
                let csv = eval_from(
                    engine_state,
                    stack,
                    "to csv",
                    Value::list(recs, span).into_pipeline_data(),
                    span,
                )?
                .into_value(span)?
                .coerce_into_string()?;
                ("data", csv)
            }
            (Some(k @ ("prose" | "markdown")), _) => (k, render_value(&v, engine_state)),
            (None, None) => ("prose", render_value(&v, engine_state)),
            (Some(other), _) => {
                return Err(err(
                    format!("present --as: expected data | prose | markdown, got `{other}`"),
                    span,
                ));
            }
        };
        env::push_fx(serde_json::json!({
            "kind": "present",
            "card_kind": kind,
            "name": name.unwrap_or_default(),
            "text": text,
        }));
        Ok(PipelineData::empty())
    }
}

/// Text form for `prose`/`markdown` presents, the same render the log
/// gets, minus the box table (prose wants plain text).
fn render_value(v: &Value, engine_state: &EngineState) -> String {
    match v {
        Value::String { val, .. } => val.clone(),
        _ => v.to_expanded_string("", engine_state.get_config()),
    }
}

/// `eval <card-id> [--save name]`, run another card's program. The
/// shell can't eval Mimas in-process, so this drains as an fx: the host
/// runs the card's `checks` and reports back, optionally saving the
/// result json into the vfs.
#[derive(Clone)]
pub struct Eval;

impl Command for Eval {
    fn name(&self) -> &str {
        "eval"
    }
    fn signature(&self) -> Signature {
        Signature::build("eval")
            .required("card", SyntaxShape::String, "card id (from `cards`)")
            .named(
                "save",
                SyntaxShape::String,
                "also save the result json to a vfs file",
                Some('s'),
            )
            .category(Category::Default)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Run a `code`/`repl` card's program on the host and report the result."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let id: Spanned<String> = call.req(engine_state, stack, 0)?;
        let save: Option<String> = call.get_flag(engine_state, stack, "save")?;
        let card = find_card(&id.item, id.span)?;
        let kind = field_str(&card, "kind");
        if matches!(kind.as_str(), "shell" | "vfs") {
            return Err(err(
                format!("won't eval a `{kind}` card — `eval` runs `code`/`repl` programs"),
                id.span,
            ));
        }
        env::push_fx(serde_json::json!({
            "kind": "eval",
            "id": id.item,
            "save": save.unwrap_or_default(),
        }));
        Ok(PipelineData::empty())
    }
}

/// `edit <card-id> [text]`, rewrite a card's text (arg or pipeline
/// input). Shell and vfs cards are refused: a shell editing its own log
/// or the filesystem mid-eval would corrupt both.
#[derive(Clone)]
pub struct Edit;

impl Command for Edit {
    fn name(&self) -> &str {
        "edit"
    }
    fn signature(&self) -> Signature {
        Signature::build("edit")
            .required("card", SyntaxShape::String, "card id")
            .optional(
                "text",
                SyntaxShape::String,
                "new text (else pipeline input)",
            )
            .category(Category::Default)
            .input_output_types(vec![
                (Type::Nothing, Type::Nothing),
                (Type::String, Type::Nothing),
            ])
    }
    fn description(&self) -> &str {
        "Replace a card's text (arg or pipeline input)."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let id: Spanned<String> = call.req(engine_state, stack, 0)?;
        let arg: Option<String> = call.opt(engine_state, stack, 1)?;
        let card = find_card(&id.item, id.span)?;
        let kind = field_str(&card, "kind");
        if matches!(kind.as_str(), "shell" | "vfs") {
            return Err(err(
                format!("won't edit a `{kind}` card — it's the shell's own log/filesystem"),
                id.span,
            ));
        }
        let text = match arg {
            Some(t) => t,
            None => input.into_value(call.head)?.coerce_into_string()?,
        };
        env::push_fx(serde_json::json!({
            "kind": "card_set",
            "id": id.item,
            "text": text,
        }));
        Ok(PipelineData::empty())
    }
}

/// `doc size` and `doc trim`: the page's document as a thing you can
/// measure and shrink. A page keeps every edit ever made to it, so text
/// that was deleted (an erased take in a `save` card, an old draft) still
/// takes space. `doc size` says how big the document is. `doc trim`
/// deletes its history and keeps only what is on the page now. Both are
/// drained as fx: the host owns the document.
// r[impl shell.doc]
#[derive(Clone)]
pub struct DocCmd;

impl Command for DocCmd {
    fn name(&self) -> &str {
        "doc"
    }
    fn signature(&self) -> Signature {
        Signature::build("doc")
            .required("action", SyntaxShape::String, "size | trim")
            .category(Category::Default)
    }
    fn description(&self) -> &str {
        "The page's document: `doc size` measures it, `doc trim` deletes its history."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let action: Spanned<String> = call.req(engine_state, stack, 0)?;
        match action.item.as_str() {
            "size" => env::push_fx(serde_json::json!({"kind": "doc_size"})),
            "trim" => env::push_fx(serde_json::json!({"kind": "doc_trim"})),
            other => {
                return Err(err(
                    format!("doc: no action `{other}` — say `doc size` or `doc trim`"),
                    action.span,
                ))
            }
        }
        Ok(PipelineData::empty())
    }
}

/// `pin <card-id> --x --y --w --h`, move/resize a card. Omitted flags
/// keep the current value.
#[derive(Clone)]
pub struct Pin;

impl Command for Pin {
    fn name(&self) -> &str {
        "pin"
    }
    fn signature(&self) -> Signature {
        Signature::build("pin")
            .required("card", SyntaxShape::String, "card id")
            .named("x", SyntaxShape::Number, "left edge", None)
            .named("y", SyntaxShape::Number, "top edge", None)
            .named("w", SyntaxShape::Number, "width", None)
            .named("h", SyntaxShape::Number, "height", None)
            .category(Category::Default)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Move/resize a card on the page."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let id: Spanned<String> = call.req(engine_state, stack, 0)?;
        find_card(&id.item, id.span)?;
        let mut fx = serde_json::json!({"kind": "card_layout", "id": id.item});
        for f in ["x", "y", "w", "h"] {
            if let Some(v) = call.get_flag::<f64>(engine_state, stack, f)? {
                fx[f] = serde_json::json!(v);
            }
        }
        env::push_fx(fx);
        Ok(PipelineData::empty())
    }
}

/// `fetch <url> [name] [--bytes N]`, pull a URL's text into the vfs
/// (host does the fetch; the result lands as `=== name ===`). With
/// `--bytes` the file stays remote: the section records a `url:` ref
/// and env builds download (and cache) at most that many bytes, so a
/// big source never bakes into the page and replays re-resolve the ref.
#[derive(Clone)]
pub struct Fetch;

impl Command for Fetch {
    fn name(&self) -> &str {
        "fetch"
    }
    fn signature(&self) -> Signature {
        Signature::build("fetch")
            .required("url", SyntaxShape::String, "URL to fetch")
            .optional(
                "name",
                SyntaxShape::String,
                "vfs filename (else the URL's basename)",
            )
            .named(
                "bytes",
                SyntaxShape::OneOf(vec![SyntaxShape::Filesize, SyntaxShape::Int]),
                "keep the file remote and read at most this many bytes",
                Some('b'),
            )
            .category(Category::FileSystem)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Fetch a URL's text into the page's vfs. `--bytes` keeps it remote, capped."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let url: Spanned<String> = call.req(engine_state, stack, 0)?;
        let name: Option<String> = call.opt(engine_state, stack, 1)?;
        // `40mb` parses as Filesize, a bare `41943040` as Int, take both.
        let bytes: Option<i64> = match call.get_flag::<Value>(engine_state, stack, "bytes")? {
            None => None,
            Some(Value::Int { val, .. }) => Some(val),
            Some(Value::Filesize { val, .. }) => Some(val.get()),
            Some(v) => {
                return Err(ShellError::CantConvert {
                    to_type: "filesize".into(),
                    from_type: v.get_type().to_string(),
                    span: v.span(),
                    help: None,
                });
            }
        };
        env::push_fx(serde_json::json!({
            "kind": "fetch",
            "url": url.item,
            "save": name.unwrap_or_default(),
            "bytes": bytes,
        }));
        Ok(PipelineData::empty())
    }
}

/// `watch '<pipeline>'`, re-run a pipeline whenever the page changes
/// and pin its output under the shell's log. Quote it if it contains a
/// `|`, an unquoted pipe ends the `watch` call like any command.
/// `watch --clear` removes the card's watches.
#[derive(Clone)]
pub struct Watch;

impl Command for Watch {
    fn name(&self) -> &str {
        "watch"
    }
    fn signature(&self) -> Signature {
        Signature::build("watch")
            .rest(
                "pipeline",
                SyntaxShape::Any,
                "pipeline to re-run on every doc change",
            )
            .switch("clear", "remove this card's watches", None)
            .category(Category::Default)
            .input_output_types(vec![(Type::Nothing, Type::Nothing)])
    }
    fn description(&self) -> &str {
        "Re-run a pipeline on every doc change, pinned under the shell log."
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        if call.has_flag(engine_state, stack, "clear")? {
            env::push_fx(serde_json::json!({"kind": "watch_clear"}));
            return Ok(PipelineData::empty());
        }
        let parts: Vec<Value> = call.rest(engine_state, stack, 0)?;
        let src = parts
            .iter()
            .map(|v| v.as_str().unwrap_or_default())
            .collect::<Vec<_>>()
            .join(" ");
        if src.trim().is_empty() {
            return Err(err("watch needs a pipeline (or --clear)", call.head));
        }
        env::push_fx(serde_json::json!({"kind": "watch", "src": src}));
        Ok(PipelineData::empty())
    }
}

/// the env card row for `id`, verbs that point at a card fail early
/// with the same message.
fn find_card(id: &str, span: Span) -> Result<Value, ShellError> {
    let env = env::current();
    env_cards(&env)
        .into_iter()
        .find(|c| field_str(c, "id") == id)
        .ok_or_else(|| err(format!("no card `{id}` — `cards` lists them"), span))
}

/// `source <file>`, the parser keyword's command half. The parser
/// resolves the path through virtual paths (vfs) and stashes the
/// compiled block on the call; this just evals it, no filesystem
/// check, since vfs files don't exist on disk. `source-env` variant
/// merges the script's env back like upstream.
#[derive(Clone)]
pub struct Source;

impl Command for Source {
    fn name(&self) -> &str {
        "source"
    }
    fn signature(&self) -> Signature {
        Signature::build("source")
            .input_output_types(vec![(Type::Any, Type::Any)])
            .required(
                "filename",
                SyntaxShape::OneOf(vec![SyntaxShape::Filepath, SyntaxShape::Nothing]),
                "The file to source (`null` for no-op).",
            )
            .category(Category::Core)
    }
    fn description(&self) -> &str {
        "Runs a script file in the current context."
    }
    fn extra_description(&self) -> &str {
        "This command is a parser keyword."
    }
    fn command_type(&self) -> nu_protocol::engine::CommandType {
        nu_protocol::engine::CommandType::Keyword
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        if call.get_parser_info(stack, "noop").is_some() {
            return Ok(PipelineData::empty());
        }
        // Parser-set metadata: the precompiled script block + its file.
        let block_id: i64 = call.req_parser_info(engine_state, stack, "block_id")?;
        let block_id_name: String = call.req_parser_info(engine_state, stack, "block_id_name")?;
        let block = engine_state
            .get_block(nu_protocol::BlockId::new(block_id as usize))
            .clone();
        // FILE_PWD/CURRENT_FILE follow the vfs name, `source lib/x.nu`
        // inside `docs/` reports `lib/` regardless of PWD.
        let (file_pwd, cur) = file_ctx(&block_id_name, call.head);
        let old_file_pwd = stack.get_env_var(engine_state, "FILE_PWD").cloned();
        let old_current_file = stack.get_env_var(engine_state, "CURRENT_FILE").cloned();
        stack.add_env_var("FILE_PWD".to_string(), file_pwd);
        stack.add_env_var("CURRENT_FILE".to_string(), cur);
        let eval = nu_engine::get_eval_block_with_early_return(engine_state);
        let result = eval(engine_state, stack, &block, input).map(|p| p.body);
        match old_file_pwd {
            Some(v) => stack.add_env_var("FILE_PWD".to_string(), v),
            None => {
                stack.remove_env_var(engine_state, "FILE_PWD");
            }
        }
        match old_current_file {
            Some(v) => stack.add_env_var("CURRENT_FILE".to_string(), v),
            None => {
                stack.remove_env_var(engine_state, "CURRENT_FILE");
            }
        }
        result
    }
}

#[derive(Clone)]
pub struct SourceEnv;

impl Command for SourceEnv {
    fn name(&self) -> &str {
        "source-env"
    }
    fn signature(&self) -> Signature {
        Signature::build("source-env")
            .input_output_types(vec![(Type::Any, Type::Any)])
            .required(
                "filename",
                SyntaxShape::OneOf(vec![SyntaxShape::String, SyntaxShape::Nothing]),
                "The file to source the environment from (`null` for no-op).",
            )
            .category(Category::Core)
    }
    fn description(&self) -> &str {
        "Source the environment from a script file into the current environment."
    }
    fn extra_description(&self) -> &str {
        "This command is a parser keyword."
    }
    fn command_type(&self) -> nu_protocol::engine::CommandType {
        nu_protocol::engine::CommandType::Keyword
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        if call.get_parser_info(stack, "noop").is_some() {
            return Ok(PipelineData::empty());
        }
        let block_id: i64 = call.req_parser_info(engine_state, stack, "block_id")?;
        let block_id_name: String = call
            .req_parser_info(engine_state, stack, "block_id_name")
            .unwrap_or_default();
        let block = engine_state
            .get_block(nu_protocol::BlockId::new(block_id as usize))
            .clone();
        let (file_pwd, cur) = file_ctx(&block_id_name, call.head);
        stack.add_env_var("FILE_PWD".to_string(), file_pwd);
        stack.add_env_var("CURRENT_FILE".to_string(), cur);
        let mut callee = stack
            .gather_captures(engine_state, &block.captures)
            .reset_pipes();
        let eval = nu_engine::get_eval_block_with_early_return(engine_state);
        let result = eval(engine_state, &mut callee, &block, input).map(|p| p.body);
        nu_engine::redirect_env(engine_state, stack, &callee);
        stack.remove_env_var(engine_state, "FILE_PWD");
        stack.remove_env_var(engine_state, "CURRENT_FILE");
        result
    }
}

/// `run <file> [args]`, the script-run keyword's command half. Like
/// `source` but in an isolated child stack, and `def main` scripts get
/// their `main` invoked instead. `--full-reparse` is accepted for
/// parity: blocks here are always fresh (parse happens per eval).
#[derive(Clone)]
pub struct Run;

impl Command for Run {
    fn name(&self) -> &str {
        "run"
    }
    fn signature(&self) -> Signature {
        Signature::build("run")
            .input_output_types(vec![(Type::Any, Type::Any)])
            .required(
                "filename",
                SyntaxShape::OneOf(vec![SyntaxShape::Filepath, SyntaxShape::Nothing]),
                "The script file to run (`null` for no-op).",
            )
            .rest(
                "arguments",
                SyntaxShape::Any,
                "Arguments passed to the script's `def main`.",
            )
            .switch(
                "full-reparse",
                "accepted for parity; blocks are always freshly parsed",
                Some('f'),
            )
            .allows_unknown_args()
            .category(Category::Core)
    }
    fn description(&self) -> &str {
        "Runs a script file in an isolated scope as part of a pipeline."
    }
    fn extra_description(&self) -> &str {
        "This command is a parser keyword."
    }
    fn command_type(&self) -> nu_protocol::engine::CommandType {
        nu_protocol::engine::CommandType::Keyword
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        if call.get_parser_info(stack, "noop").is_some() {
            return Ok(input);
        }
        let block_id: i64 = call.req_parser_info(engine_state, stack, "block_id")?;
        let block_id_name: String = call
            .req_parser_info(engine_state, stack, "block_id_name")
            .unwrap_or_default();
        let block = engine_state
            .get_block(nu_protocol::BlockId::new(block_id as usize))
            .clone();
        let main_block = if call.get_parser_info(stack, "main_block_id").is_some() {
            let id: i64 = call.req_parser_info(engine_state, stack, "main_block_id")?;
            Some(
                engine_state
                    .get_block(nu_protocol::BlockId::new(id as usize))
                    .clone(),
            )
        } else {
            None
        };
        let (file_pwd, cur) = file_ctx(&block_id_name, call.head);
        let old_file_pwd = stack.get_env_var(engine_state, "FILE_PWD").cloned();
        let old_current_file = stack.get_env_var(engine_state, "CURRENT_FILE").cloned();
        stack.add_env_var("FILE_PWD".to_string(), file_pwd);
        stack.add_env_var("CURRENT_FILE".to_string(), cur);
        let eval = nu_engine::get_eval_block_with_early_return(engine_state);
        let result = if let Some(main) = main_block {
            // Script with `def main`: bind rest args positionally and run it.
            let eval_expr = nu_engine::get_eval_expression(engine_state);
            let args = call.rest_iter_flattened(engine_state, stack, eval_expr, 1)?;
            let signature = (*main.signature).clone();
            let callee = stack
                .gather_captures(engine_state, &main.captures)
                .reset_pipes();
            let mut call_eval =
                nu_engine::CallEval::new(callee, call.head, main.span.unwrap_or(call.head), eval);
            for a in args {
                call_eval.add_positional(&signature, std::borrow::Cow::Owned(a))?;
            }
            call_eval.finalize_for_signature(&signature)?;
            let mut mb = (*main).clone();
            *mb.signature = Signature::new("main");
            call_eval.run_prebound(engine_state, &mb, input)
        } else {
            let parent = std::sync::Arc::new(stack.clone());
            let mut callee = Stack::with_parent(parent);
            eval(engine_state, &mut callee, &block, input).map(|p| p.body)
        };
        match old_file_pwd {
            Some(v) => stack.add_env_var("FILE_PWD".to_string(), v),
            None => {
                stack.remove_env_var(engine_state, "FILE_PWD");
            }
        }
        match old_current_file {
            Some(v) => stack.add_env_var("CURRENT_FILE".to_string(), v),
            None => {
                stack.remove_env_var(engine_state, "CURRENT_FILE");
            }
        }
        result
    }
}

/// `(FILE_PWD, CURRENT_FILE)` for a sourced/run vfs file, string
/// surgery on the registered name, not a filesystem lookup.
fn file_ctx(name: &str, span: Span) -> (Value, Value) {
    let parent = name.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    (
        Value::string(parent.to_string(), span),
        Value::string(name.to_string(), span),
    )
}

/// Simple `*`/`?` glob, the ls pattern doesn't need nu-glob's depth.
fn glob_match(pat: &str, s: &str) -> bool {
    // `*`/`?` stay within a path segment, `**` crosses `/`, and a
    // `**/` prefix may collapse to zero directories (`**/x` matches
    // `x` at the root).
    fn m(p: &[u8], s: &[u8]) -> bool {
        if p.starts_with(b"**/") {
            // `**/x` matches `x` here or anywhere deeper, and must
            // not fall through to `*`, which would re-branch
            // exponentially on long names.
            return m(&p[3..], s) || (!s.is_empty() && m(p, &s[1..]));
        }
        if p.starts_with(b"**") {
            return m(&p[2..], s) || (!s.is_empty() && m(p, &s[1..]));
        }
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(b'*'), _) => m(&p[1..], s) || (!s.is_empty() && s[0] != b'/' && m(p, &s[1..])),
            (Some(b'?'), Some(c)) => *c != b'/' && m(&p[1..], &s[1..]),
            (Some(a), Some(b)) => a == b && m(&p[1..], &s[1..]),
            _ => false,
        }
    }
    m(pat.as_bytes(), s.as_bytes())
}
