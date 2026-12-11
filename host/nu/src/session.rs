//! One engine session per shell card: `EngineState` holds merged decls
//! (`def`/`use` persist), `Stack` holds `let` bindings and `$env.NINA`.
//! A restarted worker replays the card's committed history. Same model
//! as the Mimas `repl` card.

use std::cell::RefCell;
use std::collections::HashMap;

use nu_engine::command_prelude::*;
use nu_protocol::VirtualPathId;
use nu_protocol::debugger::WithoutDebug;
use nu_protocol::engine::{StateDelta, StateWorkingSet, VirtualPath};

use crate::{cmds, env, nina_cmds, render};

pub(crate) struct Session {
    engine: EngineState,
    stack: Stack,
    /// Per-card committed input → (out, err), prefix-aligned with each
    /// card's history. Cards on one page share the engine, a `let` in
    /// one shell card is visible to the next, like one tutorial REPL,
    /// while each card keeps its own display cache so remounts re-render
    /// its outputs without re-evaluating.
    cards: HashMap<String, Vec<(String, String, Option<String>)>>,
    /// `init.nu` in the vfs runs once per session, a page can ship its
    /// own shell toolkit (defs, aliases, env).
    inited: bool,
}

thread_local! {
    /// Sessions are keyed by PAGE name, every shell card on a page is
    /// one nushell session. Second index: card id → page, for `drop`.
    static SESSIONS: RefCell<HashMap<String, Session>> = RefCell::new(HashMap::new());
    static CARD_PAGES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

impl Session {
    fn new() -> Session {
        let mut engine = add_cmds(nu_cmd_lang::create_default_context());
        // The default recursion_limit (50) is tuned for a multi-MB
        // native stack; wasm gets ~1MB, so runaway defs OOB the worker
        // before the engine's guard can fire. Cut it hard.
        let mut config = engine.get_config().as_ref().clone();
        config.recursion_limit = 12;
        engine.set_config(config.clone());
        let mut stack = Stack::new();
        // `$env.config`, real nu exposes the live config here.
        stack.add_env_var(
            "config".to_string(),
            config.into_value(nu_protocol::Span::unknown()),
        );
        // `$env.PWD` — `cd` rewrites it; `std/dirs` reads it in
        // `export-env` at `use` time, before any `cd` can run.
        stack.add_env_var(
            "PWD".to_string(),
            Value::string("/", nu_protocol::Span::unknown()),
        );
        // `$env.Path` — `std/util`'s `path add` reads it.
        stack.add_env_var(
            "Path".to_string(),
            Value::list(vec![], nu_protocol::Span::unknown()),
        );
        Session {
            engine,
            stack,
            cards: HashMap::new(),
            inited: false,
        }
    }
}

/// nu-cmd-lang defaults + extras + vendored filters/formats + the
/// Nina verbs.
fn add_cmds(mut engine: EngineState) -> EngineState {
    engine = nu_cmd_extra::add_extra_command_context(engine);
    let delta = {
        let mut ws = StateWorkingSet::new(&engine);
        bind_commands(&mut ws);
        ws.render()
    };
    // A decl collision is non-fatal: the card still works minus them.
    let _ = engine.merge_delta(delta);
    // TODO probe: nu constant
    // engine.generate_nu_constant();
    // The std tree (assert, log, dirs, config, …) as virtual files,
    // plus the prelude. Non-fatal on failure: a lesson that never
    // `use`d std still gets the builtins.
    let _ = nu_std::load_standard_library(&mut engine);
    engine
}

/// Stub `run-external`: the compiler lowers every external call to it,
/// so registering the name is what lets a source keep a bare unknown
/// word — `std` modules do this inside `@example` blocks, which parse
/// but never run. A real call reaches `run()` and still gets the same
/// refusal the compile error gave.
#[derive(Clone)]
struct RunExternal;

impl Command for RunExternal {
    fn name(&self) -> &str {
        "run-external"
    }
    fn description(&self) -> &str {
        "Runs external command."
    }
    fn signature(&self) -> nu_protocol::Signature {
        nu_protocol::Signature::build(self.name())
            .input_output_types(vec![(Type::Any, Type::Any)])
            .rest(
                "command",
                nu_protocol::SyntaxShape::OneOf(vec![
                    nu_protocol::SyntaxShape::GlobPattern,
                    nu_protocol::SyntaxShape::Any,
                ]),
                "External command to run, with arguments.",
            )
            .category(nu_protocol::Category::System)
    }
    fn run(
        &self,
        _engine_state: &EngineState,
        _stack: &mut Stack,
        call: &Call,
        _input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        Err(ShellError::Generic(nu_protocol::shell_error::generic::GenericError::new(
            "external not supported",
            "The browser shell has no process table, so external commands cannot run.",
            call.head,
        )))
    }
}

/// `path expand` as identity: the vfs only holds absolute logical
/// paths, so there is nothing to canonicalize. `std/prelude`'s `pwd`
/// parses through it. `--strict`/`--no-symlink` are accepted and
/// ignored; there is no fs to check against either way.
#[derive(Clone)]
struct PathExpand;

impl Command for PathExpand {
    fn name(&self) -> &str {
        "path expand"
    }
    fn description(&self) -> &str {
        "Try to expand a path to its absolute form."
    }
    fn signature(&self) -> nu_protocol::Signature {
        nu_protocol::Signature::build(self.name())
            .input_output_types(vec![
                (Type::String, Type::String),
                (
                    Type::List(Box::new(Type::String)),
                    Type::List(Box::new(Type::String)),
                ),
            ])
            .switch(
                "strict",
                "Throw an error if the path could not be expanded.",
                Some('s'),
            )
            .switch("no-symlink", "Do not resolve symbolic links.", Some('n'))
            .category(nu_protocol::Category::Path)
    }
    fn is_const(&self) -> bool {
        true
    }
    fn run(
        &self,
        _engine_state: &EngineState,
        _stack: &mut Stack,
        _call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        Ok(input)
    }
    fn run_const(
        &self,
        _working_set: &StateWorkingSet,
        _stack: &mut Stack,
        _call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        Ok(input)
    }
}

/// `path type` against the vfs: a registered file is a `file`, a
/// path with files under it is a `dir`, anything else does not exist.
/// `std/dirs` gates on it before `dirs add`.
#[derive(Clone)]
struct PathType;

impl Command for PathType {
    fn name(&self) -> &str {
        "path type"
    }
    fn description(&self) -> &str {
        "Get the type of the object a path refers to (file, dir)."
    }
    fn signature(&self) -> nu_protocol::Signature {
        nu_protocol::Signature::build(self.name())
            .input_output_types(vec![
                (Type::String, Type::String),
                (
                    Type::List(Box::new(Type::String)),
                    Type::List(Box::new(Type::String)),
                ),
            ])
            .optional(
                "columns",
                nu_protocol::SyntaxShape::List(nu_protocol::SyntaxShape::Any.into()),
                "Optionally operate by column path.",
            )
            .rest(
                "args",
                nu_protocol::SyntaxShape::Any,
                "Column paths to check.",
            )
            .switch("strict", "Throw an error if the path does not exist.", Some('s'))
            .category(nu_protocol::Category::Path)
    }
    fn run(
        &self,
        engine_state: &EngineState,
        _stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let span = call.head;
        let files = nina_cmds::env_files(&env::current());
        let classify = |path: &str| -> Value {
            let p = nina_cmds::resolve_path(engine_state, _stack, path);
            let p = p.trim_end_matches('/');
            let kind = if p.is_empty() {
                "dir"
            } else if files.iter().any(|(f, _)| f == p) {
                "file"
            } else if files.iter().any(|(f, _)| f.starts_with(&format!("{p}/"))) {
                "dir"
            } else {
                "file"
            };
            Value::string(kind, span)
        };
        let _ = engine_state;
        match input.into_value(span)? {
            v @ Value::String { .. } => {
                let kind = classify(&v.as_str()?);
                Ok(kind.into_pipeline_data())
            }
            Value::List { vals, .. } => Ok(Value::list(
                vals.iter()
                    .filter_map(|v| v.as_str().ok())
                    .map(&classify)
                    .collect::<Vec<_>>(),
                span,
            )
            .into_pipeline_data()),
            _ => Err(ShellError::OnlySupportsThisInputType {
                exp_input_type: "string or list of strings".into(),
                wrong_type: "other".into(),
                dst_span: span,
                src_span: span,
            }),
        }
    }
}

/// `path exists` against the vfs: a registered file or a dir prefix.
/// The lessons (`$env.HOME | path exists`, `'spam/foo.nu' | path
/// exists`) read it as the filesystem's existence test.
#[derive(Clone)]
struct PathExists;

impl Command for PathExists {
    fn name(&self) -> &str {
        "path exists"
    }
    fn description(&self) -> &str {
        "Check whether a path exists in the shell's virtual filesystem."
    }
    fn signature(&self) -> nu_protocol::Signature {
        nu_protocol::Signature::build(self.name())
            .input_output_types(vec![
                (Type::String, Type::Bool),
                (
                    Type::List(Box::new(Type::String)),
                    Type::List(Box::new(Type::Bool)),
                ),
            ])
            .switch(
                "no-follow-symlinks",
                "Do not follow symbolic links (the vfs has none).",
                Some('n'),
            )
            .category(nu_protocol::Category::Path)
    }
    fn run(
        &self,
        engine_state: &EngineState,
        stack: &mut Stack,
        call: &Call,
        input: PipelineData,
    ) -> Result<PipelineData, ShellError> {
        let span = call.head;
        let files = nina_cmds::env_files(&env::current());
        let exists = |path: &str| -> Result<Value, ShellError> {
            let p = nina_cmds::resolve_path(engine_state, stack, path);
            // The vfs root and every file or dir prefix under it exist.
            let hit = p.is_empty()
                || files
                    .iter()
                    .any(|(f, _)| *f == p || f.starts_with(&format!("{p}/")));
            Ok(Value::bool(hit, span))
        };
        match input.into_value(span)? {
            Value::String { val, .. } => Ok(exists(&val)?.into_pipeline_data()),
            Value::List { vals, .. } => Ok(Value::list(
                vals.iter()
                    .filter_map(|v| v.as_str().ok().map(|s| exists(s)))
                    .collect::<Result<Vec<_>, _>>()?,
                span,
            )
            .into_pipeline_data()),
            _ => Err(ShellError::OnlySupportsThisInputType {
                exp_input_type: "string or list of strings".into(),
                wrong_type: "other".into(),
                dst_span: span,
                src_span: span,
            }),
        }
    }
}

fn bind_commands(ws: &mut StateWorkingSet) {
    use cmds::*;

    ws.add_decl(Box::new(RunExternal));
    ws.add_decl(Box::new(PathExpand));
    ws.add_decl(Box::new(PathType));
    ws.add_decl(Box::new(PathExists));
    ws.add_decl(Box::new(env::export_env::ExportEnv));
    ws.add_decl(Box::new(env::config::config_use_colors::ConfigUseColors));

    // Nina host surface.
    ws.add_decl(Box::new(nina_cmds::Ls));
    ws.add_decl(Box::new(nina_cmds::OpenPage));
    ws.add_decl(Box::new(nina_cmds::Save));
    ws.add_decl(Box::new(nina_cmds::Print));
    ws.add_decl(Box::new(nina_cmds::Help));
    ws.add_decl(Box::new(nina_cmds::Cards));
    ws.add_decl(Box::new(nina_cmds::Hash));
    ws.add_decl(Box::new(nina_cmds::Go));
    ws.add_decl(Box::new(nina_cmds::Pwd));
    ws.add_decl(Box::new(nina_cmds::Cd));
    ws.add_decl(Box::new(nina_cmds::Cp));
    ws.add_decl(Box::new(nina_cmds::Mv));
    ws.add_decl(Box::new(nina_cmds::Rm));
    ws.add_decl(Box::new(nina_cmds::Touch));
    ws.add_decl(Box::new(nina_cmds::Mkdir));
    ws.add_decl(Box::new(nina_cmds::Present));
    ws.add_decl(Box::new(nina_cmds::Eval));
    ws.add_decl(Box::new(nina_cmds::Edit));
    ws.add_decl(Box::new(nina_cmds::Pin));
    ws.add_decl(Box::new(nina_cmds::DocCmd));
    ws.add_decl(Box::new(nina_cmds::Fetch));
    ws.add_decl(Box::new(nina_cmds::Watch));
    // The `source`/`source-env`/`run` keyword decls, nu-cmd-lang leaves
    // them out (they live in nu-command with real-fs checks); these
    // versions eval the parser's precompiled block over the vfs.
    ws.add_decl(Box::new(nina_cmds::Source));
    ws.add_decl(Box::new(nina_cmds::SourceEnv));
    ws.add_decl(Box::new(nina_cmds::Run));

    // Vendored filters.
    ws.add_decl(Box::new(filters::all::All));
    ws.add_decl(Box::new(filters::any::Any));
    ws.add_decl(Box::new(filters::append::Append));
    ws.add_decl(Box::new(filters::chunk_by::ChunkBy));
    ws.add_decl(Box::new(filters::chunks::Chunks));
    ws.add_decl(Box::new(filters::columns::Columns));
    ws.add_decl(Box::new(filters::combinations::Combinations));
    ws.add_decl(Box::new(filters::compact::Compact));
    ws.add_decl(Box::new(filters::default_::Default));
    ws.add_decl(Box::new(filters::difference::Difference));
    ws.add_decl(Box::new(filters::each::Each));
    ws.add_decl(Box::new(filters::enumerate::Enumerate));
    ws.add_decl(Box::new(filters::every::Every));
    ws.add_decl(Box::new(filters::filter::Filter));
    ws.add_decl(Box::new(filters::find::Find));
    ws.add_decl(Box::new(filters::first::First));
    ws.add_decl(Box::new(filters::flatten::Flatten));
    ws.add_decl(Box::new(filters::get::Get));
    ws.add_decl(Box::new(filters::group_by::GroupBy));
    ws.add_decl(Box::new(filters::headers::Headers));
    ws.add_decl(Box::new(filters::insert::Insert));
    ws.add_decl(Box::new(filters::interleave::Interleave));
    ws.add_decl(Box::new(filters::intersect::Intersect));
    ws.add_decl(Box::new(filters::is_empty::IsEmpty));
    ws.add_decl(Box::new(filters::is_not_empty::IsNotEmpty));
    ws.add_decl(Box::new(filters::items::Items));
    ws.add_decl(Box::new(filters::join::Join));
    ws.add_decl(Box::new(filters::last::Last));
    ws.add_decl(Box::new(filters::length::Length));
    ws.add_decl(Box::new(filters::lines::Lines));
    ws.add_decl(Box::new(filters::merge::Merge));
    ws.add_decl(Box::new(filters::merge::MergeDeep));
    ws.add_decl(Box::new(filters::move_::Move));
    ws.add_decl(Box::new(filters::peek::Peek));
    ws.add_decl(Box::new(filters::permutations::Permutations));
    ws.add_decl(Box::new(filters::prepend::Prepend));
    ws.add_decl(Box::new(filters::reduce::Reduce));
    ws.add_decl(Box::new(filters::reject::Reject));
    ws.add_decl(Box::new(filters::rename::Rename));
    ws.add_decl(Box::new(filters::reverse::Reverse));
    ws.add_decl(Box::new(filters::select::Select));
    ws.add_decl(Box::new(filters::slice::Slice));
    ws.add_decl(Box::new(filters::sort::Sort));
    ws.add_decl(Box::new(filters::sort_by::SortBy));
    ws.add_decl(Box::new(filters::transpose::Transpose));
    ws.add_decl(Box::new(filters::union::Union));
    ws.add_decl(Box::new(filters::uniq::Uniq));
    ws.add_decl(Box::new(filters::uniq_by::UniqBy));
    ws.add_decl(Box::new(filters::update::Update));
    ws.add_decl(Box::new(filters::upsert::Upsert));
    ws.add_decl(Box::new(filters::values::Values));
    ws.add_decl(Box::new(filters::where_::Where));
    ws.add_decl(Box::new(filters::drop::Drop));
    ws.add_decl(Box::new(filters::drop::DropColumn));
    ws.add_decl(Box::new(filters::drop::DropNth));
    ws.add_decl(Box::new(filters::skip::Skip));
    ws.add_decl(Box::new(filters::skip::SkipUntil));
    ws.add_decl(Box::new(filters::skip::SkipWhile));
    ws.add_decl(Box::new(filters::take::Take));
    ws.add_decl(Box::new(filters::take::TakeUntil));
    ws.add_decl(Box::new(filters::take::TakeWhile));

    // Vendored formats.
    ws.add_decl(Box::new(formats::to::json::ToJson));
    ws.add_decl(Box::new(formats::to::nuon::ToNuon));
    ws.add_decl(Box::new(formats::to::csv::ToCsv));
    ws.add_decl(Box::new(formats::to::tsv::ToTsv));
    ws.add_decl(Box::new(formats::to::text::TO_TEXT));
    ws.add_decl(Box::new(formats::to::text::TO_TXT));
    ws.add_decl(Box::new(formats::to::md::ToMd));
    ws.add_decl(Box::new(formats::from::json::FromJson));
    ws.add_decl(Box::new(formats::from::nuon::FromNuon));
    ws.add_decl(Box::new(formats::from::csv::FromCsv));
    ws.add_decl(Box::new(formats::from::tsv::FromTsv));
    ws.add_decl(Box::new(formats::from::ssv::FromSsv));
    ws.add_decl(Box::new(formats::from::md::FromMd));
    ws.add_decl(Box::new(formats::to::toml::ToToml));
    ws.add_decl(Box::new(formats::to::yaml::TO_YAML));
    ws.add_decl(Box::new(formats::to::yaml::TO_YML));
    ws.add_decl(Box::new(formats::to::xml::ToXml));
    ws.add_decl(Box::new(formats::to::kdl::ToKdl));
    ws.add_decl(Box::new(formats::from::toml::FromToml));
    ws.add_decl(Box::new(formats::from::yaml::FROM_YAML));
    ws.add_decl(Box::new(formats::from::yaml::FROM_YML));
    ws.add_decl(Box::new(formats::from::xml::FromXml));
    ws.add_decl(Box::new(formats::from::kdl::FromKdl));

    // `metadata`/`metadata set` for provenance; `view source` because
    // `std/assert` renders a failing block through it.
    ws.add_decl(Box::new(debug::metadata::Metadata));
    ws.add_decl(Box::new(debug::metadata_set::MetadataSet));
    ws.add_decl(Box::new(debug::metadata_access::MetadataAccess));
    ws.add_decl(Box::new(debug::view::View));
    ws.add_decl(Box::new(debug::view_source::ViewSource));
    ws.add_decl(Box::new(debug::view_span::ViewSpan));

    // Vendored strings.
    ws.add_decl(Box::new(strings::split::command::Split));
    ws.add_decl(Box::new(strings::split::chars::SplitChars));
    ws.add_decl(Box::new(strings::split::column::SplitColumn));
    ws.add_decl(Box::new(strings::split::list::SubCommand));
    ws.add_decl(Box::new(strings::split::row::SplitRow));
    ws.add_decl(Box::new(strings::split::words::SplitWords));
    ws.add_decl(Box::new(strings::str_::case::str_::Str));
    ws.add_decl(Box::new(strings::str_::case::capitalize::StrCapitalize));
    ws.add_decl(Box::new(strings::str_::case::downcase::StrDowncase));
    ws.add_decl(Box::new(strings::str_::case::upcase::StrUpcase));
    ws.add_decl(Box::new(strings::str_::case::upcase::StrUppercase));
    ws.add_decl(Box::new(strings::str_::contains::StrContains));
    ws.add_decl(Box::new(strings::str_::distance::StrDistance));
    ws.add_decl(Box::new(strings::str_::ends_with::StrEndswith));
    ws.add_decl(Box::new(strings::str_::escape_regex::StrEscapeRegex));
    ws.add_decl(Box::new(strings::str_::expand::StrExpand));
    ws.add_decl(Box::new(strings::str_::index_of::StrIndexOf));
    ws.add_decl(Box::new(strings::str_::join::StrJoin));
    ws.add_decl(Box::new(strings::str_::length::StrLength));
    ws.add_decl(Box::new(strings::str_::replace::StrReplace));
    ws.add_decl(Box::new(strings::str_::reverse::StrReverse));
    ws.add_decl(Box::new(strings::str_::starts_with::StrStartsWith));
    ws.add_decl(Box::new(strings::str_::stats::StrStats));
    ws.add_decl(Box::new(strings::str_::substring::StrSubstring));
    ws.add_decl(Box::new(strings::str_::trim::trim_::StrTrim));
    ws.add_decl(Box::new(strings::char_::Char));
    ws.add_decl(Box::new(strings::parse::Parse));
    ws.add_decl(Box::new(strings::detect_columns::DetectColumns));
    ws.add_decl(Box::new(strings::ansi::ansi_::Ansi));
    ws.add_decl(Box::new(strings::ansi::strip::AnsiStrip));

    // Vendored math.
    ws.add_decl(Box::new(math::math_::MathCommand));
    ws.add_decl(Box::new(math::abs::MathAbs));
    ws.add_decl(Box::new(math::avg::MathAvg));
    ws.add_decl(Box::new(math::cbrt::MathCbrt));
    ws.add_decl(Box::new(math::ceil::MathCeil));
    ws.add_decl(Box::new(math::floor::MathFloor));
    ws.add_decl(Box::new(math::log::MathLog));
    ws.add_decl(Box::new(math::max::MathMax));
    ws.add_decl(Box::new(math::median::MathMedian));
    ws.add_decl(Box::new(math::min::MathMin));
    ws.add_decl(Box::new(math::mode::MathMode));
    ws.add_decl(Box::new(math::product::MathProduct));
    ws.add_decl(Box::new(math::round::MathRound));
    ws.add_decl(Box::new(math::sqrt::MathSqrt));
    ws.add_decl(Box::new(math::stddev::MathStddev));
    ws.add_decl(Box::new(math::sum::MathSum));
    ws.add_decl(Box::new(math::variance::MathVariance));

    // Vendored conversions + generators + dates + paths.
    ws.add_decl(Box::new(conversions::fill::Fill));
    ws.add_decl(Box::new(conversions::split_cell_path::SplitCellPath));
    ws.add_decl(Box::new(conversions::into::command::Into));
    ws.add_decl(Box::new(conversions::into::binary::IntoBinary));
    ws.add_decl(Box::new(conversions::into::bool::IntoBool));
    ws.add_decl(Box::new(conversions::into::cell_path::IntoCellPath));
    ws.add_decl(Box::new(conversions::into::datetime::IntoDatetime));
    ws.add_decl(Box::new(conversions::into::duration::IntoDuration));
    ws.add_decl(Box::new(conversions::into::filesize::IntoFilesize));
    ws.add_decl(Box::new(conversions::into::float::IntoFloat));
    ws.add_decl(Box::new(conversions::into::glob::IntoGlob));
    ws.add_decl(Box::new(conversions::into::int::IntoInt));
    ws.add_decl(Box::new(conversions::into::record::IntoRecord));
    ws.add_decl(Box::new(conversions::into::semver::IntoSemver));
    ws.add_decl(Box::new(conversions::into::semver_range::IntoSemverRange));
    ws.add_decl(Box::new(conversions::into::string::IntoString));
    ws.add_decl(Box::new(conversions::into::value::IntoValue));
    ws.add_decl(Box::new(generators::generate::Generate));
    ws.add_decl(Box::new(generators::seq::Seq));
    ws.add_decl(Box::new(generators::seq_char::SeqChar));
    ws.add_decl(Box::new(generators::seq_date::SeqDate));
    ws.add_decl(Box::new(date::date_::Date));
    ws.add_decl(Box::new(date::from_human::DateFromHuman));
    ws.add_decl(Box::new(date::humanize::DateHumanize));
    ws.add_decl(Box::new(date::list_timezone::DateListTimezones));
    ws.add_decl(Box::new(date::now::DateNow));
    ws.add_decl(Box::new(date::to_timezone::DateToTimezone));
    ws.add_decl(Box::new(path::path_::Path));
    ws.add_decl(Box::new(path::basename::PathBasename));
    ws.add_decl(Box::new(path::dirname::PathDirname));
    ws.add_decl(Box::new(path::join::PathJoin));
    ws.add_decl(Box::new(path::parse::PathParse));
    ws.add_decl(Box::new(path::relative_to::PathRelativeTo));
    ws.add_decl(Box::new(path::split::PathSplit));
    ws.add_decl(Box::new(misc::unlet::DeleteVar));
    ws.add_decl(Box::new(semver::semver_::Semver));
    ws.add_decl(Box::new(semver::bump::SemverBump));
}

/// Register the vfs as parser virtual paths. The fork's `find_in_dirs`
/// checks `find_virtual_path` first, so `source`/`use`/`run` resolve vfs
/// files natively once registered. Dirs are registered deepest-first so
/// each `VirtualPath::Dir` can hold its child ids.
fn register_vfs(ws: &mut StateWorkingSet) {
    let files = nina_cmds::env_files(&env::current());
    if files.is_empty() {
        return;
    }
    let mut ids: HashMap<String, VirtualPathId> = HashMap::new();
    for (name, text) in &files {
        let fid = ws.add_file(name, text.as_bytes());
        let vpid = ws.add_virtual_path(name.clone(), VirtualPath::File(fid));
        ids.insert(name.clone(), vpid);
    }
    // dir → immediate children (files AND intermediate dirs)
    let mut kids: HashMap<String, Vec<String>> = HashMap::new();
    for (name, _) in &files {
        let mut p = name.as_str();
        while let Some((d, _)) = p.rsplit_once('/') {
            let v = kids.entry(d.to_string()).or_default();
            if !v.iter().any(|k| k == p) {
                v.push(p.to_string());
            }
            p = d;
        }
    }
    let mut dirs: Vec<String> = kids.keys().cloned().collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
    for d in dirs {
        let children = kids[&d]
            .iter()
            .filter_map(|k| ids.get(k).copied())
            .collect();
        let vpid = ws.add_virtual_path(d.clone(), VirtualPath::Dir(children));
        ids.insert(d, vpid);
    }
}

/// Byte range of the first whitespace-delimited (or quoted) token.
fn token_span(s: &str) -> Option<(usize, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= b.len() {
        return None;
    }
    let start = i;
    if b[i] == b'"' || b[i] == b'\'' {
        let q = b[i];
        i += 1;
        while i < b.len() && b[i] != q {
            i += 1;
        }
        Some((start, (i + 1).min(b.len())))
    } else {
        // `;` and `|` end the statement, `)]}` close a subexpression,
        // none are part of a bare path token.
        while i < b.len() && !b[i].is_ascii_whitespace() && !b";|)]}".contains(&b[i]) {
            i += 1;
        }
        Some((start, i))
    }
}

/// `source`/`use`/`run` resolve at PARSE time, when the parser's cwd is
/// `""`. `$env.PWD` lives on the stack it can't see. Rewrite a literal
/// path arg to its PWD-resolved vfs path (`source utils.nu` under
/// `docs/` → `source "docs/utils.nu"`). Anything non-literal stays for
/// the parser to report.
fn rewrite_vfs_arg(sess: &Session, src: &str) -> Option<String> {
    let t = src.trim_start();
    let lead = &src[..src.len() - t.len()];
    let (k1s, k1e) = token_span(t)?;
    let kw1 = &t[k1s..k1e];
    let (arg_at, dir_ok) = match kw1 {
        "source" | "source-env" | "run" => (k1e, false),
        "use" => (k1e, true),
        "export" | "overlay" => {
            let rest = &t[k1e..];
            let (s, e) = token_span(rest)?;
            if &rest[s..e] != "use" {
                return None;
            }
            (k1e + e, true)
        }
        _ => return None,
    };
    let (as_, ae) = token_span(&t[arg_at..])?;
    let (as_, ae) = (arg_at + as_, arg_at + ae);
    let raw = &t[as_..ae];
    let arg = if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        &raw[1..raw.len() - 1]
    } else {
        raw
    };
    if arg.is_empty() || arg.starts_with(['$', '(', '^']) {
        return None;
    }
    let resolved = nina_cmds::resolve_path(&sess.engine, &sess.stack, arg);
    if resolved == arg {
        // Already root-absolute or PWD is root, `find_virtual_path`
        // sees it as written.
        return None;
    }
    let files = nina_cmds::env_files(&env::current());
    let is_file = |p: &str| files.iter().any(|(n, _)| *n == p);
    let is_dir = |p: &str| files.iter().any(|(n, _)| n.starts_with(&format!("{p}/")));
    let pick = if dir_ok {
        // `use` accepts a module file, `x` → `x.nu`, a dir, or a dir's
        // `mod.nu`, try them in that order.
        if is_file(&resolved) || is_dir(&resolved) {
            resolved.clone()
        } else if is_file(&format!("{resolved}.nu")) {
            format!("{resolved}.nu")
        } else if is_file(&format!("{resolved}/mod.nu")) {
            resolved.clone()
        } else {
            return None;
        }
    } else if is_file(&resolved) {
        resolved.clone()
    } else {
        return None;
    };
    let escaped = pick.replace('\\', "\\\\").replace('"', "\\\"");
    let mut out = String::with_capacity(src.len() + 8);
    out.push_str(lead);
    out.push_str(&t[..as_]);
    out.push('"');
    out.push_str(&escaped);
    out.push('"');
    out.push_str(&t[ae..]);
    Some(out)
}

/// Evaluate one pipeline in `sess`; returns `(out, err, parsed_ok)`.
fn eval_src(sess: &mut Session, src: &str) -> (String, Option<String>, bool) {
    // `cookbook/` bare-path shorthand: rewrite to `cd "…"` when the
    // token resolves to a vfs dir under the current PWD.
    let rewritten;
    let src = match crate::nina_cmds::bare_cd_target(&sess.engine, &sess.stack, src) {
        Some(dir) => {
            rewritten = format!("cd \"{}\"", dir.replace('\\', "\\\\").replace('"', "\\\""));
            rewritten.as_str()
        }
        None => src,
    };
    let rewritten2;
    let src = match rewrite_vfs_arg(sess, src) {
        Some(r) => {
            rewritten2 = r;
            rewritten2.as_str()
        }
        None => src,
    };
    let base;
    let (block, delta): (std::sync::Arc<nu_protocol::ast::Block>, StateDelta) = {
        let mut ws = StateWorkingSet::new(&sess.engine);
        register_vfs(&mut ws);
        base = ws.next_span_start();
        let block = nu_parser::parse(&mut ws, None, src.as_bytes(), false);
        if let Some(e) = ws.parse_errors.first() {
            return (String::new(), Some(render::render_ws_err(e, &ws, src, base)), false);
        }
        if let Some(e) = ws.compile_errors.first() {
            return (String::new(), Some(render::render_compile_err(e, &ws)), false);
        }
        (block, ws.render())
    };
    if let Err(e) = sess.engine.merge_delta(delta) {
        return (String::new(), Some(e.to_string()), false);
    }
    sess.stack.add_env_var("NINA".to_string(), env::current());
    match nu_engine::eval_block::<WithoutDebug>(
        &sess.engine,
        &mut sess.stack,
        &block,
        PipelineData::empty(),
    ) {
        Ok(outcome) => match outcome.body.into_value(Span::unknown()) {
            Ok(v) => (render::render(&v, &sess.engine, &sess.stack), None, true),
            Err(e) => (String::new(), Some(render::render_err(&e, src, base)), true),
        },
        Err(e) => (String::new(), Some(render::render_err(&e, src, base)), true),
    }
}

/// The session's page, `env.page`, else the card id as a fallback
/// namespace (env-less evals still get a session).
fn page_of(id: &str) -> String {
    match env::current().get_data_by_key("page") {
        Some(Value::String { val, .. }) => val,
        _ => id.to_string(),
    }
}

/// Replay `history` into `sess` where the cache diverges, the shared
/// prefix comes back cached, so this is free after the first pass.
fn replay_history(sess: &mut Session, id: &str, history: &[String]) -> Vec<serde_json::Value> {
    let mut replays = Vec::with_capacity(history.len());
    let outs = sess.cards.entry(id.to_string()).or_default();
    let mut i = 0;
    while i < history.len() {
        match outs.get(i) {
            Some((cached_in, out, err)) if *cached_in == history[i] => {
                replays.push(serde_json::json!({"out": out, "err": err}));
                i += 1;
            }
            _ => break,
        }
    }
    if i < history.len() {
        // Diverged, re-eval the tail; outs stays aligned with
        // the card's text.
        outs.truncate(i);
        let mut fresh: Vec<(String, String, Option<String>)> = Vec::new();
        for h in &history[i..] {
            let (out, err, _) = eval_src(sess, h);
            fresh.push((h.clone(), out.clone(), err.clone()));
            replays.push(serde_json::json!({"out": out, "err": err}));
        }
        let outs = sess.cards.entry(id.to_string()).or_default();
        outs.extend(fresh);
    }
    replays
}

/// `init.nu` in the vfs runs once per session, a page can ship its own
/// shell toolkit (defs/aliases/env). Its error, if any, prefixes the
/// first eval's err so it doesn't fail silently.
fn maybe_init(sess: &mut Session) -> Option<String> {
    if sess.inited {
        return None;
    }
    sess.inited = true;
    let files = nina_cmds::env_files(&env::current());
    let src = files.iter().find(|(n, _)| n == "init.nu")?.1.clone();
    let (_, err, _) = eval_src(sess, &src);
    err
}

/// Stamp the emitting shell on every drained fx, `eval`/`edit`/`pin`
/// carry a target `id`, so the emitter key must not collide with it.
fn stamp_fx(fx: &mut [serde_json::Value], id: &str) {
    for f in fx.iter_mut() {
        if let serde_json::Value::Object(o) = f {
            o.entry("shell".to_string())
                .or_insert_with(|| serde_json::json!(id));
        }
    }
}

/// `(out, err, replays, fx, committed)`, the card UI contract, same
/// shape as `replEval`.
pub(crate) fn eval(id: &str, history: &[String], env_json: &str, input: &str) -> serde_json::Value {
    if let Err(e) = env::set(env_json) {
        return serde_json::json!({"out": "", "err": e, "replays": [], "fx": [], "committed": false});
    }
    SESSIONS.with(|sessions| {
        let page = page_of(id);
        CARD_PAGES.with(|cp| {
            cp.borrow_mut().insert(id.to_string(), page.clone());
        });
        let mut sessions = sessions.borrow_mut();
        let sess = sessions.entry(page).or_insert_with(Session::new);
        let init_err = maybe_init(sess);
        let replays = replay_history(sess, id, history);
        let (out, err, committed) = eval_src(sess, input);
        if committed && !input.is_empty() {
            sess.cards.entry(id.to_string()).or_default().push((
                input.to_string(),
                out.clone(),
                err.clone(),
            ));
        }
        // `$env.config.X = …` assignments take effect, like real nu.
        let _ = sess.stack.update_config(&sess.engine);
        let err = match (init_err, err) {
            (Some(a), Some(b)) => Some(format!("init.nu: {a}\n{b}")),
            (Some(a), None) => Some(format!("init.nu: {a}")),
            (None, e) => e,
        };
        let mut fx = env::drain_fx();
        stamp_fx(&mut fx, id);
        serde_json::json!({
            "out": out,
            "err": err,
            "replays": replays,
            "fx": fx,
            "committed": committed,
        })
    })
}

/// `(out, err, fx)`, a non-committing eval for `watch`: replays
/// history (a restarted worker re-derives the session) but the input
/// itself never lands in the card's text.
pub(crate) fn eval_transient(
    id: &str,
    history: &[String],
    env_json: &str,
    input: &str,
) -> serde_json::Value {
    if let Err(e) = env::set(env_json) {
        return serde_json::json!({"out": "", "err": e, "fx": []});
    }
    SESSIONS.with(|sessions| {
        let page = page_of(id);
        CARD_PAGES.with(|cp| {
            cp.borrow_mut().insert(id.to_string(), page.clone());
        });
        let mut sessions = sessions.borrow_mut();
        let sess = sessions.entry(page).or_insert_with(Session::new);
        let init_err = maybe_init(sess);
        replay_history(sess, id, history);
        let (out, err, _) = eval_src(sess, input);
        let _ = sess.stack.update_config(&sess.engine);
        let err = match (init_err, err) {
            (Some(a), Some(b)) => Some(format!("init.nu: {a}\n{b}")),
            (Some(a), None) => Some(format!("init.nu: {a}")),
            (None, e) => e,
        };
        let mut fx = env::drain_fx();
        stamp_fx(&mut fx, id);
        serde_json::json!({"out": out, "err": err, "fx": fx})
    })
}

/// `{from, options:[{label,detail}]}`, the prompt's completer. `pos`
/// is a CHAR offset (JS caret); `from` likewise. Command position lists
/// decls; argument position knows each verb's domain (vfs paths, pages,
/// card ids).
pub(crate) fn complete(id: &str, env_json: &str, input: &str, pos: usize) -> serde_json::Value {
    if env::set(env_json).is_err() {
        return serde_json::json!({"from": pos, "options": []});
    }
    SESSIONS.with(|sessions| {
        let page = page_of(id);
        let mut sessions = sessions.borrow_mut();
        let sess = sessions.entry(page).or_insert_with(Session::new);
        let pos = pos.min(input.chars().count());
        let bpos = input
            .char_indices()
            .nth(pos)
            .map(|(i, _)| i)
            .unwrap_or(input.len());
        let upto = &input[..bpos];
        let wb = upto.as_bytes();
        let is_word = |b: u8| b.is_ascii_alphanumeric() || b"._-/".contains(&b);
        let mut ws0 = wb.len();
        while ws0 > 0 && is_word(wb[ws0 - 1]) {
            ws0 -= 1;
        }
        let word = &upto[ws0..];
        // Which pipeline segment is the word in? `a | b <word>` → the
        // segment after the last `|`/`;`/newline/`(`/`{`.
        let seg_start = upto[..ws0]
            .rfind(|c| "|;({\n".contains(c))
            .map(|i| i + 1)
            .unwrap_or(0);
        let seg = upto[seg_start..ws0].trim();
        let mut toks = seg.split_whitespace();
        let t1 = toks.next().unwrap_or("");
        let t2 = toks.next().unwrap_or("");
        let env = env::current();
        let files = nina_cmds::env_files(&env);
        let pages = nina_cmds::page_names(&env);
        let mut opts: Vec<serde_json::Value> = Vec::new();
        let mut add = |label: String, detail: &str| {
            if label.starts_with(word) {
                opts.push(serde_json::json!({"label": label, "detail": detail}));
            }
        };
        let ctx = match (t1, t2) {
            ("export" | "overlay", "use") => "use",
            (h, _) => h,
        };
        if ctx.is_empty() {
            for (name, did) in sess.engine.get_decls_sorted(false) {
                let n = String::from_utf8_lossy(&name).into_owned();
                let d = sess.engine.get_decl(did).signature().call_signature();
                add(n, &d);
            }
        } else {
            let all_dirs = {
                let mut dirs = std::collections::BTreeSet::new();
                for n in files
                    .iter()
                    .map(|f| f.0.as_str())
                    .chain(pages.iter().map(String::as_str))
                {
                    let mut p = n;
                    while let Some((d, _)) = p.rsplit_once('/') {
                        dirs.insert(d.to_string());
                        p = d;
                    }
                }
                dirs.into_iter().collect::<Vec<_>>()
            };
            match ctx {
                "use" | "source" | "source-env" | "run" => {
                    for (n, _) in &files {
                        add(n.clone(), "file");
                    }
                    if ctx == "use" {
                        for d in &all_dirs {
                            add(d.clone(), "dir");
                        }
                    }
                }
                "open" | "cp" | "mv" | "rm" | "touch" | "save" | "ls" | "mkdir" => {
                    for (n, _) in &files {
                        add(n.clone(), "file");
                    }
                    if matches!(ctx, "open" | "ls" | "mkdir") {
                        for d in &all_dirs {
                            add(d.clone(), "dir");
                        }
                    }
                    if ctx == "open" {
                        for p in &pages {
                            add(p.clone(), "page");
                        }
                    }
                }
                "cd" => {
                    for d in &all_dirs {
                        add(d.clone(), "dir");
                    }
                }
                "go" => {
                    for p in &pages {
                        add(p.clone(), "page");
                    }
                }
                "eval" => {
                    for c in nina_cmds::env_cards(&env) {
                        let kind = nina_cmds::field_str(&c, "kind");
                        if matches!(kind.as_str(), "code" | "repl") {
                            add(nina_cmds::field_str(&c, "id"), &kind);
                        }
                    }
                }
                "edit" => {
                    for c in nina_cmds::env_cards(&env) {
                        let kind = nina_cmds::field_str(&c, "kind");
                        if !matches!(kind.as_str(), "shell" | "vfs") {
                            add(nina_cmds::field_str(&c, "id"), &kind);
                        }
                    }
                }
                "pin" => {
                    for c in nina_cmds::env_cards(&env) {
                        add(
                            nina_cmds::field_str(&c, "id"),
                            &nina_cmds::field_str(&c, "kind"),
                        );
                    }
                }
                "help" => {
                    for (name, _) in sess.engine.get_decls_sorted(false) {
                        add(String::from_utf8_lossy(&name).into_owned(), "command");
                    }
                }
                _ => {}
            }
        }
        opts.truncate(50);
        serde_json::json!({
            "from": input[..ws0].chars().count(),
            "options": opts,
        })
    })
}

/// Drop the card's history cache, the card was deleted or re-kinded.
/// The page session (engine) lives on for its other cards.
pub(crate) fn drop(id: &str) {
    let page = CARD_PAGES.with(|cp| cp.borrow_mut().remove(id));
    if let Some(page) = page {
        SESSIONS.with(|s| {
            if let Some(sess) = s.borrow_mut().get_mut(&page) {
                sess.cards.remove(id);
            }
        });
    }
}
