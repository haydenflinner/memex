//! The input IR: the Shokado SSA IR, in a form that this crate can own.
//!
//! `host/shokado-wasm` builds Shokado IR through `skd_irb_*` calls. The
//! tags here have the same numbers as its `SKD_IRB_*` constants, so a
//! later adapter can map each call to one node without a lookup table:
//!
//! - [`Scalar::tag`]: `SKD_IRB_VOID` 0, `U32` 1, `I32` 2, `F32` 3, `B32` 4.
//! - [`BinOp::tag`]: `SKD_IRB_OP_ADD` 1 to `SKD_IRB_OP_LOR` 18.
//! - [`UnOp::tag`]: `SKD_IRB_OP_NEG` 19, `NOT` 20, `BNOT` 21.
//! - [`Builtin`]: `skd_irb_dispatch_tid_x`, `wg_id_x`, `wg_local_idx` and
//!   `wg_count_x`.
//!
//! A function holds an arena of typed expression nodes and a body of
//! structured statements (`if`, `loop`, `break`, `continue`, `return`),
//! the same structure that `skd_irb_if_begin` and `skd_irb_loop_begin`
//! give. The lowering emits a node at its first use, as an SSA value,
//! and reuses it in each block that its block dominates. A
//! [`Stmt::Eval`] pins a load or a call to its place in the body.

// r[impl shokado.spirv.ir-tags]
/// A scalar type, with the tags of `SKD_IRB_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scalar {
    Void,
    U32,
    I32,
    F32,
    B32,
}

impl Scalar {
    /// The `SKD_IRB_*` tag.
    pub const fn tag(self) -> u32 {
        match self {
            Scalar::Void => 0,
            Scalar::U32 => 1,
            Scalar::I32 => 2,
            Scalar::F32 => 3,
            Scalar::B32 => 4,
        }
    }

    pub const fn from_tag(tag: u32) -> Option<Scalar> {
        match tag {
            0 => Some(Scalar::Void),
            1 => Some(Scalar::U32),
            2 => Some(Scalar::I32),
            3 => Some(Scalar::F32),
            4 => Some(Scalar::B32),
            _ => None,
        }
    }

    pub const fn is_int(self) -> bool {
        matches!(self, Scalar::U32 | Scalar::I32)
    }

    pub const fn is_signed(self) -> bool {
        matches!(self, Scalar::I32)
    }
}

/// A scalar or a vector of 2 to 4 lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ty {
    pub scalar: Scalar,
    pub lanes: u8,
}

impl Ty {
    pub const VOID: Ty = Ty::new(Scalar::Void, 1);
    pub const U32: Ty = Ty::new(Scalar::U32, 1);
    pub const I32: Ty = Ty::new(Scalar::I32, 1);
    pub const F32: Ty = Ty::new(Scalar::F32, 1);
    pub const BOOL: Ty = Ty::new(Scalar::B32, 1);
    pub const VEC2: Ty = Ty::new(Scalar::F32, 2);
    pub const VEC4: Ty = Ty::new(Scalar::F32, 4);

    pub const fn new(scalar: Scalar, lanes: u8) -> Ty {
        Ty { scalar, lanes }
    }

    /// The same lane count with another scalar.
    pub const fn with_scalar(self, scalar: Scalar) -> Ty {
        Ty::new(scalar, self.lanes)
    }
}

/// Binary operators, with the tags of `SKD_IRB_OP_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Neq,
    Lt,
    Leq,
    Gt,
    Geq,
    LogicAnd,
    LogicOr,
}

const BIN_OPS: [BinOp; 18] = [
    BinOp::Add,
    BinOp::Sub,
    BinOp::Mul,
    BinOp::Div,
    BinOp::Rem,
    BinOp::BitAnd,
    BinOp::BitOr,
    BinOp::BitXor,
    BinOp::Shl,
    BinOp::Shr,
    BinOp::Eq,
    BinOp::Neq,
    BinOp::Lt,
    BinOp::Leq,
    BinOp::Gt,
    BinOp::Geq,
    BinOp::LogicAnd,
    BinOp::LogicOr,
];

impl BinOp {
    /// The `SKD_IRB_OP_*` tag, 1 to 18.
    pub fn tag(self) -> u32 {
        BIN_OPS
            .iter()
            .position(|o| *o == self)
            .map_or(0, |i| i as u32 + 1)
    }

    pub fn from_tag(tag: u32) -> Option<BinOp> {
        if tag == 0 {
            return None;
        }
        BIN_OPS.get(tag as usize - 1).copied()
    }

    /// True for an operator whose result is a boolean.
    pub fn is_compare(self) -> bool {
        matches!(
            self,
            BinOp::Eq
                | BinOp::Neq
                | BinOp::Lt
                | BinOp::Leq
                | BinOp::Gt
                | BinOp::Geq
                | BinOp::LogicAnd
                | BinOp::LogicOr
        )
    }
}

/// Unary operators, with the tags of `SKD_IRB_OP_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

impl UnOp {
    pub const fn tag(self) -> u32 {
        match self {
            UnOp::Neg => 19,
            UnOp::Not => 20,
            UnOp::BitNot => 21,
        }
    }

    pub const fn from_tag(tag: u32) -> Option<UnOp> {
        match tag {
            19 => Some(UnOp::Neg),
            20 => Some(UnOp::Not),
            21 => Some(UnOp::BitNot),
            _ => None,
        }
    }
}

/// The compute built-ins of the Shokado IR builder. Each is a `u32`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Builtin {
    /// `skd_irb_dispatch_tid_x`: `GlobalInvocationId.x`.
    DispatchTidX,
    /// `skd_irb_wg_id_x`: `WorkgroupId.x`.
    WgIdX,
    /// `skd_irb_wg_local_idx`: `LocalInvocationIndex`.
    WgLocalIdx,
    /// `skd_irb_wg_count_x`: `NumWorkgroups.x`.
    WgCountX,
}

/// The index of an expression node in its function.
pub type ExprId = u32;
/// The index of a function in its module.
pub type FnId = u32;

/// An expression. Its type is in the [`Node`] that holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    ConstU32(u32),
    ConstI32(i32),
    ConstF32(f32),
    ConstBool(bool),
    Param(u32),
    Binary(BinOp, ExprId, ExprId),
    Unary(UnOp, ExprId),
    /// A conversion to the node's type from the operand's type.
    Convert(ExprId),
    /// `cond ? a : b`, lane by lane.
    Select(ExprId, ExprId, ExprId),
    Call(FnId, Vec<ExprId>),
    LoadLocal(u32),
    StorageLoad {
        buffer: u32,
        index: ExprId,
    },
    AtomicAddU32 {
        buffer: u32,
        index: ExprId,
        delta: ExprId,
    },
    UniformField {
        block: u32,
        field: u32,
    },
    Builtin(Builtin),
    /// An input of the entry point, by its index in [`Entry::inputs`].
    Input(u32),
    Construct(Vec<ExprId>),
    Extract(ExprId, u32),
    Splat(ExprId),
    /// One texel of a texture at integer coordinates, mip level 0.
    TexelFetch {
        texture: u32,
        x: ExprId,
        y: ExprId,
    },
    /// `min(max(x, lo), hi)`.
    Clamp(ExprId, ExprId, ExprId),
}

impl Expr {
    /// The expressions that this one reads.
    pub fn operands(&self) -> Vec<ExprId> {
        match self {
            Expr::Binary(_, a, b) => vec![*a, *b],
            Expr::Unary(_, a) | Expr::Convert(a) | Expr::Extract(a, _) | Expr::Splat(a) => {
                vec![*a]
            }
            Expr::Select(c, a, b) | Expr::Clamp(c, a, b) => vec![*c, *a, *b],
            Expr::Call(_, args) | Expr::Construct(args) => args.clone(),
            Expr::StorageLoad { index, .. } => vec![*index],
            Expr::AtomicAddU32 { index, delta, .. } => vec![*index, *delta],
            Expr::TexelFetch { x, y, .. } => vec![*x, *y],
            _ => Vec::new(),
        }
    }
}

/// An expression with its type.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub expr: Expr,
    pub ty: Ty,
}

/// A structured statement.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    /// Emit an expression here, for its side effect or its order.
    Eval(ExprId),
    Store {
        local: u32,
        value: ExprId,
    },
    StorageStore {
        buffer: u32,
        index: ExprId,
        value: ExprId,
    },
    /// Write an output of the entry point.
    Output {
        index: u32,
        value: ExprId,
    },
    If {
        cond: ExprId,
        then: Vec<Stmt>,
        els: Vec<Stmt>,
    },
    /// A loop with no condition of its own; `Break` leaves it.
    Loop {
        body: Vec<Stmt>,
    },
    Break,
    Continue,
    Return(Option<ExprId>),
    /// Fragment only: drop the fragment (`OpKill`).
    Discard,
}

impl Stmt {
    /// The expressions that this statement reads, not those of nested
    /// statements.
    pub fn roots(&self) -> Vec<ExprId> {
        match self {
            Stmt::Eval(e) => vec![*e],
            Stmt::Store { value, .. } | Stmt::Output { value, .. } => vec![*value],
            Stmt::StorageStore { index, value, .. } => vec![*index, *value],
            Stmt::If { cond, .. } => vec![*cond],
            Stmt::Return(Some(e)) => vec![*e],
            _ => Vec::new(),
        }
    }

    /// The nested statement lists.
    pub fn children(&self) -> Vec<&[Stmt]> {
        match self {
            Stmt::If { then, els, .. } => vec![then.as_slice(), els.as_slice()],
            Stmt::Loop { body } => vec![body.as_slice()],
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Compute { workgroup: [u32; 3] },
    Vertex,
    Fragment,
}

/// Where an input or an output of an entry point lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoKind {
    Location(u32),
    Position,
    FragCoord,
    FragDepth,
    VertexIndex,
    InstanceIndex,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Io {
    pub name: String,
    pub kind: IoKind,
    pub ty: Ty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub stage: Stage,
    pub inputs: Vec<Io>,
    pub outputs: Vec<Io>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub locals: Vec<Ty>,
    pub nodes: Vec<Node>,
    pub body: Vec<Stmt>,
    pub entry: Option<Entry>,
}

impl Function {
    pub fn new(name: &str, params: Vec<Ty>, ret: Ty) -> Function {
        Function {
            name: name.to_string(),
            params,
            ret,
            locals: Vec::new(),
            nodes: Vec::new(),
            body: Vec::new(),
            entry: None,
        }
    }

    /// An entry point: no parameters and no return value.
    pub fn entry(name: &str, stage: Stage) -> Function {
        let mut f = Function::new(name, Vec::new(), Ty::VOID);
        f.entry = Some(Entry {
            stage,
            inputs: Vec::new(),
            outputs: Vec::new(),
        });
        f
    }

    pub fn push(&mut self, expr: Expr, ty: Ty) -> ExprId {
        self.nodes.push(Node { expr, ty });
        self.nodes.len() as ExprId - 1
    }

    pub fn ty_of(&self, e: ExprId) -> Ty {
        self.nodes.get(e as usize).map_or(Ty::VOID, |n| n.ty)
    }

    pub fn u32(&mut self, v: u32) -> ExprId {
        self.push(Expr::ConstU32(v), Ty::U32)
    }
    pub fn i32(&mut self, v: i32) -> ExprId {
        self.push(Expr::ConstI32(v), Ty::I32)
    }
    pub fn f32(&mut self, v: f32) -> ExprId {
        self.push(Expr::ConstF32(v), Ty::F32)
    }
    pub fn bool(&mut self, v: bool) -> ExprId {
        self.push(Expr::ConstBool(v), Ty::BOOL)
    }
    pub fn param(&mut self, i: u32) -> ExprId {
        let ty = self.params.get(i as usize).copied().unwrap_or(Ty::VOID);
        self.push(Expr::Param(i), ty)
    }

    /// A binary operation. A comparison gives booleans with the operand's
    /// lane count; any other operator gives the operand's type.
    pub fn bin(&mut self, op: BinOp, a: ExprId, b: ExprId) -> ExprId {
        let t = self.ty_of(a);
        let ty = if op.is_compare() {
            t.with_scalar(Scalar::B32)
        } else {
            t
        };
        self.push(Expr::Binary(op, a, b), ty)
    }

    pub fn un(&mut self, op: UnOp, a: ExprId) -> ExprId {
        let ty = self.ty_of(a);
        self.push(Expr::Unary(op, a), ty)
    }

    pub fn convert(&mut self, a: ExprId, to: Scalar) -> ExprId {
        let ty = self.ty_of(a).with_scalar(to);
        self.push(Expr::Convert(a), ty)
    }

    pub fn select(&mut self, cond: ExprId, a: ExprId, b: ExprId) -> ExprId {
        let ty = self.ty_of(a);
        self.push(Expr::Select(cond, a, b), ty)
    }

    pub fn call(&mut self, f: FnId, args: Vec<ExprId>, ret: Ty) -> ExprId {
        self.push(Expr::Call(f, args), ret)
    }

    /// A new function-local variable.
    pub fn local(&mut self, ty: Ty) -> u32 {
        self.locals.push(ty);
        self.locals.len() as u32 - 1
    }

    pub fn load(&mut self, local: u32) -> ExprId {
        let ty = self.locals.get(local as usize).copied().unwrap_or(Ty::VOID);
        self.push(Expr::LoadLocal(local), ty)
    }

    pub fn extract(&mut self, v: ExprId, lane: u32) -> ExprId {
        let ty = Ty::new(self.ty_of(v).scalar, 1);
        self.push(Expr::Extract(v, lane), ty)
    }

    pub fn construct(&mut self, parts: Vec<ExprId>) -> ExprId {
        let scalar = parts.first().map_or(Scalar::F32, |p| self.ty_of(*p).scalar);
        let ty = Ty::new(scalar, parts.len() as u8);
        self.push(Expr::Construct(parts), ty)
    }

    /// The expressions that the body reads, directly or through other
    /// expressions. An expression that no statement reads is dead, and
    /// the lowering never emits it.
    pub fn live_exprs(&self) -> Vec<bool> {
        let mut live = vec![false; self.nodes.len()];
        let mut stack = Vec::new();
        let mut lists: Vec<&[Stmt]> = vec![self.body.as_slice()];
        while let Some(list) = lists.pop() {
            for s in list {
                stack.extend(s.roots());
                lists.extend(s.children());
            }
        }
        while let Some(e) = stack.pop() {
            let i = e as usize;
            if i >= live.len() || live[i] {
                continue;
            }
            live[i] = true;
            stack.extend(self.nodes[i].expr.operands());
        }
        live
    }
}

/// A storage buffer: a runtime array of one scalar type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageBuffer {
    pub name: String,
    pub binding: u32,
    pub elem: Scalar,
    pub read_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// A uniform buffer, std140, in descriptor set 0.
    Uniform,
    /// Push constants, std430, with no descriptor.
    PushConstant,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UniformBlock {
    pub name: String,
    pub binding: u32,
    pub kind: BlockKind,
    pub fields: Vec<(String, Ty)>,
}

/// A sampled 2D float texture that the shader reads with `TexelFetch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texture {
    pub name: String,
    pub binding: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Module {
    pub functions: Vec<Function>,
    pub storage: Vec<StorageBuffer>,
    pub uniforms: Vec<UniformBlock>,
    pub textures: Vec<Texture>,
}

impl Module {
    pub fn new() -> Module {
        Module::default()
    }

    pub fn add_function(&mut self, f: Function) -> FnId {
        self.functions.push(f);
        self.functions.len() as FnId - 1
    }

    pub fn add_storage(&mut self, name: &str, binding: u32, elem: Scalar, read_only: bool) -> u32 {
        self.storage.push(StorageBuffer {
            name: name.to_string(),
            binding,
            elem,
            read_only,
        });
        self.storage.len() as u32 - 1
    }

    pub fn add_uniform(
        &mut self,
        name: &str,
        binding: u32,
        kind: BlockKind,
        fields: Vec<(String, Ty)>,
    ) -> u32 {
        self.uniforms.push(UniformBlock {
            name: name.to_string(),
            binding,
            kind,
            fields,
        });
        self.uniforms.len() as u32 - 1
    }

    pub fn add_texture(&mut self, name: &str, binding: u32) -> u32 {
        self.textures.push(Texture {
            name: name.to_string(),
            binding,
        });
        self.textures.len() as u32 - 1
    }

    pub fn function_by_name(&self, name: &str) -> Option<FnId> {
        self.functions
            .iter()
            .position(|f| f.name == name)
            .map(|i| i as FnId)
    }

    /// The functions that are entry points, in order.
    pub fn entry_points(&self) -> Vec<FnId> {
        (0..self.functions.len() as FnId)
            .filter(|i| self.functions[*i as usize].entry.is_some())
            .collect()
    }

    /// The functions that `root` reaches through calls in live
    /// expressions, `root` first.
    pub fn reachable(&self, root: FnId) -> Vec<FnId> {
        let mut seen = vec![false; self.functions.len()];
        let mut order = Vec::new();
        let mut stack = vec![root];
        while let Some(f) = stack.pop() {
            let Some(func) = self.functions.get(f as usize) else {
                continue;
            };
            if seen[f as usize] {
                continue;
            }
            seen[f as usize] = true;
            order.push(f);
            let live = func.live_exprs();
            for (i, n) in func.nodes.iter().enumerate() {
                if let (true, Expr::Call(callee, _)) = (live[i], &n.expr) {
                    stack.push(*callee);
                }
            }
        }
        order
    }
}
