//! Single-threaded mirror of `rayon_core`'s public API. Every pool
//! primitive executes its closures inline, which is what the real pool
//! already devolves to on wasm32 (it can never spawn threads there).

use std::error::Error;
use std::fmt;
use std::marker::PhantomData;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yield {
    Executed,
    Idle,
}

pub fn yield_now() -> Option<Yield> {
    None
}

pub fn yield_local() -> Option<Yield> {
    None
}

pub fn current_num_threads() -> usize {
    1
}

pub fn max_num_threads() -> usize {
    1
}

pub fn current_thread_index() -> Option<usize> {
    Some(0)
}

pub fn current_thread_has_pending_tasks() -> Option<bool> {
    Some(false)
}

// -- join -------------------------------------------------------------------

pub fn join<A, B, RA, RB>(oper_a: A, oper_b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    (oper_a(), oper_b())
}

pub fn join_context<A, B, RA, RB>(oper_a: A, oper_b: B) -> (RA, RB)
where
    A: FnOnce(&mut FnContext) -> RA + Send,
    B: FnOnce(&mut FnContext) -> RB + Send,
    RA: Send,
    RB: Send,
{
    let mut ctx = FnContext { _private: () };
    (oper_a(&mut ctx), oper_b(&mut ctx))
}

pub struct FnContext {
    _private: (),
}

impl FnContext {
    pub fn migrated(&self) -> bool {
        false
    }
    pub fn num_threads(&self) -> usize {
        1
    }
    pub fn thread_index(&self) -> usize {
        0
    }
}

// -- spawn --------------------------------------------------------------------

pub fn spawn<F>(func: F)
where
    F: FnOnce() + Send,
{
    func()
}

pub fn spawn_fifo<F>(func: F)
where
    F: FnOnce() + Send,
{
    func()
}

// -- broadcast ------------------------------------------------------------------

pub struct BroadcastContext<'a> {
    _marker: PhantomData<&'a mut dyn Fn()>,
}

impl fmt::Debug for BroadcastContext<'_> {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.debug_struct("BroadcastContext")
            .field("index", &self.index())
            .field("num_threads", &self.num_threads())
            .finish()
    }
}

impl BroadcastContext<'_> {
    pub fn index(&self) -> usize {
        0
    }

    pub fn num_threads(&self) -> usize {
        1
    }
}

pub fn broadcast<OP, R>(op: OP) -> Vec<R>
where
    OP: Fn(BroadcastContext<'_>) -> R + Sync,
    R: Send,
{
    vec![op(BroadcastContext {
        _marker: PhantomData,
    })]
}

pub fn spawn_broadcast<OP>(op: OP)
where
    OP: Fn(BroadcastContext<'_>) + Send + Sync,
{
    op(BroadcastContext {
        _marker: PhantomData,
    })
}

// -- scope -----------------------------------------------------------------------

pub struct Scope<'scope> {
    _env: PhantomData<&'scope mut &'scope ()>,
}

pub struct ScopeFifo<'scope> {
    _env: PhantomData<&'scope mut &'scope ()>,
}

fn mk_scope<'scope>() -> Scope<'scope> {
    Scope { _env: PhantomData }
}

fn mk_scope_fifo<'scope>() -> ScopeFifo<'scope> {
    ScopeFifo { _env: PhantomData }
}

impl<'scope> Scope<'scope> {
    pub fn spawn<BODY>(&self, body: BODY)
    where
        BODY: FnOnce(&Scope<'scope>) + Send + 'scope,
    {
        body(self)
    }

    /// Superset convenience: real rayon's `Scope` has no `spawn_fifo`;
    /// kept so generic consumers compile. `ScopeFifo::spawn_fifo` is the
    /// canonical entry.
    pub fn spawn_fifo<BODY>(&self, body: BODY)
    where
        BODY: FnOnce(&ScopeFifo<'scope>) + Send + 'scope,
    {
        body(&mk_scope_fifo())
    }

    pub fn spawn_broadcast<BODY>(&self, body: BODY)
    where
        BODY: Fn(&Scope<'scope>, BroadcastContext<'_>) + Send + Sync + 'scope,
    {
        body(
            self,
            BroadcastContext {
                _marker: PhantomData,
            },
        )
    }
}

impl<'scope> ScopeFifo<'scope> {
    /// Superset convenience over real rayon's `ScopeFifo::spawn_fifo`.
    pub fn spawn<BODY>(&self, body: BODY)
    where
        BODY: FnOnce(&ScopeFifo<'scope>) + Send + 'scope,
    {
        body(self)
    }

    pub fn spawn_fifo<BODY>(&self, body: BODY)
    where
        BODY: FnOnce(&ScopeFifo<'scope>) + Send + 'scope,
    {
        body(self)
    }

    pub fn spawn_broadcast<BODY>(&self, body: BODY)
    where
        BODY: Fn(&ScopeFifo<'scope>, BroadcastContext<'_>) + Send + Sync + 'scope,
    {
        body(
            self,
            BroadcastContext {
                _marker: PhantomData,
            },
        )
    }
}

pub fn scope<'scope, OP, R>(op: OP) -> R
where
    OP: FnOnce(&Scope<'scope>) -> R + Send,
    R: Send,
{
    op(&mk_scope())
}

pub fn scope_fifo<'scope, OP, R>(op: OP) -> R
where
    OP: FnOnce(&ScopeFifo<'scope>) -> R + Send,
    R: Send,
{
    op(&mk_scope_fifo())
}

pub fn in_place_scope<'scope, OP, R>(op: OP) -> R
where
    OP: FnOnce(&Scope<'scope>) -> R,
{
    op(&mk_scope())
}

pub fn in_place_scope_fifo<'scope, OP, R>(op: OP) -> R
where
    OP: FnOnce(&ScopeFifo<'scope>) -> R,
{
    op(&mk_scope_fifo())
}

// -- ThreadPool / builder ----------------------------------------------------------

#[derive(Debug)]
pub struct ThreadPool {
    _private: (),
}

impl ThreadPool {
    pub fn install<OP, R>(&self, op: OP) -> R
    where
        OP: FnOnce() -> R + Send,
        R: Send,
    {
        op()
    }

    pub fn join<A, B, RA, RB>(&self, oper_a: A, oper_b: B) -> (RA, RB)
    where
        A: FnOnce() -> RA + Send,
        B: FnOnce() -> RB + Send,
        RA: Send,
        RB: Send,
    {
        join(oper_a, oper_b)
    }

    pub fn scope<'scope, OP, R>(&self, op: OP) -> R
    where
        OP: FnOnce(&Scope<'scope>) -> R + Send,
        R: Send,
    {
        scope(op)
    }

    pub fn scope_fifo<'scope, OP, R>(&self, op: OP) -> R
    where
        OP: FnOnce(&ScopeFifo<'scope>) -> R + Send,
        R: Send,
    {
        scope_fifo(op)
    }

    pub fn in_place_scope<'scope, OP, R>(&self, op: OP) -> R
    where
        OP: FnOnce(&Scope<'scope>) -> R,
    {
        in_place_scope(op)
    }

    pub fn in_place_scope_fifo<'scope, OP, R>(&self, op: OP) -> R
    where
        OP: FnOnce(&ScopeFifo<'scope>) -> R,
    {
        in_place_scope_fifo(op)
    }

    pub fn spawn<OP>(&self, op: OP)
    where
        OP: FnOnce() + Send,
    {
        op()
    }

    pub fn spawn_fifo<OP>(&self, op: OP)
    where
        OP: FnOnce() + Send,
    {
        op()
    }

    pub fn broadcast<OP, R>(&self, op: OP) -> Vec<R>
    where
        OP: Fn(BroadcastContext<'_>) -> R + Sync,
        R: Send,
    {
        broadcast(op)
    }

    pub fn spawn_broadcast<OP>(&self, op: OP)
    where
        OP: Fn(BroadcastContext<'_>) + Send + Sync,
    {
        spawn_broadcast(op)
    }

    pub fn yield_now(&self) -> Option<Yield> {
        yield_now()
    }

    pub fn yield_local(&self) -> Option<Yield> {
        yield_local()
    }

    pub fn current_num_threads(&self) -> usize {
        1
    }

    pub fn current_thread_index(&self) -> Option<usize> {
        Some(0)
    }
}

#[derive(Debug)]
pub struct ThreadPoolBuildError {
    _private: (),
}

impl fmt::Display for ThreadPoolBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "thread pool unavailable in sequential rayon shim")
    }
}

impl Error for ThreadPoolBuildError {}

/// Mirror of `rayon_core::ThreadBuilder`. The handle a `spawn_handler`
/// would launch a worker from. `run` is a no-op: there are no workers.
pub struct ThreadBuilder<'a> {
    _private: PhantomData<&'a ()>,
}

impl ThreadBuilder<'_> {
    pub fn index(&self) -> usize {
        0
    }
    pub fn name(&self) -> Option<&str> {
        None
    }
    pub fn stack_size(&self) -> Option<usize> {
        None
    }
    pub fn run(self) {}
}

mod spawn_kinds {
    /// Unnameable upstream; kept behind a private module like rayon does.
    pub struct DefaultSpawn;
    pub struct CustomSpawn<F>(pub F);
}

use spawn_kinds::{CustomSpawn, DefaultSpawn};

pub struct ThreadPoolBuilder<S = DefaultSpawn> {
    _marker: PhantomData<S>,
}

impl ThreadPoolBuilder<DefaultSpawn> {
    pub fn new() -> Self {
        ThreadPoolBuilder {
            _marker: PhantomData,
        }
    }
}

impl Default for ThreadPoolBuilder<DefaultSpawn> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> ThreadPoolBuilder<S> {
    pub fn num_threads(self, _num_threads: usize) -> Self {
        self
    }

    pub fn use_current_thread(self) -> Self {
        self
    }

    pub fn stack_size(self, _size: usize) -> Self {
        self
    }

    pub fn breadth_first(self) -> Self {
        self
    }

    pub fn thread_name<F>(self, _closure: F) -> Self
    where
        F: FnMut(usize) -> String,
    {
        self
    }

    pub fn panic_handler<H>(self, _panic_handler: H) -> Self
    where
        H: Fn(Box<dyn std::any::Any + Send>) + Send + Sync + 'static,
    {
        self
    }

    pub fn start_handler<H>(self, _start_handler: H) -> Self
    where
        H: Fn(usize) + Send + Sync + 'static,
    {
        self
    }

    pub fn exit_handler<H>(self, _exit_handler: H) -> Self
    where
        H: Fn(usize) + Send + Sync + 'static,
    {
        self
    }

    pub fn spawn_handler<F>(self, _spawn: F) -> ThreadPoolBuilder<CustomSpawn<F>>
    where
        F: Fn(ThreadBuilder<'_>) -> std::io::Result<()> + Send + Sync + 'static,
    {
        ThreadPoolBuilder {
            _marker: PhantomData,
        }
    }

    pub fn build(self) -> Result<ThreadPool, ThreadPoolBuildError> {
        Ok(ThreadPool { _private: () })
    }

    pub fn build_global(self) -> Result<(), ThreadPoolBuildError> {
        Ok(())
    }

    pub fn build_scoped<W, F, R>(self, _wrapper: W, with_pool: F) -> Result<R, ThreadPoolBuildError>
    where
        W: Fn(ThreadBuilder<'_>) -> F,
        F: FnOnce(&ThreadPool) -> R,
    {
        Ok(with_pool(&ThreadPool { _private: () }))
    }
}

/// Deprecated pre-`ThreadPoolBuilder` configuration API; still exported
/// by rayon-core and used by some consumers.
pub struct Configuration {
    _private: (),
}

impl Configuration {
    pub fn new() -> Self {
        Configuration { _private: () }
    }

    pub fn build(self) -> Result<ThreadPool, Box<dyn Error>> {
        Ok(ThreadPool { _private: () })
    }

    pub fn num_threads(self, _num_threads: usize) -> Configuration {
        self
    }

    pub fn thread_name<F>(self, _closure: F) -> Configuration
    where
        F: FnMut(usize) -> String,
    {
        self
    }

    pub fn panic_handler<H>(self, _panic_handler: H) -> Configuration
    where
        H: Fn(Box<dyn std::any::Any + Send>) + Send + Sync + 'static,
    {
        self
    }

    pub fn stack_size(self, _stack_size: usize) -> Configuration {
        self
    }

    pub fn breadth_first(self) -> Configuration {
        self
    }

    pub fn start_handler<H>(self, _start_handler: H) -> Configuration
    where
        H: Fn(usize) + Send + Sync + 'static,
    {
        self
    }

    pub fn exit_handler<H>(self, _exit_handler: H) -> Configuration
    where
        H: Fn(usize) + Send + Sync + 'static,
    {
        self
    }
}

impl Default for Configuration {
    fn default() -> Self {
        Self::new()
    }
}

pub fn initialize(_config: Configuration) -> Result<(), Box<dyn Error>> {
    Ok(())
}
