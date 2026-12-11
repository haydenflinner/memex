// r[impl app.agent.ask]
//! `agent` — a Mimas program's door to the operator above it.
//!
//! `agent::ask(prompt, opts?)` is BASIC's `INPUT` generalized for an
//! operator that need not be human: the call parks the whole vm with the
//! question, the body that hosts the frame routes it to a responder, and
//! the answer resumes the computation as the call's own value. The
//! suspend/resume half is the real console machinery (`ws` requests,
//! frame retry, receipt binding); the responder is a host concern, so a
//! canned responder can prove the seam without pretending to be a model.
//!
//! The receipt is a dict, deliberately not a bare string: `answer` is
//! untrusted text, while `responder`, `model`, `ms`, `canned` and error
//! fields travel with it so ordinary Mimas `check`s and explicit
//! contracts can decide whether the answer is within tolerance. Nothing
//! in the vm trusts the text by construction; trust is a program-level
//! contract on the resumed value.

use lina::native;
use lina::vm::{Ctx, RtErr, Val};

/// `agent::ask(prompt, opts?)` — suspend with a question for the
/// operator and resume with the responder's receipt dict.
///
/// `opts` is an open dict passed through to the host (`responder`,
/// `system`, `max_tokens`, `timeout_ms`, `batch`, …); unknown keys are
/// preserved rather than silently dropped, because routing policy belongs
/// to the body and evolves faster than the language surface. Omitting
/// `responder` asks the host's default chain. `responder: "canned"` is a
/// labelled deterministic seam for tests, not a model.
// r[impl app.agent.ask]
#[native]
#[effects(yield)]
fn ask<'gc>(ctx: Ctx<'gc>, prompt: String, opts: Option<Val<'gc>>) -> Result<Val<'gc>, RtErr> {
    let mut args = serde_json::json!({"prompt": prompt});
    if let Some(opts) = opts {
        let extra = crate::inspect_json(&ctx.inspect(opts));
        if let (serde_json::Value::Object(base), serde_json::Value::Object(more)) =
            (&mut args, &extra)
        {
            for (k, v) in more {
                base.insert(k.clone(), v.clone());
            }
        } else {
            return Err(RtErr::InvalidArgument(
                "agent::ask opts must be a dict".into(),
            ));
        }
    }
    crate::ws::ws_request(ctx, "ask", serde_json::json!({"op": "ask", "args": args}))
}

/// `Vm::compile` install closure contribution: the `agent` module's
/// operator-facing verbs.
// r[impl app.agent.ask]
pub fn install<'gc>(api: &mut lina::vm::api::Api<'_, 'gc>) {
    let mut m = api.module("agent");
    m.add(ask);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ws::{fulfill, take_request};

    fn compile(src: &str) -> lina::Vm {
        lina::vm::Vm::compile(src, |api| {
            lina::library::std(api);
            install(api);
        })
        .unwrap()
    }

    // r[verify app.agent.ask]
    /// The proof in miniature: a computation parks mid-expression, a
    /// receipt lands, and the retried call resumes with both the answer
    /// and the caller's locals/control position intact.
    #[test]
    fn ask_resumes_with_answer_and_locals() {
        let mut vm = compile(
            "let before = \"kept\";\nlet r = agent::ask(\"say exactly: resumed-42\", {responder: \"canned\", batch: \"test\"});\nprint(r[\"answer\"]! + \"/\" + before);",
        );
        assert_eq!(vm.run_frame().unwrap(), false);
        let req = take_request(&vm).expect("the question is parked");
        assert_eq!(req["op"], "ask");
        assert_eq!(req["args"]["prompt"], "say exactly: resumed-42");
        assert_eq!(req["args"]["responder"], "canned");
        assert_eq!(req["args"]["batch"], "test");
        fulfill(
            &vm,
            serde_json::json!({
                "ok": true,
                "answer": "resumed-42",
                "responder": "canned",
                "canned": true
            }),
        );
        assert!(vm.run_frame().unwrap());
        let lines = vm.fixture::<lina::vm::fixtures::Prints>().take();
        assert!(
            lines.iter().any(|(_, _, l)| l.contains("resumed-42/kept")),
            "{lines:?}"
        );
    }

    // r[verify app.agent.ask]
    /// A non-dict options argument faults before anything is parked: the
    /// language surface is open, but still shaped.
    #[test]
    fn ask_rejects_non_dict_options() {
        let mut vm = compile("agent::ask(\"hi\", 42);");
        let err = vm.run_frame().unwrap_err().to_string();
        assert!(err.contains("opts must be a dict"), "{err}");
    }
}
