//! Direct Mimas AST -> Shokado IR lowering.
//!
//! Parses real Mimas source (`mimas-parse`), lowers pure helpers and
//! `@kernel(wg_x)` compute kernels directly into Shokado's SSA IR via
//! `SKDIRBuilder`, verifies with `skd_ir_verify`, optimizes via `skd_opt`,
//! and emits:
//! - SPIR-V -> Naga -> WGSL (WebGPU on Mac Metal, Windows Vulkan/DX12, Browser)
//! - Native Apple Metal AIR bitcode (via Shokado's AIR backend)
//! - Native Windows DXIL bitcode (via Shokado's DXIL backend)
//! - Deterministic execution on Shokado's Checked CPU VM (`skd_eval_call`)

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::slice;

use parse::components::{Annotation, PatKind};
use parse::expr::{
    Access, Call, EqualityOp, EvaluationOp, Expr, ExprKind, Literal, LogicalOp, UnaryOp,
};
use parse::item::{Function, Item, ItemKind};
use parse::lex::{Lexer, TyKw};
use parse::stmt::{Assignment, AssignmentOp, Stmt, StmtKind};
use parse::Parser;
use serde::Serialize;

mod ecs_fuse;
pub use ecs_fuse::{eval_ecs_lane_vm, lower_ecs_fused, EcsFuseSpec};

use self::ecs_fuse::dotted_path;
use crate::{
    flatten_json_args, on_diag_eval, on_eval_result, spirv_to_wgsl_and_glsl, BindingReflection,
    Diagnostic, EvalCollector, EvalVmResult, SkdDiagCb, SkdEvalCb, SkdFnCb, SkdSpvCb,
};

// ---------------------------------------------------------------------------
// C FFI to SkdIrb in shokado_shim.c
// ---------------------------------------------------------------------------
#[repr(C)]
struct SkdIrb {
    _private: [u8; 0],
}

type SkdIrbVal = u64;

const SKD_IRB_VOID: u32 = 0;
const SKD_IRB_U32: u32 = 1;
const SKD_IRB_I32: u32 = 2;
const SKD_IRB_F32: u32 = 3;
const SKD_IRB_B32: u32 = 4;

const SKD_IRB_OP_ADD: u32 = 1;
const SKD_IRB_OP_SUB: u32 = 2;
const SKD_IRB_OP_MUL: u32 = 3;
const SKD_IRB_OP_DIV: u32 = 4;
const SKD_IRB_OP_REM: u32 = 5;
const SKD_IRB_OP_BAND: u32 = 6;
const SKD_IRB_OP_BOR: u32 = 7;
const SKD_IRB_OP_BXOR: u32 = 8;
const SKD_IRB_OP_SHL: u32 = 9;
const SKD_IRB_OP_SHR: u32 = 10;
const SKD_IRB_OP_EQ: u32 = 11;
const SKD_IRB_OP_NEQ: u32 = 12;
const SKD_IRB_OP_LT: u32 = 13;
const SKD_IRB_OP_LEQ: u32 = 14;
const SKD_IRB_OP_GT: u32 = 15;
const SKD_IRB_OP_GEQ: u32 = 16;
const SKD_IRB_OP_LAND: u32 = 17;
const SKD_IRB_OP_LOR: u32 = 18;
const SKD_IRB_OP_NEG: u32 = 19;
const SKD_IRB_OP_NOT: u32 = 20;
const SKD_IRB_OP_BNOT: u32 = 21;

type SkdBlobCb = unsafe extern "C" fn(
    udata: *mut c_void,
    entry_name: *const c_char,
    entry_name_len: usize,
    target: *const c_char,
    bytes: *const u8,
    len: usize,
);

type SkdTextCb = unsafe extern "C" fn(udata: *mut c_void, text: *const c_char, len: usize);

extern "C" {
    fn skd_irb_new(diag_cb: SkdDiagCb, udata: *mut c_void) -> *mut SkdIrb;
    fn skd_irb_free(irb: *mut SkdIrb);

    fn skd_irb_bind_storage(
        irb: *mut SkdIrb,
        name: *const c_char,
        name_len: usize,
        binding: u32,
        elem_ty: u32,
    ) -> i32;

    fn skd_irb_bind_uniform_struct(
        irb: *mut SkdIrb,
        name: *const c_char,
        name_len: usize,
        binding: u32,
        field_names: *const *const c_char,
        field_name_lens: *const usize,
        field_tys: *const u32,
        n_fields: usize,
    ) -> i32;

    fn skd_irb_fn_begin(
        irb: *mut SkdIrb,
        name: *const c_char,
        name_len: usize,
        param_tys: *const u32,
        n_params: usize,
        ret_ty: u32,
        is_compute: c_int,
        wg_x: u32,
        wg_y: u32,
        wg_z: u32,
    ) -> i32;
    fn skd_irb_fn_end(irb: *mut SkdIrb);

    fn skd_irb_param(irb: *mut SkdIrb, index: u32) -> SkdIrbVal;
    fn skd_irb_const_u32(irb: *mut SkdIrb, v: u32) -> SkdIrbVal;
    fn skd_irb_const_i32(irb: *mut SkdIrb, v: i32) -> SkdIrbVal;
    fn skd_irb_const_f32(irb: *mut SkdIrb, v: f32) -> SkdIrbVal;
    fn skd_irb_const_bool(irb: *mut SkdIrb, v: c_int) -> SkdIrbVal;

    fn skd_irb_alloca(irb: *mut SkdIrb, ty: u32) -> SkdIrbVal;
    fn skd_irb_load(irb: *mut SkdIrb, ptr: SkdIrbVal, ty: u32) -> SkdIrbVal;
    fn skd_irb_store(irb: *mut SkdIrb, ptr: SkdIrbVal, val: SkdIrbVal);

    fn skd_irb_storage_elem_ptr(
        irb: *mut SkdIrb,
        global_id: i32,
        index_u32: SkdIrbVal,
        elem_ty: u32,
    ) -> SkdIrbVal;
    fn skd_irb_uniform_field_load(
        irb: *mut SkdIrb,
        global_id: i32,
        field_idx: u32,
        field_ty: u32,
    ) -> SkdIrbVal;
    fn skd_irb_atomic_add_u32(
        irb: *mut SkdIrb,
        elem_ptr: SkdIrbVal,
        delta_u32: SkdIrbVal,
    ) -> SkdIrbVal;

    fn skd_irb_dispatch_tid_x(irb: *mut SkdIrb) -> SkdIrbVal;
    fn skd_irb_wg_id_x(irb: *mut SkdIrb) -> SkdIrbVal;
    fn skd_irb_wg_local_idx(irb: *mut SkdIrb) -> SkdIrbVal;
    fn skd_irb_wg_count_x(irb: *mut SkdIrb) -> SkdIrbVal;

    fn skd_irb_binary(
        irb: *mut SkdIrb,
        op: u32,
        operand_ty: u32,
        res_ty: u32,
        a: SkdIrbVal,
        b: SkdIrbVal,
    ) -> SkdIrbVal;
    fn skd_irb_unary(
        irb: *mut SkdIrb,
        op: u32,
        operand_ty: u32,
        res_ty: u32,
        a: SkdIrbVal,
    ) -> SkdIrbVal;
    fn skd_irb_convert(irb: *mut SkdIrb, val: SkdIrbVal, from_ty: u32, to_ty: u32) -> SkdIrbVal;
    fn skd_irb_call(
        irb: *mut SkdIrb,
        fn_id: i32,
        args: *const SkdIrbVal,
        n_args: usize,
        ret_ty: u32,
    ) -> SkdIrbVal;

    fn skd_irb_if_begin(irb: *mut SkdIrb, cond_b32: SkdIrbVal) -> u32;
    fn skd_irb_if_else(irb: *mut SkdIrb, if_base: u32);
    fn skd_irb_if_end(irb: *mut SkdIrb);
    fn skd_irb_yield(irb: *mut SkdIrb);
    fn skd_irb_loop_begin(irb: *mut SkdIrb) -> u32;
    fn skd_irb_loop_end(irb: *mut SkdIrb);
    fn skd_irb_break(irb: *mut SkdIrb, edge: u32);
    fn skd_irb_continue(irb: *mut SkdIrb, edge: u32);
    fn skd_irb_return(irb: *mut SkdIrb, has_val: c_int, val: SkdIrbVal);

    fn skd_irb_finish_and_compile(
        irb: *mut SkdIrb,
        optimize: c_int,
        emit_native_backends: c_int,
        ir_cb: SkdTextCb,
        spv_cb: SkdSpvCb,
        native_cb: SkdBlobCb,
        fn_cb: SkdFnCb,
        udata: *mut c_void,
    ) -> c_int;

    fn skd_irb_finish_and_eval_vm(
        irb: *mut SkdIrb,
        fn_name: *const c_char,
        fn_name_len: usize,
        arg_lanes: *const u64,
        arg_kinds: *const u8,
        n_arg_lanes: usize,
        step_limit: u64,
        eval_cb: SkdEvalCb,
        udata: *mut c_void,
    ) -> c_int;
}

// ---------------------------------------------------------------------------
// Public result types for Mimas -> Shokado IR lowering
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Serialize)]
pub struct MimasKernelEntry {
    pub name: String,
    pub stage: String,
    pub workgroup_size: [u32; 3],
    pub wgsl: String,
    pub spirv_bytes: usize,
    pub air_bytes: usize,
    pub dxil_bytes: usize,
    #[serde(skip)]
    pub air_blob: Vec<u8>,
    #[serde(skip)]
    pub dxil_blob: Vec<u8>,
    pub bindings: Vec<BindingReflection>,
    /// In declaration order, before narrow lanes become WGSL words.
    pub column_formats: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MimasLowerResult {
    pub ok: bool,
    pub version: String,
    pub ir: String,
    pub diagnostics: Vec<Diagnostic>,
    pub entries: Vec<MimasKernelEntry>,
    pub functions: Vec<serde_json::Value>,
    /// Number of runtime bounds/overflow/div-by-zero checks proven trap-free
    /// via `shared::CheckedOp::Proved`; unproved ops stay checked in `skd_vm` / GPU.
    // r[impl lina.blood3.octagon]
    pub proved_trap_count: usize,
}

// ---------------------------------------------------------------------------
// Types & lowering state
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScalarTy {
    Void,
    U32,
    I32,
    F32,
    B32,
}

impl ScalarTy {
    fn tag(self) -> u32 {
        match self {
            ScalarTy::Void => SKD_IRB_VOID,
            ScalarTy::U32 => SKD_IRB_U32,
            ScalarTy::I32 => SKD_IRB_I32,
            ScalarTy::F32 => SKD_IRB_F32,
            ScalarTy::B32 => SKD_IRB_B32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParamKind {
    Scalar(ScalarTy),
    Storage(ScalarTy, u32),
}

#[derive(Debug, Clone)]
struct FnSig {
    fn_id: i32,
    param_tys: Vec<ScalarTy>,
    ret_ty: ScalarTy,
}

#[derive(Debug, Clone)]
struct LocalSlot {
    ptr: SkdIrbVal,
    ty: ScalarTy,
}

#[derive(Debug, Clone)]
struct StorageBinding {
    global_id: i32,
    elem_ty: ScalarTy,
    bits: u32,
}

impl StorageBinding {
    // r[impl lina.array.packed]
    // Narrow columns occupy little-endian lanes of a u32 storage word.
    fn read(&self, irb: *mut SkdIrb, index: SkdIrbVal) -> SkdIrbVal {
        let constant = |x| unsafe { skd_irb_const_u32(irb, x) };
        let binary = |op, a, b| unsafe { skd_irb_binary(irb, op, SKD_IRB_U32, SKD_IRB_U32, a, b) };
        let word = if self.bits == 32 {
            index
        } else {
            binary(SKD_IRB_OP_SHR, index, constant((32 / self.bits).trailing_zeros()))
        };
        let value = unsafe {
            let ptr = skd_irb_storage_elem_ptr(irb, self.global_id, word, self.elem_ty.tag());
            skd_irb_load(irb, ptr, self.elem_ty.tag())
        };
        if self.bits == 32 {
            return value;
        }
        let pos = binary(SKD_IRB_OP_BAND, index, constant(32 / self.bits - 1));
        let shift = binary(SKD_IRB_OP_MUL, pos, constant(self.bits));
        let lane = binary(SKD_IRB_OP_SHR, value, shift);
        binary(SKD_IRB_OP_BAND, lane, constant((1 << self.bits) - 1))
    }
}

#[derive(Debug, Clone)]
struct UniformField {
    global_id: i32,
    field_idx: u32,
    ty: ScalarTy,
}

#[derive(Debug, Clone)]
struct KernelMeta {
    wg_x: u32,
    wg_y: u32,
    wg_z: u32,
}

fn parse_scalar_ann(ann: &Annotation) -> Result<ScalarTy, String> {
    match ann {
        Annotation::Unit => Ok(ScalarTy::Void),
        Annotation::Kw(TyKw::Int) => Ok(ScalarTy::I32),
        Annotation::Kw(TyKw::Float) => Ok(ScalarTy::F32),
        Annotation::Kw(TyKw::Bool) => Ok(ScalarTy::B32),
        Annotation::Ty(id) => match id.lexeme.as_str() {
            "u32" => Ok(ScalarTy::U32),
            "i32" | "int" => Ok(ScalarTy::I32),
            "f32" | "float" => Ok(ScalarTy::F32),
            "bool" | "b32" => Ok(ScalarTy::B32),
            other => Err(format!("unsupported Shokado scalar type `{other}`")),
        },
        other => Err(format!("unsupported Shokado type annotation `{other}`")),
    }
}

fn parse_param_ann(ann: &Annotation) -> Result<ParamKind, String> {
    match ann {
        Annotation::Array(inner, _) => match inner.as_ref() {
            Annotation::Ty(name) if name.lexeme == "u1" => Ok(ParamKind::Storage(ScalarTy::U32, 1)),
            Annotation::Ty(name) if name.lexeme == "u8" => Ok(ParamKind::Storage(ScalarTy::U32, 8)),
            Annotation::Ty(name) if name.lexeme == "u16" => Ok(ParamKind::Storage(ScalarTy::U32, 16)),
            _ => Ok(ParamKind::Storage(parse_scalar_ann(inner)?, 32)),
        },
        Annotation::Inout(_, inner) => parse_param_ann(inner),
        other => Ok(ParamKind::Scalar(parse_scalar_ann(other)?)),
    }
}

fn extract_kernel_attr(item: &Item) -> Option<KernelMeta> {
    for attr in item.attrs() {
        if attr.name.lexeme == "kernel" || attr.name.lexeme == "compute" {
            let wg_x = attr
                .args
                .first()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(64);
            let wg_y = attr
                .args
                .get(1)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            let wg_z = attr
                .args
                .get(2)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            return Some(KernelMeta { wg_x, wg_y, wg_z });
        }
    }
    None
}

struct IrbGuard(*mut SkdIrb);

impl Drop for IrbGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { skd_irb_free(self.0) };
        }
    }
}

struct Lowerer {
    irb: *mut SkdIrb,
    fns: HashMap<String, FnSig>,
    scopes: Vec<HashMap<String, LocalSlot>>,
    // r[impl bento.ecs.struct-fields]
    // A struct value lives in one scalar local per field, named `p.x`. These
    // scopes name the struct type of each such local, as `p` -> `Pos`.
    struct_scopes: Vec<HashMap<String, String>>,
    // Scalar-field struct declarations of the module, fields in order.
    structs: HashMap<String, Vec<(String, ScalarTy)>>,
    // An inlined ECS system must fall through to the stores after it.
    forbid_return: bool,
    storage_params: HashMap<String, StorageBinding>,
    column_formats: HashMap<String, Vec<String>>,
    lifted_lane: Option<SkdIrbVal>,
    uniform_params: HashMap<String, UniformField>,
    current_ret_ty: ScalarTy,
    terminated: bool,
    loop_depth: u32,
    /// Nodes proven trap-free by octagon / range analysis (`CheckedOp::Proved`).
    /// Unproved operations stay `CheckedOp::Checked` in `skd_vm` / GPU.
    // r[impl lina.blood3.octagon]
    proved_ops: std::collections::HashSet<parse::NodeId>,
    proved_trap_count: usize,
}

impl Lowerer {
    fn new(irb: *mut SkdIrb) -> Self {
        Self {
            irb,
            fns: HashMap::new(),
            scopes: Vec::new(),
            struct_scopes: Vec::new(),
            structs: HashMap::new(),
            forbid_return: false,
            storage_params: HashMap::new(),
            column_formats: HashMap::new(),
            lifted_lane: None,
            uniform_params: HashMap::new(),
            current_ret_ty: ScalarTy::Void,
            terminated: false,
            loop_depth: 0,
            proved_ops: std::collections::HashSet::new(),
            proved_trap_count: 0,
        }
    }

    fn checked_op(&self, id: parse::NodeId) -> shared::CheckedOp {
        if self.proved_ops.contains(&id) {
            shared::CheckedOp::Proved
        } else {
            shared::CheckedOp::Checked
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
        self.struct_scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.struct_scopes.pop();
    }

    fn declare_local(&mut self, name: String, ty: ScalarTy, init: SkdIrbVal) -> Result<(), String> {
        let ptr = unsafe { skd_irb_alloca(self.irb, ty.tag()) };
        unsafe { skd_irb_store(self.irb, ptr, init) };
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, LocalSlot { ptr, ty });
            Ok(())
        } else {
            Err("no active scope for local declaration".into())
        }
    }

    fn lookup_local(&self, name: &str) -> Option<LocalSlot> {
        for scope in self.scopes.iter().rev() {
            if let Some(slot) = scope.get(name) {
                return Some(slot.clone());
            }
        }
        None
    }

    fn convert(&self, val: SkdIrbVal, from: ScalarTy, to: ScalarTy) -> Result<SkdIrbVal, String> {
        if from == to {
            return Ok(val);
        }
        if from == ScalarTy::Void || to == ScalarTy::Void {
            return Err(format!("cannot convert between {from:?} and {to:?}"));
        }
        Ok(unsafe { skd_irb_convert(self.irb, val, from.tag(), to.tag()) })
    }

    fn is_untyped_int_literal(expr: &Expr) -> Option<i64> {
        match expr.kind() {
            ExprKind::Literal(Literal::Int(n)) => Some(*n),
            ExprKind::Literal(Literal::Hex(h)) => {
                let s = h
                    .trim_start_matches("0x")
                    .trim_start_matches("0X")
                    .replace('_', "");
                i64::from_str_radix(&s, 16).ok()
            }
            ExprKind::Grouping(g) => Self::is_untyped_int_literal(&g.inner),
            ExprKind::Unary(u) if u.op == UnaryOp::Negative => {
                Self::is_untyped_int_literal(&u.right).map(|n| -n)
            }
            _ => None,
        }
    }

    fn lower_module(&mut self, src: &str, name: &str) -> Result<(), String> {
        let (ast, errors) = Parser::new(Lexer::new(src, 0, name.into())).into_ast();
        let real_errors: Vec<String> = errors
            .iter()
            .filter(|e| {
                // `@kernel(...)` and `@compute(...)` are consumed by this Shokado lowering
                // pass, so suppress Mimas's unread-mark `UnknownAttribute` for them.
                match e.downcast_ref::<parse::errors::UnknownAttribute>() {
                    Some(ua) if ua.name == "kernel" || ua.name == "compute" => false,
                    _ => true,
                }
            })
            .map(|e| format!("{e}"))
            .collect();
        if !real_errors.is_empty() {
            return Err(format!("Mimas parse error: {}", real_errors.join("; ")));
        }

        let mut helpers: Vec<&Function> = Vec::new();
        let mut kernels: Vec<(&Function, KernelMeta)> = Vec::new();

        for stmt in ast.own_stmts() {
            if let StmtKind::Item(item) = stmt.kind() {
                if let ItemKind::Function(f) = item.kind() {
                    if let Some(km) = extract_kernel_attr(item) {
                        kernels.push((f, km));
                    } else {
                        helpers.push(f);
                    }
                }
            }
        }

        if helpers.is_empty() && kernels.is_empty() {
            return Err("no Mimas functions found to lower to Shokado IR".into());
        }

        // First lower pure helper functions so kernels can call them by fn_id.
        for f in helpers {
            self.lower_pure_fn(f)?;
        }

        // Next lower @kernel(...) compute entry points.
        let mut next_binding: u32 = 0;
        for (f, km) in kernels {
            self.lower_kernel_fn(f, &km, &mut next_binding)?;
        }

        Ok(())
    }

    fn lower_pure_fn(&mut self, f: &Function) -> Result<(), String> {
        let fname = f.name.lexeme.as_str();
        let mut param_names = Vec::new();
        let mut param_tys = Vec::new();
        let mut param_tags = Vec::new();

        for p in &f.parameters {
            let pname = p
                .left
                .as_ident()
                .ok_or_else(|| format!("function `{fname}`: only identifier parameters are supported"))?
                .lexeme
                .clone();
            let ann = p
                .annotation
                .as_ref()
                .ok_or_else(|| format!("function `{fname}` parameter `{pname}` needs a type annotation"))?;
            let ty = parse_scalar_ann(ann)?;
            param_names.push(pname);
            param_tys.push(ty);
            param_tags.push(ty.tag());
        }

        let ret_ty = match &f.return_type {
            Some(ann) => parse_scalar_ann(ann)?,
            None => ScalarTy::Void,
        };

        let fn_id = unsafe {
            skd_irb_fn_begin(
                self.irb,
                fname.as_ptr() as *const c_char,
                fname.len(),
                param_tags.as_ptr(),
                param_tags.len(),
                ret_ty.tag(),
                0,
                0,
                0,
                0,
            )
        };
        if fn_id < 0 {
            return Err(format!("failed to begin Shokado IR function `{fname}`"));
        }

        self.fns.insert(
            fname.to_string(),
            FnSig {
                fn_id,
                param_tys: param_tys.clone(),
                ret_ty,
            },
        );

        self.storage_params.clear();
        self.uniform_params.clear();
        self.scopes.clear();
        self.struct_scopes.clear();
        self.push_scope();
        self.current_ret_ty = ret_ty;
        self.terminated = false;
        self.loop_depth = 0;

        for (idx, (pname, pty)) in param_names.into_iter().zip(param_tys.into_iter()).enumerate() {
            let pval = unsafe { skd_irb_param(self.irb, idx as u32) };
            self.declare_local(pname, pty, pval)?;
        }

        let body_val = self.lower_expr(&f.body, if ret_ty == ScalarTy::Void { None } else { Some(ret_ty) })?;
        if !self.terminated {
            if ret_ty == ScalarTy::Void {
                unsafe { skd_irb_return(self.irb, 0, 0) };
            } else {
                let (v, vt) = body_val;
                let cv = self.convert(v, vt, ret_ty)?;
                unsafe { skd_irb_return(self.irb, 1, cv) };
            }
        }

        self.pop_scope();
        unsafe { skd_irb_fn_end(self.irb) };
        Ok(())
    }

    fn lower_kernel_fn(
        &mut self,
        f: &Function,
        km: &KernelMeta,
        next_binding: &mut u32,
    ) -> Result<(), String> {
        let fname = f.name.lexeme.as_str();
        self.storage_params.clear();
        self.uniform_params.clear();

        let mut uniform_fields: Vec<(String, ScalarTy)> = Vec::new();

        for p in &f.parameters {
            let pname = p
                .left
                .as_ident()
                .ok_or_else(|| format!("kernel `{fname}`: only identifier parameters are supported"))?
                .lexeme
                .clone();
            let ann = p
                .annotation
                .as_ref()
                .ok_or_else(|| format!("kernel `{fname}` parameter `{pname}` needs a type annotation"))?;
            match parse_param_ann(ann)? {
                ParamKind::Storage(elem_ty, bits) => {
                    let format = match elem_ty {
                        ScalarTy::U32 => format!("u{bits}"),
                        ScalarTy::I32 => "i32".into(),
                        ScalarTy::F32 => "f32".into(),
                        ScalarTy::B32 => "b32".into(),
                        ScalarTy::Void => return Err("void storage element".into()),
                    };
                    self.column_formats.entry(fname.to_owned()).or_default().push(format);
                    let b = *next_binding;
                    *next_binding += 1;
                    let gid = unsafe {
                        skd_irb_bind_storage(
                            self.irb,
                            pname.as_ptr() as *const c_char,
                            pname.len(),
                            b,
                            elem_ty.tag(),
                        )
                    };
                    if gid < 0 {
                        return Err(format!("failed to bind storage buffer `{pname}`"));
                    }
                    self.storage_params
                        .insert(pname, StorageBinding { global_id: gid, elem_ty, bits });
                }
                ParamKind::Scalar(sty) => {
                    uniform_fields.push((pname, sty));
                }
            }
        }

        if !uniform_fields.is_empty() {
            let b = *next_binding;
            *next_binding += 1;
            let fptrs: Vec<*const c_char> = uniform_fields
                .iter()
                .map(|(n, _)| n.as_ptr() as *const c_char)
                .collect();
            let flens: Vec<usize> = uniform_fields.iter().map(|(n, _)| n.len()).collect();
            let ftys: Vec<u32> = uniform_fields.iter().map(|(_, t)| t.tag()).collect();
            let uname = format!("{fname}_params");
            let ugid = unsafe {
                skd_irb_bind_uniform_struct(
                    self.irb,
                    uname.as_ptr() as *const c_char,
                    uname.len(),
                    b,
                    fptrs.as_ptr(),
                    flens.as_ptr(),
                    ftys.as_ptr(),
                    uniform_fields.len(),
                )
            };
            if ugid < 0 {
                return Err(format!("failed to bind uniform struct for kernel `{fname}`"));
            }
            for (i, (n, t)) in uniform_fields.into_iter().enumerate() {
                self.uniform_params.insert(
                    n,
                    UniformField {
                        global_id: ugid,
                        field_idx: i as u32,
                        ty: t,
                    },
                );
            }
        }

        let fn_id = unsafe {
            skd_irb_fn_begin(
                self.irb,
                fname.as_ptr() as *const c_char,
                fname.len(),
                std::ptr::null(),
                0,
                SKD_IRB_VOID,
                1,
                km.wg_x,
                km.wg_y,
                km.wg_z,
            )
        };
        if fn_id < 0 {
            return Err(format!("failed to begin compute kernel `{fname}`"));
        }

        self.scopes.clear();
        self.struct_scopes.clear();
        self.push_scope();
        self.current_ret_ty = ScalarTy::Void;
        self.terminated = false;
        self.loop_depth = 0;

        let _ = self.lower_expr(&f.body, None)?;
        if !self.terminated {
            unsafe { skd_irb_return(self.irb, 0, 0) };
        }

        self.pop_scope();
        unsafe { skd_irb_fn_end(self.irb) };
        Ok(())
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        if self.terminated {
            return Ok(());
        }
        match stmt.kind() {
            StmtKind::Let(let_stmt) => {
                let name = match let_stmt.left.kind() {
                    PatKind::Ident(id) => id.lexeme.clone(),
                    other => return Err(format!("unsupported let pattern `{other}` in GPU kernel")),
                };
                if let Some((sname, fields)) = self.struct_value(&let_stmt.right)? {
                    return self.declare_struct(&name, &sname, fields);
                }
                let expected = match &let_stmt.annotation {
                    Some(ann) => Some(parse_scalar_ann(ann)?),
                    None => None,
                };
                let (val, vty) = self.lower_expr(&let_stmt.right, expected)?;
                let final_ty = expected.unwrap_or(vty);
                let cval = self.convert(val, vty, final_ty)?;
                self.declare_local(name, final_ty, cval)?;
                Ok(())
            }
            StmtKind::Assignment(assign) => {
                // Target can be an ident (local variable) or storage buffer index `buf[idx]`.
                match assign.left.kind() {
                    ExprKind::Ident(id) if self.struct_type(&id.lexeme).is_some() => {
                        self.assign_struct(&id.lexeme, assign)
                    }
                    ExprKind::Ident(id) => {
                        let slot = self.lookup_local(&id.lexeme).ok_or_else(|| {
                            format!("cannot assign to unknown local variable `{}`", id.lexeme)
                        })?;
                        self.assign_local(slot, assign)
                    }
                    // r[impl bento.ecs.struct-fields]
                    ExprKind::Access(Access::Dot { .. }) => {
                        let path = dotted_path(&assign.left).ok_or_else(|| {
                            format!("unsupported assignment target `{}`", assign.left)
                        })?;
                        if self.struct_type(&path).is_some() {
                            return self.assign_struct(&path, assign);
                        }
                        let slot = self
                            .lookup_local(&path)
                            .ok_or_else(|| format!("cannot assign to unknown field `{path}`"))?;
                        self.assign_local(slot, assign)
                    }
                    ExprKind::Access(Access::Square { left, key, .. }) => {
                        let bname = left
                            .as_ident()
                            .ok_or_else(|| "storage store target must be a buffer parameter".to_string())?
                            .lexeme
                            .as_str();
                        let sb = self
                            .storage_params
                            .get(bname)
                            .cloned()
                            .ok_or_else(|| format!("unknown storage buffer `{bname}`"))?;
                        if sb.bits != 32 { return Err("packed storage columns are read-only".into()); }
                        let (idx_v, idx_t) = self.lower_expr(key, Some(ScalarTy::U32))?;
                        let idx_u32 = self.convert(idx_v, idx_t, ScalarTy::U32)?;
                        let ptr = unsafe {
                            skd_irb_storage_elem_ptr(
                                self.irb,
                                sb.global_id,
                                idx_u32,
                                sb.elem_ty.tag(),
                            )
                        };
                        let (rhs, rty) = self.lower_expr(&assign.right, Some(sb.elem_ty))?;
                        let rhs_c = self.convert(rhs, rty, sb.elem_ty)?;
                        let final_v = if assign.op == AssignmentOp::Identity {
                            rhs_c
                        } else {
                            let cur = unsafe { skd_irb_load(self.irb, ptr, sb.elem_ty.tag()) };
                            let op_tag = match assign.op {
                                AssignmentOp::PlusEqual => SKD_IRB_OP_ADD,
                                AssignmentOp::MinusEqual => SKD_IRB_OP_SUB,
                                AssignmentOp::StarEqual => SKD_IRB_OP_MUL,
                                AssignmentOp::SlashEqual | AssignmentOp::DivEqual => SKD_IRB_OP_DIV,
                                AssignmentOp::ModEqual => SKD_IRB_OP_REM,
                                AssignmentOp::AndEqual => SKD_IRB_OP_BAND,
                                AssignmentOp::OrEqual => SKD_IRB_OP_BOR,
                                AssignmentOp::XorEqual => SKD_IRB_OP_BXOR,
                                other => return Err(format!("unsupported assignment op `{other}`")),
                            };
                            unsafe {
                                skd_irb_binary(
                                    self.irb,
                                    op_tag,
                                    sb.elem_ty.tag(),
                                    sb.elem_ty.tag(),
                                    cur,
                                    rhs_c,
                                )
                            }
                        };
                        unsafe { skd_irb_store(self.irb, ptr, final_v) };
                        Ok(())
                    }
                    other => Err(format!("unsupported assignment target `{other}`")),
                }
            }
            StmtKind::Expr(e) => {
                let _ = self.lower_expr(e, None)?;
                Ok(())
            }
            StmtKind::Item(_) => Ok(()),
            other => Err(format!("unsupported statement `{other}` in Shokado IR lowering")),
        }
    }

    // Store `assign.right` into one scalar local, with its compound operator.
    fn assign_local(&mut self, slot: LocalSlot, assign: &Assignment) -> Result<(), String> {
        let (rhs, rty) = self.lower_expr(&assign.right, Some(slot.ty))?;
        let rhs_c = self.convert(rhs, rty, slot.ty)?;
        let new_val = if assign.op == AssignmentOp::Identity {
            rhs_c
        } else {
            let cur = unsafe { skd_irb_load(self.irb, slot.ptr, slot.ty.tag()) };
            let op_tag = match assign.op {
                AssignmentOp::PlusEqual => SKD_IRB_OP_ADD,
                AssignmentOp::MinusEqual => SKD_IRB_OP_SUB,
                AssignmentOp::StarEqual => SKD_IRB_OP_MUL,
                AssignmentOp::SlashEqual | AssignmentOp::DivEqual => SKD_IRB_OP_DIV,
                AssignmentOp::ModEqual => SKD_IRB_OP_REM,
                AssignmentOp::AndEqual => SKD_IRB_OP_BAND,
                AssignmentOp::OrEqual => SKD_IRB_OP_BOR,
                AssignmentOp::XorEqual => SKD_IRB_OP_BXOR,
                other => return Err(format!("unsupported assignment op `{other}`")),
            };
            unsafe { skd_irb_binary(self.irb, op_tag, slot.ty.tag(), slot.ty.tag(), cur, rhs_c) }
        };
        unsafe { skd_irb_store(self.irb, slot.ptr, new_val) };
        Ok(())
    }

    fn lower_expr(
        &mut self,
        expr: &Expr,
        expected: Option<ScalarTy>,
    ) -> Result<(SkdIrbVal, ScalarTy), String> {
        match expr.kind() {
            ExprKind::Grouping(g) => self.lower_expr(&g.inner, expected),

            ExprKind::Literal(lit) => match lit {
                Literal::True => Ok((unsafe { skd_irb_const_bool(self.irb, 1) }, ScalarTy::B32)),
                Literal::False => Ok((unsafe { skd_irb_const_bool(self.irb, 0) }, ScalarTy::B32)),
                Literal::Unit => Ok((0, ScalarTy::Void)),
                Literal::Int(n) => match expected {
                    Some(ScalarTy::U32) => {
                        Ok((unsafe { skd_irb_const_u32(self.irb, *n as u32) }, ScalarTy::U32))
                    }
                    Some(ScalarTy::F32) => {
                        Ok((unsafe { skd_irb_const_f32(self.irb, *n as f32) }, ScalarTy::F32))
                    }
                    _ => Ok((unsafe { skd_irb_const_i32(self.irb, *n as i32) }, ScalarTy::I32)),
                },
                Literal::Hex(h) => {
                    let s = h
                        .trim_start_matches("0x")
                        .trim_start_matches("0X")
                        .replace('_', "");
                    let u = u32::from_str_radix(&s, 16)
                        .map_err(|_| format!("invalid hex literal `{h}`"))?;
                    match expected {
                        Some(ScalarTy::I32) => {
                            Ok((unsafe { skd_irb_const_i32(self.irb, u as i32) }, ScalarTy::I32))
                        }
                        _ => Ok((unsafe { skd_irb_const_u32(self.irb, u) }, ScalarTy::U32)),
                    }
                }
                Literal::Float(f) => {
                    Ok((unsafe { skd_irb_const_f32(self.irb, *f as f32) }, ScalarTy::F32))
                }
                other => Err(format!("unsupported literal `{other}` in Shokado IR")),
            },

            ExprKind::Ident(id) => {
                if let Some(slot) = self.lookup_local(&id.lexeme) {
                    let v = unsafe { skd_irb_load(self.irb, slot.ptr, slot.ty.tag()) };
                    return Ok((v, slot.ty));
                }
                if let Some(uf) = self.uniform_params.get(&id.lexeme) {
                    let v = unsafe {
                        skd_irb_uniform_field_load(
                            self.irb,
                            uf.global_id,
                            uf.field_idx,
                            uf.ty.tag(),
                        )
                    };
                    return Ok((v, uf.ty));
                }
                if let (Some(lane), Some(sb)) = (self.lifted_lane, self.storage_params.get(&id.lexeme)) {
                    return Ok((sb.read(self.irb,lane), sb.elem_ty));
                }
                Err(format!("unknown identifier `{}` in Shokado IR lowering", id.lexeme))
            }

            // r[impl lina.array.lift]
            // f(g(buffer))[lane] passes only scalars to the helper calls.
            ExprKind::Access(Access::Square { left, key, .. }) if matches!(left.kind(), ExprKind::Call(_) | ExprKind::Evaluation(_) | ExprKind::Grouping(_) | ExprKind::Unary(_)) => {
                let (index, ty) = self.lower_expr(key, Some(ScalarTy::U32))?;
                let lane = self.convert(index, ty, ScalarTy::U32)?;
                let previous = self.lifted_lane.replace(lane);
                let result = self.lower_expr(left, expected);
                self.lifted_lane = previous;
                result
            }
            ExprKind::Access(Access::Square { left, key, .. }) => {
                let bname = left
                    .as_ident()
                    .ok_or_else(|| "indexing is only supported on storage buffer parameters".to_string())?
                    .lexeme
                    .as_str();
                let sb = self
                    .storage_params
                    .get(bname)
                    .cloned()
                    .ok_or_else(|| format!("unknown storage buffer `{bname}`"))?;
                let (idx_v, idx_t) = self.lower_expr(key, Some(ScalarTy::U32))?;
                let idx_u32 = self.convert(idx_v, idx_t, ScalarTy::U32)?;
                Ok((sb.read(self.irb,idx_u32), sb.elem_ty))
            }

            // r[impl bento.ecs.struct-fields]
            // `p.x` and `c.value.dt` read the scalar local of one field.
            ExprKind::Access(Access::Dot { .. }) => {
                let path = dotted_path(expr)
                    .ok_or_else(|| format!("unsupported field access `{expr}` in Shokado IR"))?;
                let slot = self
                    .lookup_local(&path)
                    .ok_or_else(|| format!("unknown field `{path}` in Shokado IR lowering"))?;
                let v = unsafe { skd_irb_load(self.irb, slot.ptr, slot.ty.tag()) };
                Ok((v, slot.ty))
            }

            ExprKind::Unary(u) => {
                let (rv, rt) = self.lower_expr(&u.right, expected)?;
                match u.op {
                    UnaryOp::Positive => Ok((rv, rt)),
                    UnaryOp::Negative => Ok((
                        unsafe { skd_irb_unary(self.irb, SKD_IRB_OP_NEG, rt.tag(), rt.tag(), rv) },
                        rt,
                    )),
                    UnaryOp::Not => {
                        let b = self.convert(rv, rt, ScalarTy::B32)?;
                        Ok((
                            unsafe {
                                skd_irb_unary(
                                    self.irb,
                                    SKD_IRB_OP_NOT,
                                    SKD_IRB_B32,
                                    SKD_IRB_B32,
                                    b,
                                )
                            },
                            ScalarTy::B32,
                        ))
                    }
                    UnaryOp::BitwiseNot => Ok((
                        unsafe {
                            skd_irb_unary(self.irb, SKD_IRB_OP_BNOT, rt.tag(), rt.tag(), rv)
                        },
                        rt,
                    )),
                }
            }

            ExprKind::Evaluation(ev) => {
                let (lv, lt, rv, rt) = self.lower_bin_operands(&ev.left, &ev.right, expected)?;
                let op_ty = self.unify_num_ty(lt, rt)?;
                let lc = self.convert(lv, lt, op_ty)?;
                let rc = self.convert(rv, rt, op_ty)?;
                let op_tag = match ev.op {
                    EvaluationOp::Plus => SKD_IRB_OP_ADD,
                    EvaluationOp::Minus => SKD_IRB_OP_SUB,
                    EvaluationOp::Multiply => SKD_IRB_OP_MUL,
                    EvaluationOp::Divide | EvaluationOp::Div | EvaluationOp::Obelus => {
                        SKD_IRB_OP_DIV
                    }
                    EvaluationOp::Modulo => SKD_IRB_OP_REM,
                    EvaluationOp::And => SKD_IRB_OP_BAND,
                    EvaluationOp::Or => SKD_IRB_OP_BOR,
                    EvaluationOp::Xor => SKD_IRB_OP_BXOR,
                    EvaluationOp::BitShiftLeft => SKD_IRB_OP_SHL,
                    EvaluationOp::BitShiftRight => SKD_IRB_OP_SHR,
                    other => return Err(format!("unsupported binary operator `{other}` in Shokado IR")),
                };
                if matches!(
                    ev.op,
                    EvaluationOp::Plus
                        | EvaluationOp::Minus
                        | EvaluationOp::Multiply
                        | EvaluationOp::Div
                        | EvaluationOp::Obelus
                        | EvaluationOp::Modulo
                ) && self.checked_op(expr.id()) == shared::CheckedOp::Proved
                {
                    self.proved_trap_count += 1;
                }
                let res = unsafe {
                    skd_irb_binary(self.irb, op_tag, op_ty.tag(), op_ty.tag(), lc, rc)
                };
                Ok((res, op_ty))
            }

            ExprKind::Equality(eq) => {
                let (lv, lt, rv, rt) = self.lower_bin_operands(&eq.left, &eq.right, None)?;
                let op_ty = self.unify_num_ty(lt, rt)?;
                let lc = self.convert(lv, lt, op_ty)?;
                let rc = self.convert(rv, rt, op_ty)?;
                let op_tag = match eq.op {
                    EqualityOp::Equal => SKD_IRB_OP_EQ,
                    EqualityOp::NotEqual => SKD_IRB_OP_NEQ,
                    EqualityOp::Less => SKD_IRB_OP_LT,
                    EqualityOp::LessOrEqual => SKD_IRB_OP_LEQ,
                    EqualityOp::Greater => SKD_IRB_OP_GT,
                    EqualityOp::GreaterOrEqual => SKD_IRB_OP_GEQ,
                };
                let res = unsafe {
                    skd_irb_binary(self.irb, op_tag, op_ty.tag(), SKD_IRB_B32, lc, rc)
                };
                Ok((res, ScalarTy::B32))
            }

            ExprKind::Logical(lg) => {
                let (lv, lt) = self.lower_expr(&lg.left, Some(ScalarTy::B32))?;
                let (rv, rt) = self.lower_expr(&lg.right, Some(ScalarTy::B32))?;
                let lb = self.convert(lv, lt, ScalarTy::B32)?;
                let rb = self.convert(rv, rt, ScalarTy::B32)?;
                let op_tag = match lg.op {
                    LogicalOp::And => SKD_IRB_OP_LAND,
                    LogicalOp::Or => SKD_IRB_OP_LOR,
                };
                let res = unsafe {
                    skd_irb_binary(self.irb, op_tag, SKD_IRB_B32, SKD_IRB_B32, lb, rb)
                };
                Ok((res, ScalarTy::B32))
            }

            ExprKind::Call(call) => self.lower_call(call),

            ExprKind::Block(blk) => {
                self.push_scope();
                for stmt in &blk.body {
                    self.lower_stmt(stmt)?;
                    if self.terminated {
                        break;
                    }
                }
                let res = if !self.terminated {
                    if let Some(ref y) = blk.yielded_expr {
                        self.lower_expr(y, expected)?
                    } else {
                        (0, ScalarTy::Void)
                    }
                } else {
                    (0, ScalarTy::Void)
                };
                self.pop_scope();
                Ok(res)
            }

            ExprKind::If(if_e) => {
                let (cv, ct) = self.lower_expr(&if_e.condition, Some(ScalarTy::B32))?;
                let cb = self.convert(cv, ct, ScalarTy::B32)?;

                if let Some(exp_ty) = expected.filter(|t| *t != ScalarTy::Void) {
                    // Expression-form `if`: allocate temp slot and store branch values.
                    let tmp = unsafe { skd_irb_alloca(self.irb, exp_ty.tag()) };
                    let base = unsafe { skd_irb_if_begin(self.irb, cb) };
                    self.terminated = false;
                    let (tv, tt) = self.lower_expr(&if_e.main_body, Some(exp_ty))?;
                    let then_term = self.terminated;
                    if !then_term {
                        if tt != ScalarTy::Void {
                            let tc = self.convert(tv, tt, exp_ty)?;
                            unsafe { skd_irb_store(self.irb, tmp, tc) };
                        }
                        unsafe { skd_irb_yield(self.irb) };
                    }
                    let mut else_term = false;
                    if let Some(ref els) = if_e.else_expr {
                        unsafe { skd_irb_if_else(self.irb, base) };
                        self.terminated = false;
                        let (ev, et) = self.lower_expr(els, Some(exp_ty))?;
                        else_term = self.terminated;
                        if !else_term {
                            if et != ScalarTy::Void {
                                let ec = self.convert(ev, et, exp_ty)?;
                                unsafe { skd_irb_store(self.irb, tmp, ec) };
                            }
                            unsafe { skd_irb_yield(self.irb) };
                        }
                    }
                    unsafe { skd_irb_if_end(self.irb) };
                    self.terminated = then_term && else_term;
                    if self.terminated {
                        Ok((0, ScalarTy::Void))
                    } else {
                        let loaded = unsafe { skd_irb_load(self.irb, tmp, exp_ty.tag()) };
                        Ok((loaded, exp_ty))
                    }
                } else {
                    let base = unsafe { skd_irb_if_begin(self.irb, cb) };
                    self.terminated = false;
                    let _ = self.lower_expr(&if_e.main_body, None)?;
                    let then_term = self.terminated;
                    if !then_term {
                        unsafe { skd_irb_yield(self.irb) };
                    }
                    let mut else_term = false;
                    if let Some(ref els) = if_e.else_expr {
                        unsafe { skd_irb_if_else(self.irb, base) };
                        self.terminated = false;
                        let _ = self.lower_expr(els, None)?;
                        else_term = self.terminated;
                        if !else_term {
                            unsafe { skd_irb_yield(self.irb) };
                        }
                    }
                    unsafe { skd_irb_if_end(self.irb) };
                    self.terminated = then_term && else_term;
                    Ok((0, ScalarTy::Void))
                }
            }

            ExprKind::While(w) => {
                let _ = unsafe { skd_irb_loop_begin(self.irb) };
                self.loop_depth += 1;
                self.terminated = false;

                let (cv, ct) = self.lower_expr(&w.header, Some(ScalarTy::B32))?;
                let cb = self.convert(cv, ct, ScalarTy::B32)?;
                let not_c = unsafe {
                    skd_irb_unary(self.irb, SKD_IRB_OP_NOT, SKD_IRB_B32, SKD_IRB_B32, cb)
                };
                let _ = unsafe { skd_irb_if_begin(self.irb, not_c) };
                unsafe { skd_irb_break(self.irb, 0) };
                unsafe { skd_irb_if_end(self.irb) };

                self.terminated = false;
                let _ = self.lower_expr(&w.body, None)?;
                if !self.terminated {
                    unsafe { skd_irb_continue(self.irb, 0) };
                }

                self.loop_depth -= 1;
                unsafe { skd_irb_loop_end(self.irb) };
                self.terminated = false;
                Ok((0, ScalarTy::Void))
            }

            ExprKind::Loop(l) => {
                let _ = unsafe { skd_irb_loop_begin(self.irb) };
                self.loop_depth += 1;
                self.terminated = false;
                let _ = self.lower_expr(&l.body, None)?;
                if !self.terminated {
                    unsafe { skd_irb_continue(self.irb, 0) };
                }
                self.loop_depth -= 1;
                unsafe { skd_irb_loop_end(self.irb) };
                self.terminated = false;
                Ok((0, ScalarTy::Void))
            }

            ExprKind::For(fl) => {
                let var_name = match fl.binding.kind() {
                    PatKind::Ident(id) => id.lexeme.clone(),
                    other => return Err(format!("unsupported for-loop pattern `{other}`")),
                };
                let ExprKind::Range(range) = fl.iterator.kind() else {
                    return Err("for-loops in Shokado kernels must iterate over a range `a..b` or `a..=b`".into());
                };
                let (sv, st, ev, et) = self.lower_bin_operands(&range.start, &range.end, None)?;
                let ity = self.unify_num_ty(st, et)?;
                let sc = self.convert(sv, st, ity)?;
                let ec = self.convert(ev, et, ity)?;

                self.push_scope();
                let iv_ptr = unsafe { skd_irb_alloca(self.irb, ity.tag()) };
                unsafe { skd_irb_store(self.irb, iv_ptr, sc) };
                let started_ptr = unsafe { skd_irb_alloca(self.irb, SKD_IRB_B32) };
                let c_false = unsafe { skd_irb_const_bool(self.irb, 0) };
                let c_true = unsafe { skd_irb_const_bool(self.irb, 1) };
                unsafe { skd_irb_store(self.irb, started_ptr, c_false) };

                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(var_name, LocalSlot { ptr: iv_ptr, ty: ity });
                }

                let _ = unsafe { skd_irb_loop_begin(self.irb) };
                self.loop_depth += 1;
                self.terminated = false;

                // On continue/subsequent iterations, advance iv by 1.
                let started = unsafe { skd_irb_load(self.irb, started_ptr, SKD_IRB_B32) };
                let _ = unsafe { skd_irb_if_begin(self.irb, started) };
                let cur_i = unsafe { skd_irb_load(self.irb, iv_ptr, ity.tag()) };
                let one = match ity {
                    ScalarTy::U32 => unsafe { skd_irb_const_u32(self.irb, 1) },
                    _ => unsafe { skd_irb_const_i32(self.irb, 1) },
                };
                let next_i = unsafe {
                    skd_irb_binary(self.irb, SKD_IRB_OP_ADD, ity.tag(), ity.tag(), cur_i, one)
                };
                unsafe { skd_irb_store(self.irb, iv_ptr, next_i) };
                unsafe { skd_irb_yield(self.irb) };
                unsafe { skd_irb_if_end(self.irb) };
                unsafe { skd_irb_store(self.irb, started_ptr, c_true) };

                // Check bound: break when !(i < end) or !(i <= end)
                let cur_i2 = unsafe { skd_irb_load(self.irb, iv_ptr, ity.tag()) };
                let cmp_op = if range.inclusive {
                    SKD_IRB_OP_GT
                } else {
                    SKD_IRB_OP_GEQ
                };
                let done = unsafe {
                    skd_irb_binary(self.irb, cmp_op, ity.tag(), SKD_IRB_B32, cur_i2, ec)
                };
                let _ = unsafe { skd_irb_if_begin(self.irb, done) };
                unsafe { skd_irb_break(self.irb, 0) };
                unsafe { skd_irb_if_end(self.irb) };

                self.terminated = false;
                let _ = self.lower_expr(&fl.body, None)?;
                if !self.terminated {
                    unsafe { skd_irb_continue(self.irb, 0) };
                }

                self.loop_depth -= 1;
                unsafe { skd_irb_loop_end(self.irb) };
                self.pop_scope();
                self.terminated = false;
                Ok((0, ScalarTy::Void))
            }

            ExprKind::Break(_) => {
                if self.loop_depth == 0 {
                    return Err("`break` outside loop".into());
                }
                unsafe { skd_irb_break(self.irb, 0) };
                self.terminated = true;
                Ok((0, ScalarTy::Void))
            }

            ExprKind::Continue(_) => {
                if self.loop_depth == 0 {
                    return Err("`continue` outside loop".into());
                }
                unsafe { skd_irb_continue(self.irb, 0) };
                self.terminated = true;
                Ok((0, ScalarTy::Void))
            }

            ExprKind::Return(r) => {
                if self.forbid_return {
                    return Err(
                        "a fused ECS system cannot `return` early; end its body with the value"
                            .into(),
                    );
                }
                if let Some(ref vexpr) = r.value {
                    let (v, vt) = self.lower_expr(vexpr, Some(self.current_ret_ty))?;
                    let cv = self.convert(v, vt, self.current_ret_ty)?;
                    unsafe { skd_irb_return(self.irb, 1, cv) };
                } else {
                    unsafe { skd_irb_return(self.irb, 0, 0) };
                }
                self.terminated = true;
                Ok((0, ScalarTy::Void))
            }

            other => Err(format!("unsupported expression `{other}` in Shokado IR lowering")),
        }
    }

    fn lower_bin_operands(
        &mut self,
        left: &Expr,
        right: &Expr,
        expected: Option<ScalarTy>,
    ) -> Result<(SkdIrbVal, ScalarTy, SkdIrbVal, ScalarTy), String> {
        // If one side is a plain integer literal and the other isn't, lower the non-literal
        // first so the literal inherits its exact type (e.g. `u32` vs `i32`).
        let left_is_lit = Self::is_untyped_int_literal(left).is_some();
        let right_is_lit = Self::is_untyped_int_literal(right).is_some();
        if left_is_lit && !right_is_lit {
            let (rv, rt) = self.lower_expr(right, expected)?;
            let (lv, lt) = self.lower_expr(left, Some(rt))?;
            Ok((lv, lt, rv, rt))
        } else if right_is_lit && !left_is_lit {
            let (lv, lt) = self.lower_expr(left, expected)?;
            let (rv, rt) = self.lower_expr(right, Some(lt))?;
            Ok((lv, lt, rv, rt))
        } else {
            let (lv, lt) = self.lower_expr(left, expected)?;
            let (rv, rt) = self.lower_expr(right, expected.or(Some(lt)))?;
            Ok((lv, lt, rv, rt))
        }
    }

    fn unify_num_ty(&self, a: ScalarTy, b: ScalarTy) -> Result<ScalarTy, String> {
        if a == b {
            return Ok(a);
        }
        match (a, b) {
            (ScalarTy::U32, ScalarTy::I32) | (ScalarTy::I32, ScalarTy::U32) => Ok(ScalarTy::U32),
            (ScalarTy::F32, ScalarTy::I32)
            | (ScalarTy::I32, ScalarTy::F32)
            | (ScalarTy::F32, ScalarTy::U32)
            | (ScalarTy::U32, ScalarTy::F32) => Ok(ScalarTy::F32),
            _ => Err(format!("incompatible operand types {a:?} and {b:?}")),
        }
    }

    fn lower_call(&mut self, call: &Call) -> Result<(SkdIrbVal, ScalarTy), String> {
        let callee = call
            .left
            .as_ident()
            .ok_or_else(|| format!("unsupported call target `{}` in Shokado IR", call.left))?
            .lexeme
            .as_str();

        // Built-in GPU intrinsics & casts
        match callee {
            "gpu_tid" => {
                return Ok((unsafe { skd_irb_dispatch_tid_x(self.irb) }, ScalarTy::U32));
            }
            "gpu_wg_id" => {
                return Ok((unsafe { skd_irb_wg_id_x(self.irb) }, ScalarTy::U32));
            }
            "gpu_lid" => {
                return Ok((unsafe { skd_irb_wg_local_idx(self.irb) }, ScalarTy::U32));
            }
            "gpu_num_wgs" => {
                return Ok((unsafe { skd_irb_wg_count_x(self.irb) }, ScalarTy::U32));
            }
            "u32" | "i32" | "int" | "f32" | "float" | "bool" => {
                if call.arguments.len() != 1 {
                    return Err(format!("cast `{callee}(...)` expects 1 argument"));
                }
                let target = match callee {
                    "u32" => ScalarTy::U32,
                    "i32" | "int" => ScalarTy::I32,
                    "f32" | "float" => ScalarTy::F32,
                    _ => ScalarTy::B32,
                };
                let (v, vt) = self.lower_expr(&call.arguments[0].value, Some(target))?;
                let c = self.convert(v, vt, target)?;
                return Ok((c, target));
            }
            "atomic_add" => {
                if call.arguments.len() != 3 {
                    return Err("atomic_add(buf, index, delta) expects 3 arguments".into());
                }
                let bname = call.arguments[0]
                    .value
                    .as_ident()
                    .ok_or_else(|| "atomic_add first argument must be a storage buffer parameter".to_string())?
                    .lexeme
                    .as_str();
                let sb = self
                    .storage_params
                    .get(bname)
                    .cloned()
                    .ok_or_else(|| format!("atomic_add: unknown storage buffer `{bname}`"))?;
                if sb.elem_ty != ScalarTy::U32 || sb.bits != 32 {
                    return Err("atomic_add currently requires a [u32] storage buffer".into());
                }
                let (idx_v, idx_t) =
                    self.lower_expr(&call.arguments[1].value, Some(ScalarTy::U32))?;
                let idx_u32 = self.convert(idx_v, idx_t, ScalarTy::U32)?;
                let (dv, dt) = self.lower_expr(&call.arguments[2].value, Some(ScalarTy::U32))?;
                let du32 = self.convert(dv, dt, ScalarTy::U32)?;
                let ptr = unsafe {
                    skd_irb_storage_elem_ptr(self.irb, sb.global_id, idx_u32, SKD_IRB_U32)
                };
                let old = unsafe { skd_irb_atomic_add_u32(self.irb, ptr, du32) };
                return Ok((old, ScalarTy::U32));
            }
            _ => {}
        }

        let sig = self
            .fns
            .get(callee)
            .cloned()
            .ok_or_else(|| format!("unknown function `{callee}` in Shokado IR lowering"))?;
        if call.arguments.len() != sig.param_tys.len() {
            return Err(format!(
                "function `{callee}` expects {} args, got {}",
                sig.param_tys.len(),
                call.arguments.len()
            ));
        }

        let mut arg_vals = Vec::with_capacity(call.arguments.len());
        for (arg, &pty) in call.arguments.iter().zip(sig.param_tys.iter()) {
            let (v, vt) = self.lower_expr(&arg.value, Some(pty))?;
            arg_vals.push(self.convert(v, vt, pty)?);
        }

        let res = unsafe {
            skd_irb_call(
                self.irb,
                sig.fn_id,
                arg_vals.as_ptr(),
                arg_vals.len(),
                sig.ret_ty.tag(),
            )
        };
        Ok((res, sig.ret_ty))
    }
}

// ---------------------------------------------------------------------------
// Callbacks & public Rust entrypoints
// ---------------------------------------------------------------------------
struct MimasCompileCollector {
    diagnostics: Vec<Diagnostic>,
    ir: String,
    entries: Vec<MimasKernelEntry>,
    native_blobs: HashMap<(String, String), Vec<u8>>,
    functions: Vec<serde_json::Value>,
}

unsafe extern "C" fn on_mimas_diag(
    udata: *mut c_void,
    severity: *const c_char,
    line: u32,
    col: u32,
    msg: *const c_char,
    msg_len: usize,
) {
    let c = &mut *(udata as *mut MimasCompileCollector);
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

unsafe extern "C" fn on_mimas_ir(udata: *mut c_void, text: *const c_char, len: usize) {
    let c = &mut *(udata as *mut MimasCompileCollector);
    if !text.is_null() && len > 0 {
        c.ir = String::from_utf8_lossy(slice::from_raw_parts(text as *const u8, len)).into_owned();
    }
}

unsafe extern "C" fn on_mimas_fn(udata: *mut c_void, meta_json: *const c_char, len: usize) {
    let c = &mut *(udata as *mut MimasCompileCollector);
    if !meta_json.is_null() && len > 0 {
        let s = String::from_utf8_lossy(slice::from_raw_parts(meta_json as *const u8, len));
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            c.functions.push(v);
        }
    }
}

unsafe extern "C" fn on_mimas_blob(
    udata: *mut c_void,
    entry_name: *const c_char,
    entry_name_len: usize,
    target: *const c_char,
    bytes: *const u8,
    len: usize,
) {
    let c = &mut *(udata as *mut MimasCompileCollector);
    let ename = String::from_utf8_lossy(slice::from_raw_parts(
        entry_name as *const u8,
        entry_name_len,
    ))
    .into_owned();
    let tname = CStr::from_ptr(target).to_string_lossy().into_owned();
    let data = if !bytes.is_null() && len > 0 {
        slice::from_raw_parts(bytes, len).to_vec()
    } else {
        Vec::new()
    };
    c.native_blobs.insert((ename, tname), data);
}

unsafe extern "C" fn on_mimas_spv(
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
    let c = &mut *(udata as *mut MimasCompileCollector);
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

    match spirv_to_wgsl_and_glsl(spv, &stage_s) {
        Ok((wgsl, _glsl, _glsl_err, mut bindings)) => {
            for b in &mut bindings {
                let bkind = if b.kind.starts_with("storage") {
                    "storage"
                } else {
                    b.kind.as_str()
                };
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
            c.entries.push(MimasKernelEntry {
                name,
                stage: stage_s,
                workgroup_size: [wg_x, wg_y, wg_z],
                wgsl,
                spirv_bytes: spv_len,
                air_bytes: 0,
                dxil_bytes: 0,
                air_blob: Vec::new(),
                dxil_blob: Vec::new(),
                bindings,
                column_formats: Vec::new(),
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

pub fn lower_lina_to_shokado(source: &str, name: &str) -> MimasLowerResult {
    lower_with(|lowerer| lowerer.lower_module(source, name))
}

// Lower with `lower`, then verify, optimize and emit every backend.
fn lower_with(lower: impl FnOnce(&mut Lowerer) -> Result<(), String>) -> MimasLowerResult {
    let mut collector = MimasCompileCollector {
        diagnostics: Vec::new(),
        ir: String::new(),
        entries: Vec::new(),
        native_blobs: HashMap::new(),
        functions: Vec::new(),
    };

    let irb = unsafe {
        skd_irb_new(
            on_mimas_diag,
            (&mut collector as *mut MimasCompileCollector) as *mut c_void,
        )
    };
    if irb.is_null() {
        return MimasLowerResult {
            ok: false,
            version: crate::shokado_version(),
            ir: String::new(),
            diagnostics: vec![Diagnostic {
                severity: "error".into(),
                line: 1,
                col: 1,
                message: "failed to initialize Shokado IR builder".into(),
            }],
            entries: Vec::new(),
            functions: Vec::new(),
            proved_trap_count: 0,
        };
    }
    let _guard = IrbGuard(irb);

    let mut lowerer = Lowerer::new(irb);
    if let Err(err) = lower(&mut lowerer) {
        collector.diagnostics.push(Diagnostic {
            severity: "error".into(),
            line: 1,
            col: 1,
            message: err,
        });
        return MimasLowerResult {
            ok: false,
            version: crate::shokado_version(),
            ir: String::new(),
            diagnostics: collector.diagnostics,
            entries: Vec::new(),
            functions: Vec::new(),
            proved_trap_count: 0,
        };
    }

    let rc = unsafe {
        skd_irb_finish_and_compile(
            irb,
            1, // optimize (mem2reg + constant folding + DCE)
            1, // also emit native Metal AIR & Windows DXIL!
            on_mimas_ir,
            on_mimas_spv,
            on_mimas_blob,
            on_mimas_fn,
            (&mut collector as *mut MimasCompileCollector) as *mut c_void,
        )
    };

    for entry in &mut collector.entries {
        entry.column_formats = lowerer.column_formats.remove(&entry.name).unwrap_or_default();
        if let Some(blob) = collector
            .native_blobs
            .remove(&(entry.name.clone(), "air".to_string()))
        {
            entry.air_bytes = blob.len();
            entry.air_blob = blob;
        }
        if let Some(blob) = collector
            .native_blobs
            .remove(&(entry.name.clone(), "dxil".to_string()))
        {
            entry.dxil_bytes = blob.len();
            entry.dxil_blob = blob;
        }
    }

    let has_err = collector.diagnostics.iter().any(|d| d.severity == "error");
    MimasLowerResult {
        ok: rc == 0 && !has_err,
        version: crate::shokado_version(),
        ir: collector.ir,
        diagnostics: collector.diagnostics,
        entries: collector.entries,
        functions: collector.functions,
        proved_trap_count: lowerer.proved_trap_count,
    }
}

pub fn eval_lina_shokado_vm(source: &str, fn_name: &str, args_json: &str) -> EvalVmResult {
    eval_with(fn_name, args_json, |lowerer| {
        lowerer.lower_module(source, "kernel.mim")
    })
}

// Lower with `lower`, then run `fn_name` on the checked CPU VM.
fn eval_with(
    fn_name: &str,
    args_json: &str,
    lower: impl FnOnce(&mut Lowerer) -> Result<(), String>,
) -> EvalVmResult {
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

    let irb = unsafe {
        skd_irb_new(
            on_diag_eval,
            (&mut collector as *mut EvalCollector) as *mut c_void,
        )
    };
    if irb.is_null() {
        return EvalVmResult {
            ok: false,
            value: None,
            ty: None,
            steps_used: 0,
            diagnostics: vec![Diagnostic {
                severity: "error".into(),
                line: 1,
                col: 1,
                message: "failed to initialize Shokado IR builder".into(),
            }],
            };
    }
    let _guard = IrbGuard(irb);

    let mut lowerer = Lowerer::new(irb);
    if let Err(err) = lower(&mut lowerer) {
        collector.diagnostics.push(Diagnostic {
            severity: "error".into(),
            line: 1,
            col: 1,
            message: err,
        });
        return EvalVmResult {
            ok: false,
            value: None,
            ty: None,
            steps_used: 0,
            diagnostics: collector.diagnostics,
        };
    }

    let rc = unsafe {
        skd_irb_finish_and_eval_vm(
            irb,
            fn_name.as_ptr() as *const c_char,
            fn_name.len(),
            lanes.as_ptr(),
            kinds.as_ptr(),
            lanes.len(),
            1 << 20,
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
