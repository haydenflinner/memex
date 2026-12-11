//! `pliron-mimas` — end-to-end driver for `mimas-plgen`.
//!
//! For each `.mimas` fixture: compile it to a `Program` once, run it under
//! the interpreter, emit `.pliron` text, run the pliron front end
//! (`scan` → iropt → `lower_to_object`), link the object into a dylib,
//! dlopen it, feed the `@mimas_pliron_bodies` table to `Vm::install_bc`,
//! and diff `TEST_VALUE` / the `keep` log / the error outcome against the
//! interpreter run — the same comparison `jit-test`'s parity tests make.
//!
//!     cargo run -p pliron-mimas -- [fixture.mimas ...] [--dump]
//!
//! Artifacts land in `target/plgen/` (the emitted `.pliron` text, the `.o`,
//! the dylib, and the dylib's `.natrt-b3` runtime-fingerprint sidecar).
//! `--dump` also prints the `.pliron` to stdout.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pliron::combine::Parser;
use pliron::context::Context;
use pliron::location::Source;
use pliron::operation::Operation;
use pliron::parsable::{state_stream_from_iterator, State as PState};
use pliron_clif_lower::{iropt, lower, scan, types};

use vm::bc::BodyFn;
use vm::{Captured, Vm};

mod natives;

/// The `mimas-natrt` static archive this build's `build.rs` compiled in
/// the mimas workspace — the companion runtime the generated `.o`s link
/// against (the "embed the interpreter" half of the pipeline).
const NATRT_A: &str = env!("NATRT_A");

/// BLAKE3 of `NATRT_A`, computed once by `build.rs` when this driver was
/// built. Artifact opens compare this constant with the sidecar written at
/// link time; they never reread the archive itself.
const NATRT_B3: &str = env!("NATRT_B3");

/// Hard per-item wall clock. We've been burned by unbounded stages —
/// a page's emit+lower once ran 24 min and kept going after the object
/// was written. The watchdog thread (spawned in `main` when
/// `--timeout`/`MIMAS_TIMEOUT` is nonzero, default 600 s) reads this
/// state every few seconds and `exit(124)`s with the current stage, so
/// no stage — compile, emit, lower, link, or a `vm.run` that never
/// returns — can hang the driver. `exit` also skips the multi-GB
/// debug-mode drop of the IR state, which is itself minutes on pages.
struct Watch {
    deadline: Instant,
    budget: Duration,
    item: String,
    stage: &'static str,
}
static WATCH: Mutex<Option<Watch>> = Mutex::new(None);

fn start_item(name: &str, budget: Duration) {
    *WATCH.lock().unwrap() = Some(Watch {
        deadline: Instant::now() + budget,
        budget,
        item: name.to_string(),
        stage: "start",
    });
}

fn set_stage(stage: &'static str) {
    if let Some(w) = &mut *WATCH.lock().unwrap() {
        w.stage = stage;
    }
}

fn clif_isa() -> Arc<dyn cranelift_codegen::isa::TargetIsa> {
    use cranelift_codegen::settings::{self, Configurable};
    let mut fb = settings::builder();
    fb.set("is_pic", "true").unwrap();
    fb.set("enable_verifier", "false").unwrap();
    fb.set(
        "preserve_frame_pointers",
        if std::env::var("PLIRON_FP").is_ok() {
            "true"
        } else {
            "false"
        },
    )
    .unwrap();
    fb.set(
        "opt_level",
        &std::env::var("PLIRON_OPTLEVEL").unwrap_or_else(|_| "speed_and_size".into()),
    )
    .unwrap();
    fb.set("enable_llvm_abi_extensions", "true").unwrap();
    fb.enable("enable_multi_ret_implicit_sret").unwrap();
    let flags = settings::Flags::new(fb);
    cranelift_native::builder()
        .expect("native ISA builder")
        .finish(flags)
        .expect("native ISA finish")
}

/// `.pliron` text → object bytes — `plirun`'s pipeline verbatim. With
/// `wasm`, the tail is `lower_clif_wasm` + the waffle emit instead of
/// `lower_to_object`: a pliron wasm object (module + `pliron.link`
/// section) that `pliron-wasm-ld` links against a wasm build of the
/// companion runtime.
/// `PLIRON_STAGE_MS=1` prints per-stage wall time inside `compile_pliron`
/// (parse / scan / each iropt pass / lower) for compile-time profiling.
fn stage_ms(stage: &str, src_name: &str, t: Instant) {
    if std::env::var("PLIRON_STAGE_MS").is_ok() {
        eprintln!(
            "{src_name}: {stage} {:.0} ms",
            t.elapsed().as_secs_f64() * 1e3
        );
    }
}

fn compile_pliron(
    text: &str,
    src_name: &str,
    isa: &Arc<dyn cranelift_codegen::isa::TargetIsa>,
    wasm: bool,
) -> Vec<u8> {
    let mut ctx = Context::new();
    let t = Instant::now();
    let module = {
        let source = Source::new_from_file(&ctx, src_name.to_string());
        let ss = state_stream_from_iterator(text.chars(), PState::new(&mut ctx, source));
        Operation::top_level_parser()
            .parse(ss)
            .unwrap_or_else(|e| panic!("parse {src_name}: {e:?}"))
            .0
    };
    stage_ms("parse", src_name, t);

    {
        let flag = |name: &str| {
            isa.isa_flags()
                .iter()
                .find(|v| v.name == name)
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        };
        types::WIDE_SIMD.store(true, Relaxed);
        types::NATIVE_F16.store(flag("has_fp16") || flag("has_avx512fp16"), Relaxed);
        types::F16C.store(flag("has_fp16") || flag("has_f16c"), Relaxed);
        types::NATIVE_BF16.store(flag("has_avx512bf16"), Relaxed);
        let wide = if flag("has_avx512f") {
            512
        } else if flag("has_avx2") {
            256
        } else {
            0
        };
        types::WIDE_F32_BITS.store(wide, Relaxed);
    }

    if wasm {
        // 32-bit pointers for every layout/leaf query from here on
        // (`types::PTR32` is the layout mirror of `Target::wasm32`), and
        // no SIMD: the module is scalar and the object requests no
        // simd128 feature.
        types::PTR32.store(true, Relaxed);
        types::NATIVE_SIMD.store(false, Relaxed);
    }
    let t = Instant::now();
    let mut st = scan::scan(&mut ctx, module);
    stage_ms("scan", src_name, t);
    if wasm {
        st.target = pliron_cfg::target::Target::wasm32();
    }
    let t = Instant::now();
    let mut adj = None;
    let mode = iropt::inline::Mode {
        small: false,
        small_limit: iropt::inline::SMALL_LIMIT,
        hot: 0,
    };
    iropt::inline::run(&mut ctx, &mut st, mode, None, false, None, &mut adj);
    stage_ms("iropt::inline", src_name, t);
    // IPO inference over the bodied functions, then the facts the passes
    // can't infer for bodiless `mj_*` decls. `willreturn`/`nounwind`
    // travel on the decls themselves (`llvm_func_attrs`, emitted by
    // plgen) — honor what the text declares rather than asserting it
    // here. `nocapture` has no declared slot for parameters, so it stays
    // seeded: helper pointer args are used in-call only — the VM stores
    // *values*, never borrowed pointers.
    let t = Instant::now();
    iropt::nowrite::run(&ctx, &mut st);
    iropt::willreturn::run(&ctx, &mut st);
    iropt::nocapture::run(&ctx, &mut st);
    iropt::nnret::run(&ctx, &mut st);
    stage_ms("iropt::ipo", src_name, t);
    for name in plgen::spec_names() {
        if let Some(fi) = st.funcs.get(name) {
            let nc: rustc_hash::FxHashSet<u32> = (0..fi.nparams as u32).collect();
            st.nocapture.insert(name.to_string(), nc);
            let declared_willreturn = Operation::get_op::<pliron_llvm::ops::FuncOp>(fi.op, &ctx)
                .and_then(|f| f.get_attr_llvm_func_attrs(&ctx))
                .is_some_and(|a| a.has("willreturn"));
            if declared_willreturn {
                st.willreturn.insert(name.to_string());
            } else {
                eprintln!("warn: {name} has no declared willreturn — check plgen decl attrs");
            }
        }
    }
    let t = Instant::now();
    let skip = std::env::var("PLIRON_SKIP").unwrap_or_default();
    if !skip.contains("instcombine") {
        iropt::instcombine::run(&mut ctx, &mut st);
    }
    if !skip.contains("memcpyopt") {
        iropt::memcpyopt::run(&mut ctx, &mut st);
    }
    if !skip.contains("phisimp") {
        iropt::phisimp::run(&mut ctx, &mut st);
    }
    if !skip.contains("sroa") {
        iropt::sroa::run(&mut ctx, &mut st);
    }
    if !skip.contains("constload") {
        iropt::constload::run(&mut ctx, &mut st);
    }
    if !skip.contains("callgvn") {
        iropt::callgvn::run(&mut ctx, &st);
    }
    stage_ms("iropt::main", src_name, t);

    if std::env::var("PLIRON_DUMP_OPT").is_ok() {
        eprintln!(
            "allocas={} promoted={}",
            st.allocas.len(),
            st.promoted.len()
        );
        for (v, (sz, al)) in st.allocas.iter() {
            if !st.promoted.contains(v) {
                eprintln!("unpromoted {} (sz={sz} al={al})", v.disp(&ctx));
            }
        }
        use pliron::printable::Printable;
        eprintln!(
            "==== post-opt {src_name} ====\n{}",
            Printable::disp(&*module.deref(&ctx), &ctx)
        );
    }

    if wasm {
        // The wasm generic feature set (backend `target_features` minus
        // the rustc plumbing — the module is scalar, so no simd128).
        const FEATURES: &[&str] = &[
            "bulk-memory",
            "multivalue",
            "mutable-globals",
            "nontrapping-fptoint",
            "reference-types",
            "sign-ext",
        ];
        let feats: Vec<String> = FEATURES.iter().map(|s| s.to_string()).collect();
        let t = Instant::now();
        let obj = pliron_wasm::lower_to_wasm_clif(
            lower::CtxSlot::Ref(&ctx),
            &st,
            &lower::NoHost,
            "mimas",
            &feats,
            false,
        );
        stage_ms("lower", src_name, t);
        obj
    } else {
        let t = Instant::now();
        let obj = lower::lower_to_object(
            false,
            false,
            lower::CtxSlot::Ref(&ctx),
            &st,
            isa.clone(),
            "mimas",
            &lower::NoHost,
        );
        stage_ms("lower", src_name, t);
        obj
    }
}

/// Keeps the dlopen'd library and the extracted body table alive together —
/// the `BodyFn`s are pointers into it.
struct PlBodies {
    _lib: libloading::Library,
    bodies: Vec<Option<BodyFn>>,
    /// `mj_slow_call_*_count` accessors inside the linked-in
    /// `mimas-natrt` — read after the run to see how many calls missed
    /// the inline fast path and took the megashim.
    slow_calls: [extern "C" fn() -> u64; 2],
    /// `mj_estep_count` accessor — how many ops fell back to the
    /// interpreter through `mj_step_at`.
    esteps: extern "C" fn() -> u64,
}

/// Fingerprint of the exact `mimas-natrt` archive this process links into
/// new artifacts. The archive is the runtime copy embedded in every linked
/// dylib: feature bits, `Val` layout and helper behavior all travel with its
/// bytes. Hashing it at driver build time is stronger than comparing the
/// current host against the current runtime — a prelinked artifact can outlive
/// both — and keeps multi-GB debug archives out of the measured artifact-open
/// path.
fn natrt_fingerprint() -> &'static str {
    NATRT_B3
}

/// Sidecar naming the runtime fingerprint embedded in `dy_path`. Keeping the
/// fingerprint beside the artifact preserves the benchmark driver's stable
/// `<stem>.dylib` interface while making a stale runtime copy visible before
/// any body pointer is trusted.
fn natrt_stamp_path(dy_path: &Path) -> PathBuf {
    let mut path = dy_path.as_os_str().to_os_string();
    path.push(".natrt-b3");
    PathBuf::from(path)
}

fn write_natrt_stamp(dy_path: &Path) {
    std::fs::write(
        natrt_stamp_path(dy_path),
        format!("{}\n", natrt_fingerprint()),
    )
    .expect("write natrt fingerprint stamp");
}

fn assert_natrt_stamp_current(dy_path: &Path) {
    let stamp_path = natrt_stamp_path(dy_path);
    let got = std::fs::read_to_string(&stamp_path).unwrap_or_else(|e| {
        panic!(
            "{}: missing natrt fingerprint stamp ({e}); the dylib embeds an unknown runtime copy — rerun `pliron-mimas --aot-compile` instead of trusting it",
            stamp_path.display()
        )
    });
    let want = natrt_fingerprint();
    assert_eq!(
        got.trim(),
        want,
        "{}: stale natrt runtime embedded in artifact — rerun `pliron-mimas --aot-compile`",
        dy_path.display()
    );
}

/// Open an already-linked pliron body dylib and return its installed body table.
/// `nbodies` is the program's chunk count; the object, runtime native-table
/// fingerprint, and embedded runtime fingerprint are checked before any body
/// pointer is trusted.
fn open_bodies(dy_path: &Path, nbodies: usize, nsig: u64) -> PlBodies {
    assert_natrt_stamp_current(dy_path);
    unsafe {
        let lib = libloading::Library::new(&dy_path).expect("dlopen");
        // `scan` detaches every global initializer to zero, so the
        // off/idx/count values only exist as `mimas_pliron_init`'s
        // stores — call it before anything reads them (the table fill
        // below writes the same slots init does; both stay).
        let init: libloading::Symbol<extern "C" fn()> =
            lib.get(plgen::INIT_FN.as_bytes()).expect("dlsym init");
        init();
        // The object was emitted against a native table fingerprinted
        // at compile time — refuse to run against a different install
        // rather than misdispatch shifted `NativeId`s (e.g. a stale
        // cached/linked object).
        let nsig_f: libloading::Symbol<extern "C" fn() -> i64> =
            lib.get(plgen::NSIG_FN.as_bytes()).expect("dlsym nsig");
        let got = nsig_f() as u64;
        assert_eq!(
            got, nsig,
            "native-table drift: object nsig {got:#x} != install {nsig:#x}"
        );
        // The `.pliron` text path can't carry symbol initializers — the
        // table global is emitted mutable+zero and we fill it here from
        // the `mimas_body_*` symbols, so the megashims' `tbl[body]`
        // indexing sees real pointers too.
        let tbl: libloading::Symbol<*mut usize> = lib
            .get(plgen::BODIES_GLOBAL.as_bytes())
            .expect("dlsym bodies");
        let tbl = *tbl;
        let bodies: Vec<Option<BodyFn>> = (0..nbodies)
            .map(|i| {
                // tbl[i] = the per-index entry trampoline, which shifts
                // `code.ip` into the shared body's canonical range.
                let name = plgen::body_name(i);
                let f: libloading::Symbol<BodyFn> = lib
                    .get(name.as_bytes())
                    .unwrap_or_else(|_| panic!("dlsym {name}"));
                tbl.add(i).write(*f as usize);
                Some(*f)
            })
            .collect();
        fn nul() -> extern "C" fn() -> u64 {
            extern "C" fn zero() -> u64 {
                0
            }
            zero
        }
        let slow_calls = ["mj_slow_call_body_count", "mj_slow_call_dyn_count"].map(|s| {
            lib.get::<extern "C" fn() -> u64>(s.as_bytes())
                .map(|f| *f)
                .unwrap_or(nul())
        });
        let esteps = lib
            .get::<extern "C" fn() -> u64>(b"mj_estep_count")
            .map(|f| *f)
            .unwrap_or(nul());
        PlBodies {
            _lib: lib,
            bodies,
            slow_calls,
            esteps,
        }
    }
}

/// `.o` → `cc -dynamiclib` with the `mimas-natrt` archive (the whole VM as
/// companion runtime) → dlopen → read the exported globals. The link is
/// deliberately strict — every `mj_*` reference resolves by name, no
/// `dynamic_lookup`.
fn load_bodies(obj: &[u8], out_dir: &Path, tag: &str, hashes: &[u64], nsig: u64) -> PlBodies {
    let o_path = out_dir.join(format!("{tag}.o"));
    let dy_path = out_dir.join(format!("{tag}.dylib"));
    std::fs::write(&o_path, obj).expect("write .o");
    let mut cmd = std::process::Command::new("cc");
    cmd.args([
        "-dynamiclib",
        "-o",
        dy_path.to_str().unwrap(),
        o_path.to_str().unwrap(),
        NATRT_A,
        // keep the slow-path counters alive for the post-run read
        "-Wl,-u,_mj_slow_call_body_count",
        "-Wl,-u,_mj_slow_call_dyn_count",
        "-Wl,-u,_mj_estep_count",
    ]);
    if cfg!(target_os = "macos") {
        cmd.args(["-framework", "CoreFoundation", "-framework", "IOKit"]);
    }
    let status = cmd.status().expect("spawn cc");
    assert!(status.success(), "cc -dynamiclib failed: {status}");
    write_natrt_stamp(&dy_path);
    open_bodies(&dy_path, hashes.len(), nsig)
}

/// `vm::bc::jit::layout()` as probed by `liblina_natrt` itself, fetched
/// through its cdylib and asserted equal to this binary's own probe. The
/// generated `.o` bakes `Val`/`Flow`/`RtResult` tag constants and struct
/// offsets that both the archive's `mj_*` helpers and the driver's `match`
/// must read identically — a dep drift between the two `mimas-vm` builds
/// (a second `smallvec` version is the concrete case: `Flow::Call` embeds
/// `SmallVec<[Val; 8]>`) used to silently move the `Return` discriminant.
fn natrt_layout() -> vm::bc::jit::Layout {
    let local = vm::bc::jit::layout();
    let dy = Path::new(NATRT_A).with_file_name("liblina_natrt.dylib");
    unsafe {
        let lib = libloading::Library::new(&dy)
            .unwrap_or_else(|e| panic!("dlopen {}: {e}", dy.display()));
        let f: libloading::Symbol<unsafe extern "C" fn(*mut vm::bc::jit::Layout)> =
            lib.get(b"mj_layout").expect("dlsym mj_layout");
        let mut remote = std::mem::MaybeUninit::uninit();
        f(remote.as_mut_ptr());
        let remote = remote.assume_init();
        assert!(
            local == remote,
            "mimas-vm layout drift: this binary and libmimas_natrt disagree on the \
             Val/Flow/RtResult ABI\nlocal:\n{local:#x?}\nnatrt:\n{remote:#x?}\n(check \
             `cargo tree -i smallvec` in both workspaces for duplicate versions)"
        );
        remote
    }
}

/// `jit-test`'s `run` — `TEST_VALUE`, the `keep` log, the error string.
fn run(
    program: compile::Program,
    sources: vm::Sources,
    bodies: Option<Vec<Option<BodyFn>>>,
    install: fn(&mut vm::api::Api<'_, '_>),
) -> (Option<Captured>, Vec<Captured>, Option<String>) {
    let mut vm = Vm::new();
    vm.load_prebuilt(program, sources, install);
    if let Some(bodies) = bodies {
        eprintln!("install_bc: {} slots", bodies.len());
        vm.install_bc(bodies);
    }
    let err = vm.run().err().map(|e| e.to_string());
    let test_value = vm.resolve_name("TEST_VALUE");
    let kept = vm.fixture::<natives::Kept>().0.borrow().clone();
    (test_value, kept, err)
}

struct Numbers {
    frontend_ms: f64,
    emit_ms: f64,
    pliron_ms: f64,
    obj_bytes: usize,
    interp_ms: f64,
    native_ms: f64,
    parity: bool,
    /// emit-only (pages): no interp/native run to compare — the check
    /// was that compile/emit/lower succeeded.
    emit_only: bool,
}

/// Page path: emit the bodies and lower the program as size-balanced
/// group modules across worker threads. A page's `Program` pulls in the
/// whole game/sim/std chunk set — one serial `scan`+iropt pass over the
/// ~290 MB of text was a 20-minute-plus stage. `assemble_module` makes
/// each group self-contained (absent bodies get bodiless decls), so each
/// worker runs its own `scan` → iropt → object. Nothing links the parts
/// — the objects prove the pipeline end-to-end.
fn page_emit_lower(
    prog: &compile::Program,
    lyt: &vm::bc::jit::Layout,
    wasm: bool,
    isa: &Arc<dyn cranelift_codegen::isa::TargetIsa>,
    name: &str,
    out_dir: &Path,
    nthr: usize,
    nsig: u64,
) -> (f64, f64, Vec<Vec<u8>>, Vec<u64>) {
    let t0 = Instant::now();
    // Serial emit: `Program` holds an `Rc` (`!Sync`), so `&Program` can't
    // cross threads. Emit is cheap next to scan+lower anyway.
    let n = prog.chunks.len();
    let tiers = tier_plan(prog);
    let (hashes, texts) = plgen::emit_bodies_t(prog, lyt, wasm, &|i| tiers[i], seg_ops());
    let offs = plgen::chunk_spans(prog);
    let mut bodies: Vec<(usize, String)> = texts.into_iter().enumerate().collect();
    let emit_ms = t0.elapsed().as_secs_f64() * 1e3;

    // Greedy largest-first bin packing so the big generated functions
    // spread across groups instead of clumping.
    let ngroups = (nthr * 2).min(n.max(1));
    let mut order: Vec<usize> = (0..bodies.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(bodies[i].1.len()));
    let mut groups: Vec<Vec<(usize, String)>> = (0..ngroups).map(|_| Vec::new()).collect();
    let mut sz = vec![0usize; ngroups];
    for i in order {
        let g = sz
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| *s)
            .map(|(g, _)| g)
            .unwrap();
        sz[g] += bodies[i].1.len();
        groups[g].push(std::mem::take(&mut bodies[i]));
    }

    let t1 = Instant::now();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let objs: Vec<Mutex<Option<Vec<u8>>>> = groups.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..nthr.min(ngroups) {
            s.spawn(|| loop {
                let g = next.fetch_add(1, Relaxed);
                if g >= groups.len() {
                    break;
                }
                let gname = format!("{name}.g{g}");
                let text = plgen::assemble_module(&offs, lyt, wasm, &groups[g], &hashes, nsig);
                std::fs::write(out_dir.join(format!("{gname}.pliron")), &text)
                    .expect("write group .pliron");
                let obj = compile_pliron(&text, &gname, isa, wasm);
                *objs[g].lock().unwrap() = Some(obj);
            });
        }
    });
    let pliron_ms = t1.elapsed().as_secs_f64() * 1e3;
    let objs = objs
        .into_iter()
        .map(|m| m.into_inner().unwrap().expect("group object"))
        .collect();
    (emit_ms, pliron_ms, objs, hashes)
}

/// Bump when the lowering pipeline or object format changes in ways the
/// `.pliron` text doesn't capture — stale cache entries would silently
/// reuse objects built under different rules.
const CACHE_SCHEMA: u32 = 3;

/// The interp run's per-chunk op tallies — set by `one()` around the
/// interp baseline (or a budgeted profile pass for pages), consumed by
/// `MIMAS_TIER=hot`. Single-threaded driver: a plain slot.
static PROFILE: Mutex<Option<Vec<u64>>> = Mutex::new(None);

/// `i:count` lines — the profile file `MIMAS_TIER=hot=path` reads and
/// `MIMAS_PROFILE=path` writes. Trivially parseable, no serde.
fn write_profile(path: &str, counts: &[u64]) {
    let mut s = String::new();
    for (i, &c) in counts.iter().enumerate() {
        if c > 0 {
            s.push_str(&format!("{i}:{c}\n"));
        }
    }
    std::fs::write(path, s).expect("write profile");
}

fn read_profile(path: &str, n: usize) -> Option<Vec<u64>> {
    let mut v = vec![0u64; n];
    for line in std::fs::read_to_string(path).ok()?.lines() {
        if let Some((i, c)) = line.split_once(':') {
            if let (Ok(i), Ok(c)) = (i.parse::<usize>(), c.parse::<u64>()) {
                if i < n {
                    v[i] = c;
                }
            }
        }
    }
    Some(v)
}

/// Per-chunk emit tier plan from `MIMAS_TIER`:
/// `thick` (default), `thin` (all bodies), `auto`/`auto=N` (thin any
/// body with more than N ops, default 300), `init[=N]` (thin only
/// zero-arg bodies over N ops — the module-init bodies, which run
/// once), `map=i,j,...` (thin those chunk indexes), or `hot` —
/// HotSpot-style: thin every chunk outside the measured-hot prefix.
/// `hot` uses the run's own profile (`op-count` tallies collected
/// during the interp baseline, or a budgeted pass for pages),
/// `hot=NN` covers NN% of stepped ops (default 99 — the smallest
/// top-count prefix that covers it stays thick, the rest thins),
/// `hot=path` reads counts from a profile file instead of the live run.
/// Thin bodies run their ops through the shared `estep` interpreter
/// path at interp speed; the tier exists to make cold bodies near-free
/// to emit and lower. Body text differs per tier, so the content hash
/// keeps tiered objects apart in the cache.
fn tier_plan(prog: &compile::Program) -> Vec<plgen::Tier> {
    use plgen::Tier;
    let spec = std::env::var("LINA_TIER").or_else(|_| std::env::var("MIMAS_TIER")).unwrap_or_default();
    let n = prog.chunks.len();
    let mut t = vec![Tier::Thick; n];
    let ops_len = |i: usize| prog.ops(compile::BodyId::from(i as u32)).len();
    match spec.as_str() {
        "" | "thick" => {}
        "thin" => t.fill(Tier::Thin),
        s if s.starts_with("map=") => {
            for i in s[4..].split(',') {
                match i.trim().parse::<usize>() {
                    Ok(i) if i < n => t[i] = Tier::Thin,
                    _ => eprintln!("MIMAS_TIER: bad chunk index {i:?}"),
                }
            }
        }
        s if s.starts_with("hot") => {
            let arg = s.split('=').nth(1);
            let counts: Option<Vec<u64>> = match arg {
                Some(a) if a.chars().all(|c| c.is_ascii_digit()) || a.is_empty() => {
                    PROFILE.lock().unwrap().clone()
                }
                Some(path) => read_profile(path, n),
                None => PROFILE.lock().unwrap().clone(),
            };
            match counts {
                None => {
                    eprintln!("MIMAS_TIER=hot: no profile (run had no interp pass) — all thick")
                }
                Some(counts) if counts.iter().all(|&c| c == 0) => {
                    eprintln!("MIMAS_TIER=hot: empty profile — all thick")
                }
                Some(counts) => {
                    let cover: u64 = arg
                        .filter(|a| a.chars().all(|c| c.is_ascii_digit()))
                        .map(|a| a.parse().unwrap_or(99))
                        .unwrap_or(99);
                    // smallest top-count prefix covering `cover`% of ops
                    let total: u64 = counts.iter().sum();
                    let mut order: Vec<usize> = (0..n).filter(|&i| counts[i] > 0).collect();
                    order.sort_by_key(|&i| std::cmp::Reverse(counts[i]));
                    let mut acc = 0u64;
                    let mut hotset = std::collections::HashSet::new();
                    for &i in &order {
                        if acc * 100 >= total.saturating_mul(cover) {
                            break;
                        }
                        acc += counts[i];
                        hotset.insert(i);
                    }
                    for i in 0..n {
                        if !hotset.contains(&i) {
                            t[i] = Tier::Thin;
                        }
                    }
                    eprintln!(
                        "MIMAS_TIER=hot: {}/{} chunks cover {}% of {} ops",
                        hotset.len(),
                        n,
                        cover,
                        total
                    );
                }
            }
        }
        s if s.starts_with("auto") || s.starts_with("init") => {
            let thr: usize = s
                .split('=')
                .nth(1)
                .unwrap_or("300")
                .parse()
                .expect("MIMAS_TIER: bad threshold");
            let init = s.starts_with("init");
            for i in 0..n {
                let c = &prog.chunks[compile::BodyId::from(i as u32)];
                if (!init || c.args == 0) && ops_len(i) > thr {
                    t[i] = Tier::Thin;
                }
            }
        }
        s => eprintln!("MIMAS_TIER: unknown mode {s:?} (thick|thin|auto[=N]|init[=N]|map=i,j,..)"),
    }
    let nth = t.iter().filter(|&&x| x == Tier::Thin).count();
    if nth > 0 {
        eprintln!("MIMAS_TIER: {nth}/{n} bodies thin");
    }
    t
}

/// Thick-body segment size from `MIMAS_SEG`: bodies over N ops emit as
/// ceil(ops/N) segment fns plus a tiny dispatcher, so clif-lower's
/// per-function parallelism applies within a body and the compile-time
/// tail of a 500+ op chunk shrinks by the segment count. `0`/unset
/// keeps one fn per body. The text differs, so the content hash keeps
/// segmented objects apart in the cache.
fn seg_ops() -> usize {
    match std::env::var("LINA_SEG").or_else(|_| std::env::var("MIMAS_SEG")) {
        Ok(s) => s.parse().expect("MIMAS_SEG: bad op count"),
        Err(_) => 0,
    }
}

/// Lowering inputs that change the object but not the emitted text:
/// the arch, the codegen-affecting ISA feature flags, word width/SIMD
/// mode, the iropt skip set and frame-pointer policy. Everything else
/// (emitter output, layout constants, chunk content) is already inside
/// the hashed module text.
fn lower_config(wasm: bool, isa: &Arc<dyn cranelift_codegen::isa::TargetIsa>) -> String {
    let flag = |name: &str| {
        isa.isa_flags()
            .iter()
            .find(|v| v.name == name)
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };
    format!(
        "v{CACHE_SCHEMA},arch={},wasm={wasm},simd={},{},{},{},{},{},skip={},fp={},optl={}",
        std::env::consts::ARCH,
        types::NATIVE_SIMD.load(Relaxed),
        flag("has_fp16") || flag("has_avx512fp16"),
        flag("has_f16c"),
        flag("has_avx512bf16"),
        flag("has_avx512f"),
        flag("has_avx2"),
        std::env::var("PLIRON_SKIP").unwrap_or_default(),
        std::env::var("PLIRON_FP").is_ok(),
        std::env::var("PLIRON_OPTLEVEL").unwrap_or_else(|_| "speed_and_size".into()),
    )
}

/// Page path with per-chunk objects and a content-keyed cache. Chunk
/// modules come from `assemble_module_ex(.., tail = false)`, so each
/// object is only the chunk's body plus undefined refs — it depends on
/// the body text and the lowering config, not on the program's chunk
/// count. The key is therefore sha256(`lower_config` + body text): the
/// std/game/squish/music chunks are identical across pages and runs, so
/// the second run of a page lowers almost nothing and a kit shared
/// between pages lowers once. `assemble_init_module` owns the table,
/// count and `mimas_pliron_init` and is compiled fresh each run — its
/// text is a few KB.
fn page_emit_lower_cached(
    prog: &compile::Program,
    lyt: &vm::bc::jit::Layout,
    wasm: bool,
    isa: &Arc<dyn cranelift_codegen::isa::TargetIsa>,
    name: &str,
    out_dir: &Path,
    nthr: usize,
    nsig: u64,
) -> (f64, f64, Vec<Vec<u8>>, Vec<u64>) {
    use sha2::{Digest, Sha256};
    let t0 = Instant::now();
    // Serial emit, same as the group path: `Program` is `!Sync`.
    let n = prog.chunks.len();
    let tiers = tier_plan(prog);
    let (hashes, bodies) = plgen::emit_bodies_t(prog, lyt, wasm, &|i| tiers[i], seg_ops());
    let offs = plgen::chunk_spans(prog);
    let emit_ms = t0.elapsed().as_secs_f64() * 1e3;
    if std::env::var("LINA_BODY_SIZES").or_else(|_| std::env::var("MIMAS_BODY_SIZES")).is_ok() {
        // Emitted-text size per chunk, descending — the monster bodies
        // that dominate cold lower.
        let mut sizes: Vec<(usize, usize)> = bodies
            .iter()
            .enumerate()
            .map(|(i, b)| (b.len(), i))
            .collect();
        sizes.sort_unstable();
        for (sz, i) in sizes.iter().rev().take(15) {
            eprintln!("  body {i}: {sz} B");
        }
        let total: usize = sizes.iter().map(|s| s.0).sum();
        eprintln!("  total {total} B over {} bodies", sizes.len());
    }

    let cache = out_dir.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    let cfg = lower_config(wasm, isa);

    let t1 = Instant::now();
    // program tail: decls + the real globals + mimas_pliron_init.
    let init_obj = {
        let text = plgen::assemble_init_module(&offs, lyt, wasm, &hashes, nsig);
        compile_pliron(&text, &format!("{name}.init"), isa, wasm)
    };
    let ext = if wasm { "wobj" } else { "o" };
    std::fs::write(out_dir.join(format!("{name}.init.{ext}")), &init_obj)
        .expect("write init object");
    let init_bytes = init_obj.len();

    let next = std::sync::atomic::AtomicUsize::new(0);
    let hits = std::sync::atomic::AtomicUsize::new(0);
    let objs: Vec<Mutex<Option<Vec<u8>>>> = (0..n).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        let next = &next;
        let hits = &hits;
        let objs = &objs;
        let bodies = &bodies;
        let cache = &cache;
        let cfg = &cfg;
        let offs = &offs;
        let hashes = &hashes;
        for _ in 0..nthr.min(n) {
            let isa = isa.clone();
            s.spawn(move || loop {
                let i = next.fetch_add(1, Relaxed);
                if i >= n {
                    break;
                }
                let cname = format!("{name}.c{i}");
                let mut h = Sha256::new();
                h.update(cfg.as_bytes());
                h.update(bodies[i].as_bytes());
                let key = format!("{:x}", h.finalize());
                let opath = cache.join(format!("{key}.o"));
                let obj = match std::fs::read(&opath) {
                    Ok(b) => {
                        hits.fetch_add(1, Relaxed);
                        b
                    }
                    Err(_) => {
                        std::fs::write(cache.join(format!("{key}.body")), &bodies[i])
                            .expect("write cache .body");
                        let text = plgen::assemble_module_ex(
                            &offs,
                            lyt,
                            wasm,
                            &[(i, bodies[i].clone())],
                            false,
                            &hashes,
                            None,
                            nsig,
                        );
                        let o = compile_pliron(&text, &cname, &isa, wasm);
                        std::fs::write(&opath, &o).expect("write cache .o");
                        o
                    }
                };
                *objs[i].lock().unwrap() = Some(obj);
            });
        }
    });
    let pliron_ms = t1.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "{name}: chunk cache {} hits / {n} chunks, init {init_bytes} B",
        hits.load(Relaxed)
    );
    let objs = objs
        .into_iter()
        .map(|m| m.into_inner().unwrap().expect("chunk object"))
        .collect();
    (emit_ms, pliron_ms, objs, hashes)
}

fn one(
    path: &Path,
    out_dir: &Path,
    dump: bool,
    native_only: bool,
    wasm: bool,
    group_lower: bool,
    budget: Duration,
) -> Result<Numbers, String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("{path:?}: {e}"))?;
    let name = path.file_stem().unwrap().to_str().unwrap().to_string();
    start_item(&name, budget);

    // A `use`d page module means the source needs host's environment
    // (`literate-eval`'s game/sim/squish natives + `<music>` source
    // module). Pages are event-loop programs — no TEST_VALUE, host
    // fixtures the shim doesn't carry — so they run emit-only: the
    // check is that compile/emit/lower all succeed.
    let page = ["use game", "use squish", "use music", "use sim", "use host"]
        .iter()
        .any(|u| source.contains(u));

    let t = Instant::now();
    set_stage("compile");
    let install = if page {
        natives::install_page
    } else {
        natives::install
    };
    let (program, sources) = Vm::compile_parts(&[("main", &source)], install)
        .map_err(|e| format!("{name}: compile_parts: {e}"))?;
    // The `Library::fingerprint_install` of the install `NativeId`s were
    // numbered against — baked into the module's `mimas_pliron_nsig` and
    // checked by the loader (native) and the wasm shim. Scoped to the
    // install fn's own span: `install_into` wraps it in inventory-sweep
    // phases whose contents depend on which crates the binary links.
    let nsig = {
        let mut probe = Vm::new();
        let lib = probe.install_library(install);
        if std::env::var("LINA_DUMP_NATIVES").or_else(|_| std::env::var("MIMAS_DUMP_NATIVES")).is_ok() {
            eprintln!("{name}: install table\n{}", lib.install_debug());
        }
        lib.fingerprint_install()
    };
    let frontend_ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "{name}: compile_parts done {frontend_ms:.0} ms, {} chunks",
        program.chunks.len()
    );
    if std::env::var("PLIRON_OPS").is_ok() {
        for (i, (_, ch)) in program.chunks.iter().enumerate() {
            let nops = program.ops(compile::BodyId::from(i as u32)).len();
            let mut lnames: Vec<&str> = ch.locals.keys().map(|s| s.as_str()).collect();
            lnames.sort_unstable();
            lnames.truncate(8);
            let src = ch
                .locs
                .first()
                .and_then(|(_, loc)| sources.get(&loc.file_id).map(|s| (s, loc)))
                .map(|(s, loc)| {
                    let text: &str = s.inner();
                    let line = text[..loc.span.start().min(text.len())]
                        .matches('\n')
                        .count()
                        + 1;
                    format!("{}:{line}", s.name())
                })
                .unwrap_or_else(|| "?".into());
            eprintln!(
                "== chunk {i} ops={nops} regs={} args={} offset={:#x} src={src} locals={:?}",
                ch.regs, ch.args, ch.offset, lnames
            );
            if std::env::var("PLIRON_OPS").unwrap_or_default() != "2" {
                for (off, op) in program.ops(compile::BodyId::from(i as u32)) {
                    eprintln!("  {off:4} {op:?}");
                }
            }
        }
    }

    // interpreter baseline (skippable when profiling the native lane;
    // a page has no terminating run to compare against). The op-count
    // tallies feed `MIMAS_TIER=hot` — reset before, snapshot after.
    let t = Instant::now();
    set_stage("interp");
    let hot_mode = std::env::var("LINA_TIER").or_else(|_| std::env::var("MIMAS_TIER"))
        .unwrap_or_default()
        .starts_with("hot");
    let interp = if native_only || page {
        Default::default()
    } else {
        Vm::reset_op_counts();
        let r = run(program.clone(), sources.clone(), None, install);
        if hot_mode || std::env::var("LINA_PROFILE").or_else(|_| std::env::var("MIMAS_PROFILE")).is_ok() {
            *PROFILE.lock().unwrap() = Some(Vm::chunk_op_counts());
        }
        r
    };
    let interp_ms = t.elapsed().as_secs_f64() * 1e3;
    // A page never finishes `vm.run()` — profile it by bounding the op
    // budget: the tallies land before OutOfFuel stops the entry. The
    // counts then describe module init plus the first frames, which is
    // where the tier plan's leverage is anyway.
    // `hot=path` reads counts from the file — no live pass needed.
    let hot_live = hot_mode
        && !std::env::var("LINA_TIER").or_else(|_| std::env::var("MIMAS_TIER"))
            .unwrap_or_default()
            .split('=')
            .nth(1)
            .is_some_and(|a| !a.chars().all(|c| c.is_ascii_digit()) && !a.is_empty());
    if page && hot_live {
        Vm::reset_op_counts();
        let mut vm = Vm::new();
        vm.load_prebuilt(program.clone(), sources.clone(), install);
        let ops: u64 = std::env::var("LINA_PROFILE_OPS").or_else(|_| std::env::var("MIMAS_PROFILE_OPS"))
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20_000_000);
        vm.set_op_budget(ops);
        let _ = vm.run(); // OutOfFuel is the expected stop
        *PROFILE.lock().unwrap() = Some(Vm::chunk_op_counts());
    }
    if let Ok(p) = std::env::var("LINA_PROFILE").or_else(|_| std::env::var("MIMAS_PROFILE")) {
        if let Some(c) = PROFILE.lock().unwrap().as_ref() {
            write_profile(&p, c);
            eprintln!("{name}: profile -> {p}");
        }
    }

    // emit .pliron — bake layout constants probed by libmimas_natrt itself:
    // the emitted tag compares must match the archive's compiled
    // `Val`/`Flow`/`RtResult` layouts, not this binary's. Asserting the two
    // agree makes a dependency drift between the builds (a second smallvec,
    // a feature flip) a loud failure instead of silent miscompiles.
    let lyt = if wasm {
        // wasm32 offsets differ everywhere (usize = 4B, different Vec
        // headers/discriminants) — the constants come from the wasm
        // build's own `jit::layout()` probe (`mimas-plwasm`'s
        // `mimas_wasm_layout` export, run standalone under node).
        let p = out_dir.join("layout-wasm32.txt");
        match std::fs::read_to_string(&p) {
            Ok(s) => {
                let v: Vec<u64> = s
                    .split_whitespace()
                    .map(|x| x.parse().expect("wasm layout pair"))
                    .collect();
                vm::bc::jit::layout_from_pairs(&v)
            }
            // Bootstrap: the probe module itself links a .wobj, so a
            // layout must exist before one can be probed. A host-layout
            // object still links and runs the probe — the emitted body
            // code is wrong for wasm, which `wasm.sh` re-emits after
            // the real pairs land.
            Err(_) => {
                eprintln!(
                    "{name}: {} missing — emitting with HOST layout (bootstrap only; run wasm_probe.mjs, then re-emit)",
                    p.display()
                );
                natrt_layout()
            }
        }
    } else {
        natrt_layout()
    };
    if std::env::var("PLIRON_LAYOUT").is_ok() {
        eprintln!(
            "layout: regs_off={} frames_off={} vec_ptr={} vec_len={} vec_cap={} ops_left_off={} frame_size={} frame_base={} code_ip={} val_size={} out_tag={} out_tsz={} out_ret={} out_ret_pay={}",
            lyt.regs_off, lyt.frames_off, lyt.vec_ptr, lyt.vec_len, lyt.vec_cap,
            lyt.ops_left_off, lyt.frame_size, lyt.frame_base, lyt.code_ip, lyt.val_size,
            lyt.out_tag, lyt.out_tsz, lyt.out_ret, lyt.out_ret_pay
        );
    }
    // emit .pliron → object. Pages go through `page_emit_lower`: the
    // program is split into group modules parsed/iropt'd/lowered in
    // parallel (a single serial pass over ~290 MB of text is a
    // 20-minute stage), and each `*.gN.pliron`/`*.gN.o` lands beside the
    // fixture's usual artifacts. Everything else keeps the one-module
    // path — the object's codegen is what the native run executes.
    let isa = clif_isa();
    let nthr = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8);
    let (emit_ms, pliron_ms, objs, chunk_tag, hashes) = if page && program.chunks.len() > 8 {
        if group_lower {
            set_stage("emit+lower (parallel)");
            let (e, p, o, hh) =
                page_emit_lower(&program, &lyt, wasm, &isa, &name, out_dir, nthr, nsig);
            (e, p, o, "g", hh)
        } else {
            set_stage("emit+lower (chunks)");
            let (e, p, o, hh) =
                page_emit_lower_cached(&program, &lyt, wasm, &isa, &name, out_dir, nthr, nsig);
            (e, p, o, "c", hh)
        }
    } else {
        let t = Instant::now();
        set_stage("emit");
        let tiers = tier_plan(&program);
        let (hashes, text) =
            plgen::emit_module_t(&program, &lyt, wasm, nsig, &|i| tiers[i], seg_ops());
        let emit_ms = t.elapsed().as_secs_f64() * 1e3;
        let pliron_path = out_dir.join(format!("{name}.pliron"));
        std::fs::write(&pliron_path, &text).expect("write .pliron");
        if dump {
            println!("{text}");
        }
        let t = Instant::now();
        set_stage("lower");
        let obj = compile_pliron(&text, &pliron_path.display().to_string(), &isa, wasm);
        let pliron_ms = t.elapsed().as_secs_f64() * 1e3;
        eprintln!("{name}: lower done {pliron_ms:.0} ms");
        (emit_ms, pliron_ms, vec![obj], "", hashes)
    };
    let obj_total: usize = objs.iter().map(|o| o.len()).sum();
    eprintln!(
        "{name}: emit+lower done emit={emit_ms:.0} ms lower={pliron_ms:.0} ms obj={obj_total} B"
    );

    if page {
        // emit-only: the objects prove the whole pipeline — no link, no
        // run (a page's `vm.run()` is an event loop that never returns,
        // which is exactly the hang the watchdog now bounds anyway).
        for (i, obj) in objs.iter().enumerate() {
            let ext = if wasm { "wobj" } else { "o" };
            let p = out_dir.join(if objs.len() == 1 {
                format!("{name}.{ext}")
            } else {
                format!("{name}.{chunk_tag}{i}.{ext}")
            });
            std::fs::write(&p, obj).expect("write object");
        }
        eprintln!(
            "{name}: emit-only — {} chunks, {} object(s) {} B total",
            program.chunks.len(),
            objs.len(),
            obj_total
        );
        return Ok(Numbers {
            frontend_ms,
            emit_ms,
            pliron_ms,
            obj_bytes: obj_total,
            interp_ms,
            native_ms: 0.0,
            parity: true,
            emit_only: true,
        });
    }
    let obj = objs.into_iter().next().unwrap();
    if wasm {
        let wobj_path = out_dir.join(format!("{name}.wobj"));
        std::fs::write(&wobj_path, &obj).expect("write .wobj");
        eprintln!(
            "{name}: wasm object {} B -> {}",
            obj.len(),
            wobj_path.display()
        );
        // expected line for the wasm lane's parity check — the same
        // `format!("{c}")`/`ERR {e}` the shim produces (wasm_run.mjs
        // prints it verbatim).
        let want = match (&interp.0, &interp.2) {
            (Some(v), _) => format!("{v}"),
            (None, Some(e)) => format!("ERR {e}"),
            (None, None) => "MISSING".to_string(),
        };
        eprintln!("{name}: want {want}");
        return Ok(Numbers {
            frontend_ms,
            emit_ms,
            pliron_ms,
            obj_bytes: obj.len(),
            interp_ms,
            native_ms: 0.0,
            parity: true,
            emit_only: false,
        });
    }
    set_stage("link");
    let pl = load_bodies(&obj, out_dir, &name, &hashes, nsig);

    // native run
    set_stage("native run");
    eprintln!("{name}: native run start");
    let t = Instant::now();
    let native = run(program, sources, Some(pl.bodies.clone()), install);
    let native_ms = t.elapsed().as_secs_f64() * 1e3;
    let slow = pl.slow_calls.map(|f| f());
    eprintln!("{name}: slow calls: body={} dyn={}", slow[0], slow[1]);
    eprintln!("{name}: esteps: {}", (pl.esteps)());

    let parity = native_only || interp == native;
    if !parity {
        eprintln!("{name}: interp={interp:?} native={native:?}");
    }

    Ok(Numbers {
        frontend_ms,
        emit_ms,
        pliron_ms,
        obj_bytes: obj.len(),
        interp_ms,
        native_ms,
        parity,
        emit_only: false,
    })
}

fn install_std(api: &mut vm::api::Api<'_, '_>) {
    library::std(api);
}

/// Compile one benchmark program ahead of time into `<stem>.dylib`. This is
/// the existing plgen → pliron → Cranelift-object path, but with the normal
/// `library::std` install rather than the parity harness's capturing print.
/// No benchmark execution happens here: the wall numbers printed on stderr
/// are the once-per-artifact compile cost the benchmark matrix reports
/// separately.
fn compile_aot(path: &Path, out_dir: &Path) -> Result<(), String> {
    let total0 = Instant::now();
    let source = std::fs::read_to_string(path).map_err(|e| format!("{path:?}: {e}"))?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| format!("{path:?}: bad file stem"))?
        .to_string();

    let t = Instant::now();
    let (program, sources) = Vm::compile_parts(&[("main", source.as_str())], install_std)
        .map_err(|e| format!("{name}: compile_parts: {e}"))?;
    let nsig = {
        let mut probe = Vm::new();
        probe.install_library(install_std).fingerprint_install()
    };
    let frontend_ms = t.elapsed().as_secs_f64() * 1e3;

    // Profile-guided AOT: with `MIMAS_TIER=hot` the compile pass first pays
    // one interpreted execution and uses its per-chunk op counts to keep only
    // the hot prefix thick. The profile run is part of the reported compile
    // cost — hiding it would make the tier look cheaper than it is.
    let mut profile_ms = 0.0;
    let tier_spec = std::env::var("LINA_TIER").or_else(|_| std::env::var("MIMAS_TIER")).unwrap_or_default();
    let hot_path = tier_spec
        .split('=')
        .nth(1)
        .is_some_and(|a| !a.is_empty() && !a.chars().all(|c| c.is_ascii_digit()));
    if tier_spec.starts_with("hot") && !hot_path {
        let t = Instant::now();
        Vm::reset_op_counts();
        let mut vm = Vm::new();
        vm.load_prebuilt(program.clone(), sources.clone(), install_std);
        vm.run().map_err(|e| format!("{name}: profile run: {e}"))?;
        *PROFILE.lock().unwrap() = Some(Vm::chunk_op_counts());
        profile_ms = t.elapsed().as_secs_f64() * 1e3;
    }

    let lyt = natrt_layout();
    let isa = clif_isa();
    let t = Instant::now();
    let tiers = tier_plan(&program);
    let (hashes, text) =
        plgen::emit_module_t(&program, &lyt, false, nsig, &|i| tiers[i], seg_ops());
    let emit_ms = t.elapsed().as_secs_f64() * 1e3;
    let pliron_path = out_dir.join(format!("{name}.pliron"));
    std::fs::write(&pliron_path, &text).expect("write .pliron");

    let t = Instant::now();
    let obj = compile_pliron(&text, &pliron_path.display().to_string(), &isa, false);
    let lower_ms = t.elapsed().as_secs_f64() * 1e3;

    let t = Instant::now();
    let _linked = load_bodies(&obj, out_dir, &name, &hashes, nsig);
    let link_ms = t.elapsed().as_secs_f64() * 1e3;
    let total_ms = total0.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "aot-compile {name} frontend_ms={frontend_ms:.3} profile_ms={profile_ms:.3} emit_ms={emit_ms:.3} lower_ms={lower_ms:.3} link_ms={link_ms:.3} total_ms={total_ms:.3} obj_bytes={} chunks={}",
        obj.len(),
        program.chunks.len()
    );
    Ok(())
}

/// Run a benchmark through an existing ahead-of-time dylib. stdout belongs to
/// the program alone, so the benchmark harness can compare it byte-for-byte
/// with the interpreter and native implementations. The Mimas front end still
/// runs here because the artifact is a body table plus companion VM runtime,
/// not yet a serialized whole-program executable; that cost is included in
/// the measured run and called out in the devlog.
fn run_aot(path: &Path, out_dir: &Path) -> Result<(), String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("{path:?}: {e}"))?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| format!("{path:?}: bad file stem"))?
        .to_string();
    let t = Instant::now();
    let (program, sources) = Vm::compile_parts(&[("main", source.as_str())], install_std)
        .map_err(|e| format!("{name}: compile_parts: {e}"))?;
    let frontend_ms = t.elapsed().as_secs_f64() * 1e3;
    let nsig = {
        let mut probe = Vm::new();
        probe.install_library(install_std).fingerprint_install()
    };
    let dy_path = out_dir.join(format!("{name}.dylib"));
    if !dy_path.exists() {
        return Err(format!(
            "{} missing — run `pliron-mimas --aot-compile {}` first",
            dy_path.display(),
            path.display()
        ));
    }
    let t = Instant::now();
    let pl = open_bodies(&dy_path, program.chunks.len(), nsig);
    let load_ms = t.elapsed().as_secs_f64() * 1e3;
    let mut vm = Vm::new();
    vm.load_prebuilt(program, sources, install_std);
    vm.install_bc(pl.bodies);
    let t = Instant::now();
    let result = vm.run().map_err(|e| format!("{name}: {e}"));
    let run_ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "aot-run {name} frontend_ms={frontend_ms:.3} load_ms={load_ms:.3} run_ms={run_ms:.3}"
    );
    result
}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(
        raw_args.first().map(String::as_str),
        Some("--aot-compile") | Some("--aot-run")
    ) {
        let compile_mode = raw_args[0] == "--aot-compile";
        let Some(file) = raw_args.get(1) else {
            eprintln!("usage: pliron-mimas {} <program.mim>", raw_args[0]);
            std::process::exit(2);
        };
        let out_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/plgen");
        std::fs::create_dir_all(&out_dir).unwrap();
        let result = if compile_mode {
            compile_aot(Path::new(file), &out_dir)
        } else {
            run_aot(Path::new(file), &out_dir)
        };
        if let Err(e) = result {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }

    let mut paths: Vec<PathBuf> = Vec::new();
    let mut dump = false;
    let mut native_only = false;
    let mut wasm = false;
    let mut group_lower = false;
    // Per-item wall clock. Default 10 min — a single fixture has no
    // business taking longer unattended (the page that started this ran
    // 24 min). `--timeout 0` opts out; `MIMAS_TIMEOUT` sets the default.
    // Long-running fixtures (e.g. floats_huge's interpreter baseline is
    // ~36 min) get an explicit `--timeout` bump or `--native-only`.
    let mut timeout_secs: f64 = std::env::var("LINA_TIMEOUT").or_else(|_| std::env::var("MIMAS_TIMEOUT"))
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600.0);
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        if a == "--dump" {
            dump = true;
        } else if a == "--native-only" {
            native_only = true;
        } else if a == "--wasm" {
            wasm = true;
        } else if a == "--groups" {
            group_lower = true;
        } else if a == "--timeout" {
            timeout_secs = args
                .next()
                .expect("--timeout needs a seconds value")
                .parse()
                .expect("--timeout secs");
        } else if let Some(v) = a.strip_prefix("--timeout=") {
            timeout_secs = v.parse().expect("--timeout secs");
        } else {
            paths.push(a.into());
        }
    }
    let budget = Duration::from_secs_f64(timeout_secs.max(0.0));
    if timeout_secs > 0.0 {
        std::thread::spawn(|| loop {
            std::thread::sleep(Duration::from_secs(5));
            if let Some(w) = &*WATCH.lock().unwrap() {
                if Instant::now() > w.deadline {
                    eprintln!(
                        "{}: TIMEOUT — stage '{}' exceeded the {:.0}s per-item budget (exit 124)",
                        w.item,
                        w.stage,
                        w.budget.as_secs_f64()
                    );
                    std::process::exit(124);
                }
            }
        });
    }
    if paths.is_empty() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let mut fs: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("read fixtures dir")
            .filter_map(|e| {
                let p = e.unwrap().path();
                (p.extension().is_some_and(|x| x == "mimas")).then_some(p)
            })
            .collect();
        fs.sort();
        paths = fs;
    }

    let out_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/plgen");
    std::fs::create_dir_all(&out_dir).unwrap();

    println!(
        "{:<14} {:>10} {:>10} {:>10} {:>10} {:>10} {:>8} {}",
        "fixture", "front ms", "emit ms", "plir ms", "intr ms", "nat ms", "obj KB", "parity"
    );
    let mut fail = false;
    for p in &paths {
        let tag = p.file_stem().unwrap().to_str().unwrap().to_string();
        match one(p, &out_dir, dump, native_only, wasm, group_lower, budget) {
            Ok(n) => println!(
                "{tag:<14} {:>10.2} {:>10.2} {:>10.2} {:>10.2} {:>10.2} {:>8.1} {}",
                n.frontend_ms,
                n.emit_ms,
                n.pliron_ms,
                n.interp_ms,
                n.native_ms,
                n.obj_bytes as f64 / 1024.0,
                if n.emit_only {
                    "emit"
                } else if n.parity {
                    "OK"
                } else {
                    "FAIL"
                },
            ),
            Err(e) => {
                println!("{tag:<14} ERROR: {e}");
                fail = true;
            }
        }
    }
    if fail {
        std::process::exit(1);
    }
}
