//! SPIR-V 1.3 Vulkan backend tests: the header and section order, id
//! bounds, interning, reachability pruning, safe integer division run on
//! a small interpreter of the emitted words, std140 and std430 offsets,
//! the 24-bit pick ID and the disassembly.
//!
//!   cargo test --locked -p shokado-spirv --test spirv_vulkan

use std::collections::HashMap;

use shokado_spirv::disasm::{count_op, disassemble, format_inst, opcode_of};
use shokado_spirv::ir::{
    BinOp, BlockKind, Builtin, Expr, Function, Io, IoKind, Module, Scalar, Stage, Stmt, Ty, UnOp,
};
use shokado_spirv::lower::{
    lower_entry, lower_module, safe_div_i32, safe_div_u32, safe_rem_i32, safe_rem_u32,
};
use shokado_spirv::pick::{
    decode_rgb, decode_unorm, encode_rgb, encode_unorm, first_hit, pick_module, pick_reference,
    pick_spirv, NEIGHBOR_OFFSETS, PICK_ID_MAX,
};
use shokado_spirv::spirv::*;
use shokado_spirv::uniform_packing::{pack_block, shape, FieldTy, Layout, SlotPacking};

// --- Helpers ---------------------------------------------------------------

/// A helper `name(a, b) -> a op b` over one scalar type.
fn binary_fn(name: &str, s: Scalar, op: BinOp) -> Function {
    let t = Ty::new(s, 1);
    let mut f = Function::new(name, vec![t, t], t);
    let a = f.param(0);
    let b = f.param(1);
    let r = f.bin(op, a, b);
    f.body.push(Stmt::Return(Some(r)));
    f
}

/// A compute kernel that calls the four integer division helpers on
/// buffer words, so each helper is reachable.
fn division_module() -> Module {
    let mut m = Module::new();
    let signed = m.add_storage("signed_io", 0, Scalar::I32, false);
    let unsigned = m.add_storage("unsigned_io", 1, Scalar::U32, false);
    let div_i = m.add_function(binary_fn("div_i32", Scalar::I32, BinOp::Div));
    let rem_i = m.add_function(binary_fn("rem_i32", Scalar::I32, BinOp::Rem));
    let div_u = m.add_function(binary_fn("div_u32", Scalar::U32, BinOp::Div));
    let rem_u = m.add_function(binary_fn("rem_u32", Scalar::U32, BinOp::Rem));
    let mut k = Function::entry(
        "main",
        Stage::Compute {
            workgroup: [64, 1, 1],
        },
    );
    let tid = k.push(Expr::Builtin(Builtin::DispatchTidX), Ty::U32);
    let four = k.u32(4);
    let base = k.bin(BinOp::Mul, tid, four);
    let one = k.u32(1);
    let next = k.bin(BinOp::Add, base, one);
    for (buffer, s, fns) in [
        (signed, Scalar::I32, [div_i, rem_i]),
        (unsigned, Scalar::U32, [div_u, rem_u]),
    ] {
        let t = Ty::new(s, 1);
        let a = k.push(
            Expr::StorageLoad {
                buffer,
                index: base,
            },
            t,
        );
        let b = k.push(
            Expr::StorageLoad {
                buffer,
                index: next,
            },
            t,
        );
        k.body.push(Stmt::Eval(a));
        k.body.push(Stmt::Eval(b));
        for (slot, f) in fns.into_iter().enumerate() {
            let r = k.call(f, vec![a, b], t);
            let off = k.u32(2 + slot as u32);
            let at = k.bin(BinOp::Add, base, off);
            k.body.push(Stmt::StorageStore {
                buffer,
                index: at,
                value: r,
            });
        }
    }
    k.body.push(Stmt::Return(None));
    m.add_function(k);
    m
}

/// A module with one used and one unused helper, buffer, uniform block
/// and texture.
fn pruning_module() -> Module {
    let mut m = Module::new();
    let used_buf = m.add_storage("used_buf", 0, Scalar::F32, false);
    m.add_storage("unused_buf", 1, Scalar::F32, true);
    m.add_uniform(
        "unused_block",
        2,
        BlockKind::Uniform,
        vec![("scale".into(), Ty::F32)],
    );
    m.add_texture("unused_tex", 3);
    let used = m.add_function(binary_fn("used_helper", Scalar::F32, BinOp::Add));
    let unused = m.add_function(binary_fn("unused_helper", Scalar::F32, BinOp::Mul));
    let mut k = Function::entry(
        "main",
        Stage::Compute {
            workgroup: [8, 8, 1],
        },
    );
    let tid = k.push(Expr::Builtin(Builtin::DispatchTidX), Ty::U32);
    let x = k.push(
        Expr::StorageLoad {
            buffer: used_buf,
            index: tid,
        },
        Ty::F32,
    );
    let y = k.call(used, vec![x, x], Ty::F32);
    // A call that no statement reads is dead, and so is its callee.
    let _dead = k.call(unused, vec![x, x], Ty::F32);
    k.body.push(Stmt::StorageStore {
        buffer: used_buf,
        index: tid,
        value: y,
    });
    m.add_function(k);
    m
}

/// Each instruction of a module as (opcode, operands).
fn instructions(words: &[u32]) -> Vec<(u32, Vec<u32>)> {
    let mut out = Vec::new();
    let mut pos = 5;
    while pos < words.len() {
        let wc = (words[pos] >> 16) as usize;
        out.push((words[pos] & 0xffff, words[pos + 1..pos + wc].to_vec()));
        pos += wc;
    }
    out
}

/// Runs one straight-line function of a module on 32-bit arguments. A
/// division by zero or `i32::MIN / -1` is an error, as it would trap or be
/// undefined on a GPU.
fn run(words: &[u32], name: &str, args: &[u32]) -> Result<u32, String> {
    let insts = instructions(words);
    let mut names = HashMap::new();
    let mut vals: HashMap<u32, u32> = HashMap::new();
    for (op, ops) in &insts {
        match *op {
            OP_NAME => {
                let (text, _) = read_string(&ops[1..]).ok_or("bad name")?;
                names.insert(text, ops[0]);
            }
            OP_CONSTANT => {
                vals.insert(ops[1], ops[2]);
            }
            OP_CONSTANT_TRUE => {
                vals.insert(ops[1], 1);
            }
            OP_CONSTANT_FALSE => {
                vals.insert(ops[1], 0);
            }
            _ => {}
        }
    }
    let fid = *names.get(name).ok_or("no such function")?;
    let start = insts
        .iter()
        .position(|(op, ops)| *op == OP_FUNCTION && ops[1] == fid)
        .ok_or("no OpFunction")?;
    let mut next_arg = 0;
    for (op, ops) in &insts[start + 1..] {
        let v = |i: usize| -> Result<u32, String> {
            vals.get(&ops[i])
                .copied()
                .ok_or(format!("id %{} has no value", ops[i]))
        };
        let result = match *op {
            OP_FUNCTION_PARAMETER => {
                next_arg += 1;
                *args.get(next_arg - 1).ok_or("too few arguments")?
            }
            OP_LABEL => continue,
            OP_RETURN_VALUE => return v(0),
            OP_I_EQUAL => (v(2)? == v(3)?) as u32,
            OP_LOGICAL_AND => v(2)? & v(3)?,
            OP_LOGICAL_OR => v(2)? | v(3)?,
            OP_SELECT => {
                if v(2)? != 0 {
                    v(3)?
                } else {
                    v(4)?
                }
            }
            OP_S_DIV | OP_S_REM => {
                let (a, b) = (v(2)? as i32, v(3)? as i32);
                if b == 0 || (a == i32::MIN && b == -1) {
                    return Err(format!("trap: {a} / {b}"));
                }
                (if *op == OP_S_DIV { a / b } else { a % b }) as u32
            }
            OP_U_DIV | OP_U_MOD => {
                let (a, b) = (v(2)?, v(3)?);
                if b == 0 {
                    return Err(format!("trap: {a} / 0"));
                }
                if *op == OP_U_DIV {
                    a / b
                } else {
                    a % b
                }
            }
            OP_I_MUL => v(2)?.wrapping_mul(v(3)?),
            OP_I_SUB => v(2)?.wrapping_sub(v(3)?),
            OP_I_ADD => v(2)?.wrapping_add(v(3)?),
            other => return Err(format!("the interpreter has no opcode {other}")),
        };
        vals.insert(ops[1], result);
    }
    Err("function has no return".into())
}

const SIGNED_EDGES: [i32; 11] = [
    0,
    1,
    -1,
    2,
    -2,
    7,
    -7,
    100,
    i32::MAX,
    i32::MIN,
    i32::MIN + 1,
];
const UNSIGNED_EDGES: [u32; 8] = [0, 1, 2, 3, 7, 100, u32::MAX, u32::MAX - 1];

// --- Header and sections ---------------------------------------------------

// r[verify shokado.spirv.header]
#[test]
fn header_is_spirv_1_3_with_a_tight_bound() {
    let words = lower_entry(&division_module(), 4).expect("lower");
    assert_eq!(words[0], 0x0723_0203);
    assert_eq!(words[1], 0x0001_0300);
    assert_eq!(words[2], GENERATOR);
    assert_eq!(words[4], 0);
    let s = validate(&words).expect("valid");
    assert_eq!(s.version, VERSION_1_3);
    assert!(s.max_id < s.bound, "max id {} bound {}", s.max_id, s.bound);
    assert_eq!(s.bound, words[3]);
    // Every id the builder handed out is defined: the bound is tight.
    assert_eq!(s.max_id + 1, s.bound);
}

// r[verify shokado.spirv.sections]
#[test]
fn sections_come_in_specification_order() {
    let words = pick_spirv(4).expect("pick");
    let s = validate(&words).expect("valid");
    let order: Vec<Section> = s.sections.iter().map(|x| x.0).collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted);
    assert_eq!(
        order,
        vec![
            Section::Capability,
            Section::ExtInstImport,
            Section::MemoryModel,
            Section::EntryPoint,
            Section::ExecutionMode,
            Section::DebugName,
            Section::Annotation,
            Section::Global,
            Section::Function,
        ]
    );
}

// r[verify shokado.spirv.validate]
#[test]
fn validator_rejects_broken_streams() {
    let good = lower_entry(&pruning_module(), 2).expect("lower");
    assert!(validate(&good).is_ok());

    let mut bad_magic = good.clone();
    bad_magic[0] = 0x0302_2307;
    assert!(validate(&bad_magic).unwrap_err().contains("magic"));

    let mut bad_version = good.clone();
    bad_version[1] = 0x0001_0600;
    assert!(validate(&bad_version).is_err());

    let mut low_bound = good.clone();
    low_bound[3] = 3;
    assert!(validate(&low_bound).unwrap_err().contains("bound"));

    // Move the first OpCapability after the memory model.
    let mut swapped = good.clone();
    let cap = swapped.remove(5);
    let cap_operand = swapped.remove(5);
    let mm = (5..swapped.len())
        .find(|i| swapped[*i] & 0xffff == OP_MEMORY_MODEL)
        .unwrap();
    swapped.insert(mm + 3, cap_operand);
    swapped.insert(mm + 3, cap);
    assert!(validate(&swapped).unwrap_err().contains("after section"));

    // Cut the stream inside the last instruction.
    let cut = &good[..good.len() - 1];
    assert!(validate(cut).is_err());

    // A block without a terminator.
    let mut b = Builder::new();
    let void = b.type_void();
    let fty = b.type_function(void, &[]);
    let f = b.id();
    let label = b.id();
    let mut body = Vec::new();
    spv_inst(&mut body, OP_FUNCTION, &[void, f, 0, fty]);
    spv_inst(&mut body, OP_LABEL, &[label]);
    spv_inst(&mut body, OP_FUNCTION_END, &[]);
    b.push_function(&body);
    b.entry_point(EXEC_MODEL_GL_COMPUTE, f, "main", &[]);
    assert!(validate(&b.finish()).unwrap_err().contains("ended block"));
}

// r[verify shokado.spirv.dedup]
#[test]
fn types_constants_and_strings_are_interned() {
    let mut b = Builder::new();
    let u = b.type_u32();
    assert_eq!(b.type_u32(), u);
    assert_ne!(b.type_i32(), u);
    let v = b.type_vector(u, 3);
    assert_eq!(b.type_vector(u, 3), v);
    let c = b.const_u32(7);
    assert_eq!(b.const_u32(7), c);
    assert_ne!(b.const_i32(7), c);
    assert_eq!(b.const_f32(0.5), b.const_f32(0.5));
    assert_eq!(b.const_bool(true), b.const_bool(true));
    let s = b.string("shokado");
    assert_eq!(b.string("shokado"), s);
    assert_eq!(
        b.ext_inst_import(GLSL_STD_450),
        b.ext_inst_import(GLSL_STD_450)
    );
    b.capability(CAP_SHADER);
    b.extension("SPV_KHR_storage_buffer_storage_class");
    b.extension("SPV_KHR_storage_buffer_storage_class");
    let words = b.finish();
    assert_eq!(count_op(&words, OP_CAPABILITY), 1);
    assert_eq!(count_op(&words, OP_EXTENSION), 1);
    assert_eq!(count_op(&words, OP_TYPE_INT), 2);
    assert_eq!(count_op(&words, OP_STRING), 1);
    assert_eq!(count_op(&words, OP_EXT_INST_IMPORT), 1);

    // Two read-only buffers of one element type share a Block struct that
    // is decorated once.
    let mut m = Module::new();
    let a = m.add_storage("a", 0, Scalar::U32, true);
    let bb = m.add_storage("b", 1, Scalar::U32, true);
    let mut k = Function::entry(
        "main",
        Stage::Compute {
            workgroup: [1, 1, 1],
        },
    );
    let i = k.u32(0);
    let x = k.push(
        Expr::StorageLoad {
            buffer: a,
            index: i,
        },
        Ty::U32,
    );
    let y = k.push(
        Expr::StorageLoad {
            buffer: bb,
            index: i,
        },
        Ty::U32,
    );
    let z = k.bin(BinOp::Add, x, y);
    k.body.push(Stmt::Eval(z));
    m.add_function(k);
    let words = lower_entry(&m, 0).expect("lower");
    let listing = disassemble(&words).unwrap();
    assert_eq!(count_op(&words, OP_TYPE_STRUCT), 1);
    assert_eq!(count_op(&words, OP_TYPE_RUNTIME_ARRAY), 1);
    assert_eq!(listing.matches(" Block").count(), 1, "{listing}");
    assert_eq!(listing.matches("NonWritable").count(), 1);
    assert_eq!(listing.matches("ArrayStride 4").count(), 1);
}

#[test]
fn literal_strings_pad_to_a_word() {
    let mut w = Vec::new();
    spv_string(&mut w, "main");
    assert_eq!(w, vec![u32::from_le_bytes(*b"main"), 0]);
    let mut w = Vec::new();
    spv_string(&mut w, "GLSL.std.450");
    assert_eq!(w.len(), 4);
    assert_eq!(read_string(&w), Some(("GLSL.std.450".to_string(), 4)));
    let mut w = Vec::new();
    spv_string(&mut w, "abc");
    assert_eq!(w, vec![u32::from_le_bytes(*b"abc\0")]);
    let mut w = Vec::new();
    spv_string(&mut w, "");
    assert_eq!(w, vec![0]);
}

// --- Entry points and pruning ---------------------------------------------

// r[verify shokado.spirv.per-entry]
#[test]
fn one_module_per_entry_point() {
    let mut m = pruning_module();
    let mut frag = Function::entry("frag_main", Stage::Fragment);
    if let Some(e) = frag.entry.as_mut() {
        e.outputs.push(Io {
            name: "color".into(),
            kind: IoKind::Location(0),
            ty: Ty::VEC4,
        });
    }
    let one = frag.f32(1.0);
    let c = frag.construct(vec![one, one, one, one]);
    frag.body.push(Stmt::Output { index: 0, value: c });
    m.add_function(frag);
    let mut vert = Function::entry("vert_main", Stage::Vertex);
    if let Some(e) = vert.entry.as_mut() {
        e.inputs.push(Io {
            name: "corner".into(),
            kind: IoKind::Location(0),
            ty: Ty::VEC2,
        });
        e.outputs.push(Io {
            name: "pos".into(),
            kind: IoKind::Position,
            ty: Ty::VEC4,
        });
    }
    let corner = vert.push(Expr::Input(0), Ty::VEC2);
    let x = vert.extract(corner, 0);
    let y = vert.extract(corner, 1);
    let z = vert.f32(0.0);
    let w = vert.f32(1.0);
    let p = vert.construct(vec![x, y, z, w]);
    vert.body.push(Stmt::Output { index: 0, value: p });
    m.add_function(vert);

    let mods = lower_module(&m).expect("lower");
    let names: Vec<&str> = mods.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, vec!["main", "frag_main", "vert_main"]);
    for l in &mods {
        let s = validate(&l.words).expect("valid");
        assert_eq!(s.entry_points, vec![l.name.clone()]);
        assert_eq!(count_op(&l.words, OP_ENTRY_POINT), 1);
    }
    let frag_listing = disassemble(&mods[1].words).unwrap();
    assert!(frag_listing.contains("OpEntryPoint Fragment"));
    assert!(frag_listing.contains("OriginUpperLeft"));
    // The fragment module holds no compute helper and no buffer.
    assert!(!frag_listing.contains("used_helper"));
    assert_eq!(count_op(&mods[1].words, OP_FUNCTION), 1);
    let vert_listing = disassemble(&mods[2].words).unwrap();
    assert!(vert_listing.contains("OpEntryPoint Vertex"));
    assert!(vert_listing.contains("BuiltIn Position"));
    assert!(!vert_listing.contains("OpExecutionMode"));
}

// r[verify shokado.spirv.prune]
#[test]
fn unreferenced_functions_and_globals_are_pruned() {
    let words = lower_entry(&pruning_module(), 2).expect("lower");
    let listing = disassemble(&words).unwrap();
    assert!(listing.contains("\"used_helper\""), "{listing}");
    assert!(listing.contains("\"used_buf\""));
    for gone in ["unused_helper", "unused_buf", "unused_block", "unused_tex"] {
        assert!(!listing.contains(gone), "{gone} survived:\n{listing}");
    }
    assert_eq!(count_op(&words, OP_FUNCTION), 2);
    assert_eq!(count_op(&words, OP_VARIABLE), 2); // the buffer and the tid
    assert_eq!(count_op(&words, OP_TYPE_IMAGE), 0);
    // No float conversion and no clamp: GLSL.std.450 is not imported.
    assert_eq!(count_op(&words, OP_EXT_INST_IMPORT), 0);
    // SPIR-V 1.3 lists only Input and Output variables in the interface.
    let ep = listing
        .lines()
        .find(|l| l.starts_with("OpEntryPoint"))
        .unwrap();
    assert_eq!(ep.matches('%').count(), 2, "{ep}");
}

#[test]
fn helpers_reach_helpers() {
    let mut m = Module::new();
    let leaf = m.add_function(binary_fn("leaf", Scalar::U32, BinOp::Add));
    let mut mid = Function::new("mid", vec![Ty::U32], Ty::U32);
    let a = mid.param(0);
    let r = mid.call(leaf, vec![a, a], Ty::U32);
    mid.body.push(Stmt::Return(Some(r)));
    let mid = m.add_function(mid);
    let out = m.add_storage("out", 0, Scalar::U32, false);
    let mut k = Function::entry(
        "main",
        Stage::Compute {
            workgroup: [1, 1, 1],
        },
    );
    let i = k.u32(0);
    let v = k.call(mid, vec![i], Ty::U32);
    k.body.push(Stmt::StorageStore {
        buffer: out,
        index: i,
        value: v,
    });
    m.add_function(k);
    assert_eq!(m.reachable(2), vec![2, 1, 0]);
    let words = lower_entry(&m, 2).expect("lower");
    assert_eq!(count_op(&words, OP_FUNCTION), 3);
    assert_eq!(count_op(&words, OP_FUNCTION_CALL), 2);
}

// --- Safe integer division ---------------------------------------------------

// r[verify shokado.spirv.safe-div]
#[test]
fn reference_division_never_traps() {
    assert_eq!(safe_div_i32(7, 0), 7);
    assert_eq!(safe_rem_i32(7, 0), 0);
    assert_eq!(safe_div_i32(i32::MIN, -1), i32::MIN);
    assert_eq!(safe_rem_i32(i32::MIN, -1), 0);
    assert_eq!(safe_div_i32(-7, 2), -3);
    assert_eq!(safe_rem_i32(-7, 2), -1);
    assert_eq!(safe_rem_i32(7, -2), 1);
    assert_eq!(safe_div_u32(9, 0), 9);
    assert_eq!(safe_rem_u32(9, 0), 0);
    assert_eq!(safe_div_u32(u32::MAX, 2), u32::MAX / 2);
    for a in SIGNED_EDGES {
        for b in SIGNED_EDGES {
            if b != 0 && !(a == i32::MIN && b == -1) {
                assert_eq!(safe_div_i32(a, b), a / b);
                assert_eq!(safe_rem_i32(a, b), a % b);
            }
        }
    }
}

#[test]
fn emitted_division_matches_the_reference_and_never_traps() {
    let words = lower_entry(&division_module(), 4).expect("lower");
    validate(&words).expect("valid");
    for a in SIGNED_EDGES {
        for b in SIGNED_EDGES {
            let args = [a as u32, b as u32];
            let d = run(&words, "div_i32", &args).expect("div_i32 ran");
            let r = run(&words, "rem_i32", &args).expect("rem_i32 ran");
            assert_eq!(d as i32, safe_div_i32(a, b), "{a} / {b}");
            assert_eq!(r as i32, safe_rem_i32(a, b), "{a} % {b}");
        }
    }
    for a in UNSIGNED_EDGES {
        for b in UNSIGNED_EDGES {
            let d = run(&words, "div_u32", &[a, b]).expect("div_u32 ran");
            let r = run(&words, "rem_u32", &[a, b]).expect("rem_u32 ran");
            assert_eq!(d, safe_div_u32(a, b), "{a} / {b}");
            assert_eq!(r, safe_rem_u32(a, b), "{a} % {b}");
        }
    }
}

#[test]
fn signed_remainder_avoids_op_s_rem() {
    let words = lower_entry(&division_module(), 4).expect("lower");
    assert_eq!(count_op(&words, OP_S_REM), 0);
    assert_eq!(count_op(&words, OP_S_DIV), 2);
    assert_eq!(count_op(&words, OP_U_DIV), 1);
    assert_eq!(count_op(&words, OP_U_MOD), 1);
    assert_eq!(count_op(&words, OP_SELECT), 4);
    // The unguarded words trap in the interpreter: the guard is load-bearing.
    let mut b = Builder::new();
    let i = b.type_i32();
    let fty = b.type_function(i, &[i, i]);
    let f = b.id();
    let (pa, pb, label, q) = (b.id(), b.id(), b.id(), b.id());
    b.name(f, "raw");
    let mut body = Vec::new();
    spv_inst(&mut body, OP_FUNCTION, &[i, f, 0, fty]);
    spv_inst(&mut body, OP_FUNCTION_PARAMETER, &[i, pa]);
    spv_inst(&mut body, OP_FUNCTION_PARAMETER, &[i, pb]);
    spv_inst(&mut body, OP_LABEL, &[label]);
    spv_inst(&mut body, OP_S_DIV, &[i, q, pa, pb]);
    spv_inst(&mut body, OP_RETURN_VALUE, &[q]);
    spv_inst(&mut body, OP_FUNCTION_END, &[]);
    b.push_function(&body);
    let raw = b.finish();
    assert!(run(&raw, "raw", &[5, 0]).unwrap_err().contains("trap"));
    assert!(run(&raw, "raw", &[i32::MIN as u32, u32::MAX])
        .unwrap_err()
        .contains("trap"));
}

#[test]
fn vector_division_uses_splatted_guards() {
    let mut m = Module::new();
    let t = Ty::new(Scalar::I32, 4);
    let mut f = Function::new("div4", vec![t, t], t);
    let a = f.param(0);
    let b = f.param(1);
    let r = f.bin(BinOp::Div, a, b);
    f.body.push(Stmt::Return(Some(r)));
    let div4 = m.add_function(f);
    let mut k = Function::entry(
        "main",
        Stage::Compute {
            workgroup: [1, 1, 1],
        },
    );
    let one = k.i32(1);
    let v = k.push(Expr::Splat(one), t);
    let q = k.call(div4, vec![v, v], t);
    k.body.push(Stmt::Eval(q));
    m.add_function(k);
    let words = lower_entry(&m, 1).expect("lower");
    validate(&words).expect("valid");
    let listing = disassemble(&words).unwrap();
    // Zero, one, i32::MIN and -1, each splatted to four lanes.
    assert_eq!(count_op(&words, OP_CONSTANT_COMPOSITE), 4, "{listing}");
    assert!(listing.contains("OpTypeVector"));
    assert!(listing.contains("OpSDiv"));
}

// --- Conversions, flat inputs and errors -------------------------------------

// r[verify shokado.spirv.convert-clamp]
#[test]
fn float_to_int_conversion_clamps_first() {
    let mut m = Module::new();
    let out = m.add_storage("out", 0, Scalar::I32, false);
    let src = m.add_storage("src", 1, Scalar::F32, true);
    let mut k = Function::entry(
        "main",
        Stage::Compute {
            workgroup: [1, 1, 1],
        },
    );
    let i = k.u32(0);
    let x = k.push(
        Expr::StorageLoad {
            buffer: src,
            index: i,
        },
        Ty::F32,
    );
    let n = k.convert(x, Scalar::I32);
    k.body.push(Stmt::StorageStore {
        buffer: out,
        index: i,
        value: n,
    });
    m.add_function(k);
    let words = lower_entry(&m, 0).expect("lower");
    let listing = disassemble(&words).unwrap();
    assert!(listing.contains("OpExtInstImport \"GLSL.std.450\""));
    assert!(listing.contains("FClamp"), "{listing}");
    let clamp_line = listing.lines().position(|l| l.contains("FClamp")).unwrap();
    let convert_line = listing
        .lines()
        .position(|l| l.contains("OpConvertFToS"))
        .unwrap();
    assert!(clamp_line < convert_line);
    for bound in [-2_147_483_648.0f32, 2_147_483_520.0f32] {
        let tail = format!(" {}", bound.to_bits());
        assert!(
            listing
                .lines()
                .any(|l| l.contains("= OpConstant %") && l.ends_with(&tail)),
            "no clamp bound {bound}:\n{listing}"
        );
    }
}

// r[verify shokado.spirv.flat]
#[test]
fn integer_fragment_inputs_are_flat_and_vertex_inputs_are_not() {
    let mut m = Module::new();
    let mut frag = Function::entry("frag", Stage::Fragment);
    let mut vert = Function::entry("vert", Stage::Vertex);
    for f in [&mut frag, &mut vert] {
        if let Some(e) = f.entry.as_mut() {
            e.inputs.push(Io {
                name: "id_in".into(),
                kind: IoKind::Location(1),
                ty: Ty::U32,
            });
            e.inputs.push(Io {
                name: "uv_in".into(),
                kind: IoKind::Location(2),
                ty: Ty::VEC2,
            });
        }
        f.body.push(Stmt::Return(None));
    }
    m.add_function(frag);
    m.add_function(vert);
    let mods = lower_module(&m).expect("lower");
    let frag_listing = disassemble(&mods[0].words).unwrap();
    let vert_listing = disassemble(&mods[1].words).unwrap();
    assert_eq!(frag_listing.matches(" Flat").count(), 1, "{frag_listing}");
    assert_eq!(vert_listing.matches(" Flat").count(), 0, "{vert_listing}");
}

#[test]
fn bad_modules_are_refused() {
    let compute = Stage::Compute {
        workgroup: [1, 1, 1],
    };
    // A break outside a loop.
    let mut m = Module::new();
    let mut k = Function::entry("main", compute);
    k.body.push(Stmt::Break);
    m.add_function(k);
    assert!(lower_entry(&m, 0).unwrap_err().0.contains("outside a loop"));

    // A write to a read-only buffer.
    let mut m = Module::new();
    let ro = m.add_storage("ro", 0, Scalar::U32, true);
    let mut k = Function::entry("main", compute);
    let i = k.u32(0);
    k.body.push(Stmt::StorageStore {
        buffer: ro,
        index: i,
        value: i,
    });
    m.add_function(k);
    assert!(lower_entry(&m, 0).unwrap_err().0.contains("read-only"));

    // Discard in a compute kernel, and a zero workgroup size.
    let mut m = Module::new();
    let mut k = Function::entry("main", compute);
    k.body.push(Stmt::Discard);
    m.add_function(k);
    assert!(lower_entry(&m, 0).is_err());
    let mut m = Module::new();
    m.add_function(Function::entry(
        "main",
        Stage::Compute {
            workgroup: [0, 1, 1],
        },
    ));
    assert!(lower_entry(&m, 0).is_err());

    // Recursion.
    let mut m = Module::new();
    let mut r = Function::new("again", vec![Ty::U32], Ty::U32);
    let a = r.param(0);
    let c = r.call(0, vec![a], Ty::U32);
    r.body.push(Stmt::Return(Some(c)));
    m.add_function(r);
    let mut k = Function::entry("main", compute);
    let i = k.u32(1);
    let v = k.call(0, vec![i], Ty::U32);
    k.body.push(Stmt::Eval(v));
    m.add_function(k);
    assert!(lower_entry(&m, 1).unwrap_err().0.contains("recursive"));

    // A mixed-type binary operation and a function that is not an entry.
    let mut m = Module::new();
    let mut k = Function::entry("main", compute);
    let a = k.u32(1);
    let b = k.i32(1);
    let s = k.bin(BinOp::Add, a, b);
    k.body.push(Stmt::Eval(s));
    m.add_function(k);
    m.add_function(binary_fn("helper", Scalar::U32, BinOp::Add));
    assert!(lower_entry(&m, 0).is_err());
    assert!(lower_entry(&m, 1).is_err());
}

#[test]
fn loops_and_branches_are_structured() {
    let mut m = Module::new();
    let out = m.add_storage("out", 0, Scalar::U32, false);
    let mut k = Function::entry(
        "main",
        Stage::Compute {
            workgroup: [1, 1, 1],
        },
    );
    let n = k.local(Ty::U32);
    let zero = k.u32(0);
    k.body.push(Stmt::Store {
        local: n,
        value: zero,
    });
    let cur = k.load(n);
    let ten = k.u32(10);
    let done = k.bin(BinOp::Geq, cur, ten);
    let one = k.u32(1);
    let bumped = k.bin(BinOp::Add, cur, one);
    let odd = k.bin(BinOp::BitAnd, cur, one);
    let is_odd = k.bin(BinOp::Neq, odd, zero);
    let not_odd = k.un(UnOp::Not, is_odd);
    k.body.push(Stmt::Loop {
        body: vec![
            Stmt::Eval(cur),
            Stmt::If {
                cond: done,
                then: vec![Stmt::Break],
                els: Vec::new(),
            },
            Stmt::Store {
                local: n,
                value: bumped,
            },
            Stmt::If {
                cond: not_odd,
                then: vec![Stmt::Continue],
                els: vec![Stmt::StorageStore {
                    buffer: out,
                    index: cur,
                    value: cur,
                }],
            },
        ],
    });
    m.add_function(k);
    let words = lower_entry(&m, 0).expect("lower");
    validate(&words).expect("valid");
    assert_eq!(count_op(&words, OP_LOOP_MERGE), 1);
    assert_eq!(count_op(&words, OP_SELECTION_MERGE), 2);
    assert_eq!(count_op(&words, OP_LOGICAL_NOT), 1);
    // The local is loaded once: `Eval(cur)` pins the load for the body.
    assert_eq!(count_op(&words, OP_LOAD), 1);
}

// --- Uniform layouts -----------------------------------------------------------

// r[verify shokado.spirv.uniform-layout]
#[test]
fn std140_and_std430_offsets() {
    type F = FieldTy;
    let f_v3_f = [F::Scalar, F::Vec(3), F::Scalar];
    let b = pack_block(&f_v3_f, Layout::Std140);
    assert_eq!((b.offsets, b.size), (vec![0, 16, 28], 32));

    let v3_f = [F::Vec(3), F::Scalar];
    assert_eq!(pack_block(&v3_f, Layout::Std140).offsets, vec![0, 12]);
    assert_eq!(pack_block(&v3_f, Layout::Std140).size, 16);

    let f_arr = [F::Scalar, F::Array(Box::new(F::Scalar), 3)];
    let b140 = pack_block(&f_arr, Layout::Std140);
    let b430 = pack_block(&f_arr, Layout::Std430);
    assert_eq!((b140.offsets.clone(), b140.size), (vec![0, 16], 64));
    assert_eq!((b430.offsets.clone(), b430.size), (vec![0, 4], 16));
    assert_eq!(
        shape(&F::Array(Box::new(F::Scalar), 3), Layout::Std140).stride,
        16
    );
    assert_eq!(
        shape(&F::Array(Box::new(F::Scalar), 3), Layout::Std430).stride,
        4
    );

    let f_v2 = [F::Scalar, F::Vec(2)];
    assert_eq!(pack_block(&f_v2, Layout::Std430).offsets, vec![0, 8]);

    let mat = [F::Scalar, F::Mat { cols: 3, rows: 3 }];
    let b = pack_block(&mat, Layout::Std140);
    assert_eq!((b.offsets, b.size), (vec![0, 16], 64));
    assert_eq!(shape(&F::Mat { cols: 4, rows: 4 }, Layout::Std430).size, 64);
    assert_eq!(shape(&F::Mat { cols: 2, rows: 2 }, Layout::Std140).size, 32);
    assert_eq!(shape(&F::Mat { cols: 2, rows: 2 }, Layout::Std430).size, 16);

    let nested = [F::Scalar, F::Struct(vec![F::Scalar]), F::Scalar];
    let b140 = pack_block(&nested, Layout::Std140);
    let b430 = pack_block(&nested, Layout::Std430);
    assert_eq!((b140.offsets, b140.size), (vec![0, 16, 32], 48));
    assert_eq!((b430.offsets, b430.size), (vec![0, 4, 8], 12));

    let arr_v2 = F::Array(Box::new(F::Vec(2)), 2);
    assert_eq!(shape(&arr_v2, Layout::Std140).stride, 16);
    assert_eq!(shape(&arr_v2, Layout::Std430).stride, 8);
}

#[test]
fn uniform_blocks_carry_their_offsets() {
    let mut m = Module::new();
    let fields = vec![
        ("t".to_string(), Ty::F32),
        ("dir".to_string(), Ty::new(Scalar::F32, 3)),
        ("count".to_string(), Ty::U32),
        ("tint".to_string(), Ty::VEC4),
    ];
    let ubo = m.add_uniform("Params", 0, BlockKind::Uniform, fields.clone());
    let pc = m.add_uniform("Push", 0, BlockKind::PushConstant, fields);
    let out = m.add_storage("out", 1, Scalar::U32, false);
    let mut k = Function::entry(
        "main",
        Stage::Compute {
            workgroup: [1, 1, 1],
        },
    );
    let a = k.push(
        Expr::UniformField {
            block: ubo,
            field: 2,
        },
        Ty::U32,
    );
    let b = k.push(
        Expr::UniformField {
            block: pc,
            field: 2,
        },
        Ty::U32,
    );
    let s = k.bin(BinOp::Add, a, b);
    let zero = k.u32(0);
    k.body.push(Stmt::StorageStore {
        buffer: out,
        index: zero,
        value: s,
    });
    m.add_function(k);
    let words = lower_entry(&m, 0).expect("lower");
    let listing = disassemble(&words).unwrap();
    // float, vec3 at 16, u32 at 28, vec4 at 32, for std140 and std430 alike.
    for (member, offset) in [(0, 0), (1, 16), (2, 28), (3, 32)] {
        let tail = format!(" {member} Offset {offset}");
        assert!(
            listing
                .lines()
                .any(|l| l.starts_with("OpMemberDecorate") && l.ends_with(&tail)),
            "{tail} missing:\n{listing}"
        );
    }
    // Both blocks have one layout, so they share one Block struct.
    assert_eq!(count_op(&words, OP_TYPE_STRUCT), 2);
    assert!(listing.contains("OpTypePointer PushConstant"));
    assert!(listing.contains("OpTypePointer Uniform"));
    // Push constants have no descriptor; the uniform buffer has one.
    assert_eq!(listing.matches("DescriptorSet 0").count(), 2);
    assert!(listing.contains("OpMemberName"));
    assert!(listing.contains("\"count\""));
}

#[test]
fn makepad_slot_placement() {
    let mut cursor = 0;
    let p = SlotPacking::Std140;
    assert_eq!(p.place(&mut cursor, 1), 0);
    assert_eq!(p.place(&mut cursor, 2), 2);
    assert_eq!(p.place(&mut cursor, 3), 4);
    assert_eq!(p.place(&mut cursor, 1), 7);
    let mut cursor = 0;
    let p = SlotPacking::Metal;
    assert_eq!(p.place(&mut cursor, 3), 0);
    assert_eq!(p.place(&mut cursor, 1), 4);
    let mut cursor = 3;
    assert_eq!(SlotPacking::Hlsl.place(&mut cursor, 2), 4);
    let mut cursor = 3;
    assert_eq!(SlotPacking::Tight.place(&mut cursor, 2), 3);
}

// --- Pick IDs ------------------------------------------------------------------

// r[verify shokado.spirv.pick-id]
#[test]
fn pick_ids_round_trip_in_24_bits() {
    assert_eq!(encode_rgb(0x00ab_cdef), Some([0xef, 0xcd, 0xab]));
    assert_eq!(encode_rgb(PICK_ID_MAX + 1), None);
    assert_eq!(decode_rgb([0xef, 0xcd, 0xab]), 0x00ab_cdef);
    let mut id = 0u32;
    while id <= PICK_ID_MAX {
        let rgb = encode_rgb(id).unwrap();
        assert_eq!(decode_rgb(rgb), id);
        assert_eq!(decode_unorm(encode_unorm(id).unwrap()), id);
        id += 4093;
    }
    for id in [0, 1, 255, 256, 65535, 65536, PICK_ID_MAX - 1, PICK_ID_MAX] {
        assert_eq!(decode_unorm(encode_unorm(id).unwrap()), id);
    }
    // Each byte survives a 1/1000 drift of the stored float.
    let c = encode_unorm(0x0080_40ff).unwrap();
    let drift = [c[0] - 0.001, c[1] + 0.001, c[2] - 0.001, 1.0];
    assert_eq!(decode_unorm(drift), 0x0080_40ff);
}

// r[verify shokado.spirv.pick-variant]
#[test]
fn pick_neighbours_clamp_and_take_the_first_hit() {
    let only =
        |hx: i32, hy: i32, id: u32| move |x: i32, y: i32| if (x, y) == (hx, hy) { id } else { 0 };
    assert_eq!(first_hit(only(5, 5, 9), 5, 5, 10, 10), 9);
    assert_eq!(first_hit(only(6, 5, 9), 5, 5, 10, 10), 9);
    assert_eq!(first_hit(only(5, 4, 9), 5, 5, 10, 10), 9);
    assert_eq!(first_hit(only(6, 6, 9), 5, 5, 10, 10), 0);
    // At the edge the offsets clamp into the texture: a read outside it
    // fails the test.
    let bounded = |x: i32, y: i32| {
        assert!(
            (0..4).contains(&x) && (0..4).contains(&y),
            "read at {x},{y}"
        );
        if (x, y) == (3, 3) {
            3
        } else {
            0
        }
    };
    assert_eq!(first_hit(bounded, 3, 2, 4, 4), 3);
    assert_eq!(first_hit(bounded, 0, 0, 4, 4), 0);
    assert_eq!(first_hit(bounded, 3, 3, 4, 4), 3);
    // A fragment past the twin's edge reads the nearest texel.
    assert_eq!(first_hit(only(3, 1, 3), 5, 1, 4, 4), 3);
    // The order is centre, +x, -x, +y, -y.
    let both = |x: i32, y: i32| match (x, y) {
        (4, 3) => 1,
        (3, 4) => 2,
        _ => 0,
    };
    assert_eq!(first_hit(both, 3, 3, 8, 8), 1);
    assert_eq!(NEIGHBOR_OFFSETS[0], [0, 0]);

    assert_eq!(pick_reference(7, 0, 1.0, 99), encode_unorm(7));
    assert_eq!(pick_reference(7, 1, 1.0, 99), encode_unorm(99));
    assert_eq!(pick_reference(7, 1, 1.0, 0), encode_unorm(7));
    assert_eq!(pick_reference(7, 0, 0.05, 0), None);
    assert_eq!(pick_reference(0, 0, 1.0, 0), None);
    assert_eq!(pick_reference(0x0100_0000, 0, 1.0, 0), None);
}

#[test]
fn pick_shader_is_a_valid_fragment_module() {
    let m = pick_module(4);
    assert_eq!(m.uniforms[0].binding, 4);
    assert_eq!(m.textures[0].binding, 5);
    let words = pick_spirv(4).expect("pick");
    let s = validate(&words).expect("valid");
    assert_eq!(s.entry_points, vec!["pick_main".to_string()]);
    let listing = disassemble(&words).unwrap();
    assert!(listing.contains("OpEntryPoint Fragment"));
    assert!(listing.contains("BuiltIn FragCoord"));
    assert_eq!(count_op(&words, OP_IMAGE_FETCH), 5);
    assert_eq!(count_op(&words, OP_KILL), 1);
    assert!(listing.contains("SClamp"));
    assert!(listing.contains("Lod"));
    // The coordinates are converted once, before the five branches.
    assert_eq!(count_op(&words, OP_CONVERT_F_TO_S), 2);
    // Three fetched lanes per texel become bytes, and three output lanes.
    assert_eq!(count_op(&words, OP_CONVERT_F_TO_U), 15);
    assert_eq!(count_op(&words, OP_CONVERT_U_TO_F), 3);
    // A float input is never Flat.
    assert!(!listing.contains(" Flat"));
}

// --- Disassembly ---------------------------------------------------------------

// r[verify shokado.spirv.disasm]
#[test]
fn disassembly_reads_like_spirv_dis() {
    let words = lower_entry(&division_module(), 4).expect("lower");
    let listing = disassemble(&words).unwrap();
    let lines: Vec<&str> = listing.lines().collect();
    assert_eq!(lines[0], "; SPIR-V 1.3");
    assert_eq!(lines[1], "; Generator: 0");
    assert_eq!(lines[2], format!("; Bound: {}", words[3]));
    assert_eq!(lines[3], "; Schema: 0");
    assert_eq!(lines[4], "OpCapability Shader");
    assert!(lines.contains(&"OpMemoryModel Logical GLSL450"));
    assert!(listing.contains("OpEntryPoint GLCompute %"));
    assert!(listing.contains("\"main\""));
    assert!(listing.contains("LocalSize 64 1 1"));
    assert!(listing.contains("BuiltIn GlobalInvocationId"));
    assert!(listing.contains("OpTypeInt 32 1"));
    assert!(listing.contains("OpTypeInt 32 0"));
    assert!(listing.contains("OpTypePointer StorageBuffer"));
    assert!(listing.contains("DescriptorSet 0"));
    assert!(listing.contains("Binding 1"));
    assert!(listing.contains("OpFunctionEnd"));
    assert!(lines.iter().any(|l| l.contains(" = OpSDiv %")));
    assert_eq!(format_inst(OP_TYPE_INT, &[5, 32, 1]), "%5 = OpTypeInt 32 1");
    assert_eq!(format_inst(OP_BRANCH, &[9]), "OpBranch %9");
    assert_eq!(
        format_inst(OP_SELECTION_MERGE, &[9, 0]),
        "OpSelectionMerge %9 None"
    );
    assert_eq!(opcode_of("OpSDiv"), Some(OP_S_DIV));
    assert_eq!(opcode_of("UMod"), Some(OP_U_MOD));
    assert!(disassemble(&[1, 2, 3]).is_err());
}

// --- The Shokado IR tags ---------------------------------------------------------

// r[verify shokado.spirv.ir-tags]
#[test]
fn ir_tags_match_skd_irb_constants() {
    for (tag, s) in [
        (0, Scalar::Void),
        (1, Scalar::U32),
        (2, Scalar::I32),
        (3, Scalar::F32),
        (4, Scalar::B32),
    ] {
        assert_eq!(Scalar::from_tag(tag), Some(s));
        assert_eq!(s.tag(), tag);
    }
    assert_eq!(Scalar::from_tag(5), None);
    assert_eq!(BinOp::Add.tag(), 1);
    assert_eq!(BinOp::Div.tag(), 4);
    assert_eq!(BinOp::Rem.tag(), 5);
    assert_eq!(BinOp::Shr.tag(), 10);
    assert_eq!(BinOp::Geq.tag(), 16);
    assert_eq!(BinOp::LogicOr.tag(), 18);
    for tag in 1..=18 {
        assert_eq!(BinOp::from_tag(tag).map(BinOp::tag), Some(tag));
    }
    assert_eq!(BinOp::from_tag(0), None);
    assert_eq!(BinOp::from_tag(19), None);
    assert_eq!(UnOp::from_tag(19), Some(UnOp::Neg));
    assert_eq!(UnOp::BitNot.tag(), 21);
}

// r[verify shokado.spirv.self-contained]
#[test]
fn the_crate_has_no_dependencies_and_no_unsafe_code() {
    let manifest = include_str!("../Cargo.toml");
    let deps = manifest
        .split("[dependencies]")
        .nth(1)
        .expect("a [dependencies] table");
    let listed: Vec<&str> = deps
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert!(listed.is_empty(), "dependencies: {listed:?}");
    assert!(!manifest.contains("build ="), "no build script");
    assert!(!manifest.contains("[dev-dependencies]"));
    assert!(!manifest.contains("[build-dependencies]"));
    assert!(include_str!("../src/lib.rs").contains("#![forbid(unsafe_code)]"));
}
