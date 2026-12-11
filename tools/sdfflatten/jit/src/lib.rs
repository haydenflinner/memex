//! Runtime compile of flattened SDF shapes.
//!
//! The flattening itself is Nina (`tools/sdfflatten/flatten.mim`): `flat`
//! is the kit's `sdf` tree walk staged, so calling it on a shape prints
//! one straight-line Nina function with the match, the field reads and
//! the recursion already done. This crate is the other half, the part a
//! page needs at run time:
//!
//! 1. [`Kit`]: compile the kit once and call its flattener (or its tree
//!    walk, the oracle) through the Mimas interpreter, as a page does.
//! 2. [`compile`] + [`codegen`]: compile the printed source with Mimas
//!    against [`library::scalar`] and emit wasm with `mimas-wasmgen`, the
//!    float natives inlined.
//!
//! The same code builds natively (CLI timings, the differential test) and
//! for `wasm32` behind `wasm-bindgen` (browser timings): see `web/`.

#[cfg(feature = "emit")]
use std::collections::HashMap;

use lina::Vm;
#[cfg(feature = "emit")]
use lina_wasmgen::{MathNatives, Opts, math_op, wfull::emit_waffle_ir};

/// A compiled Nina program run to its end, ready for calls.
pub struct Kit {
    vm: Vm,
}

impl Kit {
    /// Compiles `src` against std and runs its top level.
    pub fn load(src: &str) -> Result<Kit, String> {
        let mut vm = Vm::compile(src, library::std).map_err(|e| format!("{e:?}"))?;
        vm.run().map_err(|e| format!("{e:?}"))?;
        Ok(Kit { vm })
    }
    /// Calls `name(args)` and reads back an `R`.
    pub fn call<R>(&mut self, name: &str, args: impl lina::vm::conversion::Args) -> Result<R, String>
    where
        R: for<'gc> lina::vm::conversion::LinaType<'gc>,
    {
        self.vm.call::<R>(name, args).map_err(|e| format!("{e:?}"))
    }
}

#[cfg(feature = "emit")]
/// The natives of one library: names by id, and which ones emit as
/// inline wasm float ops. Built once per host. Native ids depend on the
/// library, so a program must be emitted with the table of the library
/// it was compiled against.
pub struct Natives {
    pub names: HashMap<u32, String>,
    pub math: MathNatives,
}

#[cfg(feature = "emit")]
impl Natives {
    /// The table for [`library::scalar`], which [`compile`] uses.
    pub fn new() -> Natives {
        Natives::of(library::scalar)
    }
    /// The table for full std, which [`compile_std`] uses.
    pub fn std() -> Natives {
        Natives::of(library::std)
    }
    fn of<F>(install: F) -> Natives
    where
        F: for<'gc> FnOnce(&mut lina::Api<'_, 'gc>),
    {
        let lib = Vm::new().install_library(install);
        let mut names = HashMap::new();
        let mut math = MathNatives::new();
        for (id, e) in lib.natives() {
            let name = match e {
                api::ApiEntry::Function(f) => format!("{}::{}", f.module.join("::"), f.name),
                api::ApiEntry::Method(m) => format!("{}::{}", m.recv_ty, m.name),
                _ => format!("native {id:?}"),
            };
            let k = id.index() as u32;
            if let Some(op) = math_op(&name) {
                math.insert(k, op);
            }
            names.insert(k, name);
        }
        Natives { names, math }
    }
}

#[cfg(feature = "emit")]
impl Default for Natives {
    fn default() -> Self {
        Self::new()
    }
}

/// A program compiled to Mimas IR, not yet emitted.
pub struct Compiled {
    program: compile::Program,
    ir: compile::Ir,
}

/// Parse, solve and lower `src` against [`library::scalar`].
pub fn compile(src: &str) -> Result<Compiled, String> {
    let (program, ir, _sources) = Vm::compile_parts_ir(&[("flat", src)], library::scalar)
        .map_err(|e| format!("{e:?}"))?;
    Ok(Compiled { program, ir })
}

/// [`compile`] against full std: what a runtime compile costs when it
/// carries std's ~75 KB of Mimas source along.
pub fn compile_std(src: &str) -> Result<Compiled, String> {
    let (program, ir, _sources) =
        Vm::compile_parts_ir(&[("flat", src)], library::std).map_err(|e| format!("{e:?}"))?;
    Ok(Compiled { program, ir })
}

#[cfg(feature = "emit")]
/// One emitted module and what a JS host needs to bind it.
pub struct Emitted {
    pub bytes: Vec<u8>,
    /// fn name (`grid_sum`, `<top>`) -> export name (`b3`)
    pub exports: Vec<(String, String)>,
    pub skipped: Vec<String>,
}

#[cfg(feature = "emit")]
impl Emitted {
    /// The manifest `tools/wasmsdf/bench.mjs` reads: exports by fn name,
    /// skipped bodies, and native names by id (for the `env` imports).
    pub fn manifest(&self, natives: &Natives) -> String {
        let q = |s: &str| s.replace('\\', "\\\\").replace('"', "'");
        let exports: Vec<String> = self
            .exports
            .iter()
            .map(|(f, e)| format!("\"{}\":\"{}\"", q(f), q(e)))
            .collect();
        let skipped: Vec<String> = self.skipped.iter().map(|s| format!("\"{}\"", q(s))).collect();
        let nat: Vec<String> = natives
            .names
            .iter()
            .map(|(k, v)| format!("\"{k}\":\"{}\"", q(v)))
            .collect();
        format!(
            "{{\"exports\":{{{}}},\"skipped\":[{}],\"natives\":{{{}}}}}",
            exports.join(","),
            skipped.join(","),
            nat.join(",")
        )
    }
    /// The export name of fn `name`.
    pub fn export(&self, name: &str) -> Option<&str> {
        self.exports.iter().find(|(f, _)| f == name).map(|(_, e)| e.as_str())
    }
}

#[cfg(feature = "emit")]
/// Emit `c` as a wasm module, the natives in `n.math` inline.
pub fn codegen(c: &Compiled, n: &Natives) -> Result<Emitted, String> {
    let w = emit_waffle_ir(&c.ir, &c.program.strs, &Opts::default(), None, Some(&n.math), 0, 0)?;
    let mut fnames = HashMap::new();
    fn walk(m: &lina::vm::Module, prefix: &str, names: &mut HashMap<usize, String>) {
        for (n, f) in &m.functions {
            names.insert(f.body.index(), format!("{prefix}{n}"));
        }
        for (n, sub) in &m.modules {
            walk(sub, &format!("{prefix}{n}::"), names);
        }
    }
    walk(&c.program.root, "", &mut fnames);
    fnames.insert(c.program.entry.index(), "<top>".into());
    let exports = w
        .bodies
        .iter()
        .map(|b| (fnames.get(&b.body).cloned().unwrap_or_default(), b.name.clone()))
        .collect();
    let skipped = w
        .skipped
        .iter()
        .map(|s| format!("b{}: {}", s.body, s.reason))
        .collect();
    Ok(Emitted { bytes: w.bytes, exports, skipped })
}

#[cfg(target_arch = "wasm32")]
mod web {
    //! The browser surface. Each step is its own call so the page can time
    //! it with `performance.now()` (`Instant::now` panics on wasm32).
    use std::cell::RefCell;

    use wasm_bindgen::prelude::*;

    use super::*;

    thread_local! {
        static KIT: RefCell<Option<Kit>> = const { RefCell::new(None) };
        static COMPILED: RefCell<Option<Compiled>> = const { RefCell::new(None) };
    }
    #[cfg(feature = "emit")]
    thread_local! {
        // (scalar, std), and whether the last compile used std
        static NATIVES: RefCell<Option<(Natives, Natives)>> = const { RefCell::new(None) };
        static USE_STD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static EMITTED: RefCell<Option<Emitted>> = const { RefCell::new(None) };
    }

    fn err(e: String) -> JsError {
        JsError::new(&e)
    }
    fn with_kit<T>(f: impl FnOnce(&mut Kit) -> Result<T, String>) -> Result<T, JsError> {
        KIT.with_borrow_mut(|k| f(k.as_mut().ok_or("no kit: call kitLoad first")?)).map_err(err)
    }

    /// Compile and run the kit (`flatten.mim`). A page has done this already.
    #[wasm_bindgen(js_name = kitLoad)]
    pub fn kit_load(src: &str) -> Result<(), JsError> {
        let k = Kit::load(src).map_err(err)?;
        KIT.with_borrow_mut(|s| *s = Some(k));
        Ok(())
    }
    #[wasm_bindgen(js_name = kitStr)]
    pub fn kit_str(name: &str) -> Result<String, JsError> {
        with_kit(|k| k.call::<String>(name, ()))
    }
    #[wasm_bindgen(js_name = kitStrF)]
    pub fn kit_str_f(name: &str, a: f64) -> Result<String, JsError> {
        with_kit(|k| k.call::<String>(name, (a,)))
    }
    #[wasm_bindgen(js_name = kitStrI)]
    pub fn kit_str_i(name: &str, a: i32) -> Result<String, JsError> {
        with_kit(|k| k.call::<String>(name, (a as i64,)))
    }
    #[wasm_bindgen(js_name = kitIntI)]
    pub fn kit_int_i(name: &str, a: i32) -> Result<f64, JsError> {
        with_kit(|k| k.call::<i64>(name, (a as i64,))).map(|v| v as f64)
    }
    #[wasm_bindgen(js_name = kitFloatI)]
    pub fn kit_float_i(name: &str, a: i32) -> Result<f64, JsError> {
        with_kit(|k| k.call::<f64>(name, (a as i64,)))
    }
    #[wasm_bindgen(js_name = kitFloatFI)]
    pub fn kit_float_fi(name: &str, a: f64, b: i32) -> Result<f64, JsError> {
        with_kit(|k| k.call::<f64>(name, (a, b as i64)))
    }
    #[wasm_bindgen(js_name = kitFloatII)]
    pub fn kit_float_ii(name: &str, a: i32, b: i32) -> Result<f64, JsError> {
        with_kit(|k| k.call::<f64>(name, (a as i64, b as i64)))
    }

    #[cfg(feature = "emit")]
    fn pick(n: &(Natives, Natives)) -> &Natives {
        if USE_STD.get() { &n.1 } else { &n.0 }
    }
    #[cfg(feature = "emit")]
    /// Build the native table for [`library::scalar`] (once).
    #[wasm_bindgen(js_name = nativesInit)]
    pub fn natives_init() {
        NATIVES.with_borrow_mut(|n| *n = Some((Natives::new(), Natives::std())));
    }
    /// Parse, solve and lower `src`.
    #[wasm_bindgen(js_name = jitCompile)]
    pub fn jit_compile(src: &str) -> Result<(), JsError> {
        let c = compile(src).map_err(err)?;
        #[cfg(feature = "emit")]
        USE_STD.set(false);
        COMPILED.with_borrow_mut(|s| *s = Some(c));
        Ok(())
    }
    /// [`jit_compile`] against full std, for the prelude's share.
    #[wasm_bindgen(js_name = jitCompileStd)]
    pub fn jit_compile_std(src: &str) -> Result<(), JsError> {
        let c = compile_std(src).map_err(err)?;
        #[cfg(feature = "emit")]
        USE_STD.set(true);
        COMPILED.with_borrow_mut(|s| *s = Some(c));
        Ok(())
    }
    #[cfg(feature = "emit")]
    /// Emit the last compiled program; returns the wasm bytes.
    #[wasm_bindgen(js_name = jitCodegen)]
    pub fn jit_codegen() -> Result<Vec<u8>, JsError> {
        let e = COMPILED
            .with_borrow(|c| {
                NATIVES.with_borrow(|n| {
                    codegen(
                        c.as_ref().ok_or("no program: call jitCompile first")?,
                        pick(n.as_ref().ok_or("call nativesInit first")?),
                    )
                })
            })
            .map_err(err)?;
        let bytes = e.bytes.clone();
        EMITTED.with_borrow_mut(|s| *s = Some(e));
        Ok(bytes)
    }
    #[cfg(feature = "emit")]
    /// The last emitted module's manifest (JSON).
    #[wasm_bindgen(js_name = jitManifest)]
    pub fn jit_manifest() -> String {
        EMITTED.with_borrow(|e| {
            NATIVES.with_borrow(|n| match (e, n) {
                (Some(e), Some(n)) => e.manifest(pick(n)),
                _ => "{}".into(),
            })
        })
    }
}
