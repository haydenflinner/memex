//! Types: the Nina to TypeScript type table, and the prover.
//!
//! | Nina            | TypeScript            |
//! | ---             | ---                   |
//! | `int`, `float`  | `number`              |
//! | `bool`          | `boolean`             |
//! | `str`           | `string`              |
//! | `[T]`           | `T[]`                 |
//! | `{V}`           | `Record<string, V>`   |
//! | `(A, B)`        | `[A, B]`              |
//! | `T?`            | `T \| null`           |
//! | `T!`            | `T` (throws)          |
//! | `A \| B`        | `A \| B`              |
//! | `(A, B) -> R`   | `(a: A, b: B) => R`   |
//! | `Bytes`         | `Uint8Array`          |
//! | `Json`/`Unknown`| `unknown`             |
//! | a struct `S`    | `S` (interface/class) |
//! | an enum `E`     | `E` (union)           |
//! | a type alias    | `export type X = ...` |

use crate::{Decls, emit::Gen, names};
use parse::{
    Access, AccessKind, EqualityOp, EvaluationOp, Expr, ExprKind, FieldKey, Ident, Literal, Member, UnaryOp,
    components::Annotation, lex::TyKw,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Str,
    Null,
    Html,
    Bytes,
    TypedArray(String),
    Regex,
    Json,
    Any,
    List(Box<Ty>),
    Dict(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Set(Box<Ty>),
    Tuple(Vec<Ty>),
    Union(Vec<Ty>),
    Struct(String),
    Enum(String),
    Opt(Box<Ty>),
    Fn(Vec<Ty>, Box<Ty>),
    Unknown,
}

impl Ty {
    pub fn is_str(&self, decls: &Decls) -> bool {
        match self {
            Ty::Str => true,
            Ty::Enum(n) => decls.string_enums.contains_key(n),
            Ty::Union(ps) => !ps.is_empty() && ps.iter().all(|p| p.is_str(decls)),
            _ => false,
        }
    }

    pub fn is_number(&self) -> bool {
        match self {
            Ty::Int | Ty::Float => true,
            Ty::Union(parts) => !parts.is_empty() && parts.iter().all(Ty::is_number),
            _ => false,
        }
    }

    /// Strip `Opt(...)` and `Null` branches from a `Union(...)` (representing `T | undefined` / `T | null`).
    pub fn unwrap_nullish(self) -> Ty {
        match self {
            Ty::Opt(inner) => inner.unwrap_nullish(),
            Ty::Union(parts) => {
                let mut kept: Vec<Ty> = parts
                    .into_iter()
                    .map(Ty::unwrap_nullish)
                    .filter(|p| *p != Ty::Null)
                    .collect();
                match kept.len() {
                    0 => Ty::Null,
                    1 => kept.pop().unwrap(),
                    _ => Ty::Union(kept),
                }
            }
            other => other,
        }
    }

    /// A value `===` compares the way Nina's `==` does: a number, a
    /// bool, a string, null, a string-union enum, or an option of one.
    pub fn is_scalar(&self, decls: &Decls) -> bool {
        match self {
            Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Null | Ty::Any => true,
            Ty::Enum(name) => decls.string_enums.contains_key(name),
            Ty::Opt(inner) => inner.is_scalar(decls),
            Ty::Union(parts) => !parts.is_empty() && parts.iter().all(|p| p.is_scalar(decls)),
            _ => false,
        }
    }

    /// The one type two branches share. An empty list takes the other
    /// branch's element, and null beside a value is an option.
    pub fn join(self, other: Ty) -> Ty {
        match (self, other) {
            (a, b) if a == b => a,
            (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int) => Ty::Float,
            (Ty::List(a), Ty::List(b)) if *a == Ty::Unknown => Ty::List(b),
            (Ty::List(a), Ty::List(b)) if *b == Ty::Unknown => Ty::List(a),
            (Ty::Null, Ty::Opt(t)) | (Ty::Opt(t), Ty::Null) => Ty::Opt(t),
            (Ty::Null, t) | (t, Ty::Null) if t != Ty::Unknown => Ty::Opt(Box::new(t)),
            _ => Ty::Unknown,
        }
    }

    /// Whether the type holds a struct or an enum of the file.
    pub fn names_a_type(&self) -> bool {
        match self {
            Ty::Struct(_) | Ty::Enum(_) => true,
            Ty::List(t) | Ty::Dict(t) | Ty::Opt(t) => t.names_a_type(),
            Ty::Tuple(ts) | Ty::Union(ts) => ts.iter().any(Ty::names_a_type),
            _ => false,
        }
    }

    /// The type as TypeScript text, when all of it is known.
    pub fn ts(&self) -> Option<String> {
        Some(match self {
            Ty::Int | Ty::Float => "number".into(),
            Ty::Bool => "boolean".into(),
            Ty::Str => "string".into(),
            Ty::Null => "null".into(),
            Ty::Html => "string".into(),
            Ty::Bytes => "Uint8Array".into(),
            Ty::TypedArray(t) => t.clone(),
            Ty::Regex => "RegExp".into(),
            Ty::Json => "unknown".into(),
            Ty::Any => "any".into(),
            // A kit type `k::Op` reads `k.Op` through `import * as k`.
            Ty::Struct(name) | Ty::Enum(name) => ts_path(name, false),
            Ty::List(t) if matches!(**t, Ty::Opt(_) | Ty::Union(_)) => format!("({})[]", t.ts()?),
            Ty::List(t) => format!("{}[]", t.ts()?),
            Ty::Dict(t) => format!("Record<string, {}>", t.ts()?),
            Ty::Map(k, v) => format!("Map<{}, {}>", k.ts()?, v.ts()?),
            Ty::Set(t) => format!("Set<{}>", t.ts()?),
            Ty::Tuple(ts) => {
                let parts: Option<Vec<String>> = ts.iter().map(Ty::ts).collect();
                format!("[{}]", parts?.join(", "))
            }
            Ty::Union(ts) => {
                let parts: Option<Vec<String>> = ts.iter().map(Ty::ts).collect();
                parts?.join(" | ")
            }
            Ty::Opt(t) => format!("{} | null", t.ts()?),
            Ty::Fn(params, ret) => {
                let ps: Option<Vec<String>> = params
                    .iter()
                    .enumerate()
                    .map(|(i, p)| Some(format!("{}: {}", (b'a' + (i as u8 % 26)) as char, p.ts()?)))
                    .collect();
                let r = if matches!(**ret, Ty::Null) { "void".into() } else { ret.ts()? };
                format!("({}) => {r}", ps?.join(", "))
            }
            Ty::Unknown => return None,
        })
    }
}

impl Decls {
    /// The prover's reading of a declared type.
    pub fn ty(&self, a: &Annotation) -> Ty {
        self.ty_depth(a, 0)
    }

    fn ty_depth(&self, a: &Annotation, depth: usize) -> Ty {
        if depth > 8 {
            return Ty::Unknown;
        }
        match a {
            Annotation::Kw(TyKw::Int) => Ty::Int,
            Annotation::Kw(TyKw::Float) => Ty::Float,
            Annotation::Kw(TyKw::Bool) => Ty::Bool,
            Annotation::Kw(TyKw::Str) => Ty::Str,
            Annotation::Array(inner, dims) if dims.is_empty() => Ty::List(Box::new(self.ty_depth(inner, depth + 1))),
            Annotation::Dictionary(inner) => Ty::Dict(Box::new(self.ty_depth(inner, depth + 1))),
            Annotation::Tuple(parts) => Ty::Tuple(parts.iter().map(|p| self.ty_depth(p, depth + 1)).collect()),
            Annotation::Union(parts) => Ty::Union(parts.iter().map(|p| self.ty_depth(p, depth + 1)).collect()),
            Annotation::Option(inner) => Ty::Opt(Box::new(self.ty_depth(inner, depth + 1))),
            Annotation::Result(inner) => self.ty_depth(inner, depth + 1),
            Annotation::Graded(inner, _, _) => self.ty_depth(inner, depth + 1),
            Annotation::Inout(_, inner) => self.ty_depth(inner, depth + 1),
            Annotation::Function(params, ret) => Ty::Fn(
                params.iter().map(|p| self.ty_depth(p, depth + 1)).collect(),
                Box::new(if **ret == Annotation::Unit { Ty::Null } else { self.ty_depth(ret, depth + 1) }),
            ),
            Annotation::Ty(name) if name.lexeme == "Html" => Ty::Html,
            Annotation::Ty(name) if name.lexeme == "Bytes" => Ty::Bytes,
            Annotation::Ty(name) if name.lexeme == "F32Array" => Ty::TypedArray("Float32Array".into()),
            Annotation::Ty(name) if name.lexeme == "F64Array" => Ty::TypedArray("Float64Array".into()),
            Annotation::Ty(name) if name.lexeme == "U8Array" => Ty::TypedArray("Uint8Array".into()),
            Annotation::Ty(name) if name.lexeme == "I32Array" => Ty::TypedArray("Int32Array".into()),
            Annotation::Ty(name) if name.lexeme == "U32Array" => Ty::TypedArray("Uint32Array".into()),
            Annotation::Ty(name) if name.lexeme == "U16Array" => Ty::TypedArray("Uint16Array".into()),
            Annotation::Ty(name) if name.lexeme == "Regex" => Ty::Regex,
            Annotation::Ty(name) if name.lexeme == "DataView" => Ty::TypedArray("DataView".into()),
            Annotation::Ty(name) if matches!(name.lexeme.as_str(), "Json" | "Unknown") => Ty::Json,
            Annotation::Ty(name) if name.lexeme == "JsAny" => Ty::Any,
            Annotation::Ty(name) if name.lexeme == "Undef" => Ty::Null,
            Annotation::Ty(name) if self.structs.contains_key(&name.lexeme) || self.extern_structs.contains(&name.lexeme) => Ty::Struct(name.lexeme.clone()),
            Annotation::Ty(name) if self.enums.contains_key(&name.lexeme) => Ty::Enum(name.lexeme.clone()),
            Annotation::Ty(name) if self.raw_types.contains_key(&name.lexeme) => Ty::Any,
            Annotation::Ty(name) if self.type_aliases.contains_key(&name.lexeme) => {
                self.ty_depth(&self.type_aliases[&name.lexeme].annotation, depth + 1)
            }
            Annotation::Path(path) if path.len() == 2 && self.namespaces.contains_key(&path[0].lexeme) => {
                let q = format!("{}::{}", path[0].lexeme, path[1].lexeme);
                self.ty_depth(&Annotation::Ty(Ident::new(q, path[0].location)), depth + 1)
            }
            Annotation::Applied(path, args) if path.len() == 2 && self.namespaces.contains_key(&path[0].lexeme) => {
                let q = format!("{}::{}", path[0].lexeme, path[1].lexeme);
                self.ty_depth(&Annotation::Applied(vec![Ident::new(q, path[0].location)], args.clone()), depth + 1)
            }
            Annotation::Applied(path, args) => {
                if let Some(head) = path.last() {
                    if head.lexeme == "Map" && args.len() == 2 {
                        return Ty::Map(
                            Box::new(self.ty_depth(&args[0], depth + 1)),
                            Box::new(self.ty_depth(&args[1], depth + 1)),
                        );
                    }
                    if head.lexeme == "Set" && args.len() == 1 {
                        return Ty::Set(Box::new(self.ty_depth(&args[0], depth + 1)));
                    }
                    if self.structs.contains_key(&head.lexeme) || self.extern_structs.contains(&head.lexeme) {
                        return Ty::Struct(head.lexeme.clone());
                    }
                    if self.enums.contains_key(&head.lexeme) {
                        return Ty::Enum(head.lexeme.clone());
                    }
                    if let Some(ta) = self.type_aliases.get(&head.lexeme) {
                        return self.ty_depth(&ta.annotation, depth + 1);
                    }
                }
                Ty::Unknown
            }
            _ => Ty::Unknown,
        }
    }

    /// The type of field `field` of struct `name`.
    pub fn field(&self, name: &str, field: &str) -> Option<&Annotation> {
        self.structs.get(name)?.fields.iter().find_map(|f| match &f.name {
            FieldKey::Ident(i) if i.lexeme == field => Some(&f.annotation),
            _ => None,
        })
    }

    /// The payload of variant `variant` of enum `name`.
    pub fn member(&self, name: &str, variant: &str) -> Option<&Member> {
        self.enums.get(name)?.members.iter().find_map(|(v, m)| (v.lexeme == variant).then_some(m))
    }
}

impl Gen<'_> {
    /// A declared type as TypeScript text. A type outside the table is
    /// refused at `at`.
    pub fn ts_type(&mut self, a: &Annotation, at: usize) -> String {
        let refuse = |g: &mut Self, what: &str, why: &str| g.refuse(at, what, why);
        match a {
            Annotation::Kw(TyKw::Int | TyKw::Float) => "number".into(),
            Annotation::Kw(TyKw::Bool) => "boolean".into(),
            Annotation::Kw(TyKw::Str) => "string".into(),
            Annotation::Array(inner, dims) if dims.is_empty() => {
                let inner_ts = self.ts_type(inner, at);
                match **inner {
                    Annotation::Option(_) | Annotation::Function(..) | Annotation::Union(_) => format!("({inner_ts})[]"),
                    _ => format!("{inner_ts}[]"),
                }
            }
            Annotation::Array(..) => refuse(self, "fixed-size list type", "TypeScript arrays carry no length"),
            Annotation::Dictionary(inner) => format!("Record<string, {}>", self.ts_type(inner, at)),
            Annotation::Tuple(parts) => {
                let ts_parts: Vec<String> = parts.iter().map(|p| self.ts_type(p, at)).collect();
                format!("[{}]", ts_parts.join(", "))
            }
            Annotation::Union(parts) => {
                let ts_parts: Vec<String> = parts.iter().map(|p| self.ts_type(p, at)).collect();
                ts_parts.join(" | ")
            }
            Annotation::Option(inner) => {
                let inner_ts = self.ts_type(inner, at);
                match **inner {
                    Annotation::Function(..) => format!("({inner_ts}) | null"),
                    Annotation::Option(_) => refuse(self, "option of an option", "`T | null | null` loses a level"),
                    _ => format!("{inner_ts} | null"),
                }
            }
            Annotation::Result(inner) => self.ts_type(inner, at),
            Annotation::Graded(inner, _, _) => self.ts_type(inner, at),
            Annotation::Function(params, ret) => {
                let params: Vec<String> = params
                    .iter()
                    .enumerate()
                    .map(|(i, p)| format!("{}: {}", (b'a' + (i as u8 % 26)) as char, self.ts_type(p, at)))
                    .collect();
                let ret = if **ret == Annotation::Unit { "void".to_string() } else { self.ts_type(ret, at) };
                format!("({}) => {ret}", params.join(", "))
            }
            Annotation::Ty(name) if name.lexeme == "Html" => "string".into(),
            Annotation::Ty(name) if name.lexeme == "Bytes" => "Uint8Array".into(),
            Annotation::Ty(name) if name.lexeme == "F32Array" => "Float32Array".into(),
            Annotation::Ty(name) if name.lexeme == "F64Array" => "Float64Array".into(),
            Annotation::Ty(name) if name.lexeme == "U8Array" => "Uint8Array".into(),
            Annotation::Ty(name) if name.lexeme == "I32Array" => "Int32Array".into(),
            Annotation::Ty(name) if name.lexeme == "U32Array" => "Uint32Array".into(),
            Annotation::Ty(name) if name.lexeme == "U16Array" => "Uint16Array".into(),
            Annotation::Ty(name) if name.lexeme == "Regex" => "RegExp".into(),
            Annotation::Ty(name) if name.lexeme == "DataView" => "DataView".into(),
            Annotation::Ty(name) if matches!(name.lexeme.as_str(), "Json" | "Unknown") => "unknown".into(),
            Annotation::Ty(name) if name.lexeme == "JsAny" => "any".into(),
            Annotation::Ty(name) if name.lexeme == "Undef" => "undefined".into(),
            Annotation::Ty(name) if self.has_type_param(&name.lexeme) => name.lexeme.clone(),
            Annotation::Ty(name)
                if self.decls.structs.contains_key(&name.lexeme)
                    || self.decls.enums.contains_key(&name.lexeme)
                    || self.decls.type_aliases.contains_key(&name.lexeme)
                    || self.decls.extern_structs.contains(&name.lexeme) =>
            {
                self.note_type_use(&name.lexeme);
                ts_path(&name.lexeme, false)
            }
            Annotation::Path(path) if self.decls.namespaces.contains_key(&path[0].lexeme) => {
                let q = path.iter().map(|i| i.lexeme.as_str()).collect::<Vec<_>>().join("::");
                self.ts_type(&Annotation::Ty(Ident::new(q, path[0].location)), at)
            }
            Annotation::Applied(path, args) if path.len() == 2 && self.decls.namespaces.contains_key(&path[0].lexeme) => {
                let q = format!("{}::{}", path[0].lexeme, path[1].lexeme);
                self.ts_type(&Annotation::Applied(vec![Ident::new(q, path[0].location)], args.clone()), at)
            }
            Annotation::Applied(path, args) => {
                if path.len() == 1 {
                    let head = &path[0].lexeme;
                    if matches!(
                        head.as_str(),
                        "Map" | "Set" | "WeakMap" | "WeakSet" | "WeakRef"
                            | "Partial" | "Readonly" | "Required" | "Record" | "Promise" | "Pick" | "Omit"
                            | "Array" | "ReadonlyArray" | "Awaited" | "ReturnType" | "Parameters"
                            | "NonNullable" | "Extract" | "Exclude"
                            | "Iterable" | "Iterator" | "AsyncIterable" | "Generator" | "AsyncGenerator"
                    ) {
                        let ts_args: Vec<String> = args.iter().map(|arg| self.ts_type(arg, at)).collect();
                        return format!("{head}<{}>", ts_args.join(", "));
                    }
                    if self.decls.structs.contains_key(head)
                        || self.decls.enums.contains_key(head)
                        || self.decls.type_aliases.contains_key(head)
                        || self.decls.extern_structs.contains(head)
                    {
                        self.note_type_use(head);
                        let ts_args: Vec<String> = args.iter().map(|arg| self.ts_type(arg, at)).collect();
                        return format!("{}<{}>", ts_path(head, false), ts_args.join(", "));
                    }
                }
                refuse(self, "generic type", "head type is not declared in this file")
            }
            Annotation::Ty(name) => {
                let what = format!("type `{}`", name.lexeme);
                refuse(self, &what, "this file does not declare it as a struct, enum or type alias")
            }
            Annotation::Unit => "void".into(),
            Annotation::Map(..) => refuse(self, "keyed dict type `{K: V}`", "only the string-keyed `{V}` maps to an object"),
            Annotation::Path(_) => refuse(self, "module path type", "only types this file declares are known"),
            Annotation::Quantity(_) => refuse(self, "unit type", "dimensions are outside the subset"),
            Annotation::Difference(..) => refuse(self, "difference type", "use a union or enum"),
            Annotation::Atom(_) => refuse(self, "atom type", "use an enum"),
            Annotation::Inout(_, inner) => self.ts_type(inner, at),
            Annotation::Bounds(_) => refuse(self, "pact bound", "pacts are outside the subset"),
            Annotation::Poison(_) => refuse(self, "type", "it did not parse"),
        }
    }

    pub(crate) fn broadcast_pair(&self, c: &parse::Call) -> Option<([usize; 2], Ty)> {
        let name = &c.left.as_ident()?.lexeme;
        if self.lookup(name).is_some() {
            return None;
        }
        let f = self.decls.fns.get(name)?;
        let [x, y] = c.arguments.as_slice() else {
            return None;
        };
        if f.parameters.len() != 2
            || !f.parameters.iter().all(|p| {
                matches!(
                    p.annotation.as_ref().map(|a| self.decls.ty(a)),
                    Some(Ty::Int | Ty::Float | Ty::Bool)
                )
            })
        {
            return None;
        }
        if x.name.is_some() || y.name.is_some() {
            return None;
        }
        let ranks = [x, y].map(|a| {
            let mut ty = self.prove(&a.value);
            let mut depth = 0;
            while let Ty::List(inner) = ty {
                depth += 1;
                ty = *inner;
            }
            depth + usize::from(matches!(ty, Ty::Bytes | Ty::TypedArray(_)))
        });
        let depth = ranks[0].max(ranks[1]);
        if depth == 0 {
            return None;
        }
        let mut result = self.decls.ty(f.return_type.as_ref()?);
        for _ in 0..depth {
            result = Ty::List(Box::new(result));
        }
        Some((ranks, result))
    }

    // r[impl lina.array.lift]
    // Peel nested unary calls without building a list at each level.
    pub(crate) fn lifted<'b>(&self, mut c: &'b parse::Call) -> Option<(&'b Expr, Vec<String>, Ty, usize)> {
        let mut names = Vec::new();
        let mut output = None;
        loop {
            let name = &c.left.as_ident()?.lexeme;
            if self.lookup(name).is_some() {
                return None;
            }
            let f = self.decls.fns.get(name)?;
            let [param] = f.parameters.as_slice() else {
                return None;
            };
            let [arg] = c.arguments.as_slice() else {
                return None;
            };
            let ty = self.decls.ty(param.annotation.as_ref()?);
            if !matches!(ty, Ty::Int | Ty::Float | Ty::Bool) || arg.name.is_some() {
                return None;
            }
            output.get_or_insert(self.decls.ty(f.return_type.as_ref()?));
            names.push(name.clone());
            let base = &arg.value;
            if let ExprKind::Call(next) = base.kind()
                && let Some(id) = next.left.as_ident()
                && let Some(g) = self.decls.fns.get(&id.lexeme)
                && next.arguments.len() == 1
                && g.parameters.len() == 1
                && matches!(
                    g.parameters[0].annotation.as_ref().map(|a| self.decls.ty(a)),
                    Some(Ty::Int | Ty::Float | Ty::Bool)
                )
                && matches!(
                    g.return_type.as_ref().map(|a| self.decls.ty(a)),
                    Some(Ty::Int | Ty::Float | Ty::Bool)
                )
            {
                c = next;
                continue;
            }
            let mut current = self.prove(base);
            let mut rank = 0;
            while let Ty::List(inner) = current {
                rank += 1;
                current = *inner;
            }
            if rank == 0 && matches!(current, Ty::Bytes | Ty::TypedArray(_)) {
                return Some((base, names, Ty::List(Box::new(output?)), 1));
            }
            if rank == 0 {
                return None;
            }
            let mut result = output?;
            for _ in 0..rank {
                result = Ty::List(Box::new(result));
            }
            return Some((base, names, result, rank));
        }
    }

    /// What the declared types say `e` is.
    pub fn prove(&self, e: &Expr) -> Ty {
        match e.kind() {
            ExprKind::Literal(lit) => match lit {
                Literal::True | Literal::False => Ty::Bool,
                Literal::Int(_) => Ty::Int,
                Literal::Float(_) => Ty::Float,
                Literal::String(_) => Ty::Str,
                Literal::Null => Ty::Null,
                Literal::Array(items) => Ty::List(Box::new(items.first().map_or(Ty::Unknown, |i| self.prove(i)))),
                Literal::Tuple(items) => Ty::Tuple(items.iter().map(|i| self.prove(i)).collect()),
                Literal::Struct(s) => self.named(&s.name),
                Literal::Record(fields) => {
                    let vty = match fields.first() {
                        None => Ty::Unknown,
                        Some((_, first)) => {
                            let t0 = self.prove(first);
                            if t0 != Ty::Unknown && fields.iter().skip(1).all(|(_, v)| self.prove(v) == t0) {
                                t0
                            } else {
                                Ty::Unknown
                            }
                        }
                    };
                    Ty::Dict(Box::new(vty))
                }
                _ => Ty::Unknown,
            },
            ExprKind::FString(_) => Ty::Str,
            ExprKind::Range(_) => Ty::List(Box::new(Ty::Int)),
            ExprKind::Grouping(g) => self.prove(&g.inner),
            ExprKind::Unwrap(u) => match self.prove(&u.expr) {
                Ty::Opt(inner) => *inner,
                other => other,
            },
            ExprKind::Propagate(p) => self.prove(&p.expr),
            ExprKind::Absolve(a) => self.prove(&a.left).join(self.prove(&a.handler)),
            ExprKind::Catch(c) => self.prove(&c.body).join(self.prove(&c.handler)),
            ExprKind::Ident(i) => {
                if i.lexeme == "undefined" {
                    return Ty::Null;
                }
                if i.lexeme == "self" {
                    if let Some(cls) = self.current_class() {
                        return Ty::Struct(cls.to_string());
                    }
                }
                if let Some(ty) = self.lookup(&i.lexeme) {
                    return ty.clone();
                }
                if self.decls.globals.contains_key(&i.lexeme) {
                    return Ty::Any;
                }
                if let Some(c) = self.decls.consts.get(&i.lexeme) {
                    return match &c.annotation {
                        Some(a) => self.decls.ty(a),
                        None => self.prove(&c.right),
                    };
                }
                if self.decls.imported.contains_key(&i.lexeme) {
                    return Ty::Any;
                }
                if self.in_closure() && self.has_enclosing_let(&i.lexeme) {
                    return Ty::Any;
                }
                Ty::Unknown
            }
            ExprKind::Equality(_) => Ty::Bool,
            ExprKind::Logical(l) => {
                let (lt, rt) = (self.prove(&l.left).unwrap_nullish(), self.prove(&l.right).unwrap_nullish());
                if lt == Ty::Bool && rt == Ty::Bool {
                    Ty::Bool
                } else if lt.is_str(self.decls) && rt.is_str(self.decls) {
                    Ty::Str
                } else if lt.is_number() && rt.is_number() {
                    if lt == Ty::Int && rt == Ty::Int { Ty::Int } else { Ty::Float }
                } else if l.op == parse::LogicalOp::Or && matches!(lt, Ty::Any | Ty::Json | Ty::Unknown) && rt != Ty::Bool {
                    rt
                } else if l.op == parse::LogicalOp::Or && matches!(rt, Ty::Any | Ty::Json | Ty::Unknown) && lt != Ty::Bool {
                    lt
                } else if matches!(lt, Ty::Any) || matches!(rt, Ty::Any) {
                    Ty::Any
                } else {
                    Ty::Bool
                }
            }
            ExprKind::Unary(u) => match u.op {
                UnaryOp::Not => Ty::Bool,
                UnaryOp::Negative | UnaryOp::Positive => self.prove(&u.right),
                UnaryOp::BitwiseNot => Ty::Int,
            },
            ExprKind::Evaluation(ev) => {
                let (l, r) = (self.prove(&ev.left).unwrap_nullish(), self.prove(&ev.right).unwrap_nullish());
                let num_like = |t: &Ty| t.is_number() || matches!(t, Ty::Any | Ty::Json | Ty::Unknown);
                let str_like = |t: &Ty| t.is_str(self.decls) || matches!(t, Ty::Any | Ty::Json | Ty::Unknown);
                match ev.op {
                    // r[impl tsgen.list.concat]
                    EvaluationOp::Plus if matches!((&l, &r), (Ty::List(_), Ty::List(_))) => {
                        match l.clone().join(r) {
                            Ty::Unknown => l,
                            joined => joined,
                        }
                    }
                    EvaluationOp::Plus if (l.is_str(self.decls) || r.is_str(self.decls)) && str_like(&l) && str_like(&r) => Ty::Str,
                    EvaluationOp::Plus | EvaluationOp::Minus | EvaluationOp::Multiply | EvaluationOp::Modulo
                        if num_like(&l) && num_like(&r) =>
                    {
                        if l == Ty::Int && r == Ty::Int { Ty::Int } else { Ty::Float }
                    }
                    EvaluationOp::Divide if num_like(&l) && num_like(&r) => Ty::Float,
                    EvaluationOp::Div
                    | EvaluationOp::Obelus
                    | EvaluationOp::And
                    | EvaluationOp::Or
                    | EvaluationOp::Xor
                    | EvaluationOp::BitShiftLeft
                    | EvaluationOp::BitShiftRight
                        if num_like(&l) && num_like(&r) =>
                    {
                        Ty::Int
                    }
                    EvaluationOp::Pow if num_like(&l) && num_like(&r) => {
                        if l == Ty::Int && r == Ty::Int { Ty::Int } else { Ty::Float }
                    }
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Coalescence(c) => match (self.prove(&c.left), self.prove(&c.right)) {
                (Ty::Opt(inner), r) if *inner == r => r,
                (Ty::Opt(inner), _) if *inner != Ty::Unknown => *inner,
                (_, r) if r != Ty::Unknown => r,
                _ => Ty::Unknown,
            },
            ExprKind::If(i) if i.binding.is_none() => {
                let (Some(a), Some(b)) = (yielded(&i.main_body), i.else_expr.as_ref().and_then(yielded)) else {
                    return Ty::Unknown;
                };
                self.prove(a).join(self.prove(b))
            }
            ExprKind::Match(m) => {
                let mut acc: Option<Ty> = None;
                for case in &m.cases {
                    let Some(body) = yielded(case.body()) else { return Ty::Unknown };
                    let t = self.prove(body);
                    if t == Ty::Unknown {
                        continue;
                    }
                    acc = Some(match acc {
                        None => t,
                        Some(prev) => prev.join(t),
                    });
                }
                acc.unwrap_or(Ty::Unknown)
            }
            ExprKind::Access(Access::Identity { .. }) => {
                self.current_class().map_or(Ty::Unknown, |c| Ty::Struct(c.to_string()))
            }
            ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct | AccessKind::Option }) => {
                let unwrapped = self.prove(left).unwrap_nullish();
                if let (Ty::Tuple(parts), ExprKind::Literal(Literal::Int(idx))) = (&unwrapped, right.kind()) {
                    if *idx >= 0 && (*idx as usize) < parts.len() {
                        return parts[*idx as usize].clone();
                    }
                }
                match (unwrapped, right.as_ident()) {
                    (Ty::Struct(s), Some(field)) => {
                        if let Some(a) = self.decls.field(&s, &field.lexeme) {
                            self.decls.ty(a)
                        } else if let Some(nina_name) = self.decls.renamed_fields.get(&s).and_then(|m| m.iter().find(|(_, v)| v.as_str() == field.lexeme).map(|(k, _)| k.as_str()))
                            && let Some(a) = self.decls.field(&s, nina_name)
                        {
                            self.decls.ty(a)
                        } else if let Some(meth) = self.decls.impl_method(&s, &field.lexeme) {
                            meth.return_type.as_ref().map_or(Ty::Any, |a| self.decls.ty(a))
                        } else if self.decls.extern_structs.contains(&s)
                            || self.decls.class_extends.contains_key(&s)
                            || self.decls.raw_types.contains_key(&s)
                        {
                            Ty::Any
                        } else {
                            Ty::Unknown
                        }
                    }
                    (Ty::Union(parts), Some(field)) => {
                        for p in parts {
                            if let Ty::Struct(s) = p {
                                if let Some(a) = self.decls.field(&s, &field.lexeme) {
                                    return self.decls.ty(a);
                                }
                            }
                        }
                        Ty::Any
                    }
                    (Ty::Bytes | Ty::TypedArray(_), Some(f)) if matches!(f.lexeme.as_str(), "byteLength" | "byteOffset" | "length") => Ty::Int,
                    (Ty::Bytes | Ty::TypedArray(_), Some(f)) if f.lexeme == "buffer" => Ty::Any,
                    (Ty::Regex, Some(f)) if f.lexeme == "lastIndex" => Ty::Int,
                    (Ty::Regex, Some(f)) if matches!(f.lexeme.as_str(), "source" | "flags") => Ty::Str,
                    (Ty::List(_), Some(f)) if matches!(f.lexeme.as_str(), "length" | "index") => Ty::Int,
                    (Ty::List(_), Some(f)) if f.lexeme == "input" => Ty::Str,
                    (Ty::List(_), Some(f)) if f.lexeme == "groups" => Ty::Any,
                    (Ty::Map(..) | Ty::Set(_), Some(f)) if f.lexeme == "size" => Ty::Int,
                    (Ty::Any | Ty::Json, Some(_)) => Ty::Any,
                    _ => Ty::Unknown,
                }
            }
            ExprKind::Access(Access::DoubleColon { .. }) => match self.decls.path_name(e).and_then(|q| self.decls.consts.get(&q)) {
                Some(c) => c.annotation.as_ref().map_or(Ty::Unknown, |a| self.decls.ty(a)),
                None => self.named(e),
            },
            ExprKind::Access(Access::Square { left, key, kind: AccessKind::Direct | AccessKind::Option }) => match self.prove(left) {
                t @ (Ty::List(_) | Ty::TypedArray(_) | Ty::Bytes) if matches!(self.prove(key), Ty::List(_) | Ty::TypedArray(_) | Ty::Bytes) => t,
                Ty::List(inner) => *inner,
                Ty::Dict(inner) => Ty::Opt(inner),
                Ty::Bytes => Ty::Int,
                Ty::TypedArray(t) => if t.starts_with("Float") { Ty::Float } else { Ty::Int },
                Ty::Any => Ty::Any,
                _ => Ty::Unknown,
            },
            ExprKind::Call(call) => match call.left.kind() {
                ExprKind::Ident(f) => {
                    if let Some(Ty::Fn(_, ret)) = self.lookup(&f.lexeme) {
                        return (**ret).clone();
                    }
                    if f.lexeme.starts_with("__html_") {
                        return Ty::Html;
                    }
                    match f.lexeme.as_str() {
                        "json_parse" | "json_field" | "error_new" | "obj_merge" => return Ty::Json,
                        "BigInt" | "await_js" | "__await" | "__async" | "__opt_call" | "__svelte_effect" | "__css_sheet" | "__css_rule" | "__css_at" | "__css_decl" | "import_meta" | "import_meta_env" | "js_import" | "js_opt_field" | "js_opt_call" | "js_opt_index" | "js_new" | "js_new_typed" | "js_bigint" | "js_omit" | "obj_assign" | "js_prop" | "js_method" | "js_method_typed" | "js_call_typed" | "js_set_prop" | "js_async" | "js_get" | "js_find" | "js_pop" | "js_shift" | "js_exec" | "js_match" | "js_match_all" | "js_coalesce_assign" | "js_computed" | "js_tagged" | "js_rest" | "js_uninit" | "js_void" | "js_pred" | "sv_state" | "sv_state_raw" | "sv_derived" | "sv_derived_by" | "sv_effect" | "sv_effect_root" => return Ty::Any,
                        "js_as" => {
                            if call.arguments.get(1).is_some_and(|a| matches!(a.value.kind(), ExprKind::Literal(Literal::String(s)) if s == "const")) {
                                return call.arguments.first().map_or(Ty::Any, |a| self.prove(&a.value));
                            }
                            return Ty::Any;
                        }
                        "js_undef" => return Ty::Null,
                        "js_non_null" => {
                            return call.arguments.first().map_or(Ty::Any, |a| match self.prove(&a.value) {
                                Ty::Opt(inner) => *inner,
                                other => other,
                            });
                        }
                        "js_at" => {
                            return call.arguments.first().map_or(Ty::Any, |a| match self.prove(&a.value) {
                                Ty::List(inner) => *inner,
                                Ty::Dict(inner) => *inner,
                                Ty::Bytes => Ty::Int,
                                Ty::TypedArray(t) => if t.starts_with("Float") { Ty::Float } else { Ty::Int },
                                _ => Ty::Any,
                            });
                        }
                        "__op_quot_rem" | "quot_rem" => return Ty::Tuple(vec![Ty::Int, Ty::Int]),
                        "json_stringify" | "utf8_decode" | "encode_uri_component" | "decode_uri_component" | "re_replace" | "js_typeof" | "str_of" | "import_meta_url" | "str_from_char_code" | "str_from_code_point" => return Ty::Str,
                        "json_is_arr" | "json_is_obj" | "json_is_str" | "json_is_num" | "json_is_bool" | "re_test" | "is_error" | "bool_of" | "js_in" | "js_instanceof" | "obj_has_own" | "js_is_nullish" | "js_not_nullish" => return Ty::Bool,
                        "obj_keys" => return Ty::List(Box::new(Ty::Str)),
                        "obj_values" => return Ty::List(Box::new(Ty::Any)),
                        "obj_entries" => return Ty::List(Box::new(Ty::Tuple(vec![Ty::Str, Ty::Any]))),
                        "obj_from_entries" => return Ty::Dict(Box::new(Ty::Any)),
                        "js_spread" | "__spread" => {
                            return call.arguments.first().map_or(Ty::Unknown, |a| match self.prove(&a.value).unwrap_nullish() {
                                Ty::List(inner) | Ty::Set(inner) | Ty::Dict(inner) => *inner,
                                Ty::Bytes => Ty::Int,
                                Ty::TypedArray(t) => if t.starts_with("Float") { Ty::Float } else { Ty::Int },
                                Ty::Map(k, v) => Ty::Tuple(vec![*k, *v]),
                                Ty::Str => Ty::Str,
                                other => other,
                            });
                        }
                        "num_of" => return Ty::Float,
                        "ushr" | "date_now" => return Ty::Int,
                        "json_as_str" => return Ty::Opt(Box::new(Ty::Str)),
                        "json_as_num" => return Ty::Opt(Box::new(Ty::Float)),
                        "json_as_bool" => return Ty::Opt(Box::new(Ty::Bool)),
                        "json_as_arr" | "arr_from" => return Ty::Opt(Box::new(Ty::List(Box::new(Ty::Json)))),
                        "json_as_obj" => return Ty::Opt(Box::new(Ty::Dict(Box::new(Ty::Json)))),
                        "re_new" | "__lit_re" => return Ty::Regex,
                        "__fmt_spec" => return Ty::Str,
                        "re_exec" => return Ty::Opt(Box::new(Ty::List(Box::new(Ty::Str)))),
                        "bytes_new" | "utf8_encode" => return Ty::Bytes,
                        "data_view" => return Ty::TypedArray("DataView".into()),
                        "f32_array" => return Ty::TypedArray("Float32Array".into()),
                        "f64_array" => return Ty::TypedArray("Float64Array".into()),
                        "i32_array" => return Ty::TypedArray("Int32Array".into()),
                        "u32_array" => return Ty::TypedArray("Uint32Array".into()),
                        "u8_array" => return Ty::TypedArray("Uint8Array".into()),
                        "u16_array" => return Ty::TypedArray("Uint16Array".into()),
                        "map_new" | "map_of" => return Ty::Map(Box::new(Ty::Unknown), Box::new(Ty::Unknown)),
                        "set_new" => return Ty::Set(Box::new(Ty::Unknown)),
                        "set_of" => {
                            let inner = call.arguments.first().map_or(Ty::Unknown, |a| match self.prove(&a.value) {
                                Ty::List(t) => *t,
                                _ => Ty::Unknown,
                            });
                            return Ty::Set(Box::new(inner));
                        }
                        _ => {}
                    }
                    match self.decls.fns.get(&f.lexeme) {
                        Some(f) => self.lifted(call).map(|(_,_,ty,_)| ty)
                            .or_else(|| self.broadcast_pair(call).map(|(_,ty)|ty))
                            .unwrap_or_else(|| f.return_type.as_ref().map_or(Ty::Unknown, |a| self.decls.ty(a))),
                        None if self.decls.imported.contains_key(&f.lexeme) || self.decls.globals.contains_key(&f.lexeme) => Ty::Any,
                        None => self.named(&call.left),
                    }
                }
                ExprKind::Access(Access::DoubleColon { left, right }) => {
                    if let Some(f) = self.decls.path_name(&call.left).filter(|q| q.contains("::")).and_then(|q| self.decls.fns.get(&q)) {
                        return f.return_type.as_ref().map_or(Ty::Unknown, |a| self.decls.ty(a));
                    }
                    if right.lexeme == "parse" {
                        if let Some(en) = self.decls.path_name(left).filter(|q| q.contains("::")) {
                            if self.decls.enums.contains_key(&en) && self.decls.member(&en, "parse").is_none() {
                                return Ty::Opt(Box::new(Ty::Enum(en)));
                            }
                        }
                    }
                    if right.lexeme == "new" {
                        if let Some(cls) = left.as_ident() {
                            return match cls.lexeme.as_str() {
                                "Uint8Array" => Ty::Bytes,
                                "Float32Array" | "Float64Array" | "Int32Array" | "Uint32Array" | "Uint16Array" | "Int16Array" | "Int8Array" | "Uint8ClampedArray" | "DataView" => {
                                    Ty::TypedArray(cls.lexeme.clone())
                                }
                                "RegExp" => Ty::Regex,
                                "Map" => Ty::Map(Box::new(Ty::Unknown), Box::new(Ty::Unknown)),
                                "Set" => Ty::Set(Box::new(Ty::Unknown)),
                                s if self.decls.structs.contains_key(s) => Ty::Struct(s.to_string()),
                                _ => Ty::Any,
                            };
                        }
                    }
                    if let Some(cls) = left.as_ident() {
                        if let Some(m) = self.decls.impl_method(&cls.lexeme, &right.lexeme) {
                            return m.return_type.as_ref().map_or(Ty::Unknown, |a| self.decls.ty(a));
                        }
                        // `E::parse(s)` (r[impl lina.enum.text])
                        if right.lexeme == "parse" && self.decls.enums.contains_key(&cls.lexeme) && self.decls.member(&cls.lexeme, "parse").is_none() {
                            return Ty::Opt(Box::new(Ty::Enum(cls.lexeme.clone())));
                        }
                    }
                    self.named(&call.left)
                }
                ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct | AccessKind::Option }) => {
                    let recv = self.prove(left).unwrap_nullish();
                    if let (Ty::Struct(s), Some(field)) = (&recv, right.as_ident()) {
                        if let Some(ann) = self.decls.field(s, &field.lexeme) {
                            if let Ty::Fn(_, ret) = self.decls.ty(ann).unwrap_nullish() {
                                return *ret;
                            }
                        }
                        if let Some(m) = self.decls.impl_method(s, &field.lexeme) {
                            return m.return_type.as_ref().map_or(Ty::Unknown, |a| self.decls.ty(a));
                        }
                        if self.decls.extern_structs.contains(s) {
                            return Ty::Any;
                        }
                    }
                    if matches!(&recv, Ty::Any) {
                        return Ty::Any;
                    }
                    match (right.as_ident().map(|i| i.lexeme.as_str()), recv) {
                        // List / TypedArray / Bytes / Map / Set
                        (Some("len" | "size"), Ty::List(_) | Ty::Dict(_) | Ty::Bytes | Ty::TypedArray(_) | Ty::Map(..) | Ty::Set(_)) => Ty::Int,
                        (Some("get"), Ty::Map(_, v)) => Ty::Opt(v),
                        (Some("has" | "delete"), Ty::Map(..) | Ty::Set(_)) => Ty::Bool,
                        (Some("keys"), Ty::Map(k, _)) => Ty::List(k),
                        (Some("values"), Ty::Map(_, v)) => Ty::List(v),
                        (Some("values"), Ty::Set(t)) => Ty::List(t),
                        (Some("entries"), Ty::Map(k, v)) => Ty::List(Box::new(Ty::Tuple(vec![*k, *v]))),
                        (Some("test"), Ty::Regex) => Ty::Bool,
                        (Some("exec"), Ty::Regex) => Ty::Opt(Box::new(Ty::List(Box::new(Ty::Str)))),
                        (Some("is_match"), Ty::Regex) => Ty::Bool,
                        (Some("find"), Ty::Regex) => Ty::Opt(Box::new(Ty::Str)),
                        (Some("find_all" | "captures" | "split"), Ty::Regex) => Ty::List(Box::new(Ty::Str)),
                        (Some("captures_all"), Ty::Regex) => Ty::List(Box::new(Ty::List(Box::new(Ty::Str)))),
                        (Some("replace" | "replace_all" | "source"), Ty::Regex) => Ty::Str,
                        (Some("get"), Ty::TypedArray(t)) => Ty::Opt(Box::new(if t.starts_with("Float") { Ty::Float } else { Ty::Int })),
                        (Some("slice" | "slice_from"), recv @ Ty::TypedArray(_)) => recv,
                        (Some("index_of" | "last_index_of" | "utf16_len" | "char_code_at" | "code_point_at" | "locale_compare"), Ty::Str) => Ty::Int,
                        (Some("pad_start" | "pad_end" | "char_at" | "trim_start" | "trim_end"), Ty::Str) => Ty::Str,
                        (Some("match_all"), Ty::Str) => Ty::List(Box::new(Ty::List(Box::new(Ty::Str)))),
                        (Some("index_of"), Ty::List(_)) if call.arguments.first().is_some_and(|a| matches!(self.prove(&a.value), Ty::List(_))) => Ty::List(Box::new(Ty::Int)),
                        (Some("key" | "where"), Ty::List(_)) if call.arguments.is_empty() => Ty::List(Box::new(Ty::Int)),
                        (Some("integrate" | "sum_before" | "unique" | "replicate" | "segmented_scan" | "segmented_reduce"), recv @ Ty::List(_)) => recv,
                        (Some("membership"), Ty::List(_)) => Ty::List(Box::new(Ty::Bool)),
                        (Some("index_of" | "last_index_of" | "find_index" | "searchsorted"), Ty::List(_)) => Ty::Int,
                        (Some("at"), Ty::List(inner)) => Ty::Opt(inner),
                        (Some("is_integer"), Ty::Int | Ty::Float) => Ty::Bool,
                        (Some("to_fixed" | "to_radix"), Ty::Int | Ty::Float) => Ty::Str,
                        (Some("imul" | "clz32"), Ty::Int | Ty::Float) => Ty::Int,
                        (Some("trunc" | "log2" | "log10" | "cbrt" | "fround"), Ty::Float | Ty::Int) => Ty::Float,
                        (Some("subarray"), recv @ (Ty::Bytes | Ty::TypedArray(_))) => recv,
                        (Some("byte_length" | "byte_offset"), Ty::Bytes | Ty::TypedArray(_)) => Ty::Int,
                        (Some("buffer"), Ty::Bytes | Ty::TypedArray(_)) => Ty::Any,
                        (Some("shift"), Ty::List(inner)) => Ty::Opt(inner),
                        (Some("sort_by"), recv @ Ty::List(_)) => recv,
                        (Some("get" | "pop"), Ty::List(inner)) => Ty::Opt(inner),
                        (Some("find"), Ty::List(inner)) => Ty::Opt(inner),
                        (Some("filter" | "concat" | "slice" | "slice_from" | "reversed" | "sorted"), recv @ Ty::List(_)) => recv,
                        (Some("enumerate"), Ty::List(inner)) => Ty::List(Box::new(Ty::Tuple(vec![Ty::Int, *inner]))),
                        (Some("sum"), Ty::List(inner)) if inner.is_number() => *inner,
                        (Some("min" | "max"), Ty::List(inner)) if inner.is_number() => Ty::Opt(inner),
                        (Some("map" | "flat_map"), Ty::List(_)) => Ty::List(Box::new(Ty::Unknown)),
                        (Some("reduce"), Ty::List(_)) => Ty::Any,
                        // `xs.fold(init, f)` is the type of its start value.
                        (Some("fold"), Ty::List(_)) => call.arguments.first().map_or(Ty::Unknown, |a| self.prove(&a.value)),
                        (Some("flatten"), Ty::List(inner)) => match *inner {
                            inner @ Ty::List(_) => inner,
                            _ => Ty::List(Box::new(Ty::Unknown)),
                        },
                        (Some("join"), Ty::List(_)) => Ty::Str,
                        // Dict
                        (Some("get" | "remove" | "insert"), Ty::Dict(v)) => Ty::Opt(v),
                        (Some("keys"), Ty::Dict(_)) => Ty::List(Box::new(Ty::Str)),
                        (Some("values"), Ty::Dict(v)) => Ty::List(v),
                        (Some("pairs"), Ty::Dict(v)) => Ty::List(Box::new(Ty::Tuple(vec![Ty::Str, *v]))),
                        (Some("contains_key"), Ty::Dict(_)) => Ty::Bool,
                        // Bytes
                        (Some("get"), Ty::Bytes) => Ty::Opt(Box::new(Ty::Int)),
                        (Some("slice" | "slice_from"), Ty::Bytes) => Ty::Bytes,
                        // Str
                        (Some("slice" | "slice_from" | "trim" | "to_upper" | "to_lower" | "capitalize" | "replace" | "replace_once" | "repeat" | "reversed" | "normalize"), Ty::Str) => Ty::Str,
                        (Some("strip_prefix" | "strip_suffix"), Ty::Str) => Ty::Opt(Box::new(Ty::Str)),
                        (Some("split" | "chars" | "lines"), Ty::Str) => Ty::List(Box::new(Ty::Str)),
                        (Some("split_once" | "rsplit_once"), Ty::Str) => Ty::Opt(Box::new(Ty::Tuple(vec![Ty::Str, Ty::Str]))),
                        (Some("to_int" | "ord"), Ty::Str) => Ty::Opt(Box::new(Ty::Int)),
                        (Some("to_float"), Ty::Str) => Ty::Opt(Box::new(Ty::Float)),
                        (Some("find"), Ty::Str) => Ty::Opt(Box::new(Ty::List(Box::new(Ty::Str)))),
                        (Some("find_all"), Ty::Str) => Ty::Opt(Box::new(Ty::List(Box::new(Ty::List(Box::new(Ty::Str)))))),
                        // Int & Float
                        (Some("abs" | "min" | "max" | "clamp" | "pow"), Ty::Int) => Ty::Int,
                        (Some("to_int"), Ty::Float) => Ty::Int,
                        (Some("to_float"), Ty::Int) => Ty::Float,
                        (Some("abs" | "min" | "max" | "clamp" | "pow" | "floor" | "ceil" | "round" | "sqrt" | "hypot" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2" | "sinh" | "cosh" | "tanh" | "exp" | "ln" | "signum"), Ty::Float) => Ty::Float,
                        (Some("to_str" | "format"), Ty::Int | Ty::Float) => Ty::Str,
                        (Some("is_nan" | "is_finite" | "is_infinite"), Ty::Float) => Ty::Bool,
                        (Some("wrap"), Ty::Int) => Ty::Int,
                        (Some("wrap"), Ty::Float) => Ty::Float,
                        (Some("name"), Ty::Enum(_)) => Ty::Str,
                        // Html
                        (Some("render" | "text"), Ty::Html) => Ty::Str,
                        (Some("count_tag"), Ty::Html) => Ty::Int,
                        (Some("has_attr"), Ty::Html) => Ty::Bool,
                        // Predicates
                        (Some("any" | "all" | "contains" | "starts_with" | "ends_with" | "is_empty"), _) => Ty::Bool,
                        _ => Ty::Unknown,
                    }
                }
                _ => Ty::Unknown,
            },
            // A comprehension's type is known once it is emitted (the
            // element type needs the loop's bindings in scope).
            // Before that, a comprehension that collects comprehensions
            // is a list of lists, so `.flatten()` on it is proven.
            ExprKind::For(f) if crate::emit::is_comprehension(&f.body) => {
                match self.block_tys.get(&shared::Located::span(e).start()) {
                    Some(ty) => ty.clone(),
                    None => match collected(&f.body) {
                        Some(v) if is_comprehension_expr(v) => Ty::List(Box::new(self.prove(v))),
                        _ => Ty::List(Box::new(Ty::Unknown)),
                    },
                }
            }
            ExprKind::Block(b) => match self.block_tys.get(&shared::Located::span(e).start()) {
                Some(ty) => ty.clone(),
                None => b.yielded_expr.as_ref().map_or(Ty::Unknown, |y| self.prove(y)),
            },
            _ => Ty::Unknown,
        }
    }

    /// The struct or enum that `name` (`S`, or `E::V`) constructs.
    fn named(&self, name: &Expr) -> Ty {
        if let Some(s) = self.decls.path_name(name).filter(|n| self.decls.structs.contains_key(n)) {
            return Ty::Struct(s);
        }
        match name.kind() {
            ExprKind::Access(Access::DoubleColon { left, right }) => match self.decls.path_name(left) {
                Some(e) if self.decls.member(&e, &right.lexeme).is_some() => Ty::Enum(e),
                _ => Ty::Unknown,
            },
            _ => Ty::Unknown,
        }
    }
}

/// The value a comprehension's loop body collects.
fn collected(body: &Expr) -> Option<&Expr> {
    match body.kind() {
        ExprKind::Collect(c) => Some(&c.value),
        ExprKind::If(i) => collected(&i.main_body),
        ExprKind::For(f) => collected(&f.body),
        _ => None,
    }
}

/// Whether `e` is itself a comprehension.
fn is_comprehension_expr(e: &Expr) -> bool {
    matches!(e.kind(), ExprKind::For(f) if crate::emit::is_comprehension(&f.body))
}

/// The value of a block that holds no statements.
pub fn yielded(e: &Expr) -> Option<&Expr> {
    match e.kind() {
        ExprKind::Block(b) if b.body.is_empty() => b.yielded_expr.as_ref(),
        ExprKind::Block(_) => None,
        _ => Some(e),
    }
}

/// Whether `e` is a literal that `===` compares by value and that is
/// not null: a number, a string or a bool.
pub fn is_value_literal(e: &Expr) -> bool {
    matches!(
        e.kind(),
        ExprKind::Literal(Literal::Int(_) | Literal::Float(_) | Literal::String(_) | Literal::True | Literal::False)
    )
}

/// `==` or `!=`.
pub fn is_same_test(op: EqualityOp) -> bool {
    matches!(op, EqualityOp::Equal | EqualityOp::NotEqual)
}

/// How TypeScript spells the name `n`. A kit name `k::Op` (from
/// `use "kit" as k;`) reads `k.Op` through `import * as k`; a value
/// name is camel-cased after the dot (`k::run_all` is `k.runAll`).
pub fn ts_path(n: &str, value: bool) -> String {
    match n.split_once("::") {
        Some((k, rest)) if value => format!("{k}.{}", names::camel(rest)),
        Some((k, rest)) => format!("{k}.{rest}"),
        None => n.to_string(),
    }
}
