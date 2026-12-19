//! ECS schedule waves -> fused Shokado compute kernels.
//!
//! `ecs-gpu-kit.lina` plans a schedule and writes a fuse spec: for each
//! kernel, the systems in program order, the SoA columns, the presence masks
//! and the resource fields to bake. This pass inlines those systems, written
//! as ordinary Lina functions, into one compute kernel per spec entry:
//!
//! ```text
//! fn gravity(v: inout Vel, c: Res<Clock>) { v.dy += 9.8 * c.value.dt }
//! fn integrate(p: Pos, v: Vel, c: Res<Clock>) -> Pos {
//!     Pos { x = p.x + v.dx * c.value.dt, y = p.y + v.dy * c.value.dt }
//! }
//! ```
//!
//! Each thread loads its entity's columns once into scalar locals (`p.x`),
//! runs every system in order on those locals, and stores each written column
//! once. Middle values never go back to memory between systems. The result
//! goes through `skd_ir_verify` and `skd_opt` like any `@kernel`, so it emits
//! SPIR-V -> WGSL, Metal AIR and DXIL. For each written column the pass also
//! emits a pure lane function, `<kernel>__<column>`, that the checked CPU VM
//! can run on scalar inputs.

use std::collections::HashMap;
use std::ffi::c_char;

use parse::components::Annotation;
use parse::expr::{Access, Expr, ExprKind, Literal};
use parse::item::{FieldKey, Function, ItemKind};
use parse::lex::{Lexer, TyKw};
use parse::stmt::{Assignment, AssignmentOp, StmtKind};
use parse::Parser;
use serde::Deserialize;

use super::{
    eval_with, lower_with, parse_scalar_ann, LocalSlot, Lowerer, MimasLowerResult, ScalarTy,
    SkdIrbVal, StorageBinding, UniformField,
};
use super::{
    skd_irb_alloca, skd_irb_binary, skd_irb_bind_storage, skd_irb_bind_uniform_struct,
    skd_irb_const_f32, skd_irb_const_i32, skd_irb_const_u32, skd_irb_dispatch_tid_x,
    skd_irb_fn_begin, skd_irb_fn_end, skd_irb_if_begin, skd_irb_if_end, skd_irb_load,
    skd_irb_param, skd_irb_return, skd_irb_storage_elem_ptr, skd_irb_store,
    skd_irb_uniform_field_load, skd_irb_yield,
};
use super::{
    SKD_IRB_B32, SKD_IRB_OP_BAND, SKD_IRB_OP_EQ, SKD_IRB_OP_LAND, SKD_IRB_OP_LT, SKD_IRB_U32,
    SKD_IRB_VOID,
};
use crate::EvalVmResult;

// ---------------------------------------------------------------------------
// The fuse spec, as `fuse_spec` in ecs-gpu-kit.lina writes it
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Deserialize)]
pub struct EcsFuseSpec {
    pub kernels: Vec<EcsKernelSpec>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EcsKernelSpec {
    pub name: String,
    #[serde(default = "default_workgroup")]
    pub workgroup: u32,
    pub systems: Vec<EcsSystemSpec>,
    pub columns: Vec<EcsColumnSpec>,
    #[serde(default)]
    pub constants: Vec<EcsBake>,
    #[serde(default)]
    pub has_mask: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EcsSystemSpec {
    pub name: String,
    #[serde(default)]
    pub with_bits: u32,
    #[serde(default)]
    pub without_bits: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EcsColumnSpec {
    pub component: String,
    pub field: String,
    #[serde(default)]
    pub write: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EcsBake {
    pub res: String,
    pub field: String,
    pub value: f64,
}

fn default_workgroup() -> u32 {
    256
}

/// The storage buffer of one component field. `ecs-gpu-kit.lina` `column`
/// makes the same name, and the runtime binds buffers by it.
pub fn column_name(component: &str, field: &str) -> String {
    format!("{}_{field}", component.to_lowercase())
}

/// The uniform field of one live resource field.
pub fn uniform_name(res: &str, field: &str) -> String {
    format!("{}_{field}", res.to_lowercase())
}

/// The pure lane function the checked CPU VM runs for one written column.
pub fn lane_fn_name(kernel: &str, column: &str) -> String {
    format!("{kernel}__{column}")
}

/// `p`, `p.x` or `c.value.dt` as one dotted name. `None` for anything else.
pub(super) fn dotted_path(expr: &Expr) -> Option<String> {
    match expr.kind() {
        ExprKind::Ident(id) => Some(id.lexeme.clone()),
        ExprKind::Grouping(g) => dotted_path(&g.inner),
        ExprKind::Access(Access::Dot { left, right, .. }) => {
            let head = dotted_path(left)?;
            let field = right.as_ident()?;
            Some(format!("{head}.{}", field.lexeme))
        }
        _ => None,
    }
}

// Struct field lanes. A float with a unit (`px`, `px/s`) is an f32 lane: the
// checker has proved the units before the page reaches the GPU.
fn field_lane(ann: &Annotation, struct_names: &[String]) -> Option<ScalarTy> {
    match ann {
        Annotation::Quantity(_) => Some(ScalarTy::F32),
        Annotation::Kw(TyKw::Bool) => None,
        Annotation::Ty(id) if struct_names.contains(&id.lexeme) => None,
        Annotation::Ty(id) => match parse_scalar_ann(ann) {
            Ok(ScalarTy::Void) | Ok(ScalarTy::B32) => None,
            Ok(ty) => Some(ty),
            Err(_) if id.lexeme.starts_with(|c: char| c.is_ascii_lowercase()) => {
                Some(ScalarTy::F32)
            }
            Err(_) => None,
        },
        other => match parse_scalar_ann(other) {
            Ok(ScalarTy::Void) | Ok(ScalarTy::B32) | Err(_) => None,
            Ok(ty) => Some(ty),
        },
    }
}

// A scalar helper (`fn clamp01(x: float) -> float`) lowers as a pure function
// that systems can call.
fn is_scalar_fn(f: &Function) -> bool {
    f.parameters.iter().all(|p| match &p.annotation {
        Some(Annotation::Array(..)) | Some(Annotation::Inout(..)) | None => false,
        Some(ann) => parse_scalar_ann(ann).is_ok(),
    }) && f
        .return_type
        .as_ref()
        .map_or(true, |ann| parse_scalar_ann(ann).is_ok())
}

fn res_type(ann: &Annotation) -> Option<String> {
    match ann {
        Annotation::Applied(path, args)
            if path.last().map(|i| i.lexeme.as_str()) == Some("Res") =>
        {
            match args.first() {
                Some(Annotation::Ty(id)) => Some(id.lexeme.clone()),
                _ => None,
            }
        }
        _ => None,
    }
}

fn param_name(f: &Function, index: usize) -> Result<String, String> {
    f.parameters[index]
        .left
        .as_ident()
        .map(|id| id.lexeme.clone())
        .ok_or_else(|| {
            format!(
                "system `{}`: only plain parameter names lower to the GPU",
                f.name.lexeme
            )
        })
}

/// Per-thread register state: each component's fields, in declaration order.
type Fields = Vec<(String, LocalSlot)>;

// A struct value: its type name and one (field, value, type) per field.
type StructValue = (String, Vec<(String, SkdIrbVal, ScalarTy)>);

impl Lowerer {
    // -----------------------------------------------------------------------
    // Struct locals
    // -----------------------------------------------------------------------
    pub(super) fn struct_type(&self, path: &str) -> Option<String> {
        self.struct_scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(path).cloned())
    }

    fn bind_slot(&mut self, name: String, slot: LocalSlot) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, slot);
        }
    }

    fn bind_struct_type(&mut self, name: &str, sname: &str) {
        if let Some(scope) = self.struct_scopes.last_mut() {
            scope.insert(name.to_string(), sname.to_string());
        }
    }

    fn fresh_slot(&mut self, ty: ScalarTy, value: SkdIrbVal) -> LocalSlot {
        let ptr = unsafe { skd_irb_alloca(self.irb, ty.tag()) };
        unsafe { skd_irb_store(self.irb, ptr, value) };
        LocalSlot { ptr, ty }
    }

    fn load_slot(&self, slot: &LocalSlot) -> SkdIrbVal {
        unsafe { skd_irb_load(self.irb, slot.ptr, slot.ty.tag()) }
    }

    pub(super) fn declare_struct(
        &mut self,
        name: &str,
        sname: &str,
        fields: Vec<(String, SkdIrbVal, ScalarTy)>,
    ) -> Result<(), String> {
        for (field, value, ty) in fields {
            self.declare_local(format!("{name}.{field}"), ty, value)?;
        }
        self.bind_struct_type(name, sname);
        Ok(())
    }

    // r[impl bento.ecs.struct-fields]
    /// The fields of a struct literal or of a struct local, as SSA values.
    /// `Ok(None)` when `expr` is not a struct value, so a scalar lowers as before.
    pub(super) fn struct_value(&mut self, expr: &Expr) -> Result<Option<StructValue>, String> {
        match expr.kind() {
            ExprKind::Grouping(g) => self.struct_value(&g.inner),
            ExprKind::Literal(Literal::Struct(lit)) => {
                let Some(sname) = lit.name.as_ident().map(|id| id.lexeme.clone()) else {
                    return Ok(None);
                };
                let decl = self
                    .structs
                    .get(&sname)
                    .cloned()
                    .ok_or_else(|| format!("struct `{sname}` has no flat GPU layout"))?;
                let base =
                    match &lit.base {
                        Some(b) => Some(dotted_path(b).ok_or_else(|| {
                            format!("`..{b}` must name a struct local on the GPU")
                        })?),
                        None => None,
                    };
                let mut out = Vec::with_capacity(decl.len());
                for (field, ty) in decl {
                    let given = lit
                        .fields
                        .iter()
                        .find(|(key, _)| matches!(key, FieldKey::Ident(id) if id.lexeme == field));
                    let (value, vty) = if let Some((_, e)) = given {
                        self.lower_expr(e, Some(ty))?
                    } else if let Some(b) = &base {
                        let slot = self
                            .lookup_local(&format!("{b}.{field}"))
                            .ok_or_else(|| format!("unknown field `{b}.{field}`"))?;
                        (self.load_slot(&slot), slot.ty)
                    } else {
                        return Err(format!("`{sname}` literal is missing field `{field}`"));
                    };
                    let value = self.convert(value, vty, ty)?;
                    out.push((field, value, ty));
                }
                Ok(Some((sname, out)))
            }
            ExprKind::Ident(_) | ExprKind::Access(Access::Dot { .. }) => {
                let Some(path) = dotted_path(expr) else {
                    return Ok(None);
                };
                let Some(sname) = self.struct_type(&path) else {
                    return Ok(None);
                };
                let decl = self.structs.get(&sname).cloned().unwrap_or_default();
                let mut out = Vec::with_capacity(decl.len());
                for (field, _) in decl {
                    let slot = self
                        .lookup_local(&format!("{path}.{field}"))
                        .ok_or_else(|| format!("unknown field `{path}.{field}`"))?;
                    out.push((field, self.load_slot(&slot), slot.ty));
                }
                Ok(Some((sname, out)))
            }
            _ => Ok(None),
        }
    }

    /// `p = Pos { .. }` stores every field of `p`.
    pub(super) fn assign_struct(&mut self, path: &str, assign: &Assignment) -> Result<(), String> {
        if assign.op != AssignmentOp::Identity {
            return Err(format!("`{path}` is a struct; assign it with `=`"));
        }
        let expected = self.struct_type(path).unwrap_or_default();
        let (sname, fields) = self
            .struct_value(&assign.right)?
            .ok_or_else(|| format!("`{path}` needs a `{expected}` value"))?;
        if sname != expected {
            return Err(format!("`{path}` is a `{expected}`, not a `{sname}`"));
        }
        for (field, value, ty) in fields {
            let slot = self
                .lookup_local(&format!("{path}.{field}"))
                .ok_or_else(|| format!("unknown field `{path}.{field}`"))?;
            let value = self.convert(value, ty, slot.ty)?;
            unsafe { skd_irb_store(self.irb, slot.ptr, value) };
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Module
    // -----------------------------------------------------------------------
    fn lower_ecs_module(&mut self, src: &str, spec: &EcsFuseSpec) -> Result<(), String> {
        let (ast, errors) = Parser::new(Lexer::new(src, 0, "systems.lina".into())).into_ast();
        let real_errors: Vec<String> = errors
            .iter()
            .filter(
                |e| match e.downcast_ref::<parse::errors::UnknownAttribute>() {
                    Some(ua) => !matches!(
                        ua.name.as_str(),
                        "kernel" | "compute" | "with" | "without" | "changed" | "added"
                    ),
                    None => true,
                },
            )
            .map(|e| format!("{e}"))
            .collect();
        if !real_errors.is_empty() {
            return Err(format!("Lina parse error: {}", real_errors.join("; ")));
        }

        let mut struct_names = Vec::new();
        let mut fns: HashMap<String, &Function> = HashMap::new();
        for stmt in ast.own_stmts() {
            if let StmtKind::Item(item) = stmt.kind() {
                match item.kind() {
                    ItemKind::Struct(st) => struct_names.push(st.name.lexeme.clone()),
                    ItemKind::Function(f) => {
                        fns.insert(f.name.lexeme.clone(), f);
                    }
                    _ => {}
                }
            }
        }
        for stmt in ast.own_stmts() {
            if let StmtKind::Item(item) = stmt.kind() {
                if let ItemKind::Struct(st) = item.kind() {
                    let mut fields = Vec::new();
                    for f in &st.fields {
                        let (FieldKey::Ident(id), Some(ty)) =
                            (&f.name, field_lane(&f.annotation, &struct_names))
                        else {
                            fields.clear();
                            break;
                        };
                        fields.push((id.lexeme.clone(), ty));
                    }
                    if !fields.is_empty() {
                        self.structs.insert(st.name.lexeme.clone(), fields);
                    }
                }
            }
        }

        let systems: Vec<&str> = spec
            .kernels
            .iter()
            .flat_map(|k| k.systems.iter().map(|s| s.name.as_str()))
            .collect();
        let mut helpers: Vec<&Function> = fns
            .values()
            .copied()
            .filter(|f| !systems.contains(&f.name.lexeme.as_str()) && is_scalar_fn(f))
            .collect();
        helpers.sort_by(|a, b| a.name.lexeme.cmp(&b.name.lexeme));
        for f in helpers {
            self.lower_pure_fn(f)?;
        }

        let mut next_storage = 0;
        let mut next_uniform = 0;
        for k in &spec.kernels {
            let order: Vec<&Function> = k
                .systems
                .iter()
                .map(|s| {
                    fns.get(&s.name)
                        .copied()
                        .ok_or_else(|| format!("kernel `{}`: no system `{}`", k.name, s.name))
                })
                .collect::<Result<_, _>>()?;
            self.lower_ecs_kernel(k, &order, &mut next_storage, &mut next_uniform)?;
            for col in k.columns.iter().filter(|c| c.write) {
                self.lower_ecs_lane(k, &order, &column_name(&col.component, &col.field))?;
            }
        }
        Ok(())
    }

    // The type of each column, from the struct declarations.
    fn column_ty(&self, col: &EcsColumnSpec) -> Result<ScalarTy, String> {
        self.structs
            .get(&col.component)
            .and_then(|fields| fields.iter().find(|(name, _)| *name == col.field))
            .map(|(_, ty)| *ty)
            .ok_or_else(|| format!("`{}.{}` is not a flat GPU field", col.component, col.field))
    }

    // r[impl bento.ecs.specialize]
    /// The fields of every resource the systems read, each either baked as a
    /// constant or live as a uniform field: (res, field, type, baked value).
    fn res_fields(
        &self,
        k: &EcsKernelSpec,
        order: &[&Function],
    ) -> Result<Vec<(String, String, ScalarTy, Option<f64>)>, String> {
        let mut out: Vec<(String, String, ScalarTy, Option<f64>)> = Vec::new();
        for f in order {
            for p in &f.parameters {
                let Some(res) = p.annotation.as_ref().and_then(res_type) else {
                    continue;
                };
                if out.iter().any(|(r, ..)| *r == res) {
                    continue;
                }
                let fields = self
                    .structs
                    .get(&res)
                    .ok_or_else(|| format!("resource `{res}` has no flat GPU layout"))?;
                for (field, ty) in fields {
                    let baked = k
                        .constants
                        .iter()
                        .find(|b| b.res == res && b.field == *field)
                        .map(|b| b.value);
                    out.push((res.clone(), field.clone(), *ty, baked));
                }
            }
        }
        Ok(out)
    }

    fn constant(&self, ty: ScalarTy, value: f64) -> SkdIrbVal {
        unsafe {
            match ty {
                ScalarTy::U32 => skd_irb_const_u32(self.irb, value as u32),
                ScalarTy::I32 => skd_irb_const_i32(self.irb, value as i32),
                _ => skd_irb_const_f32(self.irb, value as f32),
            }
        }
    }

    // -----------------------------------------------------------------------
    // The kernel
    // -----------------------------------------------------------------------
    // r[impl bento.ecs.wave-fusion]
    fn lower_ecs_kernel(
        &mut self,
        k: &EcsKernelSpec,
        order: &[&Function],
        next_storage: &mut u32,
        next_uniform: &mut u32,
    ) -> Result<(), String> {
        self.storage_params.clear();
        self.uniform_params.clear();

        let mut columns: Vec<(String, StorageBinding, bool, String, String)> = Vec::new();
        for col in &k.columns {
            let ty = self.column_ty(col)?;
            let name = column_name(&col.component, &col.field);
            let gid = self.bind_storage(&name, ty, next_storage)?;
            columns.push((
                name,
                StorageBinding {
                    global_id: gid,
                    elem_ty: ty,
                    bits: 32,
                },
                col.write,
                col.component.clone(),
                col.field.clone(),
            ));
        }
        let mask = if k.has_mask {
            let gid = self.bind_storage("ecs_mask", ScalarTy::U32, next_storage)?;
            Some(StorageBinding {
                global_id: gid,
                elem_ty: ScalarTy::U32,
                bits: 32,
            })
        } else {
            None
        };

        // The uniform block: the entity count, then each live resource field.
        let res = self.res_fields(k, order)?;
        let mut uniforms: Vec<(String, ScalarTy)> = vec![("n".into(), ScalarTy::U32)];
        for (r, field, ty, baked) in &res {
            if baked.is_none() {
                uniforms.push((uniform_name(r, field), *ty));
            }
        }
        let uname = format!("{}_params", k.name);
        let fptrs: Vec<*const c_char> = uniforms
            .iter()
            .map(|(n, _)| n.as_ptr() as *const c_char)
            .collect();
        let flens: Vec<usize> = uniforms.iter().map(|(n, _)| n.len()).collect();
        let ftys: Vec<u32> = uniforms.iter().map(|(_, t)| t.tag()).collect();
        let ugid = unsafe {
            skd_irb_bind_uniform_struct(
                self.irb,
                uname.as_ptr() as *const c_char,
                uname.len(),
                *next_uniform,
                fptrs.as_ptr(),
                flens.as_ptr(),
                ftys.as_ptr(),
                uniforms.len(),
            )
        };
        *next_uniform += 1;
        if ugid < 0 {
            return Err(format!(
                "failed to bind the uniform block of kernel `{}`",
                k.name
            ));
        }
        for (i, (n, t)) in uniforms.iter().enumerate() {
            self.uniform_params.insert(
                n.clone(),
                UniformField {
                    global_id: ugid,
                    field_idx: i as u32,
                    ty: *t,
                },
            );
        }

        let fn_id = unsafe {
            skd_irb_fn_begin(
                self.irb,
                k.name.as_ptr() as *const c_char,
                k.name.len(),
                std::ptr::null(),
                0,
                SKD_IRB_VOID,
                1,
                k.workgroup.max(1),
                1,
                1,
            )
        };
        if fn_id < 0 {
            return Err(format!("failed to begin fused kernel `{}`", k.name));
        }
        self.begin_body(ScalarTy::Void);

        // Every storage access below is `column[i]` under `i < n`, and the
        // runtime sizes each column to `n`, so a fused kernel has no index
        // the VM must bound.
        let i = unsafe { skd_irb_dispatch_tid_x(self.irb) };
        let n = self.uniform("n")?;
        let in_range =
            unsafe { skd_irb_binary(self.irb, SKD_IRB_OP_LT, SKD_IRB_U32, SKD_IRB_B32, i, n) };
        let _ = unsafe { skd_irb_if_begin(self.irb, in_range) };

        let mut comps: HashMap<String, Fields> = HashMap::new();
        for (_, sb, _, component, field) in &columns {
            let value = sb.read(self.irb, i);
            let slot = self.fresh_slot(sb.elem_ty, value);
            comps
                .entry(component.clone())
                .or_default()
                .push((field.clone(), slot));
        }
        let mask_slot = match &mask {
            Some(sb) => {
                let value = sb.read(self.irb, i);
                Some(self.fresh_slot(ScalarTy::U32, value))
            }
            None => None,
        };
        let mut res_slots: HashMap<String, Fields> = HashMap::new();
        for (r, field, ty, baked) in &res {
            let value = match baked {
                Some(v) => self.constant(*ty, *v),
                None => self.uniform(&uniform_name(r, field))?,
            };
            let slot = self.fresh_slot(*ty, value);
            res_slots
                .entry(r.clone())
                .or_default()
                .push((field.clone(), slot));
        }

        for (f, sys) in order.iter().zip(&k.systems) {
            self.inline_system(f, sys, &comps, &res_slots, mask_slot.as_ref())?;
        }

        for (_, sb, write, component, field) in &columns {
            if !*write {
                continue;
            }
            let slot = comps[component]
                .iter()
                .find(|(name, _)| name == field)
                .map(|(_, slot)| slot.clone())
                .ok_or_else(|| format!("lost column `{component}.{field}`"))?;
            let value = self.load_slot(&slot);
            unsafe {
                let ptr = skd_irb_storage_elem_ptr(self.irb, sb.global_id, i, sb.elem_ty.tag());
                skd_irb_store(self.irb, ptr, value);
            }
        }

        unsafe { skd_irb_yield(self.irb) };
        unsafe { skd_irb_if_end(self.irb) };
        unsafe { skd_irb_return(self.irb, 0, 0) };
        self.pop_scope();
        unsafe { skd_irb_fn_end(self.irb) };
        Ok(())
    }

    fn bind_storage(&mut self, name: &str, ty: ScalarTy, next: &mut u32) -> Result<i32, String> {
        let gid = unsafe {
            skd_irb_bind_storage(
                self.irb,
                name.as_ptr() as *const c_char,
                name.len(),
                *next,
                ty.tag(),
            )
        };
        *next += 1;
        if gid < 0 {
            return Err(format!("failed to bind storage column `{name}`"));
        }
        Ok(gid)
    }

    fn uniform(&self, name: &str) -> Result<SkdIrbVal, String> {
        let uf = self
            .uniform_params
            .get(name)
            .ok_or_else(|| format!("no uniform field `{name}`"))?;
        Ok(
            unsafe {
                skd_irb_uniform_field_load(self.irb, uf.global_id, uf.field_idx, uf.ty.tag())
            },
        )
    }

    fn begin_body(&mut self, ret: ScalarTy) {
        self.scopes.clear();
        self.struct_scopes.clear();
        self.push_scope();
        self.current_ret_ty = ret;
        self.terminated = false;
        self.loop_depth = 0;
    }

    // -----------------------------------------------------------------------
    // The lane function the checked CPU VM runs
    // -----------------------------------------------------------------------
    // r[impl bento.ecs.vm-check]
    /// `fn <kernel>__<column>(columns.., mask?, live uniforms..) -> T` runs every
    /// system of the kernel on one entity's values and returns one written
    /// column. Its body is the kernel body, so a fault the VM finds here (a
    /// division by zero, an uninitialized read, a runaway loop) is a fault of
    /// the kernel on that lane.
    fn lower_ecs_lane(
        &mut self,
        k: &EcsKernelSpec,
        order: &[&Function],
        target: &str,
    ) -> Result<(), String> {
        self.storage_params.clear();
        self.uniform_params.clear();
        let res = self.res_fields(k, order)?;
        let mut params: Vec<ScalarTy> = Vec::new();
        for col in &k.columns {
            params.push(self.column_ty(col)?);
        }
        if k.has_mask {
            params.push(ScalarTy::U32);
        }
        for (_, _, ty, baked) in &res {
            if baked.is_none() {
                params.push(*ty);
            }
        }
        let target_col = k
            .columns
            .iter()
            .find(|c| column_name(&c.component, &c.field) == target)
            .ok_or_else(|| format!("kernel `{}` has no column `{target}`", k.name))?;
        let ret = self.column_ty(target_col)?;
        let name = lane_fn_name(&k.name, target);
        let tags: Vec<u32> = params.iter().map(|t| t.tag()).collect();
        let fn_id = unsafe {
            skd_irb_fn_begin(
                self.irb,
                name.as_ptr() as *const c_char,
                name.len(),
                tags.as_ptr(),
                tags.len(),
                ret.tag(),
                0,
                0,
                0,
                0,
            )
        };
        if fn_id < 0 {
            return Err(format!("failed to begin lane function `{name}`"));
        }
        self.begin_body(ret);

        let mut next = 0u32;
        let mut param = |lowerer: &mut Lowerer, ty: ScalarTy| {
            let value = unsafe { skd_irb_param(lowerer.irb, next) };
            next += 1;
            lowerer.fresh_slot(ty, value)
        };
        let mut comps: HashMap<String, Fields> = HashMap::new();
        for (col, ty) in k.columns.iter().zip(params.clone()) {
            let slot = param(self, ty);
            comps
                .entry(col.component.clone())
                .or_default()
                .push((col.field.clone(), slot));
        }
        let mask_slot = if k.has_mask {
            Some(param(self, ScalarTy::U32))
        } else {
            None
        };
        let mut res_slots: HashMap<String, Fields> = HashMap::new();
        for (r, field, ty, baked) in &res {
            let slot = match baked {
                Some(v) => {
                    let value = self.constant(*ty, *v);
                    self.fresh_slot(*ty, value)
                }
                None => param(self, *ty),
            };
            res_slots
                .entry(r.clone())
                .or_default()
                .push((field.clone(), slot));
        }

        for (f, sys) in order.iter().zip(&k.systems) {
            self.inline_system(f, sys, &comps, &res_slots, mask_slot.as_ref())?;
        }
        let slot = comps[&target_col.component]
            .iter()
            .find(|(field, _)| *field == target_col.field)
            .map(|(_, slot)| slot.clone())
            .ok_or_else(|| format!("lost column `{target}`"))?;
        let value = self.load_slot(&slot);
        unsafe { skd_irb_return(self.irb, 1, value) };
        self.pop_scope();
        unsafe { skd_irb_fn_end(self.irb) };
        self.fns.insert(
            name,
            super::FnSig {
                fn_id,
                param_tys: params,
                ret_ty: ret,
            },
        );
        Ok(())
    }

    // -----------------------------------------------------------------------
    // One system, inlined
    // -----------------------------------------------------------------------
    // r[impl bento.ecs.wave-fusion]
    /// An `inout` component aliases the thread's register slots, so an edit is
    /// visible to the next system with no store. A by-value component is a
    /// copy. `Res<T>` reads the baked or live resource fields. A returned
    /// component replaces the slots after the body ends.
    fn inline_system(
        &mut self,
        f: &Function,
        sys: &EcsSystemSpec,
        comps: &HashMap<String, Fields>,
        res: &HashMap<String, Fields>,
        mask: Option<&LocalSlot>,
    ) -> Result<(), String> {
        let fname = f.name.lexeme.clone();
        let gated = mask.is_some() && (sys.with_bits != 0 || sys.without_bits != 0);
        if gated {
            let m = self.load_slot(mask.expect("gated implies a mask"));
            let cond = unsafe {
                let with = skd_irb_const_u32(self.irb, sys.with_bits);
                let has =
                    skd_irb_binary(self.irb, SKD_IRB_OP_BAND, SKD_IRB_U32, SKD_IRB_U32, m, with);
                let ok_with =
                    skd_irb_binary(self.irb, SKD_IRB_OP_EQ, SKD_IRB_U32, SKD_IRB_B32, has, with);
                let without = skd_irb_const_u32(self.irb, sys.without_bits);
                let hit = skd_irb_binary(
                    self.irb,
                    SKD_IRB_OP_BAND,
                    SKD_IRB_U32,
                    SKD_IRB_U32,
                    m,
                    without,
                );
                let zero = skd_irb_const_u32(self.irb, 0);
                let ok_without =
                    skd_irb_binary(self.irb, SKD_IRB_OP_EQ, SKD_IRB_U32, SKD_IRB_B32, hit, zero);
                skd_irb_binary(
                    self.irb,
                    SKD_IRB_OP_LAND,
                    SKD_IRB_B32,
                    SKD_IRB_B32,
                    ok_with,
                    ok_without,
                )
            };
            let _ = unsafe { skd_irb_if_begin(self.irb, cond) };
        }
        self.push_scope();

        for index in 0..f.parameters.len() {
            let pname = param_name(f, index)?;
            let ann = f.parameters[index]
                .annotation
                .as_ref()
                .ok_or_else(|| format!("system `{fname}` parameter `{pname}` needs a type"))?;
            if let Some(r) = res_type(ann) {
                let fields = res
                    .get(&r)
                    .ok_or_else(|| format!("system `{fname}`: resource `{r}` is not bound"))?;
                for (field, slot) in fields {
                    self.bind_slot(format!("{pname}.value.{field}"), slot.clone());
                }
                self.bind_struct_type(&format!("{pname}.value"), &r);
                continue;
            }
            match ann {
                Annotation::Inout(_, inner) => {
                    if res_type(inner).is_some() {
                        return Err(format!(
                            "system `{fname}` lends a resource; a fold over entities runs on the CPU"
                        ));
                    }
                    let Annotation::Ty(id) = inner.as_ref() else {
                        return Err(format!(
                            "system `{fname}` parameter `{pname}: {ann}` is not a component"
                        ));
                    };
                    let fields = comps.get(&id.lexeme).ok_or_else(|| {
                        format!(
                            "system `{fname}`: `{}` is not a column of this kernel",
                            id.lexeme
                        )
                    })?;
                    for (field, slot) in fields {
                        self.bind_slot(format!("{pname}.{field}"), slot.clone());
                    }
                    self.bind_struct_type(&pname, &id.lexeme);
                }
                Annotation::Ty(id) if comps.contains_key(&id.lexeme) => {
                    for (field, slot) in comps[&id.lexeme].clone() {
                        let value = self.load_slot(&slot);
                        self.declare_local(format!("{pname}.{field}"), slot.ty, value)?;
                    }
                    self.bind_struct_type(&pname, &id.lexeme);
                }
                other => {
                    return Err(format!(
                        "system `{fname}` parameter `{pname}: {other}` has no GPU column"
                    ))
                }
            }
        }

        self.forbid_return = true;
        self.terminated = false;
        let result = self.lower_system_body(f, comps);
        self.forbid_return = false;
        result?;

        self.pop_scope();
        if gated {
            unsafe { skd_irb_yield(self.irb) };
            unsafe { skd_irb_if_end(self.irb) };
        }
        Ok(())
    }

    fn lower_system_body(
        &mut self,
        f: &Function,
        comps: &HashMap<String, Fields>,
    ) -> Result<(), String> {
        let target = match &f.return_type {
            None | Some(Annotation::Unit) => None,
            Some(Annotation::Ty(id)) => Some(id.lexeme.clone()),
            Some(other) => {
                return Err(format!(
                    "system `{}` returns `{other}`; a GPU system returns one component",
                    f.name.lexeme
                ))
            }
        };
        let Some(target) = target else {
            let _ = self.lower_expr(&f.body, None)?;
            return Ok(());
        };
        let slots = comps.get(&target).ok_or_else(|| {
            format!(
                "system `{}` returns `{target}`, which is not a column of this kernel",
                f.name.lexeme
            )
        })?;

        // Run the statements, then read the tail as a struct value.
        let value = match f.body.kind() {
            ExprKind::Block(blk) => {
                self.push_scope();
                for stmt in &blk.body {
                    self.lower_stmt(stmt)?;
                }
                let tail = blk.yielded_expr.as_ref().ok_or_else(|| {
                    format!(
                        "system `{}` must end with its `{target}` value",
                        f.name.lexeme
                    )
                })?;
                let value = self.struct_value(tail)?;
                self.pop_scope();
                value
            }
            _ => self.struct_value(&f.body)?,
        };
        let (sname, fields) = value.ok_or_else(|| {
            format!(
                "system `{}` must end with a `{target}` literal or local",
                f.name.lexeme
            )
        })?;
        if sname != target {
            return Err(format!(
                "system `{}` returns a `{sname}`, not a `{target}`",
                f.name.lexeme
            ));
        }
        for (field, value, ty) in fields {
            let slot = slots
                .iter()
                .find(|(name, _)| *name == field)
                .map(|(_, slot)| slot.clone())
                .ok_or_else(|| format!("`{target}` has no column `{field}`"))?;
            let value = self.convert(value, ty, slot.ty)?;
            unsafe { skd_irb_store(self.irb, slot.ptr, value) };
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------
fn parse_spec(spec_json: &str) -> Result<EcsFuseSpec, String> {
    serde_json::from_str(spec_json).map_err(|e| format!("invalid ECS fuse spec: {e}"))
}

/// Lower the systems a fuse spec names into one compute kernel per spec
/// kernel, plus a lane function per written column, and emit every backend.
pub fn lower_ecs_fused(source: &str, spec_json: &str) -> MimasLowerResult {
    let spec = parse_spec(spec_json);
    lower_with(|lowerer| lowerer.lower_ecs_module(source, &spec?))
}

/// Run one lane function of a fused kernel on the checked CPU VM.
pub fn eval_ecs_lane_vm(
    source: &str,
    spec_json: &str,
    fn_name: &str,
    args_json: &str,
) -> EvalVmResult {
    let spec = parse_spec(spec_json);
    eval_with(fn_name, args_json, |lowerer| {
        lowerer.lower_ecs_module(source, &spec?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEMS: &str = r#"
struct Pos { x: float, y: float }
struct Vel { dx: float, dy: float }
struct Clock { dt: float, g: float }
fn gravity(v: inout Vel, c: Res<Clock>) { v.dy += c.value.g * c.value.dt }
fn integrate(p: Pos, v: Vel, c: Res<Clock>) -> Pos {
    Pos { x = p.x + v.dx * c.value.dt, y = p.y + v.dy * c.value.dt }
}
fn bounce(p: Pos, v: Vel) -> Vel {
    let out = Vel { dx = v.dx, dy = v.dy }
    if p.y > 450.0 { out.dy = 0.0 - v.dy * 0.9 }
    out
}
"#;

    fn spec(bake_dt: bool) -> String {
        let constants = if bake_dt {
            r#"[{"res":"Clock","field":"dt","value":0.5}]"#
        } else {
            "[]"
        };
        format!(
            r#"{{"kernels":[{{"name":"fused_0","workgroup":256,
            "systems":[{{"name":"gravity"}},{{"name":"integrate"}},{{"name":"bounce"}}],
            "columns":[
              {{"component":"Vel","field":"dx","write":true}},
              {{"component":"Vel","field":"dy","write":true}},
              {{"component":"Pos","field":"x","write":true}},
              {{"component":"Pos","field":"y","write":true}}],
            "constants":{constants},"has_mask":false}}]}}"#
        )
    }

    // r[verify bento.ecs.wave-fusion]
    // r[verify bento.ecs.struct-fields]
    #[test]
    fn three_systems_fuse_into_one_kernel() {
        let out = lower_ecs_fused(SYSTEMS, &spec(false));
        assert!(out.ok, "{:?}", out.diagnostics);
        let kernels: Vec<_> = out
            .entries
            .iter()
            .filter(|e| e.stage == "compute")
            .collect();
        assert_eq!(kernels.len(), 1);
        let k = kernels[0];
        assert_eq!(k.name, "fused_0");
        assert!(
            k.air_bytes > 0 && k.dxil_bytes > 0,
            "Metal AIR and DXIL blobs"
        );
        for col in ["vel_dx", "vel_dy", "pos_x", "pos_y"] {
            assert!(
                k.bindings.iter().any(|b| b.name == col),
                "binding {col}, got {:?}",
                k.bindings
            );
        }
        let uniform = k
            .bindings
            .iter()
            .find(|b| b.kind == "uniform")
            .expect("uniform block");
        let names: Vec<_> = uniform.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["n", "clock_dt", "clock_g"]);
    }

    // r[verify bento.ecs.specialize]
    #[test]
    fn baked_resource_leaves_the_uniform_block() {
        let out = lower_ecs_fused(SYSTEMS, &spec(true));
        assert!(out.ok, "{:?}", out.diagnostics);
        let k = &out.entries[0];
        let uniform = k
            .bindings
            .iter()
            .find(|b| b.kind == "uniform")
            .expect("uniform block");
        let names: Vec<_> = uniform.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["n", "clock_g"]);
    }

    // r[verify bento.ecs.vm-check]
    #[test]
    fn lane_matches_the_cpu_systems() {
        // pos (10, 440), vel (-30, 100), dt 0.5, g 0 -> pos.y 490, vel.dy -90
        let args = "[-30.0, 100.0, 10.0, 440.0, 0.5, 0.0]";
        let y = eval_ecs_lane_vm(SYSTEMS, &spec(false), "fused_0__pos_y", args);
        assert!(y.ok, "{:?}", y.diagnostics);
        assert_eq!(y.value.and_then(|v| v.as_f64()), Some(490.0));
        let dy = eval_ecs_lane_vm(SYSTEMS, &spec(false), "fused_0__vel_dy", args);
        assert_eq!(dy.value.and_then(|v| v.as_f64()), Some(-90.0));
    }

    // r[verify bento.ecs.vm-check]
    #[test]
    fn division_by_zero_faults_on_the_vm() {
        let src = format!(
            "{SYSTEMS}\nstruct Hp {{ hp: int }}\nfn split(h: inout Hp, c: Res<Clock>) {{ h.hp = h.hp / int(c.value.g) }}\n"
        );
        let spec = r#"{"kernels":[{"name":"k","systems":[{"name":"split"}],
            "columns":[{"component":"Hp","field":"hp","write":true}]}]}"#;
        let out = eval_ecs_lane_vm(&src, spec, "k__hp_hp", "[7, 0.5, 0.0]");
        assert!(!out.ok, "the VM must fault on hp / 0");
    }

    #[test]
    fn early_return_is_refused() {
        let src = format!(
            "{SYSTEMS}\nfn stop(v: inout Vel) {{ if v.dx > 0.0 {{ return }} v.dx = 1.0 }}\n"
        );
        let spec = r#"{"kernels":[{"name":"k","systems":[{"name":"stop"}],
            "columns":[{"component":"Vel","field":"dx","write":true},{"component":"Vel","field":"dy","write":true}]}]}"#;
        let out = lower_ecs_fused(&src, spec);
        assert!(!out.ok);
        assert!(out.diagnostics.iter().any(|d| d.message.contains("return")));
    }

    #[test]
    fn names_match_the_kit() {
        assert_eq!(column_name("Pos", "x"), "pos_x");
        assert_eq!(uniform_name("Clock", "dt"), "clock_dt");
        assert_eq!(lane_fn_name("fused_0", "pos_x"), "fused_0__pos_x");
    }
}
