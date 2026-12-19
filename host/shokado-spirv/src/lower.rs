//! Lowers the Shokado-aligned IR to SPIR-V 1.3 for Vulkan: one module for
//! each entry point, with only the functions and globals that the entry
//! point reaches.
//!
//! The structure follows `platform/shader/src/shader_ir_spirv.rs` of
//! Makepad (MIT License, Copyright (c) 2023 Makepad B.V.). Makepad takes
//! these lowering rules from the SPIR-V backend of naga (gfx-rs, MIT OR
//! Apache-2.0), and each is marked where it is used:
//!
//! - Integer `/` and `%` never divide by zero and never overflow
//!   (`back/spv/writer.rs`, `write_wrapped_binary_op`). A zero divisor and
//!   `i32::MIN / -1` divide by 1 instead. So `x / 0 == x`, `x % 0 == 0`,
//!   `i32::MIN / -1 == i32::MIN` and `i32::MIN % -1 == 0`.
//! - A signed remainder is `l - (l / d) * d`. Makepad found that `OpSRem`
//!   of a negative operand on one Vulkan driver gave the unsigned
//!   remainder of its bits.
//! - A float to integer conversion first clamps to the range of the
//!   target (`back/spv/block.rs`, `write_as`).
//! - Each integer fragment input is `Flat`, and no vertex input is
//!   (`back/spv/writer.rs`, `write_varying`).
//! - Uniform and storage globals are `Block` structs, and a read-only
//!   storage member is `NonWritable` (`write_global_variable`).

use std::fmt;

use crate::ir::{
    BinOp, BlockKind, Builtin, Expr, ExprId, FnId, Function, Io, IoKind, Module, Scalar, Stage,
    Stmt, Ty, UnOp,
};
use crate::spirv::*;
use crate::uniform_packing::{field_ty_of, pack_block, Layout};

/// A reason that a module cannot be lowered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LowerError(pub String);

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LowerError {}

fn err<T>(msg: impl Into<String>) -> Result<T, LowerError> {
    Err(LowerError(msg.into()))
}

/// The SPIR-V module of one entry point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lowered {
    pub name: String,
    pub stage: Stage,
    pub words: Vec<u32>,
}

// r[impl shokado.spirv.per-entry]
/// One module for each entry point of `m`, in the order of the entry
/// points.
pub fn lower_module(m: &Module) -> Result<Vec<Lowered>, LowerError> {
    let mut out = Vec::new();
    for e in m.entry_points() {
        let f = &m.functions[e as usize];
        let stage = match &f.entry {
            Some(entry) => entry.stage,
            None => return err(format!("{} is not an entry point", f.name)),
        };
        out.push(Lowered {
            name: f.name.clone(),
            stage,
            words: lower_entry(m, e)?,
        });
    }
    Ok(out)
}

// r[impl shokado.spirv.safe-div]
/// The value that the emitted signed `/` gives: a zero divisor and
/// `i32::MIN / -1` divide by 1.
pub fn safe_div_i32(a: i32, b: i32) -> i32 {
    a / safe_divisor_i32(a, b)
}

/// The value that the emitted signed `%` gives: `a - (a / d) * d`.
pub fn safe_rem_i32(a: i32, b: i32) -> i32 {
    let d = safe_divisor_i32(a, b);
    a - (a / d) * d
}

/// The value that the emitted unsigned `/` gives: a zero divisor divides
/// by 1.
pub fn safe_div_u32(a: u32, b: u32) -> u32 {
    a / if b == 0 { 1 } else { b }
}

/// The value that the emitted unsigned `%` gives.
pub fn safe_rem_u32(a: u32, b: u32) -> u32 {
    a % if b == 0 { 1 } else { b }
}

fn safe_divisor_i32(a: i32, b: i32) -> i32 {
    if b == 0 || (a == i32::MIN && b == -1) {
        1
    } else {
        b
    }
}

/// True when `root` reaches itself through calls. Vulkan forbids
/// recursion.
fn has_cycle(m: &Module, root: FnId) -> bool {
    // 0: not seen, 1: on the path, 2: done.
    fn visit(m: &Module, f: FnId, state: &mut [u8]) -> bool {
        match state.get(f as usize) {
            Some(1) => return true,
            Some(2) | None => return false,
            _ => {}
        }
        state[f as usize] = 1;
        let func = &m.functions[f as usize];
        let live = func.live_exprs();
        for (i, n) in func.nodes.iter().enumerate() {
            if let (true, Expr::Call(callee, _)) = (live[i], &n.expr) {
                if visit(m, *callee, state) {
                    return true;
                }
            }
        }
        state[f as usize] = 2;
        false
    }
    let mut state = vec![0u8; m.functions.len()];
    visit(m, root, &mut state)
}

// r[impl shokado.spirv.prune]
/// The SPIR-V 1.3 words of one entry point. Functions enter the module
/// when a live call reaches them, and globals when a reached function
/// reads them; nothing else is declared.
pub fn lower_entry(m: &Module, entry: FnId) -> Result<Vec<u32>, LowerError> {
    let Some(f) = m.functions.get(entry as usize) else {
        return err(format!("no function {entry}"));
    };
    let Some(info) = &f.entry else {
        return err(format!("{} is not an entry point", f.name));
    };
    if !f.params.is_empty() || f.ret != Ty::VOID {
        return err(format!(
            "entry point {} must take no parameters and return void",
            f.name
        ));
    }
    if has_cycle(m, entry) {
        return err(format!("{} reaches a recursive call", f.name));
    }
    let mut g = Gen {
        m,
        b: Builder::new(),
        stage: info.stage,
        fn_ids: vec![0; m.functions.len()],
        queue: Vec::new(),
        storage_vars: vec![0; m.storage.len()],
        uniform_vars: vec![0; m.uniforms.len()],
        texture_vars: vec![0; m.textures.len()],
        input_vars: Vec::new(),
        output_vars: Vec::new(),
        builtin_vars: [0; 4],
        named_blocks: Vec::new(),
        interface: Vec::new(),
    };
    for io in &info.inputs {
        let id = g.io_var(io, SC_INPUT)?;
        g.input_vars.push(id);
    }
    for io in &info.outputs {
        let id = g.io_var(io, SC_OUTPUT)?;
        g.output_vars.push(id);
    }
    let main = g.fn_id(entry)?;
    while let Some(fi) = g.queue.pop() {
        g.function(fi)?;
    }
    let interface = g.interface.clone();
    match info.stage {
        Stage::Compute { workgroup } => {
            if workgroup.contains(&0) {
                return err(format!("{} has a workgroup size of 0", f.name));
            }
            g.b.entry_point(EXEC_MODEL_GL_COMPUTE, main, &f.name, &interface);
            g.b.execution_mode(main, EXEC_MODE_LOCAL_SIZE, &workgroup);
        }
        Stage::Vertex => {
            g.b.entry_point(EXEC_MODEL_VERTEX, main, &f.name, &interface);
        }
        Stage::Fragment => {
            g.b.entry_point(EXEC_MODEL_FRAGMENT, main, &f.name, &interface);
            g.b.execution_mode(main, EXEC_MODE_ORIGIN_UPPER_LEFT, &[]);
        }
    }
    Ok(g.b.finish())
}

struct Gen<'m> {
    m: &'m Module,
    b: Builder,
    stage: Stage,
    /// The SPIR-V id of each function, 0 until a live call reaches it.
    fn_ids: Vec<u32>,
    queue: Vec<FnId>,
    storage_vars: Vec<u32>,
    uniform_vars: Vec<u32>,
    texture_vars: Vec<u32>,
    input_vars: Vec<u32>,
    output_vars: Vec<u32>,
    builtin_vars: [u32; 4],
    named_blocks: Vec<u32>,
    /// The `Input` and `Output` variables: the interface of a SPIR-V 1.3
    /// entry point.
    interface: Vec<u32>,
}

/// The state of the function that is being emitted.
struct FnCx<'m> {
    f: &'m Function,
    words: Vec<u32>,
    params: Vec<u32>,
    locals: Vec<u32>,
    /// The id of each emitted pure expression, 0 when not emitted in a
    /// block that dominates the current one.
    cache: Vec<u32>,
    log: Vec<ExprId>,
    terminated: bool,
    /// The merge and continue labels of each open loop.
    loops: Vec<(u32, u32)>,
}

impl FnCx<'_> {
    /// Forgets the expressions emitted since `mark`: they live in a block
    /// that does not dominate what follows.
    fn truncate(&mut self, mark: usize) {
        while self.log.len() > mark {
            if let Some(e) = self.log.pop() {
                self.cache[e as usize] = 0;
            }
        }
    }
}

impl<'m> Gen<'m> {
    fn ty(&mut self, t: Ty) -> Result<u32, LowerError> {
        if t.lanes == 0 || t.lanes > 4 {
            return err(format!("{} lanes", t.lanes));
        }
        let s = match t.scalar {
            Scalar::Void if t.lanes == 1 => return Ok(self.b.type_void()),
            Scalar::Void => return err("a vector of void"),
            Scalar::U32 => self.b.type_u32(),
            Scalar::I32 => self.b.type_i32(),
            Scalar::F32 => self.b.type_f32(),
            Scalar::B32 => self.b.type_bool(),
        };
        if t.lanes == 1 {
            Ok(s)
        } else {
            Ok(self.b.type_vector(s, t.lanes as u32))
        }
    }

    /// A constant of `lanes` lanes, each with the 32 bits `bits`.
    fn constant(&mut self, s: Scalar, lanes: u8, bits: u32) -> Result<u32, LowerError> {
        let c = match s {
            Scalar::U32 => self.b.const_u32(bits),
            Scalar::I32 => self.b.const_i32(bits as i32),
            Scalar::F32 => self.b.const_f32(f32::from_bits(bits)),
            Scalar::B32 => self.b.const_bool(bits != 0),
            Scalar::Void => return err("a constant of void"),
        };
        if lanes <= 1 {
            return Ok(c);
        }
        let vt = self.ty(Ty::new(s, lanes))?;
        Ok(self.b.const_composite(vt, &vec![c; lanes as usize]))
    }

    fn fn_id(&mut self, fi: FnId) -> Result<u32, LowerError> {
        let Some(slot) = self.fn_ids.get(fi as usize).copied() else {
            return err(format!("call to function {fi}, which does not exist"));
        };
        if slot != 0 {
            return Ok(slot);
        }
        let id = self.b.id();
        self.fn_ids[fi as usize] = id;
        self.queue.push(fi);
        Ok(id)
    }

    // r[impl shokado.spirv.flat]
    fn io_var(&mut self, io: &Io, sc: u32) -> Result<u32, LowerError> {
        let want = match io.kind {
            IoKind::Position | IoKind::FragCoord => Some(Ty::VEC4),
            IoKind::FragDepth => Some(Ty::F32),
            IoKind::VertexIndex | IoKind::InstanceIndex if !io.ty.scalar.is_int() => {
                return err(format!("{} must be a 32-bit integer", io.name));
            }
            _ => None,
        };
        if want.is_some_and(|w| w != io.ty) {
            return err(format!("{} has the wrong type for its built-in", io.name));
        }
        let t = self.ty(io.ty)?;
        let ptr = self.b.type_pointer(sc, t);
        let id = self.b.global_variable(ptr, sc);
        self.b.name(id, &io.name);
        match io.kind {
            IoKind::Location(n) => self.b.decorate(id, DECO_LOCATION, &[n]),
            IoKind::Position => self.b.decorate(id, DECO_BUILT_IN, &[BUILTIN_POSITION]),
            IoKind::FragCoord => self.b.decorate(id, DECO_BUILT_IN, &[BUILTIN_FRAG_COORD]),
            IoKind::FragDepth => self.b.decorate(id, DECO_BUILT_IN, &[BUILTIN_FRAG_DEPTH]),
            IoKind::VertexIndex => self.b.decorate(id, DECO_BUILT_IN, &[BUILTIN_VERTEX_INDEX]),
            IoKind::InstanceIndex => self
                .b
                .decorate(id, DECO_BUILT_IN, &[BUILTIN_INSTANCE_INDEX]),
        }
        // naga `write_varying`: every integer fragment input is Flat,
        // built-ins included; a vertex input never is.
        if sc == SC_INPUT && self.stage == Stage::Fragment && io.ty.scalar.is_int() {
            self.b.decorate(id, DECO_FLAT, &[]);
        }
        self.interface.push(id);
        Ok(id)
    }

    fn storage_var(&mut self, i: u32) -> Result<u32, LowerError> {
        let m = self.m;
        let Some(buf) = m.storage.get(i as usize) else {
            return err(format!("no storage buffer {i}"));
        };
        if self.storage_vars[i as usize] != 0 {
            return Ok(self.storage_vars[i as usize]);
        }
        if !buf.elem.is_int() && buf.elem != Scalar::F32 {
            return err(format!(
                "storage buffer {} must hold u32, i32 or f32",
                buf.name
            ));
        }
        let elem = self.ty(Ty::new(buf.elem, 1))?;
        let arr = self.b.type_runtime_array(elem, 4);
        // naga `write_global_variable`: a Block struct; read-only storage
        // is NonWritable.
        let st = self.b.type_block(&[arr], &[0], buf.read_only);
        let ptr = self.b.type_pointer(SC_STORAGE_BUFFER, st);
        let var = self.b.global_variable(ptr, SC_STORAGE_BUFFER);
        self.b.name(var, &buf.name);
        self.b.decorate(var, DECO_DESCRIPTOR_SET, &[0]);
        self.b.decorate(var, DECO_BINDING, &[buf.binding]);
        self.storage_vars[i as usize] = var;
        Ok(var)
    }

    // r[impl shokado.spirv.uniform-layout]
    fn uniform_var(&mut self, i: u32) -> Result<u32, LowerError> {
        let m = self.m;
        let Some(blk) = m.uniforms.get(i as usize) else {
            return err(format!("no uniform block {i}"));
        };
        if self.uniform_vars[i as usize] != 0 {
            return Ok(self.uniform_vars[i as usize]);
        }
        let (layout, sc) = match blk.kind {
            BlockKind::Uniform => (Layout::Std140, SC_UNIFORM),
            BlockKind::PushConstant => (Layout::Std430, SC_PUSH_CONSTANT),
        };
        let mut members = Vec::new();
        let mut shapes = Vec::new();
        for (name, t) in &blk.fields {
            if t.scalar == Scalar::B32 {
                return err(format!("{}.{name}: a bool in a block; use u32", blk.name));
            }
            members.push(self.ty(*t)?);
            match field_ty_of(*t) {
                Some(s) => shapes.push(s),
                None => return err(format!("{}.{name} has no size", blk.name)),
            }
        }
        let placed = pack_block(&shapes, layout);
        let st = self.b.type_block(&members, &placed.offsets, false);
        if !self.named_blocks.contains(&st) {
            self.named_blocks.push(st);
            for (k, (name, _)) in blk.fields.iter().enumerate() {
                self.b.member_name(st, k as u32, name);
            }
        }
        let ptr = self.b.type_pointer(sc, st);
        let var = self.b.global_variable(ptr, sc);
        self.b.name(var, &blk.name);
        if blk.kind == BlockKind::Uniform {
            self.b.decorate(var, DECO_DESCRIPTOR_SET, &[0]);
            self.b.decorate(var, DECO_BINDING, &[blk.binding]);
        }
        self.uniform_vars[i as usize] = var;
        Ok(var)
    }

    fn texture_var(&mut self, i: u32) -> Result<u32, LowerError> {
        let m = self.m;
        let Some(tex) = m.textures.get(i as usize) else {
            return err(format!("no texture {i}"));
        };
        if self.texture_vars[i as usize] != 0 {
            return Ok(self.texture_vars[i as usize]);
        }
        let img = self.b.type_image_2d();
        let ptr = self.b.type_pointer(SC_UNIFORM_CONSTANT, img);
        let var = self.b.global_variable(ptr, SC_UNIFORM_CONSTANT);
        self.b.name(var, &tex.name);
        self.b.decorate(var, DECO_DESCRIPTOR_SET, &[0]);
        self.b.decorate(var, DECO_BINDING, &[tex.binding]);
        self.texture_vars[i as usize] = var;
        Ok(var)
    }

    /// The input variable of a compute built-in, and whether it is a
    /// `uvec3` (read lane x) or a `u32`.
    fn builtin_var(&mut self, which: Builtin) -> Result<(u32, bool), LowerError> {
        if !matches!(self.stage, Stage::Compute { .. }) {
            return err(format!("{which:?} exists only in a compute entry point"));
        }
        let (slot, builtin, vec3, name) = match which {
            Builtin::DispatchTidX => (
                0,
                BUILTIN_GLOBAL_INVOCATION_ID,
                true,
                "gl_GlobalInvocationID",
            ),
            Builtin::WgIdX => (1, BUILTIN_WORKGROUP_ID, true, "gl_WorkGroupID"),
            Builtin::WgLocalIdx => (
                2,
                BUILTIN_LOCAL_INVOCATION_INDEX,
                false,
                "gl_LocalInvocationIndex",
            ),
            Builtin::WgCountX => (3, BUILTIN_NUM_WORKGROUPS, true, "gl_NumWorkGroups"),
        };
        if self.builtin_vars[slot] != 0 {
            return Ok((self.builtin_vars[slot], vec3));
        }
        let u = self.b.type_u32();
        let t = if vec3 { self.b.type_vector(u, 3) } else { u };
        let ptr = self.b.type_pointer(SC_INPUT, t);
        let var = self.b.global_variable(ptr, SC_INPUT);
        self.b.name(var, name);
        self.b.decorate(var, DECO_BUILT_IN, &[builtin]);
        self.interface.push(var);
        self.builtin_vars[slot] = var;
        Ok((var, vec3))
    }

    fn function(&mut self, fi: FnId) -> Result<(), LowerError> {
        let m = self.m;
        let f = &m.functions[fi as usize];
        let fid = self.fn_ids[fi as usize];
        let ret = self.ty(f.ret)?;
        let mut param_tys = Vec::new();
        for p in &f.params {
            param_tys.push(self.ty(*p)?);
        }
        let fn_ty = self.b.type_function(ret, &param_tys);
        let mut head = Vec::new();
        spv_inst(&mut head, OP_FUNCTION, &[ret, fid, 0, fn_ty]);
        let mut cx = FnCx {
            f,
            words: Vec::new(),
            params: Vec::new(),
            locals: Vec::new(),
            cache: vec![0; f.nodes.len()],
            log: Vec::new(),
            terminated: false,
            loops: Vec::new(),
        };
        for t in &param_tys {
            let id = self.b.id();
            spv_inst(&mut head, OP_FUNCTION_PARAMETER, &[*t, id]);
            cx.params.push(id);
        }
        let label = self.b.id();
        spv_inst(&mut head, OP_LABEL, &[label]);
        // Function variables must open the first block.
        for t in &f.locals {
            let lt = self.ty(*t)?;
            let ptr = self.b.type_pointer(SC_FUNCTION, lt);
            let id = self.b.id();
            spv_inst(&mut head, OP_VARIABLE, &[ptr, id, SC_FUNCTION]);
            cx.locals.push(id);
        }
        self.stmts(&mut cx, &f.body)?;
        if !cx.terminated {
            let op = if f.ret == Ty::VOID {
                OP_RETURN
            } else {
                OP_UNREACHABLE
            };
            spv_inst(&mut cx.words, op, &[]);
        }
        spv_inst(&mut cx.words, OP_FUNCTION_END, &[]);
        head.extend_from_slice(&cx.words);
        self.b.push_function(&head);
        self.b.name(fid, &f.name);
        Ok(())
    }

    fn ins(&mut self, cx: &mut FnCx<'m>, op: u32, ty: u32, operands: &[u32]) -> u32 {
        let id = self.b.id();
        let mut words = Vec::with_capacity(operands.len() + 2);
        words.push(ty);
        words.push(id);
        words.extend_from_slice(operands);
        spv_inst(&mut cx.words, op, &words);
        id
    }

    fn emit(&mut self, cx: &mut FnCx<'m>, op: u32, operands: &[u32]) {
        spv_inst(&mut cx.words, op, operands);
    }

    fn label(&mut self, cx: &mut FnCx<'m>, id: u32) {
        spv_inst(&mut cx.words, OP_LABEL, &[id]);
        cx.terminated = false;
    }

    /// A GLSL.std.450 instruction. The set is imported on first use.
    fn ext(&mut self, cx: &mut FnCx<'m>, inst: u32, ty: u32, args: &[u32]) -> u32 {
        let set = self.b.ext_inst_import(GLSL_STD_450);
        let mut operands = vec![set, inst];
        operands.extend_from_slice(args);
        self.ins(cx, OP_EXT_INST, ty, &operands)
    }

    fn stmts(&mut self, cx: &mut FnCx<'m>, list: &'m [Stmt]) -> Result<(), LowerError> {
        for s in list {
            if cx.terminated {
                // Code after a branch or a return is dead.
                break;
            }
            self.stmt(cx, s)?;
        }
        Ok(())
    }

    /// A nested list. What it emits does not dominate what follows.
    fn block(&mut self, cx: &mut FnCx<'m>, list: &'m [Stmt]) -> Result<(), LowerError> {
        let mark = cx.log.len();
        let r = self.stmts(cx, list);
        cx.truncate(mark);
        r
    }

    fn stmt(&mut self, cx: &mut FnCx<'m>, s: &'m Stmt) -> Result<(), LowerError> {
        let f = cx.f;
        match s {
            Stmt::Eval(e) => {
                self.value(cx, *e)?;
            }
            Stmt::Store { local, value } => {
                let Some(ptr) = cx.locals.get(*local as usize).copied() else {
                    return err(format!("{}: no local {local}", f.name));
                };
                if f.ty_of(*value) != f.locals[*local as usize] {
                    return err(format!(
                        "{}: store of the wrong type to local {local}",
                        f.name
                    ));
                }
                let v = self.value(cx, *value)?;
                self.emit(cx, OP_STORE, &[ptr, v]);
            }
            Stmt::StorageStore {
                buffer,
                index,
                value,
            } => {
                let m = self.m;
                let Some(buf) = m.storage.get(*buffer as usize) else {
                    return err(format!("no storage buffer {buffer}"));
                };
                if buf.read_only {
                    return err(format!(
                        "{}: write to read-only buffer {}",
                        f.name, buf.name
                    ));
                }
                if f.ty_of(*value) != Ty::new(buf.elem, 1) {
                    return err(format!(
                        "{}: store of the wrong type to {}",
                        f.name, buf.name
                    ));
                }
                let ptr = self.storage_ptr(cx, *buffer, *index)?;
                let v = self.value(cx, *value)?;
                self.emit(cx, OP_STORE, &[ptr, v]);
            }
            Stmt::Output { index, value } => {
                let Some(var) = self.output_vars.get(*index as usize).copied() else {
                    return err(format!("{}: no output {index}", f.name));
                };
                let want = f
                    .entry
                    .as_ref()
                    .and_then(|e| e.outputs.get(*index as usize))
                    .map(|o| o.ty);
                if want != Some(f.ty_of(*value)) {
                    return err(format!("{}: output {index} has another type", f.name));
                }
                let v = self.value(cx, *value)?;
                self.emit(cx, OP_STORE, &[var, v]);
            }
            Stmt::If { cond, then, els } => {
                if f.ty_of(*cond) != Ty::BOOL {
                    return err(format!("{}: an if condition must be a bool", f.name));
                }
                let c = self.value(cx, *cond)?;
                let merge = self.b.id();
                let then_label = self.b.id();
                let else_label = if els.is_empty() { merge } else { self.b.id() };
                self.emit(cx, OP_SELECTION_MERGE, &[merge, 0]);
                self.emit(cx, OP_BRANCH_CONDITIONAL, &[c, then_label, else_label]);
                self.label(cx, then_label);
                self.block(cx, then)?;
                if !cx.terminated {
                    self.emit(cx, OP_BRANCH, &[merge]);
                }
                if !els.is_empty() {
                    self.label(cx, else_label);
                    self.block(cx, els)?;
                    if !cx.terminated {
                        self.emit(cx, OP_BRANCH, &[merge]);
                    }
                }
                self.label(cx, merge);
            }
            Stmt::Loop { body } => {
                let header = self.b.id();
                let body_label = self.b.id();
                let cont = self.b.id();
                let merge = self.b.id();
                self.emit(cx, OP_BRANCH, &[header]);
                self.label(cx, header);
                self.emit(cx, OP_LOOP_MERGE, &[merge, cont, 0]);
                self.emit(cx, OP_BRANCH, &[body_label]);
                self.label(cx, body_label);
                cx.loops.push((merge, cont));
                let r = self.block(cx, body);
                cx.loops.pop();
                r?;
                if !cx.terminated {
                    self.emit(cx, OP_BRANCH, &[cont]);
                }
                self.label(cx, cont);
                self.emit(cx, OP_BRANCH, &[header]);
                self.label(cx, merge);
            }
            Stmt::Break | Stmt::Continue => {
                let Some((merge, cont)) = cx.loops.last().copied() else {
                    return err(format!("{}: break or continue outside a loop", f.name));
                };
                let target = if *s == Stmt::Break { merge } else { cont };
                self.emit(cx, OP_BRANCH, &[target]);
                cx.terminated = true;
            }
            Stmt::Return(None) => {
                if f.ret != Ty::VOID {
                    return err(format!("{}: return with no value", f.name));
                }
                self.emit(cx, OP_RETURN, &[]);
                cx.terminated = true;
            }
            Stmt::Return(Some(e)) => {
                if f.ty_of(*e) != f.ret || f.ret == Ty::VOID {
                    return err(format!("{}: return of the wrong type", f.name));
                }
                let v = self.value(cx, *e)?;
                self.emit(cx, OP_RETURN_VALUE, &[v]);
                cx.terminated = true;
            }
            Stmt::Discard => {
                if self.stage != Stage::Fragment {
                    return err(format!("{}: discard outside a fragment shader", f.name));
                }
                self.emit(cx, OP_KILL, &[]);
                cx.terminated = true;
            }
        }
        Ok(())
    }

    fn storage_ptr(
        &mut self,
        cx: &mut FnCx<'m>,
        buffer: u32,
        index: ExprId,
    ) -> Result<u32, LowerError> {
        let m = self.m;
        let Some(buf) = m.storage.get(buffer as usize) else {
            return err(format!("no storage buffer {buffer}"));
        };
        let it = cx.f.ty_of(index);
        if it.lanes != 1 || !it.scalar.is_int() {
            return err(format!("index into {} must be an integer", buf.name));
        }
        let var = self.storage_var(buffer)?;
        let i = self.value(cx, index)?;
        let et = self.ty(Ty::new(buf.elem, 1))?;
        let pt = self.b.type_pointer(SC_STORAGE_BUFFER, et);
        let zero = self.b.const_u32(0);
        Ok(self.ins(cx, OP_ACCESS_CHAIN, pt, &[var, zero, i]))
    }

    /// The id of expression `e`. A node is emitted at its first use and
    /// reused in the blocks that its block dominates, as an SSA value. A
    /// node used in a branch and again after it is emitted again after
    /// the branch; `Stmt::Eval` before the branch pins it.
    fn value(&mut self, cx: &mut FnCx<'m>, e: ExprId) -> Result<u32, LowerError> {
        let f = cx.f;
        let i = e as usize;
        let Some(node) = f.nodes.get(i) else {
            return err(format!("{}: no expression {e}", f.name));
        };
        if cx.cache[i] != 0 {
            return Ok(cx.cache[i]);
        }
        let ty = node.ty;
        let id = match &node.expr {
            Expr::ConstU32(v) => self.constant(Scalar::U32, ty.lanes, *v)?,
            Expr::ConstI32(v) => self.constant(Scalar::I32, ty.lanes, *v as u32)?,
            Expr::ConstF32(v) => self.constant(Scalar::F32, ty.lanes, v.to_bits())?,
            Expr::ConstBool(v) => self.constant(Scalar::B32, ty.lanes, *v as u32)?,
            Expr::Param(p) => match cx.params.get(*p as usize) {
                Some(id) => *id,
                None => return err(format!("{}: no parameter {p}", f.name)),
            },
            Expr::Binary(op, a, b) => {
                let (at, bt) = (f.ty_of(*a), f.ty_of(*b));
                if at != bt {
                    return err(format!("{}: {op:?} of {at:?} and {bt:?}", f.name));
                }
                let x = self.value(cx, *a)?;
                let y = self.value(cx, *b)?;
                self.binary(cx, *op, at, x, y, ty)?
            }
            Expr::Unary(op, a) => {
                let at = f.ty_of(*a);
                let x = self.value(cx, *a)?;
                let t = self.ty(ty)?;
                let o = match (op, at.scalar) {
                    (UnOp::Neg, Scalar::F32) => OP_F_NEGATE,
                    (UnOp::Neg, Scalar::I32 | Scalar::U32) => OP_S_NEGATE,
                    (UnOp::Not, Scalar::B32) => OP_LOGICAL_NOT,
                    (UnOp::BitNot, Scalar::I32 | Scalar::U32) => OP_NOT,
                    _ => return err(format!("{}: {op:?} of {at:?}", f.name)),
                };
                self.ins(cx, o, t, &[x])
            }
            Expr::Convert(a) => {
                let from = f.ty_of(*a);
                let x = self.value(cx, *a)?;
                self.convert(cx, x, from, ty)?
            }
            Expr::Select(c, a, b) => {
                let (ct, at, bt) = (f.ty_of(*c), f.ty_of(*a), f.ty_of(*b));
                if at != bt || ct.scalar != Scalar::B32 {
                    return err(format!("{}: select of {at:?} and {bt:?} by {ct:?}", f.name));
                }
                let cv = self.value(cx, *c)?;
                let av = self.value(cx, *a)?;
                let bv = self.value(cx, *b)?;
                // SPIR-V 1.3 needs a condition with the lanes of the values.
                let cv = if ct.lanes == at.lanes {
                    cv
                } else if ct.lanes == 1 {
                    let bt = self.ty(at.with_scalar(Scalar::B32))?;
                    self.ins(cx, OP_COMPOSITE_CONSTRUCT, bt, &vec![cv; at.lanes as usize])
                } else {
                    return err(format!("{}: select lanes do not match", f.name));
                };
                let t = self.ty(ty)?;
                self.ins(cx, OP_SELECT, t, &[cv, av, bv])
            }
            Expr::Call(callee, args) => {
                let m = self.m;
                let Some(g) = m.functions.get(*callee as usize) else {
                    return err(format!("{}: call to function {callee}", f.name));
                };
                if g.entry.is_some() {
                    return err(format!("{}: call to entry point {}", f.name, g.name));
                }
                if args.len() != g.params.len()
                    || args.iter().zip(&g.params).any(|(a, p)| f.ty_of(*a) != *p)
                {
                    return err(format!("{}: arguments of {} do not match", f.name, g.name));
                }
                let mut operands = vec![self.fn_id(*callee)?];
                for a in args {
                    operands.push(self.value(cx, *a)?);
                }
                let t = self.ty(g.ret)?;
                self.ins(cx, OP_FUNCTION_CALL, t, &operands)
            }
            Expr::LoadLocal(l) => {
                let Some(ptr) = cx.locals.get(*l as usize).copied() else {
                    return err(format!("{}: no local {l}", f.name));
                };
                let t = self.ty(ty)?;
                self.ins(cx, OP_LOAD, t, &[ptr])
            }
            Expr::StorageLoad { buffer, index } => {
                let ptr = self.storage_ptr(cx, *buffer, *index)?;
                let t = self.ty(ty)?;
                self.ins(cx, OP_LOAD, t, &[ptr])
            }
            Expr::AtomicAddU32 {
                buffer,
                index,
                delta,
            } => {
                let m = self.m;
                let elem = m.storage.get(*buffer as usize).map(|b| b.elem);
                if elem != Some(Scalar::U32) || f.ty_of(*delta) != Ty::U32 {
                    return err(format!("{}: atomic add needs a u32 buffer", f.name));
                }
                let ptr = self.storage_ptr(cx, *buffer, *index)?;
                let d = self.value(cx, *delta)?;
                let u = self.b.type_u32();
                let scope = self.b.const_u32(SCOPE_DEVICE);
                let sem = self.b.const_u32(SEMANTICS_RELAXED);
                self.ins(cx, OP_ATOMIC_I_ADD, u, &[ptr, scope, sem, d])
            }
            Expr::UniformField { block, field } => {
                let m = self.m;
                let var = self.uniform_var(*block)?;
                let blk = &m.uniforms[*block as usize];
                let Some((_, fty)) = blk.fields.get(*field as usize) else {
                    return err(format!("{}: no field {field} in {}", f.name, blk.name));
                };
                let t = self.ty(*fty)?;
                let sc = match blk.kind {
                    BlockKind::Uniform => SC_UNIFORM,
                    BlockKind::PushConstant => SC_PUSH_CONSTANT,
                };
                let pt = self.b.type_pointer(sc, t);
                let k = self.b.const_u32(*field);
                let p = self.ins(cx, OP_ACCESS_CHAIN, pt, &[var, k]);
                self.ins(cx, OP_LOAD, t, &[p])
            }
            Expr::Builtin(which) => {
                let (var, vec3) = self.builtin_var(*which)?;
                let u = self.b.type_u32();
                if vec3 {
                    let v3 = self.b.type_vector(u, 3);
                    let v = self.ins(cx, OP_LOAD, v3, &[var]);
                    self.ins(cx, OP_COMPOSITE_EXTRACT, u, &[v, 0])
                } else {
                    self.ins(cx, OP_LOAD, u, &[var])
                }
            }
            Expr::Input(k) => {
                let Some(var) = self.input_vars.get(*k as usize).copied() else {
                    return err(format!("{}: no input {k}", f.name));
                };
                let t = self.ty(ty)?;
                self.ins(cx, OP_LOAD, t, &[var])
            }
            Expr::Construct(parts) => {
                let mut ids = Vec::with_capacity(parts.len());
                for p in parts {
                    ids.push(self.value(cx, *p)?);
                }
                let t = self.ty(ty)?;
                self.ins(cx, OP_COMPOSITE_CONSTRUCT, t, &ids)
            }
            Expr::Extract(v, lane) => {
                if *lane >= f.ty_of(*v).lanes as u32 {
                    return err(format!("{}: lane {lane} out of range", f.name));
                }
                let x = self.value(cx, *v)?;
                let t = self.ty(ty)?;
                self.ins(cx, OP_COMPOSITE_EXTRACT, t, &[x, *lane])
            }
            Expr::Splat(v) => {
                let x = self.value(cx, *v)?;
                let t = self.ty(ty)?;
                self.ins(cx, OP_COMPOSITE_CONSTRUCT, t, &vec![x; ty.lanes as usize])
            }
            Expr::TexelFetch { texture, x, y } => {
                if f.ty_of(*x) != Ty::I32 || f.ty_of(*y) != Ty::I32 || ty != Ty::VEC4 {
                    return err(format!("{}: texel fetch takes i32 x, y", f.name));
                }
                let var = self.texture_var(*texture)?;
                let img_t = self.b.type_image_2d();
                let img = self.ins(cx, OP_LOAD, img_t, &[var]);
                let xv = self.value(cx, *x)?;
                let yv = self.value(cx, *y)?;
                let i = self.b.type_i32();
                let iv2 = self.b.type_vector(i, 2);
                let coord = self.ins(cx, OP_COMPOSITE_CONSTRUCT, iv2, &[xv, yv]);
                let lod = self.b.const_i32(0);
                let t = self.ty(ty)?;
                self.ins(cx, OP_IMAGE_FETCH, t, &[img, coord, IMAGE_OPERAND_LOD, lod])
            }
            Expr::Clamp(x, lo, hi) => {
                let xt = f.ty_of(*x);
                if f.ty_of(*lo) != xt || f.ty_of(*hi) != xt {
                    return err(format!("{}: clamp bounds of another type", f.name));
                }
                let inst = match xt.scalar {
                    Scalar::F32 => GL_F_CLAMP,
                    Scalar::I32 => GL_S_CLAMP,
                    Scalar::U32 => GL_U_CLAMP,
                    _ => return err(format!("{}: clamp of {xt:?}", f.name)),
                };
                let xv = self.value(cx, *x)?;
                let lv = self.value(cx, *lo)?;
                let hv = self.value(cx, *hi)?;
                let t = self.ty(ty)?;
                self.ext(cx, inst, t, &[xv, lv, hv])
            }
        };
        cx.cache[i] = id;
        cx.log.push(e);
        Ok(id)
    }

    fn binary(
        &mut self,
        cx: &mut FnCx<'m>,
        op: BinOp,
        at: Ty,
        x: u32,
        y: u32,
        rt: Ty,
    ) -> Result<u32, LowerError> {
        let s = at.scalar;
        let (int, float, boolean) = (s.is_int(), s == Scalar::F32, s == Scalar::B32);
        let o = match op {
            BinOp::Add if float => OP_F_ADD,
            BinOp::Add if int => OP_I_ADD,
            BinOp::Sub if float => OP_F_SUB,
            BinOp::Sub if int => OP_I_SUB,
            BinOp::Mul if float => OP_F_MUL,
            BinOp::Mul if int => OP_I_MUL,
            BinOp::Div if float => OP_F_DIV,
            BinOp::Rem if float => OP_F_REM,
            BinOp::Div | BinOp::Rem if int => return self.safe_int_div(cx, op, x, y, at),
            BinOp::BitAnd if boolean => OP_LOGICAL_AND,
            BinOp::BitAnd if int => OP_BITWISE_AND,
            BinOp::BitOr if boolean => OP_LOGICAL_OR,
            BinOp::BitOr if int => OP_BITWISE_OR,
            BinOp::BitXor if boolean => OP_LOGICAL_NOT_EQUAL,
            BinOp::BitXor if int => OP_BITWISE_XOR,
            BinOp::Shl if int => OP_SHIFT_LEFT_LOGICAL,
            BinOp::Shr if s == Scalar::I32 => OP_SHIFT_RIGHT_ARITHMETIC,
            BinOp::Shr if s == Scalar::U32 => OP_SHIFT_RIGHT_LOGICAL,
            BinOp::LogicAnd if boolean => OP_LOGICAL_AND,
            BinOp::LogicOr if boolean => OP_LOGICAL_OR,
            BinOp::Eq if boolean => OP_LOGICAL_EQUAL,
            BinOp::Eq if float => OP_F_ORD_EQUAL,
            BinOp::Eq if int => OP_I_EQUAL,
            BinOp::Neq if boolean => OP_LOGICAL_NOT_EQUAL,
            BinOp::Neq if float => OP_F_UNORD_NOT_EQUAL,
            BinOp::Neq if int => OP_I_NOT_EQUAL,
            BinOp::Lt if float => OP_F_ORD_LESS_THAN,
            BinOp::Lt if s == Scalar::I32 => OP_S_LESS_THAN,
            BinOp::Lt if s == Scalar::U32 => OP_U_LESS_THAN,
            BinOp::Leq if float => OP_F_ORD_LESS_THAN_EQUAL,
            BinOp::Leq if s == Scalar::I32 => OP_S_LESS_THAN_EQUAL,
            BinOp::Leq if s == Scalar::U32 => OP_U_LESS_THAN_EQUAL,
            BinOp::Gt if float => OP_F_ORD_GREATER_THAN,
            BinOp::Gt if s == Scalar::I32 => OP_S_GREATER_THAN,
            BinOp::Gt if s == Scalar::U32 => OP_U_GREATER_THAN,
            BinOp::Geq if float => OP_F_ORD_GREATER_THAN_EQUAL,
            BinOp::Geq if s == Scalar::I32 => OP_S_GREATER_THAN_EQUAL,
            BinOp::Geq if s == Scalar::U32 => OP_U_GREATER_THAN_EQUAL,
            _ => return err(format!("{}: {op:?} of {at:?}", cx.f.name)),
        };
        let t = self.ty(rt)?;
        Ok(self.ins(cx, o, t, &[x, y]))
    }

    /// naga `write_wrapped_binary_op`, inlined: the divisor becomes 1 when
    /// it is 0, or when a signed division is `MIN / -1`.
    fn safe_int_div(
        &mut self,
        cx: &mut FnCx<'m>,
        op: BinOp,
        l: u32,
        r: u32,
        ty: Ty,
    ) -> Result<u32, LowerError> {
        let n = ty.lanes;
        let signed = ty.scalar.is_signed();
        let bool_t = self.ty(ty.with_scalar(Scalar::B32))?;
        let t = self.ty(ty)?;
        let zero = self.constant(ty.scalar, n, 0)?;
        let one = self.constant(ty.scalar, n, 1)?;
        let r_zero = self.ins(cx, OP_I_EQUAL, bool_t, &[r, zero]);
        let bad = if signed {
            let min = self.constant(Scalar::I32, n, 0x8000_0000)?;
            let neg = self.constant(Scalar::I32, n, 0xffff_ffff)?;
            let l_min = self.ins(cx, OP_I_EQUAL, bool_t, &[l, min]);
            let r_neg = self.ins(cx, OP_I_EQUAL, bool_t, &[r, neg]);
            let both = self.ins(cx, OP_LOGICAL_AND, bool_t, &[l_min, r_neg]);
            self.ins(cx, OP_LOGICAL_OR, bool_t, &[r_zero, both])
        } else {
            r_zero
        };
        let d = self.ins(cx, OP_SELECT, t, &[bad, one, r]);
        Ok(match (op, signed) {
            (BinOp::Div, true) => self.ins(cx, OP_S_DIV, t, &[l, d]),
            (BinOp::Div, false) => self.ins(cx, OP_U_DIV, t, &[l, d]),
            (_, true) => {
                // l - (l / d) * d, not OpSRem: see the module comment.
                let q = self.ins(cx, OP_S_DIV, t, &[l, d]);
                let p = self.ins(cx, OP_I_MUL, t, &[q, d]);
                self.ins(cx, OP_I_SUB, t, &[l, p])
            }
            (_, false) => self.ins(cx, OP_U_MOD, t, &[l, d]),
        })
    }

    // r[impl shokado.spirv.convert-clamp]
    fn convert(&mut self, cx: &mut FnCx<'m>, v: u32, from: Ty, to: Ty) -> Result<u32, LowerError> {
        if from.lanes != to.lanes {
            return err(format!("{}: convert changes the lane count", cx.f.name));
        }
        if from.scalar == to.scalar {
            return Ok(v);
        }
        let n = to.lanes;
        let t = self.ty(to)?;
        Ok(match (from.scalar, to.scalar) {
            (Scalar::I32, Scalar::F32) => self.ins(cx, OP_CONVERT_S_TO_F, t, &[v]),
            (Scalar::U32, Scalar::F32) => self.ins(cx, OP_CONVERT_U_TO_F, t, &[v]),
            (Scalar::F32, Scalar::I32) | (Scalar::F32, Scalar::U32) => {
                // naga `write_as`: clamp to the largest floats that the
                // target holds, so the conversion is never out of range.
                let (lo, hi, op) = if to.scalar == Scalar::I32 {
                    (-2_147_483_648.0f32, 2_147_483_520.0f32, OP_CONVERT_F_TO_S)
                } else {
                    (0.0f32, 4_294_967_040.0f32, OP_CONVERT_F_TO_U)
                };
                let lo = self.constant(Scalar::F32, n, lo.to_bits())?;
                let hi = self.constant(Scalar::F32, n, hi.to_bits())?;
                let ft = self.ty(from)?;
                let c = self.ext(cx, GL_F_CLAMP, ft, &[v, lo, hi]);
                self.ins(cx, op, t, &[c])
            }
            (Scalar::I32, Scalar::U32) | (Scalar::U32, Scalar::I32) => {
                self.ins(cx, OP_BITCAST, t, &[v])
            }
            (Scalar::B32, s) if s != Scalar::Void => {
                let one = if s == Scalar::F32 {
                    1.0f32.to_bits()
                } else {
                    1
                };
                let one = self.constant(s, n, one)?;
                let zero = self.constant(s, n, 0)?;
                self.ins(cx, OP_SELECT, t, &[v, one, zero])
            }
            (Scalar::I32 | Scalar::U32, Scalar::B32) => {
                let zero = self.constant(from.scalar, n, 0)?;
                self.ins(cx, OP_I_NOT_EQUAL, t, &[v, zero])
            }
            (Scalar::F32, Scalar::B32) => {
                let zero = self.constant(Scalar::F32, n, 0)?;
                self.ins(cx, OP_F_UNORD_NOT_EQUAL, t, &[v, zero])
            }
            _ => return err(format!("no conversion from {from:?} to {to:?}")),
        })
    }
}
