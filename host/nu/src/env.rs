//! The host snapshot each `nu_eval` call carries — `{page, cards, pages}` —
//! materialized as a nu `Value` so commands (and `$env.NINA`) read it
//! structurally instead of re-parsing JSON.

use std::cell::RefCell;

use nu_protocol::{Record, Span, Value};

thread_local! {
    /// Set for the duration of one `nu_eval`; commands snapshot-read it.
    static CURRENT: RefCell<Option<Value>> = const { RefCell::new(None) };
    /// Side-effect requests queued by commands during the eval, drained
    /// into the result's `fx` list for the host to honor (or ignore).
    static FX: RefCell<Vec<serde_json::Value>> = const { RefCell::new(Vec::new()) };
}

/// Install the env for this eval; returns the parsed `Value` for `$env.NINA`.
pub(crate) fn set(env_json: &str) -> Result<Value, String> {
    let raw: serde_json::Value =
        serde_json::from_str(env_json).map_err(|e| format!("bad env json: {e}"))?;
    let v = json_to_value(&raw, Span::unknown());
    CURRENT.with(|c| *c.borrow_mut() = Some(v.clone()));
    Ok(v)
}

/// The current eval's env record. `Nothing` outside of eval.
pub(crate) fn current() -> Value {
    CURRENT
        .with(|c| c.borrow().clone())
        .unwrap_or_else(|| Value::nothing(Span::unknown()))
}

/// Queue a side-effect request (`go`, future `edit`, …) for the host.
pub(crate) fn push_fx(fx: serde_json::Value) {
    FX.with(|f| f.borrow_mut().push(fx));
}

/// Take the eval's queued fx. Always called at result assembly.
pub(crate) fn drain_fx() -> Vec<serde_json::Value> {
    FX.with(|f| std::mem::take(&mut *f.borrow_mut()))
}

pub(crate) fn json_to_value(v: &serde_json::Value, span: Span) -> Value {
    use serde_json::Value as J;
    match v {
        J::Null => Value::nothing(span),
        J::Bool(b) => Value::bool(*b, span),
        J::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::int(i, span)
            } else {
                Value::float(n.as_f64().unwrap_or(f64::NAN), span)
            }
        }
        J::String(s) => Value::string(s, span),
        J::Array(xs) => Value::list(xs.iter().map(|x| json_to_value(x, span)).collect(), span),
        J::Object(m) => {
            let mut rec = Record::new();
            for (k, x) in m {
                rec.push(k, json_to_value(x, span));
            }
            Value::record(rec, span)
        }
    }
}
