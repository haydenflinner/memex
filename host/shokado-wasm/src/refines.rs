// r[impl lina.refines.differential]
//! Differential reference-comparison helper for `@refines` checks against the
//! Shokado checked CPU VM (`skd_vm`).
//!
//! Compares lowered Shokado VM execution outputs against either a caller-supplied
//! reference evaluator closure or a second Lina reference function compiled
//! through `eval_lina_shokado_vm`, with deterministic minimal divergence
//! reporting and zero new crate dependencies.

use serde::Serialize;

use crate::lina_lower::eval_lina_shokado_vm;

/// Outcome of comparing one `(fast_fn, ref_fn)` pair on a single input tuple
/// through the Shokado CPU VM.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShokadoRefinesTrial {
    pub ok: bool,
    pub fast_fn: String,
    pub ref_fn: String,
    pub args_json: String,
    pub skd_value: Option<serde_json::Value>,
    pub ref_value: Option<serde_json::Value>,
    pub skd_steps: u64,
    pub ref_steps: u64,
    pub error: Option<String>,
}

/// Summary of running differential `@refines` checks over an ordered input corpus.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShokadoRefinesReport {
    pub ok: bool,
    pub fast_fn: String,
    pub ref_fn: String,
    pub trials: usize,
    pub divergence: Option<ShokadoRefinesTrial>,
}

/// Compare two JSON values with NaN-safe / signed-zero-safe numeric equivalence.
pub fn json_values_equiv(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    match (a, b) {
        (serde_json::Value::Null, serde_json::Value::Null) => true,
        (serde_json::Value::Bool(x), serde_json::Value::Bool(y)) => x == y,
        (serde_json::Value::Number(x), serde_json::Value::Number(y)) => {
            match (x.as_f64(), y.as_f64()) {
                (Some(fx), Some(fy)) => (fx == 0.0 && fy == 0.0) || fx == fy,
                _ => x == y,
            }
        }
        (serde_json::Value::String(x), serde_json::Value::String(y)) => x == y,
        (serde_json::Value::Array(xs), serde_json::Value::Array(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| json_values_equiv(x, y))
        }
        (serde_json::Value::Object(xm), serde_json::Value::Object(ym)) => {
            xm.len() == ym.len()
                && xm
                    .iter()
                    .all(|(k, v)| ym.get(k).is_some_and(|rv| json_values_equiv(v, rv)))
        }
        _ => false,
    }
}

/// Differentially compare `fast_fn` (executed in Shokado's checked CPU VM)
/// against a host-supplied reference evaluator across `inputs_json`.
pub fn diff_skd_vm_against_reference<F>(
    source: &str,
    fast_fn: &str,
    ref_fn: &str,
    inputs_json: &[&str],
    mut ref_eval: F,
) -> ShokadoRefinesReport
where
    F: FnMut(&str) -> Result<serde_json::Value, String>,
{
    for (idx, &args_json) in inputs_json.iter().enumerate() {
        let skd = eval_lina_shokado_vm(source, fast_fn, args_json);
        let ref_out = ref_eval(args_json);
        if !skd.ok {
            let msg = skd
                .diagnostics
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join("; ");
            return ShokadoRefinesReport {
                ok: false,
                fast_fn: fast_fn.to_string(),
                ref_fn: ref_fn.to_string(),
                trials: idx + 1,
                divergence: Some(ShokadoRefinesTrial {
                    ok: false,
                    fast_fn: fast_fn.to_string(),
                    ref_fn: ref_fn.to_string(),
                    args_json: args_json.to_string(),
                    skd_value: skd.value,
                    ref_value: ref_out.ok(),
                    skd_steps: skd.steps_used,
                    ref_steps: 0,
                    error: Some(format!("shokado vm error: {msg}")),
                }),
            };
        }
        match (skd.value.as_ref(), ref_out) {
            (Some(sv), Ok(rv)) if json_values_equiv(sv, &rv) => {}
            (sv, Ok(rv)) => {
                return ShokadoRefinesReport {
                    ok: false,
                    fast_fn: fast_fn.to_string(),
                    ref_fn: ref_fn.to_string(),
                    trials: idx + 1,
                    divergence: Some(ShokadoRefinesTrial {
                        ok: false,
                        fast_fn: fast_fn.to_string(),
                        ref_fn: ref_fn.to_string(),
                        args_json: args_json.to_string(),
                        skd_value: sv.cloned(),
                        ref_value: Some(rv),
                        skd_steps: skd.steps_used,
                        ref_steps: 0,
                        error: None,
                    }),
                };
            }
            (sv, Err(err)) => {
                return ShokadoRefinesReport {
                    ok: false,
                    fast_fn: fast_fn.to_string(),
                    ref_fn: ref_fn.to_string(),
                    trials: idx + 1,
                    divergence: Some(ShokadoRefinesTrial {
                        ok: false,
                        fast_fn: fast_fn.to_string(),
                        ref_fn: ref_fn.to_string(),
                        args_json: args_json.to_string(),
                        skd_value: sv.cloned(),
                        ref_value: None,
                        skd_steps: skd.steps_used,
                        ref_steps: 0,
                        error: Some(format!("reference evaluator error: {err}")),
                    }),
                };
            }
        }
    }

    ShokadoRefinesReport {
        ok: true,
        fast_fn: fast_fn.to_string(),
        ref_fn: ref_fn.to_string(),
        trials: inputs_json.len(),
        divergence: None,
    }
}

/// Compare two functions inside the same lowered source module through
/// Shokado's checked CPU VM (`skd_vm`).
pub fn diff_lina_shokado_refines(
    source: &str,
    fast_fn: &str,
    ref_fn: &str,
    inputs_json: &[&str],
) -> ShokadoRefinesReport {
    for (idx, &args_json) in inputs_json.iter().enumerate() {
        let skd = eval_lina_shokado_vm(source, fast_fn, args_json);
        let reference = eval_lina_shokado_vm(source, ref_fn, args_json);
        let matched = skd.ok
            && reference.ok
            && matches!(
                (skd.value.as_ref(), reference.value.as_ref()),
                (Some(a), Some(b)) if json_values_equiv(a, b)
            );
        if !matched {
            let error = if !skd.ok || !reference.ok {
                let mut msgs = Vec::new();
                for d in &skd.diagnostics {
                    msgs.push(format!("{fast_fn}: {}", d.message));
                }
                for d in &reference.diagnostics {
                    msgs.push(format!("{ref_fn}: {}", d.message));
                }
                Some(msgs.join("; "))
            } else {
                None
            };
            return ShokadoRefinesReport {
                ok: false,
                fast_fn: fast_fn.to_string(),
                ref_fn: ref_fn.to_string(),
                trials: idx + 1,
                divergence: Some(ShokadoRefinesTrial {
                    ok: false,
                    fast_fn: fast_fn.to_string(),
                    ref_fn: ref_fn.to_string(),
                    args_json: args_json.to_string(),
                    skd_value: skd.value,
                    ref_value: reference.value,
                    skd_steps: skd.steps_used,
                    ref_steps: reference.steps_used,
                    error,
                }),
            };
        }
    }

    ShokadoRefinesReport {
        ok: true,
        fast_fn: fast_fn.to_string(),
        ref_fn: ref_fn.to_string(),
        trials: inputs_json.len(),
        divergence: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify lina.refines.differential]
    #[test]
    fn json_equiv_handles_signed_zero_and_nested_arrays() {
        let a = serde_json::json!([0.0, 1, { "k": "v" }]);
        let b = serde_json::json!([-0.0, 1.0, { "k": "v" }]);
        assert!(json_values_equiv(&a, &b));
        let c = serde_json::json!([1, 2]);
        assert!(!json_values_equiv(&a, &c));
    }

    // r[verify lina.refines.differential]
    #[test]
    fn reference_divergence_reports_first_failing_input() {
        let src = "fn double_fast(x: int) -> int { x + x }";
        let inputs = ["[0]", "[2]", "[5]"];
        let report =
            diff_skd_vm_against_reference(src, "double_fast", "double_ref", &inputs, |s| {
                let v: serde_json::Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
                let n = v[0].as_i64().ok_or_else(|| "expected int".to_string())?;
                Ok(serde_json::json!(if n == 5 { n * 2 + 1 } else { n * 2 }))
            });
        assert!(!report.ok);
        let div = report.divergence.expect("expected divergence");
        assert_eq!(div.args_json, "[5]");
        assert_eq!(div.ref_value, Some(serde_json::json!(11)));
    }
}
