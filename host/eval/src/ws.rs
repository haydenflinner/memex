//! `ws` — the console's door to the body it runs on. `ws::call(op, args)`
//! asks the host to run one agent op (`write`, `insert`, `goto`, …) and
//! pauses the program until the body's own dispatcher answers, so
//! `let p = ws::call("publish", {name: "mine"})` binds a real receipt.
//!
//! The model is `yield_frame` with a return value. A first call records
//! the request on the [`WsIo`] fixture, sets `paused` and asks the
//! dispatch loop to re-run the call op on resume (`State::retry_call`).
//! The host — the thin `ops.rs` dispatcher or the browser `agentops.ts`
//! — notices the pending request between frames, runs it under *its own*
//! session's capabilities, writes the receipt back with [`fulfill`], and
//! re-enters `run_frame`. The retried call finds the receipt and returns
//! it as a Mimas value, so the answer lands in `dst` like any call.
//!
//! Because the request is fulfilled by the body that runs the script, a
//! console command always carries the *typer's* capabilities — a reader
//! running an author's script card asks the reader's session to write,
//! which the author's roster refuses on its own. The rule needs no check
//! inside the native; it falls out of who dispatches.
//!
//! At most one request is in flight: a call that records a request pauses
//! until the receipt lands, so `pending` is always empty by the time the
//! next `ws::call` executes. Under a plain `vm::run()` (no frame host) a
//! call retries [`WS_EMPTY_RETRIES`] times and then faults instead of
//! spinning forever.

use std::cell::{Cell, RefCell};

use lina::native;
use lina::vm::{Ctx, RtErr, Val};

/// Host↔program ws channel. The request rides out as JSON so both bodies
/// can hand it to their existing op dispatch verbatim; the receipt rides
/// back as JSON and the native converts it to `Val` on resume.
#[derive(Default)]
pub struct WsIo {
    /// The op the last call asked for, `{op, args}` as `agentOp` would
    /// take them. `None` while a receipt is waiting or nothing asked.
    request: RefCell<Option<serde_json::Value>>,
    /// The body's answer to `request`, parked until the retried call
    /// picks it up.
    receipt: RefCell<Option<serde_json::Value>>,
    /// Calls that saw neither a receipt nor a fulfilled request. A
    /// pause-host that never fulfills (plain `vm::run()`) ends the
    /// program after this many spins rather than hanging it.
    empty: Cell<u32>,
}

/// How many resumes a call survives without a receipt before it faults.
const WS_EMPTY_RETRIES: u32 = 3;

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc WsIo {
    ctx.fixture::<WsIo>()
}

/// The pause half every ws verb shares: a parked receipt answers at
/// once, otherwise the request is recorded and the call retries on the
/// next frame. `op` names the verb for the fault text.
// r[impl app.console.ws]
pub(crate) fn ws_request<'gc>(
    ctx: Ctx<'gc>,
    op: &str,
    request: serde_json::Value,
) -> Result<Val<'gc>, RtErr> {
    if let Some(receipt) = io(ctx).receipt.borrow_mut().take() {
        io(ctx).empty.set(0);
        return Ok(json_to_val(ctx, &receipt));
    }
    if io(ctx).empty.get() >= WS_EMPTY_RETRIES {
        return Err(RtErr::Custom(format!(
            "ws::{op}: no host answered in {} — ws ops need a frame host (console, thin eval, page live), not a bare eval",
            crate::runtime::of(ctx).name()
        )));
    }
    io(ctx).empty.set(io(ctx).empty.get() + 1);
    *io(ctx).request.borrow_mut() = Some(request);
    ctx.state().paused.set(true);
    ctx.state().retry_call.set(true);
    // The first call's value is overwritten by the retried call's receipt.
    Ok(Val::Null)
}

/// `ws::call(op, args)` — run the agent op `op` with `args` on this body
/// and return its receipt. Pauses the frame until the host answers;
/// faults when no host ever will.
#[native]
#[effects(yield)]
fn call<'gc>(ctx: Ctx<'gc>, op: String, args: Val<'gc>) -> Result<Val<'gc>, RtErr> {
    let args_json = crate::inspect_json(&ctx.inspect(args));
    ws_request(
        ctx,
        &op,
        serde_json::json!({
            "op": op,
            "args": args_json,
        }),
    )
}

/// `ws::open(page)` / `ws::goto(page)` — open `page` (`@owner/name`,
/// a leaf name, or a roster id) and bind the goto receipt.
#[native]
#[effects(yield)]
fn open<'gc>(ctx: Ctx<'gc>, page: String) -> Result<Val<'gc>, RtErr> {
    ws_request(
        ctx,
        "open",
        serde_json::json!({"op": "goto", "args": {"page": page}}),
    )
}

/// `ws::read(page?)` — the page's cards: `page` given reads that page
/// without moving `current`, none reads the open one.
#[native]
#[effects(yield)]
fn read<'gc>(ctx: Ctx<'gc>, page: Option<String>) -> Result<Val<'gc>, RtErr> {
    let (op, args) = match page {
        Some(page) => ("readpage", serde_json::json!({"page": page})),
        None => ("read", serde_json::json!({})),
    };
    ws_request(ctx, "read", serde_json::json!({"op": op, "args": args}))
}

/// `ws::write(page, card, text)` — replace card `card`'s text on
/// `page`, under the typer's role. Binds the card's receipt.
#[native]
#[effects(yield)]
fn write<'gc>(ctx: Ctx<'gc>, page: String, card: String, text: String) -> Result<Val<'gc>, RtErr> {
    ws_request(
        ctx,
        "write",
        serde_json::json!({"op": "write", "args": {"page": page, "card": card, "text": text}}),
    )
}

/// `ws::insert(page, kind, text)` — a new `kind` card on `page` with
/// `text`; the receipt names the card that landed.
#[native]
#[effects(yield)]
fn insert<'gc>(ctx: Ctx<'gc>, page: String, kind: String, text: String) -> Result<Val<'gc>, RtErr> {
    ws_request(
        ctx,
        "insert",
        serde_json::json!({"op": "insert", "args": {"page": page, "kind": kind, "text": text}}),
    )
}

/// `ws::publish(name)` — publish the open page under `name`;
/// `ws::publish(name, page)` names the page without opening it.
#[native]
#[effects(yield)]
fn publish<'gc>(
    ctx: Ctx<'gc>,
    name: String,
    page: Option<String>,
) -> Result<Val<'gc>, RtErr> {
    let mut args = serde_json::json!({"name": name});
    if let Some(page) = page {
        args["page"] = serde_json::Value::String(page);
    }
    ws_request(ctx, "publish", serde_json::json!({"op": "publish", "args": args}))
}

/// `ws::goto(page)` — same op as `open`: open `page` and move
/// `current` to it.
#[native]
#[effects(yield)]
fn goto<'gc>(ctx: Ctx<'gc>, page: String) -> Result<Val<'gc>, RtErr> {
    ws_request(
        ctx,
        "goto",
        serde_json::json!({"op": "goto", "args": {"page": page}}),
    )
}

/// `ws::typeset(markup, w?)` — bake Typst markup to svg + measure,
/// `w` the width in px (the app's 420 default when omitted).
#[native]
#[effects(yield)]
fn typeset<'gc>(
    ctx: Ctx<'gc>,
    markup: String,
    w: Option<f64>,
) -> Result<Val<'gc>, RtErr> {
    let mut args = serde_json::json!({"markup": markup});
    if let Some(w) = w {
        args["w"] = serde_json::json!(w);
    }
    ws_request(ctx, "typeset", serde_json::json!({"op": "typeset", "args": args}))
}

/// serde_json → `Val`: objects become dicts, arrays lists, numbers int
/// when integral. The mirror of `inspect_json` on the way out.
fn json_to_val<'gc>(ctx: Ctx<'gc>, v: &serde_json::Value) -> Val<'gc> {
    match v {
        serde_json::Value::Null => Val::Null,
        serde_json::Value::Bool(b) => Val::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Val::Int(i)
            } else {
                Val::Float(n.as_f64().unwrap_or(f64::NAN))
            }
        }
        serde_json::Value::String(s) => Val::Str(ctx.intern(s)),
        serde_json::Value::Array(xs) => {
            let items: Vec<Val<'gc>> = xs.iter().map(|x| json_to_val(ctx, x)).collect();
            ctx.array_val(items)
        }
        serde_json::Value::Object(m) => {
            let mut out = lina::vm::DictMap::new();
            for (k, x) in m {
                out.insert(ctx.intern(k), json_to_val(ctx, x));
            }
            Val::Dict(ctx.new_dict(out))
        }
    }
}

/// The request a paused program is waiting on, for the host's dispatch.
/// `None` when nothing is in flight — a pause for another reason
/// (`yield_frame`) does not count.
pub fn take_request(vm: &lina::Vm) -> Option<serde_json::Value> {
    vm.fixture::<WsIo>().request.borrow_mut().take()
}

/// Hand the body's answer back to the paused call. Call between
/// `run_frame` returns `Ok(false)` and the next `run_frame`.
pub fn fulfill(vm: &lina::Vm, receipt: serde_json::Value) {
    *vm.fixture::<WsIo>().receipt.borrow_mut() = Some(receipt);
}

/// `Vm::compile` install closure contribution. Registers the `ws`
/// module's natives — `call` plus the console verbs, each a thin
/// wrapper over the same park-and-receipt machinery. Compose with
/// [`lina::library::std`].
// r[impl app.console.ws]
pub fn install<'gc>(api: &mut lina::vm::api::Api<'_, 'gc>) {
    let mut m = api.module("ws");
    m.add(call);
    m.add(open);
    m.add(read);
    m.add(write);
    m.add(insert);
    m.add(publish);
    m.add(goto);
    m.add(typeset);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile(src: &str) -> lina::Vm {
        lina::vm::Vm::compile(src, |api| {
            lina::library::std(api);
            install(api);
        })
        .unwrap()
    }

    // r[verify app.console.ws]
    /// A ws call pauses on a recorded request, the host's receipt lands
    /// in the call's `dst` on resume — `let p = ws::call(...)` binds it.
    #[test]
    fn call_binds_the_receipt() {
        let mut vm = compile("let p = ws::call(\"write\", {page: \"@x/y\", card: \"#0\", text: \"hi\"});\nprint(p[\"id\"]);");
        assert_eq!(vm.run_frame().unwrap(), false);
        let req = take_request(&vm).expect("a request is parked");
        assert_eq!(req["op"], "write");
        assert_eq!(req["args"]["page"], "@x/y");
        fulfill(
            &vm,
            serde_json::json!({"ok": true, "id": "abc123", "page": "y"}),
        );
        assert!(vm.run_frame().unwrap());
        let lines = vm.fixture::<lina::vm::fixtures::Prints>().take();
        assert!(
            lines.iter().any(|(_, _, l)| l.contains("abc123")),
            "{lines:?}"
        );
    }

    // r[verify app.console.ws]
    /// Two ws calls in one program: each waits for its own receipt, the
    /// in-flight slot never holds two requests.
    #[test]
    fn calls_run_one_at_a_time() {
        let mut vm = compile("let a = ws::call(\"goto\", {page: \"@x/y\"});\nlet b = ws::call(\"status\", {});\nprint(b[\"person\"]);");
        assert_eq!(vm.run_frame().unwrap(), false);
        let r1 = take_request(&vm).unwrap();
        assert_eq!(r1["op"], "goto");
        fulfill(&vm, serde_json::json!({"ok": true, "page": "y"}));
        assert_eq!(vm.run_frame().unwrap(), false);
        let r2 = take_request(&vm).unwrap();
        assert_eq!(r2["op"], "status");
        fulfill(&vm, serde_json::json!({"person": "moose"}));
        assert!(vm.run_frame().unwrap());
        let lines = vm.fixture::<lina::vm::fixtures::Prints>().take();
        assert!(
            lines.iter().any(|(_, _, l)| l.contains("moose")),
            "{lines:?}"
        );
    }

    // r[verify app.console.ws]
    /// A pause host that never fulfills ends the program with a named
    /// error instead of spinning on retries.
    #[test]
    fn unanswered_calls_fault() {
        let mut vm = compile("ws::call(\"status\", {});");
        let mut err = None;
        for _ in 0..WS_EMPTY_RETRIES + 2 {
            match vm.run_frame() {
                Ok(false) => {
                    let _ = take_request(&vm);
                }
                Ok(true) => panic!("program ended without an answer"),
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        let e = err.expect("an unhosted ws call faults");
        assert!(e.to_string().contains("no host answered"), "{e}");
    }
}
