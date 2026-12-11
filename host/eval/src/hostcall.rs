//! Host calls: a native program compiles a page once, then calls its
//! functions with typed arguments. The page is a library to it.
//!
//! This is how a server runs a sans-IO core written in Nina
//! (`host/switchboard` runs `switchboard-kit` this way). The host owns
//! sockets and clocks. The page owns the rules. Between them:
//!
//! - Arguments are values. A string reaches the page as a `str`, never as
//!   program text, so input cannot become code.
//! - A value whose type only the page declares (a struct) comes back as a
//!   [`Held`]: the host holds it, hands it to the next call, and cannot
//!   open it. The page offers accessor functions for what the host needs.
//! - Every argument is checked against the function's signature before
//!   the call, a [`Held`] by the type the page gave it.
//! - Every call runs under an op budget ([`HostPage::set_call_budget`]),
//!   so one call is bounded work. A call that faults leaves the page
//!   usable for the next one.
//!
//! The VM is not `Send`: keep a [`HostPage`] on one thread and send it
//! work through a channel.

use lina::vm::conversion::{LinaType, TypeError};
use lina::vm::{Args, Ctx, Registry, Stashed, Ty, Val};

/// A value the page made and the host keeps without opening it. It
/// remembers the type the page gave it, so handing it to a function
/// that takes another type is refused before the call.
// r[impl eval.hostcall.held]
pub struct Held {
    value: Stashed,
    ty: Ty,
}

impl Held {
    /// The page's name for this value's type (`Board`).
    pub fn ty(&self) -> String {
        self.ty.to_string()
    }
}

/// One argument of a host call: a plain value, or a [`Held`] handed back.
#[derive(Clone, Copy)]
pub enum Arg<'a> {
    Int(i64),
    Bool(bool),
    Str(&'a str),
    Held(&'a Held),
}

impl From<i64> for Arg<'_> {
    fn from(v: i64) -> Self {
        Arg::Int(v)
    }
}

impl From<bool> for Arg<'_> {
    fn from(v: bool) -> Self {
        Arg::Bool(v)
    }
}

impl<'a> From<&'a str> for Arg<'a> {
    fn from(v: &'a str) -> Self {
        Arg::Str(v)
    }
}

impl<'a> From<&'a String> for Arg<'a> {
    fn from(v: &'a String) -> Self {
        Arg::Str(v.as_str())
    }
}

impl<'a> From<&'a Held> for Arg<'a> {
    fn from(v: &'a Held) -> Self {
        Arg::Held(v)
    }
}

impl Arg<'_> {
    fn ty(&self) -> Ty {
        match self {
            Arg::Int(_) => Ty::Int,
            Arg::Bool(_) => Ty::Bool,
            Arg::Str(_) => Ty::Str,
            Arg::Held(k) => k.ty.clone(),
        }
    }
}

/// The argument list as the VM takes one. The types were checked by
/// [`HostPage::call`] before this is built.
struct List<'a>(&'a [Arg<'a>]);

impl Args for List<'_> {
    fn tys(&self, _: &Registry) -> Vec<Option<Ty>> {
        self.0.iter().map(|a| Some(a.ty())).collect()
    }

    fn into_values<'gc>(self, ctx: Ctx<'gc>) -> Vec<Val<'gc>> {
        self.0
            .iter()
            .map(|a| match a {
                Arg::Int(v) => v.into_value(ctx),
                Arg::Bool(v) => v.into_value(ctx),
                Arg::Str(v) => Val::Str(ctx.intern(v)),
                Arg::Held(k) => ctx.fetch(&k.value),
            })
            .collect()
    }
}

/// Any returned value, put aside for the host.
struct Aside(Stashed);

impl<'gc> LinaType<'gc> for Aside {
    fn lina_ty(_: &Registry) -> Option<Ty> {
        None
    }

    fn from_value(ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, TypeError> {
        Ok(Aside(ctx.stash(v)))
    }

    fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
        ctx.fetch(&self.0)
    }
}

/// A compiled page with its top level run once.
pub struct HostPage {
    vm: lina::Vm,
    call_ops: u64,
}

impl HostPage {
    /// Compile `source` with its `use "name"` pages from `resolve`, and
    /// run the top level once so constants are bound. Checks do not run.
    // r[impl eval.hostcall.compile]
    pub fn compile(
        source: &str,
        resolve: impl FnMut(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let spliced = crate::splice_includes(source, resolve)
            .map_err(|missing| format!("missing includes: {}", missing.join(", ")))?;
        let mut vm = crate::compile_page(&spliced, crate::CheckLimits::worker().mem, false)
            .map_err(|e| e.to_string())?;
        if let Some(e) = crate::run_top_level_for_checks(&mut vm) {
            return Err(e.to_string());
        }
        Ok(Self { vm, call_ops: crate::CHECK_OP_BUDGET })
    }

    /// Ops one call may run. The default is the check budget.
    pub fn set_call_budget(&mut self, ops: u64) {
        self.call_ops = ops;
    }

    /// The function at `path`, with `args` checked against its
    /// parameters: the count and each type, a [`Held`] by the type the
    /// page gave it.
    fn checked(&self, path: &str, args: &[Arg]) -> Result<lina::vm::Function, String> {
        let f = self
            .vm
            .root()
            .function(path)
            .ok_or_else(|| format!("no fn `{path}` is reachable from the host"))?
            .clone();
        let params = &f.header.parameters;
        if params.len() != args.len() {
            return Err(format!("`{path}` takes {} arguments, got {}", params.len(), args.len()));
        }
        for (i, (p, a)) in params.iter().zip(args).enumerate() {
            if p.ty != a.ty() {
                return Err(format!("argument {} of `{path}` is `{}`, but a `{}` was passed", i + 1, p.ty, a.ty()));
            }
        }
        Ok(f)
    }

    /// Call the function at `path` (`"step"`, `"kit::step"`) for a plain
    /// value: `i64`, `bool`, `String`. A fault leaves the page usable.
    // r[impl eval.hostcall.call]
    pub fn call<R: for<'gc> LinaType<'gc>>(&mut self, path: &str, args: &[Arg]) -> Result<R, String> {
        let f = self.checked(path, args)?;
        let want = R::lina_ty(self.vm.registry());
        if want.as_ref() != Some(&*f.header.return_ty) {
            return Err(format!("`{path}` returns `{}`, which the host did not ask for", f.header.return_ty));
        }
        self.vm.set_op_budget(self.call_ops);
        self.vm.call_function(&f, List(args), |_| ()).map(|(v, ())| v).map_err(|e| crate::headline(&e))
    }

    /// Call the function at `path` and hold what it returns, whatever
    /// type the page declared for it.
    pub fn call_held(&mut self, path: &str, args: &[Arg]) -> Result<Held, String> {
        let f = self.checked(path, args)?;
        self.vm.set_op_budget(self.call_ops);
        let (aside, ()) = self
            .vm
            .call_function::<Aside, ()>(&f, List(args), |_| ())
            .map_err(|e| crate::headline(&e))?;
        Ok(Held { value: aside.0, ty: (*f.header.return_ty).clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"
struct Acc { total: int, seen: [str] }
struct Other { n: int }
fn start() -> Acc { Acc { total = 0, seen = [] } }
fn other() -> Other { Other { n = 1 } }
fn add(a: Acc, n: int, tag: str) -> Acc {
    let seen: [str] = [s for s in a.seen];
    seen.push(tag);
    Acc { total = a.total + n, seen }
}
fn total(a: Acc) -> int { a.total }
fn last(a: Acc) -> str { a.seen[a.seen.len() - 1] }
fn spin() -> int { let n = 0; while true { n += 1; } n }
"#;

    // r[verify eval.hostcall.held]
    // r[verify eval.hostcall.call]
    #[test]
    fn a_host_keeps_a_page_struct_across_calls() {
        let mut page = HostPage::compile(PAGE, |_| None).unwrap();
        let a = page.call_held("start", &[]).unwrap();
        assert_eq!(a.ty(), "Acc");
        let a = page.call_held("add", &[(&a).into(), 2.into(), "two".into()]).unwrap();
        let words = "\"); spin(); (\"";
        let a = page.call_held("add", &[(&a).into(), 40.into(), words.into()]).unwrap();
        assert_eq!(page.call::<i64>("total", &[(&a).into()]).unwrap(), 42);
        // The argument arrived as data, quotes and all.
        assert_eq!(page.call::<String>("last", &[(&a).into()]).unwrap(), words);
    }

    #[test]
    fn a_call_is_bounded_and_the_page_survives_it() {
        let mut page = HostPage::compile(PAGE, |_| None).unwrap();
        page.set_call_budget(100_000);
        assert!(page.call::<i64>("spin", &[]).is_err());
        let a = page.call_held("start", &[]).unwrap();
        assert_eq!(page.call::<i64>("total", &[(&a).into()]).unwrap(), 0);
    }

    #[test]
    fn a_wrong_type_is_refused_before_the_call() {
        let mut page = HostPage::compile(PAGE, |_| None).unwrap();
        let a = page.call_held("start", &[]).unwrap();
        let o = page.call_held("other", &[]).unwrap();
        // A plain value of the wrong type, a held value of the wrong
        // type, a wrong count, a wrong return.
        assert!(page.call_held("add", &[(&a).into(), "two".into(), "two".into()]).is_err());
        assert!(page.call::<i64>("total", &[(&o).into()]).is_err());
        assert!(page.call::<i64>("total", &[]).is_err());
        assert!(page.call::<String>("total", &[(&a).into()]).is_err());
        assert!(page.call::<i64>("nope", &[]).is_err());
    }
}
