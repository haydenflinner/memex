//! Shokado + Bento shader compiler (SPIR-V -> Naga -> WGSL + GLSL ES 3.00)
//! and checked CPU VM bridge for Nina.

use std::alloc::{self, Layout};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::slice;

use serde::Serialize;
use wasm_bindgen::prelude::*;

pub mod lina_lower;
pub mod precise;
pub mod refines;
pub mod short_circuit;
pub mod structured_opt;
pub use lina_lower::{
    eval_ecs_lane_vm, eval_lina_shokado_vm, lower_ecs_fused, lower_lina_to_shokado, EcsFuseSpec,
    MimasKernelEntry, MimasLowerResult,
};
pub use refines::{
    diff_lina_shokado_refines, diff_skd_vm_against_reference, json_values_equiv,
    ShokadoRefinesReport, ShokadoRefinesTrial,
};

const STD_BENTO: &str = include_str!("../vendor/shokado/std.bento");

// ---------------------------------------------------------------------------
// Rust allocator exports for Shokado's SKDAllocator (zero libc needed!)
// ---------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn skd_rust_alloc(size: usize, alignment: usize) -> *mut c_void {
    if size == 0 {
        return std::ptr::null_mut();
    }
    let align = alignment.max(1).next_power_of_two();
    let Ok(layout) = Layout::from_size_align(size, align) else {
        return std::ptr::null_mut();
    };
    alloc::alloc(layout) as *mut c_void
}

#[no_mangle]
pub unsafe extern "C" fn skd_rust_realloc(
    ptr: *mut c_void,
    old_size: usize,
    new_size: usize,
    alignment: usize,
) -> *mut c_void {
    if ptr.is_null() {
        return skd_rust_alloc(new_size, alignment);
    }
    if new_size == 0 {
        skd_rust_free(ptr, old_size, alignment);
        return std::ptr::null_mut();
    }
    let align = alignment.max(1).next_power_of_two();
    let Ok(old_layout) = Layout::from_size_align(old_size, align) else {
        return std::ptr::null_mut();
    };
    alloc::realloc(ptr as *mut u8, old_layout, new_size) as *mut c_void
}

#[no_mangle]
pub unsafe extern "C" fn skd_rust_free(ptr: *mut c_void, size: usize, alignment: usize) {
    if ptr.is_null() || size == 0 {
        return;
    }
    let align = alignment.max(1).next_power_of_two();
    if let Ok(layout) = Layout::from_size_align(size, align) {
        alloc::dealloc(ptr as *mut u8, layout);
    }
}

// ---------------------------------------------------------------------------
// Wasm32 JS try/catch exception trampoline for Shokado's SKDExceptHandling
// ---------------------------------------------------------------------------
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(inline_js = r#"
export function __skd_js_try(fn_ptr, udata, env_ptr, invoke) {
    try {
        invoke(fn_ptr, udata);
        return 1;
    } catch (e) {
        if (e === env_ptr) {
            return 0;
        }
        throw e;
    }
}
export function __skd_js_throw(env_ptr) {
    throw env_ptr;
}
"#)]
extern "C" {
    fn __skd_js_try(
        fn_ptr: usize,
        udata: usize,
        env_ptr: usize,
        invoke: &Closure<dyn Fn(usize, usize)>,
    ) -> c_int;
    fn __skd_js_throw(env_ptr: usize);
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static INVOKE_CB: Closure<dyn Fn(usize, usize)> = Closure::wrap(Box::new(|fn_ptr: usize, udata: usize| {
        let f: unsafe extern "C" fn(*mut c_void) = unsafe { std::mem::transmute(fn_ptr) };
        unsafe { f(udata as *mut c_void) };
    }) as Box<dyn Fn(usize, usize)>);
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn skd_js_try(
    fn_ptr: unsafe extern "C" fn(*mut c_void),
    udata: *mut c_void,
    env_ptr: *mut c_void,
) -> c_int {
    INVOKE_CB.with(|cb| __skd_js_try(fn_ptr as usize, udata as usize, env_ptr as usize, cb))
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn skd_js_throw(env_ptr: *mut c_void) {
    __skd_js_throw(env_ptr as usize);
}

// ---------------------------------------------------------------------------
// C FFI bindings to shokado_shim.c
// ---------------------------------------------------------------------------
pub(crate) type SkdDiagCb = unsafe extern "C" fn(
    udata: *mut c_void,
    severity: *const c_char,
    line: u32,
    col: u32,
    msg: *const c_char,
    msg_len: usize,
);

pub(crate) type SkdSpvCb = unsafe extern "C" fn(
    udata: *mut c_void,
    entry_name: *const c_char,
    entry_name_len: usize,
    stage: *const c_char,
    wg_x: u32,
    wg_y: u32,
    wg_z: u32,
    meta_json: *const c_char,
    meta_json_len: usize,
    spv_bytes: *const u8,
    spv_len: usize,
);

pub(crate) type SkdFnCb = unsafe extern "C" fn(
    udata: *mut c_void,
    meta_json: *const c_char,
    meta_json_len: usize,
);

pub(crate) type SkdEvalCb = unsafe extern "C" fn(
    udata: *mut c_void,
    ok: c_int,
    value_json: *const c_char,
    value_json_len: usize,
    type_str: *const c_char,
    type_str_len: usize,
    steps_used: u64,
);

pub(crate) type SkdPreflightCb = unsafe extern "C" fn(
    udata: *mut c_void,
    ok: c_int,
    steps_used: u64,
    threads_tested: u32,
);

extern "C" {
    fn skd_shim_compile(
        src: *const c_char,
        src_len: usize,
        name: *const c_char,
        name_len: usize,
        std_src: *const c_char,
        std_src_len: usize,
        optimize: c_int,
        diag_cb: SkdDiagCb,
        spv_cb: SkdSpvCb,
        fn_cb: SkdFnCb,
        udata: *mut c_void,
    ) -> c_int;

    fn skd_shim_eval_vm(
        src: *const c_char,
        src_len: usize,
        name: *const c_char,
        name_len: usize,
        std_src: *const c_char,
        std_src_len: usize,
        fn_name: *const c_char,
        fn_name_len: usize,
        arg_lanes: *const u64,
        arg_kinds: *const u8,
        n_arg_lanes: usize,
        step_limit: u64,
        diag_cb: SkdDiagCb,
        eval_cb: SkdEvalCb,
        udata: *mut c_void,
    ) -> c_int;

    fn skd_shim_preflight_compute_vm(
        src: *const c_char,
        src_len: usize,
        name: *const c_char,
        name_len: usize,
        std_src: *const c_char,
        std_src_len: usize,
        entry_name: *const c_char,
        entry_name_len: usize,
        uniform_bindings: *const u32,
        uniform_ptrs: *const *const u8,
        uniform_lens: *const usize,
        n_uniforms: usize,
        storage_bindings: *const u32,
        storage_elem_counts: *const u64,
        n_storages: usize,
        wg_count_x: u32,
        wg_count_y: u32,
        wg_count_z: u32,
        step_limit: u64,
        diag_cb: SkdDiagCb,
        preflight_cb: SkdPreflightCb,
        udata: *mut c_void,
    ) -> c_int;

    fn skd_shim_version() -> *const c_char;
}

// ---------------------------------------------------------------------------
// Public JSON response types
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Serialize)]
pub struct Diagnostic {
    pub severity: String,
    pub line: u32,
    pub col: u32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FieldReflection {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub offset: u32,
    pub size: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct BindingReflection {
    pub name: String,
    pub group: u32,
    pub binding: u32,
    pub kind: String, // "uniform" | "storage_read" | "storage_read_write" | "texture" | "sampler"
    pub size: u32,
    pub fields: Vec<FieldReflection>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EntryPointResult {
    pub name: String,
    pub stage: String, // "vertex" | "fragment" | "compute"
    pub workgroup_size: [u32; 3],
    pub wgsl: String,
    pub glsl: Option<String>,
    pub glsl_error: Option<String>,
    pub spirv_bytes: usize,
    pub bindings: Vec<BindingReflection>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompileResult {
    pub ok: bool,
    pub version: String,
    pub diagnostics: Vec<Diagnostic>,
    pub entries: Vec<EntryPointResult>,
    pub functions: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvalVmResult {
    pub ok: bool,
    pub value: Option<serde_json::Value>,
    #[serde(rename = "type")]
    pub ty: Option<String>,
    pub steps_used: u64,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreflightComputeResult {
    pub ok: bool,
    pub steps_used: u64,
    pub threads_tested: u32,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct PreflightUniformInput {
    pub binding: u32,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct PreflightStorageInput {
    pub binding: u32,
    pub elem_count: u64,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct PreflightComputeConfig {
    #[serde(default)]
    pub uniforms: Vec<PreflightUniformInput>,
    #[serde(default)]
    pub storages: Vec<PreflightStorageInput>,
    #[serde(default = "default_workgroups")]
    pub workgroups: [u32; 3],
    #[serde(default = "default_preflight_step_limit")]
    pub step_limit: u64,
}

fn default_workgroups() -> [u32; 3] {
    [1, 1, 1]
}

fn default_preflight_step_limit() -> u64 {
    50_000
}

// ---------------------------------------------------------------------------
// Naga SPIR-V -> WGSL + GLSL ES 3.00 lowering & reflection
// ---------------------------------------------------------------------------
fn naga_type_name(module: &naga::Module, ty_h: naga::Handle<naga::Type>) -> String {
    let ty = &module.types[ty_h];
    if let Some(ref name) = ty.name {
        return name.clone();
    }
    match &ty.inner {
        naga::TypeInner::Scalar(s) => match (s.kind, s.width) {
            (naga::ScalarKind::Float, 4) => "f32".into(),
            (naga::ScalarKind::Float, 2) => "f16".into(),
            (naga::ScalarKind::Sint, 4) => "i32".into(),
            (naga::ScalarKind::Uint, 4) => "u32".into(),
            (naga::ScalarKind::Bool, _) => "bool".into(),
            _ => format!("{:?}{}", s.kind, s.width * 8),
        },
        naga::TypeInner::Vector { size, scalar } => {
            let n = *size as u8;
            let s = match (scalar.kind, scalar.width) {
                (naga::ScalarKind::Float, 4) => "f32",
                (naga::ScalarKind::Float, 2) => "f16",
                (naga::ScalarKind::Sint, 4) => "i32",
                (naga::ScalarKind::Uint, 4) => "u32",
                (naga::ScalarKind::Bool, _) => "bool",
                _ => "scalar",
            };
            format!("vec{n}<{s}>")
        }
        naga::TypeInner::Matrix { columns, rows, scalar } => {
            let c = *columns as u8;
            let r = *rows as u8;
            let s = if scalar.width == 2 { "f16" } else { "f32" };
            format!("mat{c}x{r}<{s}>")
        }
        naga::TypeInner::Array { base, size, .. } => {
            let inner = naga_type_name(module, *base);
            match size {
                naga::ArraySize::Constant(n) => format!("array<{inner}, {}>", n.get()),
                naga::ArraySize::Dynamic => format!("array<{inner}>"),
                naga::ArraySize::Pending(_) => format!("array<{inner}>"),
            }
        }
        naga::TypeInner::Struct { .. } => "struct".into(),
        naga::TypeInner::Image { .. } => "texture".into(),
        naga::TypeInner::Sampler { .. } => "sampler".into(),
        _ => "other".into(),
    }
}

fn reflect_naga_bindings(module: &naga::Module) -> Vec<BindingReflection> {
    let mut gctx = naga::proc::GlobalCtx {
        types: &module.types,
        constants: &module.constants,
        overrides: &module.overrides,
        global_expressions: &module.global_expressions,
    };
    let _ = &mut gctx;
    let mut out = Vec::new();
    for (_h, gv) in module.global_variables.iter() {
        let Some(ref rb) = gv.binding else {
            continue;
        };
        let kind = match gv.space {
            naga::AddressSpace::Uniform => "uniform".to_string(),
            naga::AddressSpace::Storage { access } => {
                if access.contains(naga::StorageAccess::STORE) {
                    "storage_read_write".to_string()
                } else {
                    "storage_read".to_string()
                }
            }
            naga::AddressSpace::Handle => match module.types[gv.ty].inner {
                naga::TypeInner::Sampler { .. } => "sampler".to_string(),
                _ => "texture".to_string(),
            },
            _ => continue,
        };

        let mut fields = Vec::new();
        let mut size;
        if let naga::TypeInner::Struct { ref members, span } = module.types[gv.ty].inner {
            size = span;
            // Shokado wraps uniform structs inside a single-field block struct in SPIR-V;
            // unwrap if the outer struct has a single struct member at offset 0.
            let target_members: Option<&[naga::StructMember]> =
                if members.len() == 1 && members[0].offset == 0 {
                    if let naga::TypeInner::Struct {
                        members: ref inner_m,
                        span: inner_span,
                    } = module.types[members[0].ty].inner
                    {
                        size = inner_span;
                        Some(inner_m.as_slice())
                    } else {
                        Some(members.as_slice())
                    }
                } else {
                    Some(members.as_slice())
                };
            if let Some(ms) = target_members {
                for m in ms {
                    let fsize = module.types[m.ty].inner.size(module.to_ctx());
                    fields.push(FieldReflection {
                        name: m.name.clone().unwrap_or_default(),
                        ty: naga_type_name(module, m.ty),
                        offset: m.offset,
                        size: fsize,
                    });
                }
            }
        } else {
            size = module.types[gv.ty].inner.size(module.to_ctx());
        }

        out.push(BindingReflection {
            name: gv
                .name
                .clone()
                .unwrap_or_else(|| format!("binding_{}_{}", rb.group, rb.binding)),
            group: rb.group,
            binding: rb.binding,
            kind,
            size,
            fields,
        });
    }
    out.sort_by_key(|b| (b.group, b.binding));
    out
}

/// Options for the Rust passes on the Naga module of each entry point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompileOptions {
    /// Lower `f32` division and square root to correctly rounded helpers
    /// (see `precise`). Off by default, so a module keeps the fast GPU ops.
    pub precise_math: bool,
}

impl CompileOptions {
    /// The options a Bento source asks for: `precise_math` with its pragma.
    pub fn from_source(source: &str) -> Self {
        CompileOptions {
            precise_math: precise::wants_precise(source),
        }
    }
}

/// SPIR-V to a Naga module, then the Rust passes: one-shot loop unwrapping
/// always (`structured_opt`), and `precise_math` when the options ask.
// r[impl shokado.opt.pipeline]
pub fn spirv_to_naga(spv_bytes: &[u8], opts: CompileOptions) -> Result<naga::Module, String> {
    let spv_opts = naga::front::spv::Options {
        adjust_coordinate_space: false,
        strict_capabilities: false,
        block_ctx_dump_prefix: None,
    };
    let mut module = naga::front::spv::parse_u8_slice(spv_bytes, &spv_opts)
        .map_err(|e| format!("naga spv-in: {e:?}"))?;
    structured_opt::unwrap_module(&mut module);
    if opts.precise_math {
        precise::lower_module(&mut module)?;
    }
    Ok(module)
}

pub(crate) fn spirv_to_wgsl_and_glsl(spv_bytes: &[u8], stage: &str) -> Result<NagaOutputs, String> {
    spirv_to_wgsl_and_glsl_with(spv_bytes, stage, CompileOptions::default())
}

/// WGSL, GLSL ES (or the reason it failed) and binding reflection of one entry.
type NagaOutputs = (
    String,
    Option<String>,
    Option<String>,
    Vec<BindingReflection>,
);

pub(crate) fn spirv_to_wgsl_and_glsl_with(
    spv_bytes: &[u8],
    stage: &str,
    opts: CompileOptions,
) -> Result<NagaOutputs, String> {
    let module = spirv_to_naga(spv_bytes, opts)?;

    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    let info = validator
        .validate(&module)
        .map_err(|e| format!("naga validate: {}", e.emit_to_string("")))?;

    let wgsl = naga::back::wgsl::write_string(
        &module,
        &info,
        naga::back::wgsl::WriterFlags::empty(),
    )
    .map_err(|e| format!("naga wgsl-out: {e:?}"))?;

    let bindings = reflect_naga_bindings(&module);

    // Emit GLSL ES 3.00 (WebGL2) for vertex & fragment shaders so browsers without
    // WebGPU (including software/headless Chrome) still render live!
    let (glsl, glsl_error) = if stage == "vertex" || stage == "fragment" {
        let ep = module.entry_points.first();
        if let Some(ep) = ep {
            let mut glsl_buf = String::new();
            let glsl_opts = naga::back::glsl::Options {
                version: naga::back::glsl::Version::Embedded {
                    version: 300,
                    is_webgl: true,
                },
                writer_flags: naga::back::glsl::WriterFlags::ADJUST_COORDINATE_SPACE,
                binding_map: Default::default(),
                zero_initialize_workgroup_memory: true,
            };
            let pipe_opts = naga::back::glsl::PipelineOptions {
                shader_stage: ep.stage,
                entry_point: ep.name.clone(),
                multiview: None,
            };
            let policies = naga::proc::BoundsCheckPolicies::default();
            match naga::back::glsl::Writer::new(
                &mut glsl_buf,
                &module,
                &info,
                &glsl_opts,
                &pipe_opts,
                policies,
            ) {
                Ok(mut writer) => match writer.write() {
                    Ok(_) => (Some(glsl_buf), None),
                    Err(e) => (None, Some(format!("naga glsl write: {e:?}"))),
                },
                Err(e) => (None, Some(format!("naga glsl init: {e:?}"))),
            }
        } else {
            (None, Some("no entry point in naga module".into()))
        }
    } else {
        (None, None)
    };

    Ok((wgsl, glsl, glsl_error, bindings))
}

// ---------------------------------------------------------------------------
// Callback collectors
// ---------------------------------------------------------------------------
struct CompileCollector {
    diagnostics: Vec<Diagnostic>,
    entries: Vec<EntryPointResult>,
    functions: Vec<serde_json::Value>,
    options: CompileOptions,
    /// The SPIR-V of each entry point, kept only for `compile_bento_naga`.
    spirv: Option<Vec<(String, Vec<u8>)>>,
}

unsafe extern "C" fn on_diag_compile(
    udata: *mut c_void,
    severity: *const c_char,
    line: u32,
    col: u32,
    msg: *const c_char,
    msg_len: usize,
) {
    let c = &mut *(udata as *mut CompileCollector);
    let sev = if severity.is_null() {
        "error".to_string()
    } else {
        CStr::from_ptr(severity).to_string_lossy().into_owned()
    };
    let text = if msg.is_null() || msg_len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(slice::from_raw_parts(msg as *const u8, msg_len)).into_owned()
    };
    c.diagnostics.push(Diagnostic {
        severity: sev,
        line,
        col,
        message: text,
    });
}

unsafe extern "C" fn on_fn_compile(
    udata: *mut c_void,
    meta_json: *const c_char,
    meta_json_len: usize,
) {
    let c = &mut *(udata as *mut CompileCollector);
    if meta_json.is_null() || meta_json_len == 0 {
        return;
    }
    let s = String::from_utf8_lossy(slice::from_raw_parts(meta_json as *const u8, meta_json_len));
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
        c.functions.push(v);
    }
}

unsafe extern "C" fn on_spv_compile(
    udata: *mut c_void,
    entry_name: *const c_char,
    entry_name_len: usize,
    stage: *const c_char,
    wg_x: u32,
    wg_y: u32,
    wg_z: u32,
    meta_json: *const c_char,
    meta_json_len: usize,
    spv_bytes: *const u8,
    spv_len: usize,
) {
    let c = &mut *(udata as *mut CompileCollector);
    let name = String::from_utf8_lossy(slice::from_raw_parts(
        entry_name as *const u8,
        entry_name_len,
    ))
    .into_owned();
    let stage_s = CStr::from_ptr(stage).to_string_lossy().into_owned();
    let spv = slice::from_raw_parts(spv_bytes, spv_len);
    let gmeta: Vec<serde_json::Value> = if !meta_json.is_null() && meta_json_len > 0 {
        let ms = String::from_utf8_lossy(slice::from_raw_parts(
            meta_json as *const u8,
            meta_json_len,
        ));
        serde_json::from_str(&ms).unwrap_or_default()
    } else {
        Vec::new()
    };

    if let Some(kept) = c.spirv.as_mut() {
        kept.push((name.clone(), spv.to_vec()));
    }
    match spirv_to_wgsl_and_glsl_with(spv, &stage_s, c.options) {
        Ok((wgsl, glsl, glsl_error, mut bindings)) => {
            // Merge Bento binding & struct field names onto Naga's exact layout offsets.
            for b in &mut bindings {
                let bkind = if b.kind.starts_with("storage") { "storage" } else { b.kind.as_str() };
                if let Some(gm) = gmeta.iter().find(|g| {
                    g["binding"].as_u64() == Some(b.binding as u64)
                        && g["kind"].as_str() == Some(bkind)
                }) {
                    if let Some(gn) = gm["name"].as_str() {
                        if !gn.is_empty() {
                            b.name = gn.to_string();
                        }
                    }
                    if let Some(fnames) = gm["fields"].as_array() {
                        for (fi, f) in b.fields.iter_mut().enumerate() {
                            if let Some(fn_s) = fnames.get(fi).and_then(|v| v.as_str()) {
                                if !fn_s.is_empty() {
                                    f.name = fn_s.to_string();
                                }
                            }
                        }
                    }
                }
            }
            c.entries.push(EntryPointResult {
                name,
                stage: stage_s,
                workgroup_size: [wg_x, wg_y, wg_z],
                wgsl,
                glsl,
                glsl_error,
                spirv_bytes: spv_len,
                bindings,
            });
        }
        Err(err) => {
            c.diagnostics.push(Diagnostic {
                severity: "error".into(),
                line: 1,
                col: 1,
                message: format!("entry '{name}': {err}"),
            });
        }
    }
}

pub(crate) struct EvalCollector {
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) ok: bool,
    pub(crate) value: Option<serde_json::Value>,
    pub(crate) ty: Option<String>,
    pub(crate) steps_used: u64,
}

pub(crate) unsafe extern "C" fn on_diag_eval(
    udata: *mut c_void,
    severity: *const c_char,
    line: u32,
    col: u32,
    msg: *const c_char,
    msg_len: usize,
) {
    let c = &mut *(udata as *mut EvalCollector);
    let sev = if severity.is_null() {
        "error".to_string()
    } else {
        CStr::from_ptr(severity).to_string_lossy().into_owned()
    };
    let text = if msg.is_null() || msg_len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(slice::from_raw_parts(msg as *const u8, msg_len)).into_owned()
    };
    c.diagnostics.push(Diagnostic {
        severity: sev,
        line,
        col,
        message: text,
    });
}

pub(crate) unsafe extern "C" fn on_eval_result(
    udata: *mut c_void,
    ok: c_int,
    value_json: *const c_char,
    value_json_len: usize,
    type_str: *const c_char,
    type_str_len: usize,
    steps_used: u64,
) {
    let c = &mut *(udata as *mut EvalCollector);
    c.ok = ok != 0;
    c.steps_used = steps_used;
    if !value_json.is_null() && value_json_len > 0 {
        let s = String::from_utf8_lossy(slice::from_raw_parts(
            value_json as *const u8,
            value_json_len,
        ));
        c.value = serde_json::from_str(&s).ok();
    }
    if !type_str.is_null() && type_str_len > 0 {
        c.ty = Some(
            String::from_utf8_lossy(slice::from_raw_parts(type_str as *const u8, type_str_len))
                .into_owned(),
        );
    }
}

pub(crate) fn flatten_json_args(val: &serde_json::Value, lanes: &mut Vec<u64>, kinds: &mut Vec<u8>) -> Result<(), String> {
    match val {
        serde_json::Value::Bool(b) => {
            lanes.push(if *b { 1 } else { 0 });
            kinds.push(2);
            Ok(())
        }
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                // Keep exact integer if no fractional point; shim casts to float if target param is float.
                lanes.push(i as u64);
                kinds.push(1);
            } else if let Some(u) = n.as_u64() {
                lanes.push(u);
                kinds.push(2);
            } else if let Some(f) = n.as_f64() {
                lanes.push((f as f32).to_bits() as u64);
                kinds.push(0);
            } else {
                return Err(format!("unsupported number: {n}"));
            }
            Ok(())
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                flatten_json_args(item, lanes, kinds)?;
            }
            Ok(())
        }
        serde_json::Value::Object(map) => {
            for (_k, item) in map {
                flatten_json_args(item, lanes, kinds)?;
            }
            Ok(())
        }
        _ => Err(format!("unsupported argument value: {val}")),
    }
}

// ---------------------------------------------------------------------------
// Core Rust API + wasm-bindgen exports
// ---------------------------------------------------------------------------
// Guard 1 (Naga cross-entry check): verify that any two entry points in a Bento card
// sharing a WebGPU descriptor slot `(group, binding)` agree on resource category and
// struct layout (size, field names, field types, and byte offsets).
fn binding_category(kind: &str) -> &str {
    if kind.starts_with("storage") {
        "storage"
    } else {
        kind
    }
}

fn validate_entry_binding_compatibility(entries: &[EntryPointResult]) -> Vec<Diagnostic> {
    use std::collections::BTreeMap;
    let mut seen: BTreeMap<(u32, u32), (&str, &BindingReflection)> = BTreeMap::new();
    let mut diags = Vec::new();
    for entry in entries {
        for b in &entry.bindings {
            let key = (b.group, b.binding);
            if let Some(&(prev_entry, prev)) = seen.get(&key) {
                let prev_cat = binding_category(&prev.kind);
                let cur_cat = binding_category(&b.kind);
                if prev_cat != cur_cat {
                    diags.push(Diagnostic {
                        severity: "error".into(),
                        line: 1,
                        col: 1,
                        message: format!(
                            "binding collision on group({}) binding({}): '{}' binds {} '{}' but '{}' binds {} '{}'",
                            b.group, b.binding, prev_entry, prev.kind, prev.name, entry.name, b.kind, b.name
                        ),
                    });
                    continue;
                }
                if prev_cat == "uniform" {
                    let layout_mismatch = prev.size != b.size
                        || prev.fields.len() != b.fields.len()
                        || prev.fields.iter().zip(b.fields.iter()).any(|(f1, f2)| {
                            f1.name != f2.name || f1.ty != f2.ty || f1.offset != f2.offset || f1.size != f2.size
                        });
                    if layout_mismatch {
                        let detail = prev
                            .fields
                            .iter()
                            .zip(b.fields.iter())
                            .enumerate()
                            .find(|(_, (f1, f2))| {
                                f1.name != f2.name || f1.ty != f2.ty || f1.offset != f2.offset
                            })
                            .map(|(idx, (f1, f2))| {
                                format!(
                                    "field {idx}: '{}: {} @{}' vs '{}: {} @{}'",
                                    f1.name, f1.ty, f1.offset, f2.name, f2.ty, f2.offset
                                )
                            })
                            .unwrap_or_else(|| {
                                format!(
                                    "{} B ({} fields) vs {} B ({} fields)",
                                    prev.size,
                                    prev.fields.len(),
                                    b.size,
                                    b.fields.len()
                                )
                            });
                        diags.push(Diagnostic {
                            severity: "error".into(),
                            line: 1,
                            col: 1,
                            message: format!(
                                "binding collision on group({}) binding({}): uniform '{}' in '{}' and '{}' in '{}' have incompatible layouts ({detail}). Share one struct type or use distinct binding slots.",
                                b.group, b.binding, prev.name, prev_entry, b.name, entry.name
                            ),
                        });
                    }
                }
            } else {
                seen.insert(key, (&entry.name, b));
            }
        }
    }
    diags
}

pub fn compile_bento(source: &str, name: &str) -> CompileResult {
    compile_bento_with(source, name, CompileOptions::from_source(source))
}

/// Compiles with explicit pass options, whatever the source asks for.
pub fn compile_bento_with(source: &str, name: &str, options: CompileOptions) -> CompileResult {
    compile_bento_collect(source, name, options, false).0
}

/// The Naga module of each entry point after the Rust passes, by entry name.
pub fn compile_bento_naga(
    source: &str,
    name: &str,
    options: CompileOptions,
) -> Result<Vec<(String, naga::Module)>, String> {
    let (res, spirv) = compile_bento_collect(source, name, options, true);
    if !res.ok {
        return Err(format!("compile failed: {:?}", res.diagnostics));
    }
    spirv
        .into_iter()
        .map(|(entry, bytes)| spirv_to_naga(&bytes, options).map(|m| (entry, m)))
        .collect()
}

fn compile_bento_collect(
    source: &str,
    name: &str,
    options: CompileOptions,
    keep_spirv: bool,
) -> (CompileResult, Vec<(String, Vec<u8>)>) {
    let mut collector = CompileCollector {
        diagnostics: Vec::new(),
        entries: Vec::new(),
        functions: Vec::new(),
        options,
        spirv: if keep_spirv { Some(Vec::new()) } else { None },
    };
    let rc = unsafe {
        skd_shim_compile(
            source.as_ptr() as *const c_char,
            source.len(),
            name.as_ptr() as *const c_char,
            name.len(),
            STD_BENTO.as_ptr() as *const c_char,
            STD_BENTO.len(),
            1, // optimize
            on_diag_compile,
            on_spv_compile,
            on_fn_compile,
            (&mut collector as *mut CompileCollector) as *mut c_void,
        )
    };
    let collision_diags = validate_entry_binding_compatibility(&collector.entries);
    collector.diagnostics.extend(collision_diags);
    let has_err = collector.diagnostics.iter().any(|d| d.severity == "error");
    let ok = rc == 0 && !has_err;
    if !ok {
        collector.entries.clear();
    }
    let result = CompileResult {
        ok,
        version: shokado_version(),
        diagnostics: collector.diagnostics,
        entries: collector.entries,
        functions: collector.functions,
    };
    (result, collector.spirv.unwrap_or_default())
}

struct PreflightCollector {
    diagnostics: Vec<Diagnostic>,
    ok: bool,
    steps_used: u64,
    threads_tested: u32,
}

unsafe extern "C" fn on_diag_preflight(
    udata: *mut c_void,
    severity: *const c_char,
    line: u32,
    col: u32,
    msg: *const c_char,
    msg_len: usize,
) {
    let c = &mut *(udata as *mut PreflightCollector);
    let sev = if severity.is_null() {
        "error".to_string()
    } else {
        CStr::from_ptr(severity).to_string_lossy().into_owned()
    };
    let text = if msg.is_null() || msg_len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(slice::from_raw_parts(msg as *const u8, msg_len)).into_owned()
    };
    c.diagnostics.push(Diagnostic {
        severity: sev,
        line,
        col,
        message: text,
    });
}

unsafe extern "C" fn on_preflight_result(
    udata: *mut c_void,
    ok: c_int,
    steps_used: u64,
    threads_tested: u32,
) {
    let c = &mut *(udata as *mut PreflightCollector);
    c.ok = ok != 0;
    c.steps_used = steps_used;
    c.threads_tested = threads_tested;
}

/// Guard 2: Run a fuel-bounded Shokado Checked-VM preflight dry-run of a Bento
/// `[[stage(.Compute)]]` entry point using the ACTUAL Std140 uniform bytes being
/// uploaded and bounded storage buffer lengths. Rejects infinite loops, runaway
/// step counts, OOB storage indices, div-by-zero, and uninitialized reads before
/// WebGPU/Metal is ever touched.
pub fn preflight_bento_compute(
    source: &str,
    entry_name: &str,
    cfg: &PreflightComputeConfig,
) -> PreflightComputeResult {
    let u_bindings: Vec<u32> = cfg.uniforms.iter().map(|u| u.binding).collect();
    let u_ptrs: Vec<*const u8> = cfg.uniforms.iter().map(|u| u.bytes.as_ptr()).collect();
    let u_lens: Vec<usize> = cfg.uniforms.iter().map(|u| u.bytes.len()).collect();

    let s_bindings: Vec<u32> = cfg.storages.iter().map(|s| s.binding).collect();
    let s_counts: Vec<u64> = cfg.storages.iter().map(|s| s.elem_count).collect();

    let step_limit = if cfg.step_limit == 0 { 50_000 } else { cfg.step_limit };
    let wg = [
        cfg.workgroups[0].max(1),
        cfg.workgroups[1].max(1),
        cfg.workgroups[2].max(1),
    ];

    let mut collector = PreflightCollector {
        diagnostics: Vec::new(),
        ok: false,
        steps_used: 0,
        threads_tested: 0,
    };
    let name = "card.bento";
    let rc = unsafe {
        skd_shim_preflight_compute_vm(
            source.as_ptr() as *const c_char,
            source.len(),
            name.as_ptr() as *const c_char,
            name.len(),
            STD_BENTO.as_ptr() as *const c_char,
            STD_BENTO.len(),
            entry_name.as_ptr() as *const c_char,
            entry_name.len(),
            u_bindings.as_ptr(),
            u_ptrs.as_ptr(),
            u_lens.as_ptr(),
            u_bindings.len(),
            s_bindings.as_ptr(),
            s_counts.as_ptr(),
            s_bindings.len(),
            wg[0],
            wg[1],
            wg[2],
            step_limit,
            on_diag_preflight,
            on_preflight_result,
            (&mut collector as *mut PreflightCollector) as *mut c_void,
        )
    };
    let has_err = collector.diagnostics.iter().any(|d| d.severity == "error");
    PreflightComputeResult {
        ok: rc == 0 && collector.ok && !has_err,
        steps_used: collector.steps_used,
        threads_tested: collector.threads_tested,
        diagnostics: collector.diagnostics,
    }
}

// r[impl shokado.precise.vm-parity]
pub fn eval_bento_vm(source: &str, fn_name: &str, args_json: &str) -> EvalVmResult {
    let parsed: serde_json::Value = match serde_json::from_str(args_json) {
        Ok(v) => v,
        Err(e) => {
            return EvalVmResult {
                ok: false,
                value: None,
                ty: None,
                steps_used: 0,
                diagnostics: vec![Diagnostic {
                    severity: "error".into(),
                    line: 1,
                    col: 1,
                    message: format!("invalid args JSON: {e}"),
                }],
            };
        }
    };
    let mut lanes = Vec::new();
    let mut kinds = Vec::new();
    let flatten_res = match &parsed {
        serde_json::Value::Array(items) => {
            let mut r = Ok(());
            for item in items {
                if let Err(e) = flatten_json_args(item, &mut lanes, &mut kinds) {
                    r = Err(e);
                    break;
                }
            }
            r
        }
        other => flatten_json_args(other, &mut lanes, &mut kinds),
    };
    if let Err(e) = flatten_res {
        return EvalVmResult {
            ok: false,
            value: None,
            ty: None,
            steps_used: 0,
            diagnostics: vec![Diagnostic {
                severity: "error".into(),
                line: 1,
                col: 1,
                message: e,
            }],
        };
    }

    let mut collector = EvalCollector {
        diagnostics: Vec::new(),
        ok: false,
        value: None,
        ty: None,
        steps_used: 0,
    };
    let name = "card.bento";
    let rc = unsafe {
        skd_shim_eval_vm(
            source.as_ptr() as *const c_char,
            source.len(),
            name.as_ptr() as *const c_char,
            name.len(),
            STD_BENTO.as_ptr() as *const c_char,
            STD_BENTO.len(),
            fn_name.as_ptr() as *const c_char,
            fn_name.len(),
            lanes.as_ptr(),
            kinds.as_ptr(),
            lanes.len(),
            1 << 20,
            on_diag_eval,
            on_eval_result,
            (&mut collector as *mut EvalCollector) as *mut c_void,
        )
    };
    EvalVmResult {
        ok: rc == 0 && collector.ok,
        value: collector.value,
        ty: collector.ty,
        steps_used: collector.steps_used,
        diagnostics: collector.diagnostics,
    }
}

#[wasm_bindgen]
pub fn shokado_version() -> String {
    unsafe { CStr::from_ptr(skd_shim_version()).to_string_lossy().into_owned() }
}

#[wasm_bindgen]
pub fn shokado_compile(source: &str, name: &str) -> String {
    serde_json::to_string(&compile_bento(source, name)).unwrap_or_else(|e| {
        format!(
            r#"{{"ok":false,"version":"","diagnostics":[{{"severity":"error","line":1,"col":1,"message":"serialize error: {e}"}}],"entries":[],"functions":[]}}"#
        )
    })
}

#[wasm_bindgen]
pub fn shokado_eval_vm(source: &str, fn_name: &str, args_json: &str) -> String {
    serde_json::to_string(&eval_bento_vm(source, fn_name, args_json)).unwrap_or_else(|e| {
        format!(
            r#"{{"ok":false,"value":null,"type":null,"steps_used":0,"diagnostics":[{{"severity":"error","line":1,"col":1,"message":"serialize error: {e}"}}]}}"#
        )
    })
}

#[wasm_bindgen]
pub fn shokado_preflight_compute(source: &str, entry_name: &str, config_json: &str) -> String {
    let res = match serde_json::from_str::<PreflightComputeConfig>(config_json) {
        Ok(cfg) => preflight_bento_compute(source, entry_name, &cfg),
        Err(e) => PreflightComputeResult {
            ok: false,
            steps_used: 0,
            threads_tested: 0,
            diagnostics: vec![Diagnostic {
                severity: "error".into(),
                line: 1,
                col: 1,
                message: format!("invalid preflight config JSON: {e}"),
            }],
        },
    };
    serde_json::to_string(&res).unwrap_or_else(|e| {
        format!(
            r#"{{"ok":false,"steps_used":0,"threads_tested":0,"diagnostics":[{{"severity":"error","line":1,"col":1,"message":"serialize error: {e}"}}]}}"#
        )
    })
}

#[wasm_bindgen]
pub fn shokado_lower_lina(source: &str, name: &str) -> String {
    shokado_lower_mimas(source, name)
}

#[wasm_bindgen]
pub fn shokado_lower_mimas(source: &str, name: &str) -> String {
    serde_json::to_string(&lower_lina_to_shokado(source, name)).unwrap_or_else(|e| {
        format!(
            r#"{{"ok":false,"version":"","ir":"","diagnostics":[{{"severity":"error","line":1,"col":1,"message":"serialize error: {e}"}}],"entries":[],"functions":[]}}"#
        )
    })
}

// r[impl bento.ecs.wave-fusion]
/// Lower the ECS systems that `spec_json` names into fused compute kernels.
/// The spec comes from `fuse_spec` in `ecs-gpu-kit.lina`.
#[wasm_bindgen]
pub fn shokado_lower_ecs(source: &str, spec_json: &str) -> String {
    serde_json::to_string(&lower_ecs_fused(source, spec_json)).unwrap_or_else(|e| {
        format!(
            r#"{{"ok":false,"version":"","ir":"","diagnostics":[{{"severity":"error","line":1,"col":1,"message":"serialize error: {e}"}}],"entries":[],"functions":[]}}"#
        )
    })
}

// r[impl bento.ecs.vm-check]
/// Run one lane of a fused kernel on the checked CPU VM. `fn_name` is a lane
/// function such as `fused_0__pos_x`; `args_json` lists the column values,
/// the mask word when the kernel has one, then the live uniform fields.
#[wasm_bindgen]
pub fn shokado_eval_ecs_lane_vm(
    source: &str,
    spec_json: &str,
    fn_name: &str,
    args_json: &str,
) -> String {
    serde_json::to_string(&eval_ecs_lane_vm(source, spec_json, fn_name, args_json)).unwrap_or_else(
        |e| {
            format!(
                r#"{{"ok":false,"value":null,"type":null,"steps_used":0,"diagnostics":[{{"severity":"error","line":1,"col":1,"message":"serialize error: {e}"}}]}}"#
            )
        },
    )
}

#[wasm_bindgen]
pub fn shokado_eval_lina_vm(source: &str, fn_name: &str, args_json: &str) -> String {
    shokado_eval_mimas_vm(source, fn_name, args_json)
}

#[wasm_bindgen]
pub fn shokado_eval_mimas_vm(source: &str, fn_name: &str, args_json: &str) -> String {
    serde_json::to_string(&eval_lina_shokado_vm(source, fn_name, args_json)).unwrap_or_else(|e| {
        format!(
            r#"{{"ok":false,"value":null,"type":null,"steps_used":0,"diagnostics":[{{"severity":"error","line":1,"col":1,"message":"serialize error: {e}"}}]}}"#
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_SHADER: &str = r#"
import std;
using module std;

fn sd_sphere(p: f32x3, r: f32) -> f32 {
    return length(p) - r;
}

fn sd_torus(p: f32x3, t: f32x2) -> f32 {
    let q = f32x2 { length(p.xz) - t.x, p.y };
    return length(q) - t.y;
}

fn shade(uv: f32x2, time: f32, glow: f32) -> f32x4 {
    let p = f32x3 { uv.x, uv.y, 0.0 };
    let d = sd_sphere(p, 0.45 + 0.05 * sin(time));
    let rim = glow / (abs(d) + 0.04);
    let col = clamp(f32x3 { 0.15, 0.55, 0.95 } * rim, f32x3 { 0, 0, 0 }, f32x3 { 1, 1, 1 });
    return f32x4 { col, 1.0 };
}

[[layout(.Std140)]]
struct Uniforms {
    resolution: f32x2,
    time: f32,
    glow: f32,
}

struct Covered {
    [[position]] position: f32x4,
}

[[stage(.Vertex)]]
fn vs() -> Covered with (vert: std::Vertex) {
    let uv = i32x2 { (vert.index << 1) & 2, vert.index & 2 } as f32x2;
    return { f32x4 { uv * 2.0 - 1.0, 0.0, 1.0 } };
}

struct Paint {
    [[constant(0)]] u: Uniforms,
}

struct Painted {
    [[color(0)]] color: f32x4,
}

[[stage(.Fragment)]]
fn fs(p: Paint) -> Painted with (frag: std::Fragment) {
    let uv = (frag.coord.xy * 2.0 - p.u.resolution) / p.u.resolution.y;
    return { shade(uv, p.u.time, p.u.glow) };
}
"#;

    #[test]
    fn compiles_vertex_and_fragment_to_wgsl_and_glsl_es300() {
        let res = compile_bento(SAMPLE_SHADER, "sample.bento");
        assert!(res.ok, "diagnostics: {:?}", res.diagnostics);
        assert_eq!(res.entries.len(), 2, "expected vs + fs entries");

        let vs = res.entries.iter().find(|e| e.name == "vs").expect("vs entry");
        assert_eq!(vs.stage, "vertex");
        assert!(vs.wgsl.contains("@vertex"), "vs wgsl:\n{}", vs.wgsl);
        assert!(vs.glsl.as_deref().unwrap_or("").contains("#version 300 es"), "vs glsl: {:?} err={:?}", vs.glsl, vs.glsl_error);

        let fs = res.entries.iter().find(|e| e.name == "fs").expect("fs entry");
        assert_eq!(fs.stage, "fragment");
        assert!(fs.wgsl.contains("@fragment"), "fs wgsl:\n{}", fs.wgsl);
        assert!(fs.glsl.as_deref().unwrap_or("").contains("#version 300 es"), "fs glsl: {:?} err={:?}", fs.glsl, fs.glsl_error);
        assert!(!fs.bindings.is_empty(), "expected uniform binding reflection");
        assert_eq!(fs.bindings[0].kind, "uniform");
        assert_eq!(fs.bindings[0].fields.len(), 3, "fields: {:?}", fs.bindings[0].fields);
        assert_eq!(fs.bindings[0].fields[0].name, "resolution");
        assert_eq!(fs.bindings[0].fields[1].name, "time");
        assert_eq!(fs.bindings[0].fields[2].name, "glow");

        assert!(res.functions.len() >= 3, "expected pure functions reflected: {:?}", res.functions);
    }

    #[test]
    fn compiles_compute_shader_to_wgsl() {
        let src = r#"
import std;
struct Data {
    [[storage(0)]] values: [array; _]f32,
    [[constant(0)]] scale: f32,
}
[[stage(.Compute), workgroup_size(64)]]
fn double_it(cs: Data) with (t: std::Dispatch) {
    let i = t.thread.id.x;
    cs.values[i] = cs.values[i] * cs.scale;
}
"#;
        let res = compile_bento(src, "compute.bento");
        assert!(res.ok, "diagnostics: {:?}", res.diagnostics);
        assert_eq!(res.entries.len(), 1);
        assert_eq!(res.entries[0].stage, "compute");
        assert_eq!(res.entries[0].workgroup_size, [64, 1, 1]);
        assert!(res.entries[0].wgsl.contains("@compute"));
    }

    #[test]
    fn eval_vm_computes_exact_sdf_and_color() {
        let r1 = eval_bento_vm(SAMPLE_SHADER, "sd_sphere", "[[0.0, 0.0, 0.0], 1.0]");
        assert!(r1.ok, "diags: {:?}", r1.diagnostics);
        assert_eq!(r1.value, Some(serde_json::json!(-1.0)));

        let r2 = eval_bento_vm(SAMPLE_SHADER, "sd_sphere", "[[3.0, 4.0, 0.0], 1.0]");
        assert!(r2.ok, "diags: {:?}", r2.diagnostics);
        assert_eq!(r2.value, Some(serde_json::json!(4.0)));

        let r3 = eval_bento_vm(SAMPLE_SHADER, "shade", "[[0.0, 0.0], 0.0, 0.2]");
        assert!(r3.ok, "diags: {:?}", r3.diagnostics);
        let arr = r3.value.unwrap();
        assert_eq!(arr[3], serde_json::json!(1.0));
        assert!(r3.steps_used > 0);
    }

    #[test]
    fn eval_vm_catches_checked_ub_faults() {
        let divzero = r#"
fn bad_div(x: i32, y: i32) -> i32 {
    return x / y;
}
"#;
        let r = eval_bento_vm(divzero, "bad_div", "[10, 0]");
        assert!(!r.ok, "division by zero must fault on checked VM!");
        assert!(!r.diagnostics.is_empty(), "expected VM fault diagnostic");

        let uninit = r#"
fn bad_uninit() -> f32 {
    let x: f32;
    return x;
}
"#;
        let r2 = eval_bento_vm(uninit, "bad_uninit", "[]");
        assert!(!r2.ok, "uninitialized read must fault on checked VM!");
    }

    #[test]
    fn reports_structured_syntax_and_type_diagnostics() {
        let bad = "fn nope(x: f32) -> i32 { return x; }";
        let res = compile_bento(bad, "bad.bento");
        assert!(!res.ok);
        assert!(!res.diagnostics.is_empty());
        assert_eq!(res.diagnostics[0].severity, "error");
        assert!(res.diagnostics[0].line >= 1);
    }

    #[test]
    fn lowers_mimas_chess_kernel_to_shokado_ir_wgsl_air_dxil_and_checked_vm() {
        // Real Mimas source: bit-packed chess game record:
        //   bits  0..2  : result (0 = draw, 1 = white win, 2 = black win, 3 = other)
        //   bits  2..14 : white_elo (0..4095)
        //   bits 14..26 : black_elo (0..4095)
        //   bits 26..32 : ply_bucket (0..63, ply / 4)
        let mimas_src = r#"
fn classify_game(packed: u32, min_elo: u32) -> u32 {
    let white_elo = (packed >> 2) & 4095;
    let black_elo = (packed >> 14) & 4095;
    if white_elo < min_elo || black_elo < min_elo {
        return 4;
    }
    return packed & 3;
}

fn agg_chess(games: [u32], counts: [u32], n_games: u32, min_elo: u32, stride: u32) @kernel(256) {
    let tid = gpu_tid();
    let i: u32 = tid;
    let draws: u32 = 0;
    let white_wins: u32 = 0;
    let black_wins: u32 = 0;
    let filtered: u32 = 0;
    let total_ply_b: u32 = 0;

    while i < n_games {
        let g = games[i];
        let bucket = classify_game(g, min_elo);
        if bucket == 0 {
            draws += 1;
            total_ply_b += (g >> 26) & 63;
        } else if bucket == 1 {
            white_wins += 1;
            total_ply_b += (g >> 26) & 63;
        } else if bucket == 2 {
            black_wins += 1;
            total_ply_b += (g >> 26) & 63;
        } else {
            filtered += 1;
        }
        i += stride;
    }

    if draws > 0 { atomic_add(counts, 0, draws); }
    if white_wins > 0 { atomic_add(counts, 1, white_wins); }
    if black_wins > 0 { atomic_add(counts, 2, black_wins); }
    if filtered > 0 { atomic_add(counts, 3, filtered); }
    if total_ply_b > 0 { atomic_add(counts, 4, total_ply_b); }
}
"#;
        let indices = lower_lina_to_shokado(include_str!("../tests/indices.lina"), "indices.lina");
        assert!(indices.ok, "index kernel diagnostics: {:?}", indices.diagnostics);
        let index_shader = &indices.entries[0].wgsl;
        assert!(index_shader.contains("@compute"), "index shader: {index_shader}");
        assert_eq!(indices.entries.len(), 3);
        if let Some(dir) = std::env::var_os("COLUMN_FIXTURE") {
            for entry in &indices.entries {
                let path = std::path::Path::new(&dir).join(format!("{}.json", entry.name));
                std::fs::write(path, serde_json::to_vec(entry).unwrap()).unwrap();
            }
        }
        eprintln!("Index kernel WGSL\n{index_shader}");
        let res = lower_lina_to_shokado(mimas_src, "chess.lina");
        assert!(res.ok, "lowering diagnostics: {:?}\nIR:\n{}", res.diagnostics, res.ir);
        assert!(!res.ir.is_empty(), "expected non-empty Shokado IR dump");
        assert_eq!(res.entries.len(), 1, "expected 1 compute kernel");

        let k = &res.entries[0];
        assert_eq!(k.name, "agg_chess");
        assert_eq!(k.stage, "compute");
        assert_eq!(k.workgroup_size, [256, 1, 1]);
        assert!(k.wgsl.contains("@compute"), "wgsl:\n{}", k.wgsl);
        assert!(k.wgsl.contains("atomicAdd"), "expected atomicAdd in WGSL:\n{}", k.wgsl);
        assert!(k.spirv_bytes > 0, "expected SPIR-V bytes");
        assert!(k.air_bytes > 0, "expected native Metal AIR bytes");
        assert!(k.dxil_bytes > 0, "expected native Windows DXIL bytes");

        // Verify the exact same Mimas helper executes deterministically on Shokado's Checked CPU VM!
        // Pack: result=1 (white win), white_elo=2100, black_elo=2050, ply_bucket=18
        let packed_white_win: u32 = 1 | (2100 << 2) | (2050 << 14) | (18 << 26);
        let packed_low_elo: u32 = 2 | (1500 << 2) | (2100 << 14) | (12 << 26);
        let vm1 = eval_lina_shokado_vm(
            mimas_src,
            "classify_game",
            &format!("[{packed_white_win}, 2000]"),
        );
        assert!(vm1.ok, "vm1 diags: {:?}", vm1.diagnostics);
        assert_eq!(vm1.value, Some(serde_json::json!(1)));

        let vm2 = eval_lina_shokado_vm(
            mimas_src,
            "classify_game",
            &format!("[{packed_low_elo}, 2000]"),
        );
        assert!(vm2.ok, "vm2 diags: {:?}", vm2.diagnostics);
        assert_eq!(vm2.value, Some(serde_json::json!(4)));

        eprintln!(
            "\n=== MIMAS -> SHOKADO IR SUCCESS ===\nSPIR-V: {} B | Metal AIR: {} B | Windows DXIL: {} B\nWGSL:\n{}\n",
            k.spirv_bytes, k.air_bytes, k.dxil_bytes, k.wgsl
        );
    }

    fn u32_le_bytes(words: &[u32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(words.len() * 4);
        for &w in words {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out
    }

    #[test]
    fn guard1_rejects_colliding_seed_and_query_params_on_constant0() {
        // Exact regression from the WindowServer hang: SeedParams and QueryParams both bound
        // to [[constant(0)]] with incompatible field offsets (stride @4 vs min_elo @4).
        let colliding = r#"
import std;
using module std;

[[layout(.Std140)]]
struct SeedParams {
    n_games: u32,
    stride: u32,
    pad0: u32,
    pad1: u32,
}

[[layout(.Std140)]]
struct QueryParams {
    n_games: u32,
    min_elo: u32,
    stride: u32,
    pad0: u32,
}

struct SeedBuffers {
    [[storage(0)]] games: [array; _]u32,
    [[constant(0)]] p: SeedParams,
}

struct QueryBuffers {
    [[storage(0)]] games: [array; _]u32,
    [[storage(1)]] counts: [array; _]u32,
    [[constant(0)]] p: QueryParams,
}

[[stage(.Compute), workgroup_size(256)]]
fn seed_games(cs: SeedBuffers) with (t: std::Dispatch) {
    for let i = t.thread.id.x; i < cs.p.n_games; i += cs.p.stride {
        cs.games[i] = i;
    }
}

[[stage(.Compute), workgroup_size(256)]]
fn agg_chess(cs: QueryBuffers) with (t: std::Dispatch) {
    for let i = t.thread.id.x; i < cs.p.n_games; i += cs.p.stride {
        if cs.games[i] >= cs.p.min_elo {
            std::atomic_add(&cs.counts[0], 1, std::Scope.Dispatch, 0);
        }
    }
}
"#;
        let res = compile_bento(colliding, "colliding.bento");
        assert!(!res.ok, "colliding constant(0) structs MUST fail at compile time!");
        assert!(res.entries.is_empty(), "failed compile must not expose runnable entries");
        let joined: String = res
            .diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            joined.contains("binding collision") && joined.contains("constant(0)"),
            "expected clear binding collision diagnostic for constant(0), got: {joined}"
        );
        assert!(
            joined.contains("stride") && joined.contains("min_elo"),
            "expected diagnostic to name colliding fields stride/min_elo, got: {joined}"
        );
    }

    #[test]
    fn guard1_rejects_colliding_storage_types_and_allows_shared_layouts() {
        let bad_storage = r#"
import std;
struct A { [[storage(0)]] buf: [array; _]u32, }
struct B { [[storage(0)]] buf: [array; _]f32, }
[[stage(.Compute), workgroup_size(64)]]
fn k1(cs: A) with (t: std::Dispatch) { cs.buf[t.thread.id.x] = 1; }
[[stage(.Compute), workgroup_size(64)]]
fn k2(cs: B) with (t: std::Dispatch) { cs.buf[t.thread.id.x] = 1.0; }
"#;
        let r_bad = compile_bento(bad_storage, "bad_storage.bento");
        assert!(!r_bad.ok, "colliding storage(0) element types must fail at compile time");
        assert!(
            r_bad.diagnostics.iter().any(|d| d.message.contains("storage(0)")),
            "diags: {:?}",
            r_bad.diagnostics
        );

        let shared_ok = r#"
import std;
[[layout(.Std140)]]
struct Params { n_games: u32, min_elo: u32, stride: u32, pad0: u32, }
struct A { [[storage(0)]] games: [array; _]u32, [[constant(0)]] p: Params, }
struct B { [[storage(0)]] games: [array; _]u32, [[storage(1)]] counts: [array; _]u32, [[constant(0)]] p: Params, }
[[stage(.Compute), workgroup_size(64)]]
fn k1(cs: A) with (t: std::Dispatch) { cs.games[t.thread.id.x] = cs.p.n_games; }
[[stage(.Compute), workgroup_size(64)]]
fn k2(cs: B) with (t: std::Dispatch) { cs.counts[0] = cs.games[t.thread.id.x] + cs.p.min_elo; }
"#;
        let r_ok = compile_bento(shared_ok, "shared_ok.bento");
        assert!(r_ok.ok, "shared Params + shared storage(0) must compile cleanly: {:?}", r_ok.diagnostics);
        assert_eq!(r_ok.entries.len(), 2);
    }

    #[test]
    fn guard2_preflight_catches_infinite_loop_runaway_oob_and_divzero_fast() {
        let loop_shader = r#"
import std;
[[layout(.Std140)]]
struct Params { n_games: u32, min_elo: u32, stride: u32, pad0: u32, }
struct Buf {
    [[storage(0)]] games: [array; _]u32,
    [[storage(1)]] counts: [array; _]u32,
    [[constant(0)]] p: Params,
}
[[stage(.Compute), workgroup_size(256)]]
fn scan(cs: Buf) with (t: std::Dispatch) {
    let acc: u32 = 0;
    for let i = t.thread.id.x; i < cs.p.n_games; i += cs.p.stride {
        acc += cs.games[i];
    }
    cs.counts[0] = acc;
}
"#;
        // 1. Deliberate stride == 0 infinite loop -> MUST fail in <50ms!
        let cfg_inf = PreflightComputeConfig {
            uniforms: vec![PreflightUniformInput {
                binding: 0,
                bytes: u32_le_bytes(&[3_500_000, 2000, 0, 0]),
            }],
            storages: vec![
                PreflightStorageInput { binding: 0, elem_count: 3_500_000 },
                PreflightStorageInput { binding: 1, elem_count: 8 },
            ],
            workgroups: [256, 1, 1],
            step_limit: 50_000,
        };
        let t0 = std::time::Instant::now();
        let r_inf = preflight_bento_compute(loop_shader, "scan", &cfg_inf);
        let dt_inf = t0.elapsed();
        assert!(!r_inf.ok, "stride == 0 infinite loop MUST be rejected by Checked-VM preflight!");
        assert!(dt_inf.as_millis() < 200, "infinite loop preflight took too long: {dt_inf:?}");
        assert!(!r_inf.diagnostics.is_empty(), "expected VM fault diagnostic for infinite loop");

        // 2. Deliberate runaway loop (stride == 1 on 3.5M games) -> hits fuel cap fast!
        let cfg_runaway = PreflightComputeConfig {
            uniforms: vec![PreflightUniformInput {
                binding: 0,
                bytes: u32_le_bytes(&[3_500_000, 2000, 1, 0]),
            }],
            storages: vec![
                PreflightStorageInput { binding: 0, elem_count: 3_500_000 },
                PreflightStorageInput { binding: 1, elem_count: 8 },
            ],
            workgroups: [256, 1, 1],
            step_limit: 50_000,
        };
        let t1 = std::time::Instant::now();
        let r_run = preflight_bento_compute(loop_shader, "scan", &cfg_runaway);
        let dt_run = t1.elapsed();
        assert!(!r_run.ok, "runaway stride==1 loop MUST hit Checked-VM fuel limit!");
        assert!(dt_run.as_millis() < 200, "runaway preflight took too long: {dt_run:?}");

        // 3. Valid stride (256 * 256 = 65536 on 3.5M games) -> PASSES cleanly!
        let cfg_ok = PreflightComputeConfig {
            uniforms: vec![PreflightUniformInput {
                binding: 0,
                bytes: u32_le_bytes(&[3_500_000, 2000, 65_536, 0]),
            }],
            storages: vec![
                PreflightStorageInput { binding: 0, elem_count: 3_500_000 },
                PreflightStorageInput { binding: 1, elem_count: 8 },
            ],
            workgroups: [256, 1, 1],
            step_limit: 50_000,
        };
        let r_ok = preflight_bento_compute(loop_shader, "scan", &cfg_ok);
        assert!(r_ok.ok, "valid strided scan must pass preflight: {:?}", r_ok.diagnostics);
        assert!(r_ok.threads_tested >= 2);
        assert!(r_ok.steps_used > 0 && r_ok.steps_used < 50_000);

        // 4. Deliberate OOB storage write (counts[12] when out_len == 8) -> MUST fail!
        let oob_shader = r#"
import std;
struct Buf { [[storage(0)]] counts: [array; _]u32, }
[[stage(.Compute), workgroup_size(64)]]
fn bad_oob(cs: Buf) with (t: std::Dispatch) {
    cs.counts[12] = t.thread.id.x;
}
"#;
        let r_oob = preflight_bento_compute(
            oob_shader,
            "bad_oob",
            &PreflightComputeConfig {
                uniforms: vec![],
                storages: vec![PreflightStorageInput { binding: 0, elem_count: 8 }],
                workgroups: [1, 1, 1],
                step_limit: 50_000,
            },
        );
        assert!(!r_oob.ok, "OOB counts[12] on len 8 MUST fault!");

        // 5. Deliberate OOB on large folded storage array (games[3_500_000] when storage_len == 3_500_000) -> MUST fail!
        let oob_big = r#"
import std;
[[layout(.Std140)]]
struct Params { n_games: u32, pad0: u32, pad1: u32, pad2: u32, }
struct Buf { [[storage(0)]] games: [array; _]u32, [[constant(0)]] p: Params, }
[[stage(.Compute), workgroup_size(64)]]
fn bad_big_oob(cs: Buf) with (t: std::Dispatch) {
    cs.games[cs.p.n_games] = t.thread.id.x;
}
"#;
        let r_oob_big = preflight_bento_compute(
            oob_big,
            "bad_big_oob",
            &PreflightComputeConfig {
                uniforms: vec![PreflightUniformInput {
                    binding: 0,
                    bytes: u32_le_bytes(&[3_500_000, 0, 0, 0]),
                }],
                storages: vec![PreflightStorageInput { binding: 0, elem_count: 3_500_000 }],
                workgroups: [1, 1, 1],
                step_limit: 50_000,
            },
        );
        assert!(!r_oob_big.ok, "OOB games[n_games] on large folded storage buffer MUST fault!");

        // 6. Deliberate div-by-zero inside compute kernel -> MUST fail!
        let divz_shader = r#"
import std;
[[layout(.Std140)]]
struct Params { denom: u32, pad0: u32, pad1: u32, pad2: u32, }
struct Buf { [[storage(0)]] out: [array; _]u32, [[constant(0)]] p: Params, }
[[stage(.Compute), workgroup_size(64)]]
fn bad_divz(cs: Buf) with (t: std::Dispatch) {
    cs.out[t.thread.id.x] = 100 / cs.p.denom;
}
"#;
        let r_divz = preflight_bento_compute(
            divz_shader,
            "bad_divz",
            &PreflightComputeConfig {
                uniforms: vec![PreflightUniformInput {
                    binding: 0,
                    bytes: u32_le_bytes(&[0, 0, 0, 0]),
                }],
                storages: vec![PreflightStorageInput { binding: 0, elem_count: 64 }],
                workgroups: [1, 1, 1],
                step_limit: 50_000,
            },
        );
        assert!(!r_divz.ok, "compute div-by-zero MUST fault on Checked-VM preflight!");
    }

    #[test]
    fn guard2_preflight_verifies_real_gpu_shokado_235x_lit_kernels() {
        let lit = include_str!("../../web/lessons/gpu/gpu-shokado-235x.memex");
        let start = lit.find("```bento\n").expect("bento block start") + "```bento\n".len();
        let end = lit[start..].find("\n```").expect("bento block end") + start;
        let bento_src = &lit[start..end];

        let compiled = compile_bento(bento_src, "gpu-shokado-235x.bento");
        assert!(compiled.ok, "gpu-shokado-235x.memex bento block must compile cleanly: {:?}", compiled.diagnostics);
        assert_eq!(compiled.entries.len(), 2);

        // Preflight seed_games with actual 3.5M game uniforms (1024 workgroups * 256 = 262,144 stride)
        let seed_cfg = PreflightComputeConfig {
            uniforms: vec![PreflightUniformInput {
                binding: 0,
                bytes: u32_le_bytes(&[3_500_000, 2000, 1024 * 256, 0]),
            }],
            storages: vec![PreflightStorageInput { binding: 0, elem_count: 3_500_000 }],
            workgroups: [1024, 1, 1],
            step_limit: 50_000,
        };
        let t0 = std::time::Instant::now();
        let r_seed = preflight_bento_compute(bento_src, "seed_games", &seed_cfg);
        let dt_seed = t0.elapsed();
        assert!(r_seed.ok, "seed_games preflight failed: {:?}", r_seed.diagnostics);

        // Preflight agg_chess with actual 3.5M game uniforms (256 workgroups * 256 = 65,536 stride)
        let agg_cfg = PreflightComputeConfig {
            uniforms: vec![PreflightUniformInput {
                binding: 0,
                bytes: u32_le_bytes(&[3_500_000, 2000, 256 * 256, 0]),
            }],
            storages: vec![
                PreflightStorageInput { binding: 0, elem_count: 3_500_000 },
                PreflightStorageInput { binding: 1, elem_count: 8 },
            ],
            workgroups: [256, 1, 1],
            step_limit: 50_000,
        };
        let t1 = std::time::Instant::now();
        let r_agg = preflight_bento_compute(bento_src, "agg_chess", &agg_cfg);
        let dt_agg = t1.elapsed();
        assert!(r_agg.ok, "agg_chess preflight failed: {:?}", r_agg.diagnostics);
        eprintln!(
            "Checked-VM preflight gpu-shokado-235x: seed_games={} steps ({} threads, {:?}), agg_chess={} steps ({} threads, {:?})",
            r_seed.steps_used, r_seed.threads_tested, dt_seed,
            r_agg.steps_used, r_agg.threads_tested, dt_agg
        );
    }
}
