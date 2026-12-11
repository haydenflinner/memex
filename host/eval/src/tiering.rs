//! Adaptive native tiering for the frame lanes.
//!
//! Native hosts use the compile-thread mechanism: cranelift work stays off
//! the VM dispatch critical path and artifacts install only at VM safepoints.
//!
//! The tier is measurement infrastructure first: it is off unless
//! `LITERATE_TIERING` is set to a truthy value. wasm32 never sees the
//! cranelift dependency.

/// Turn tiering on for one VM, unconditionally. Tests use this so they do
/// not mutate process-wide environment state.
#[cfg(not(target_arch = "wasm32"))]
pub fn enable(vm: &mut lina::Vm) {
    let mut config = lina::vm::tier::Config::default();
    if let Ok(v) = std::env::var("LITERATE_TIERING_OPT_LEVEL") {
        config.knobs.opt_level = v;
    }
    if let Ok(v) = std::env::var("LITERATE_TIERING_THRESHOLD") {
        config.threshold = v
            .parse()
            .unwrap_or_else(|_| panic!("invalid LITERATE_TIERING_THRESHOLD={v}"));
    }
    fn cap(name: &str, text: String) -> Option<usize> {
        if matches!(text.as_str(), "" | "0" | "off" | "none") {
            None
        } else {
            Some(
                text.parse()
                    .unwrap_or_else(|_| panic!("invalid {name}={text}")),
            )
        }
    }
    if let Ok(v) = std::env::var("LITERATE_TIERING_SHADOW_CAP") {
        config.knobs.shadow_cap = cap("LITERATE_TIERING_SHADOW_CAP", v);
    }
    if let Ok(v) = std::env::var("LITERATE_TIERING_MAX_CHUNK_OPS") {
        config.admission.max_chunk_ops = cap("LITERATE_TIERING_MAX_CHUNK_OPS", v);
    }
    if let Ok(v) = std::env::var("LITERATE_TIERING_MAX_REGISTERS") {
        config.admission.max_registers = cap("LITERATE_TIERING_MAX_REGISTERS", v).map(|n| {
            u16::try_from(n).unwrap_or_else(|_| panic!("LITERATE_TIERING_MAX_REGISTERS={n} does not fit u16"))
        });
    }
    // `sync` is measurement infrastructure: it preserves the pre-async
    // inline compiler so alternating harness rows can attribute the win to
    // overlap rather than to a changed compiler backend.
    if std::env::var("LITERATE_TIERING_COMPILE").is_ok_and(|v| v == "sync") {
        vm.enable_tiering(Box::new(lina_jit::Compiler::new()), config);
    } else {
        vm.enable_tiering_sink(Box::new(lina_jit::CompileThread::new()), config);
    }
}

/// Whether the host asked for adaptive tiering.
#[cfg(not(target_arch = "wasm32"))]
fn asked() -> bool {
    std::env::var("LITERATE_TIERING").is_ok_and(|v| {
        let v = v.to_ascii_lowercase();
        !matches!(v.as_str(), "" | "0" | "false" | "off" | "no")
    })
}

/// Turn tiering on when `LITERATE_TIERING` asks for it. Native-only.
#[cfg(not(target_arch = "wasm32"))]
pub fn maybe_enable(vm: &mut lina::Vm) {
    if asked() {
        enable(vm);
    }
}

/// wasm32 keeps the interpreter lane. The cranelift crate is not in its
/// dependency tree, so this is intentionally empty.
#[cfg(target_arch = "wasm32")]
pub fn maybe_enable(_vm: &mut lina::Vm) {}
