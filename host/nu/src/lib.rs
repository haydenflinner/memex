//! `lit-nu`. An embedded Nushell engine for the `shell` card.
//!
//! Per-card sessions (`EngineState` + `Stack`) replay committed history
//! on worker restart, exactly like the Mimas `repl` card. Nina verbs
//! (`ls`, `open`, `cards`, `hash`, `go`) read a per-eval env snapshot
//! handed in from the page; `go` drains back as a host fx request.

mod cmds;
mod env;
/// `formats/kdl/mod.rs` has `//!` docs and its own `mod` declarations,
/// a real `#[path]` module so `mod jik/nodes/types` resolve against the
/// vendored directory. Aliased to `cmds::formats::kdl`.
#[path = "../../../deps/nushell/crates/nu-command/src/formats/kdl/mod.rs"]
pub(crate) mod formats_kdl;
mod nina_cmds;
mod render;
/// `semver/parse.rs` opens with `//!` inner doc comments, `include!`
/// can't host those, so it rides in as a real `#[path]` module. The
/// vend tree aliases it to `cmds::semver::parse`.
#[path = "../../../deps/nushell/crates/nu-command/src/semver/parse.rs"]
pub(crate) mod semver_parse;
/// `semver/{value,range}.rs` carry `#[typetag::serde]` registrations,
/// `inventory` ctors abort under wasm. These copies strip that one
/// attribute; custom values still work, they just can't serde into nuon.
mod semver_range;
mod semver_value;
mod session;

use wasm_bindgen::prelude::*;

// ---- nu-command root namespace ----
// Vendored files reference these paths (`use crate::Get`, `crate::sort_by`,
// `crate::filters::empty::empty`, …); the flat re-exports mirror
// `nu-command`'s lib.rs so the includes compile unmodified.
pub(crate) use cmds::filters;
pub(crate) use cmds::formats;
pub(crate) use cmds::sort_utils::*;

// `crate::math::utils`, `crate::date::utils`, `crate::semver::…`. The
// vendored files spell their home crate's layout; re-export the subtrees
// under the same root names.
pub(crate) use cmds::date;
pub(crate) use cmds::date::utils::{generate_strftime_list, parse_date_from_string};
pub(crate) use cmds::math;
pub(crate) use cmds::semver;

/// `crate::grapheme_flags`, lives in nu-command's `strings/mod.rs`,
/// copied verbatim (it only touches nu_protocol call flags).
pub(crate) fn grapheme_flags(
    engine_state: &nu_protocol::engine::EngineState,
    stack: &mut nu_protocol::engine::Stack,
    call: &nu_protocol::engine::Call,
) -> Result<bool, nu_protocol::ShellError> {
    use nu_engine::command_prelude::CallExt;
    use nu_protocol::ShellError;
    let g_flag = call.has_flag(engine_state, stack, "grapheme-clusters")?;
    if g_flag && call.has_flag(engine_state, stack, "utf-8-bytes")? {
        Err(ShellError::IncompatibleParametersSingle {
            msg: "Incompatible flags: --grapheme-clusters (-g) and --utf-8-bytes (-b)".to_string(),
            span: call.head,
        })?
    }
    if g_flag && call.has_flag(engine_state, stack, "code-points")? {
        Err(ShellError::IncompatibleParametersSingle {
            msg: "Incompatible flags: --grapheme-clusters (-g) and --code-points (-c)".to_string(),
            span: call.head,
        })?
    }
    if g_flag && call.has_flag(engine_state, stack, "chars")? {
        Err(ShellError::IncompatibleParametersSingle {
            msg: "Incompatible flags: --grapheme-clusters (-g) and --chars (-c)".to_string(),
            span: call.head,
        })?
    }
    Ok(g_flag)
}

pub(crate) fn grapheme_flags_const(
    working_set: &nu_protocol::engine::StateWorkingSet,
    stack: &nu_protocol::engine::Stack,
    call: &nu_protocol::engine::Call,
) -> Result<bool, nu_protocol::ShellError> {
    use nu_engine::command_prelude::CallExt;
    use nu_protocol::ShellError;
    let g_flag = call.has_flag_const(working_set, stack, "grapheme-clusters")?;
    if g_flag && call.has_flag_const(working_set, stack, "utf-8-bytes")? {
        Err(ShellError::IncompatibleParametersSingle {
            msg: "Incompatible flags: --grapheme-clusters (-g) and --utf-8-bytes (-b)".to_string(),
            span: call.head,
        })?
    }
    if g_flag && call.has_flag_const(working_set, stack, "code-points")? {
        Err(ShellError::IncompatibleParametersSingle {
            msg: "Incompatible flags: --grapheme-clusters (-g) and --utf-8-bytes (-b)".to_string(),
            span: call.head,
        })?
    }
    Ok(g_flag)
}

pub(crate) use cmds::debug::metadata::Metadata;
pub(crate) use cmds::debug::metadata_set::MetadataSet;
pub(crate) use cmds::filters::drop::Drop;
pub(crate) use cmds::filters::get::Get;
pub(crate) use cmds::filters::reject::Reject;
pub(crate) use cmds::filters::skip::{Skip, SkipUntil, SkipWhile};
pub(crate) use cmds::filters::take::{TakeUntil, TakeWhile};
pub(crate) use cmds::filters::uniq::{ItemMapperState, ValueCounter};

/// The `sqlite` feature is off. Vendored `QueryPlan` references sit
/// behind `cfg` and never reach a call site, so a stub suffices.
pub(crate) mod database {
    pub(crate) struct QueryPlan;
}

/// `nuEval(id, history, env, input) -> {out, err, replays, fx, committed}`
/// — the same contract as the Mimas `repl` card's `replEval`.
#[wasm_bindgen(js_name = nuEval)]
pub fn nu_eval(id: &str, history_json: &str, env_json: &str, input: &str) -> String {
    let history: Vec<String> = serde_json::from_str(history_json).unwrap_or_default();
    session::eval(id, &history, env_json, input).to_string()
}

/// `nuDrop(id)`. Free the card's engine session.
#[wasm_bindgen(js_name = nuDrop)]
pub fn nu_drop(id: &str) {
    session::drop(id);
}

/// `nuEvalTransient(id, history, env, input) -> {out, err, fx}`. Same
/// session but the input never commits to the card's history (`watch`
/// re-evals come through here).
#[wasm_bindgen(js_name = nuEvalTransient)]
pub fn nu_eval_transient(id: &str, history_json: &str, env_json: &str, input: &str) -> String {
    let history: Vec<String> = serde_json::from_str(history_json).unwrap_or_default();
    session::eval_transient(id, &history, env_json, input).to_string()
}

/// `nuComplete(id, env, input, pos) -> {from, options:[{label,detail}]}`
/// — prompt completions: commands in command position, vfs paths / page
/// names / card ids as each verb's argument.
#[wasm_bindgen(js_name = nuComplete)]
pub fn nu_complete(id: &str, env_json: &str, input: &str, pos: usize) -> String {
    session::complete(id, env_json, input, pos).to_string()
}
