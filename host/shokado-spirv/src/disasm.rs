//! A readable listing of a SPIR-V word stream, one line per instruction,
//! in the style of `spirv-dis`: `%5 = OpTypeInt 32 1`.
//!
//! It knows the opcodes and enumerants that this crate writes. Another
//! opcode prints as `Op#<number>` with its operands as ids.

use crate::spirv::*;

const OPCODES: &[(u32, &str)] = &[
    (OP_NOP, "Nop"),
    (OP_UNDEF, "Undef"),
    (OP_SOURCE, "Source"),
    (OP_NAME, "Name"),
    (OP_MEMBER_NAME, "MemberName"),
    (OP_STRING, "String"),
    (OP_LINE, "Line"),
    (OP_EXTENSION, "Extension"),
    (OP_EXT_INST_IMPORT, "ExtInstImport"),
    (OP_EXT_INST, "ExtInst"),
    (OP_MEMORY_MODEL, "MemoryModel"),
    (OP_ENTRY_POINT, "EntryPoint"),
    (OP_EXECUTION_MODE, "ExecutionMode"),
    (OP_CAPABILITY, "Capability"),
    (OP_TYPE_VOID, "TypeVoid"),
    (OP_TYPE_BOOL, "TypeBool"),
    (OP_TYPE_INT, "TypeInt"),
    (OP_TYPE_FLOAT, "TypeFloat"),
    (OP_TYPE_VECTOR, "TypeVector"),
    (OP_TYPE_MATRIX, "TypeMatrix"),
    (OP_TYPE_IMAGE, "TypeImage"),
    (OP_TYPE_SAMPLER, "TypeSampler"),
    (OP_TYPE_SAMPLED_IMAGE, "TypeSampledImage"),
    (OP_TYPE_ARRAY, "TypeArray"),
    (OP_TYPE_RUNTIME_ARRAY, "TypeRuntimeArray"),
    (OP_TYPE_STRUCT, "TypeStruct"),
    (OP_TYPE_POINTER, "TypePointer"),
    (OP_TYPE_FUNCTION, "TypeFunction"),
    (OP_CONSTANT_TRUE, "ConstantTrue"),
    (OP_CONSTANT_FALSE, "ConstantFalse"),
    (OP_CONSTANT, "Constant"),
    (OP_CONSTANT_COMPOSITE, "ConstantComposite"),
    (OP_CONSTANT_NULL, "ConstantNull"),
    (OP_FUNCTION, "Function"),
    (OP_FUNCTION_PARAMETER, "FunctionParameter"),
    (OP_FUNCTION_END, "FunctionEnd"),
    (OP_FUNCTION_CALL, "FunctionCall"),
    (OP_VARIABLE, "Variable"),
    (OP_LOAD, "Load"),
    (OP_STORE, "Store"),
    (OP_ACCESS_CHAIN, "AccessChain"),
    (OP_DECORATE, "Decorate"),
    (OP_MEMBER_DECORATE, "MemberDecorate"),
    (OP_COMPOSITE_CONSTRUCT, "CompositeConstruct"),
    (OP_COMPOSITE_EXTRACT, "CompositeExtract"),
    (OP_IMAGE_FETCH, "ImageFetch"),
    (OP_CONVERT_F_TO_U, "ConvertFToU"),
    (OP_CONVERT_F_TO_S, "ConvertFToS"),
    (OP_CONVERT_S_TO_F, "ConvertSToF"),
    (OP_CONVERT_U_TO_F, "ConvertUToF"),
    (OP_BITCAST, "Bitcast"),
    (OP_S_NEGATE, "SNegate"),
    (OP_F_NEGATE, "FNegate"),
    (OP_I_ADD, "IAdd"),
    (OP_F_ADD, "FAdd"),
    (OP_I_SUB, "ISub"),
    (OP_F_SUB, "FSub"),
    (OP_I_MUL, "IMul"),
    (OP_F_MUL, "FMul"),
    (OP_U_DIV, "UDiv"),
    (OP_S_DIV, "SDiv"),
    (OP_F_DIV, "FDiv"),
    (OP_U_MOD, "UMod"),
    (OP_S_REM, "SRem"),
    (OP_S_MOD, "SMod"),
    (OP_F_REM, "FRem"),
    (OP_LOGICAL_EQUAL, "LogicalEqual"),
    (OP_LOGICAL_NOT_EQUAL, "LogicalNotEqual"),
    (OP_LOGICAL_OR, "LogicalOr"),
    (OP_LOGICAL_AND, "LogicalAnd"),
    (OP_LOGICAL_NOT, "LogicalNot"),
    (OP_SELECT, "Select"),
    (OP_I_EQUAL, "IEqual"),
    (OP_I_NOT_EQUAL, "INotEqual"),
    (OP_U_GREATER_THAN, "UGreaterThan"),
    (OP_S_GREATER_THAN, "SGreaterThan"),
    (OP_U_GREATER_THAN_EQUAL, "UGreaterThanEqual"),
    (OP_S_GREATER_THAN_EQUAL, "SGreaterThanEqual"),
    (OP_U_LESS_THAN, "ULessThan"),
    (OP_S_LESS_THAN, "SLessThan"),
    (OP_U_LESS_THAN_EQUAL, "ULessThanEqual"),
    (OP_S_LESS_THAN_EQUAL, "SLessThanEqual"),
    (OP_F_ORD_EQUAL, "FOrdEqual"),
    (OP_F_UNORD_NOT_EQUAL, "FUnordNotEqual"),
    (OP_F_ORD_LESS_THAN, "FOrdLessThan"),
    (OP_F_ORD_GREATER_THAN, "FOrdGreaterThan"),
    (OP_F_ORD_LESS_THAN_EQUAL, "FOrdLessThanEqual"),
    (OP_F_ORD_GREATER_THAN_EQUAL, "FOrdGreaterThanEqual"),
    (OP_SHIFT_RIGHT_LOGICAL, "ShiftRightLogical"),
    (OP_SHIFT_RIGHT_ARITHMETIC, "ShiftRightArithmetic"),
    (OP_SHIFT_LEFT_LOGICAL, "ShiftLeftLogical"),
    (OP_BITWISE_OR, "BitwiseOr"),
    (OP_BITWISE_XOR, "BitwiseXor"),
    (OP_BITWISE_AND, "BitwiseAnd"),
    (OP_NOT, "Not"),
    (OP_ATOMIC_I_ADD, "AtomicIAdd"),
    (OP_LOOP_MERGE, "LoopMerge"),
    (OP_SELECTION_MERGE, "SelectionMerge"),
    (OP_LABEL, "Label"),
    (OP_BRANCH, "Branch"),
    (OP_BRANCH_CONDITIONAL, "BranchConditional"),
    (OP_SWITCH, "Switch"),
    (OP_KILL, "Kill"),
    (OP_RETURN, "Return"),
    (OP_RETURN_VALUE, "ReturnValue"),
    (OP_UNREACHABLE, "Unreachable"),
    (OP_NO_LINE, "NoLine"),
];

/// The name of an opcode without its `Op` prefix.
pub fn opcode_name(op: u32) -> Option<&'static str> {
    OPCODES.iter().find(|(o, _)| *o == op).map(|(_, n)| *n)
}

/// The opcode of a name such as `OpSDiv` or `SDiv`.
pub fn opcode_of(name: &str) -> Option<u32> {
    let bare = name.strip_prefix("Op").unwrap_or(name);
    OPCODES.iter().find(|(_, n)| *n == bare).map(|(o, _)| *o)
}

fn table(v: u32, entries: &[(u32, &str)]) -> String {
    match entries.iter().find(|(k, _)| *k == v) {
        Some((_, n)) => n.to_string(),
        None => v.to_string(),
    }
}

fn capability(v: u32) -> String {
    table(
        v,
        &[
            (CAP_MATRIX, "Matrix"),
            (CAP_SHADER, "Shader"),
            (CAP_INT64, "Int64"),
            (CAP_IMAGE_QUERY, "ImageQuery"),
        ],
    )
}

fn storage_class(v: u32) -> String {
    table(
        v,
        &[
            (SC_UNIFORM_CONSTANT, "UniformConstant"),
            (SC_INPUT, "Input"),
            (SC_UNIFORM, "Uniform"),
            (SC_OUTPUT, "Output"),
            (SC_WORKGROUP, "Workgroup"),
            (SC_PRIVATE, "Private"),
            (SC_FUNCTION, "Function"),
            (SC_PUSH_CONSTANT, "PushConstant"),
            (SC_STORAGE_BUFFER, "StorageBuffer"),
        ],
    )
}

fn decoration(v: u32) -> String {
    table(
        v,
        &[
            (DECO_BLOCK, "Block"),
            (DECO_COL_MAJOR, "ColMajor"),
            (DECO_ARRAY_STRIDE, "ArrayStride"),
            (DECO_MATRIX_STRIDE, "MatrixStride"),
            (DECO_BUILT_IN, "BuiltIn"),
            (DECO_FLAT, "Flat"),
            (DECO_NON_WRITABLE, "NonWritable"),
            (DECO_LOCATION, "Location"),
            (DECO_BINDING, "Binding"),
            (DECO_DESCRIPTOR_SET, "DescriptorSet"),
            (DECO_OFFSET, "Offset"),
        ],
    )
}

fn builtin(v: u32) -> String {
    table(
        v,
        &[
            (BUILTIN_POSITION, "Position"),
            (BUILTIN_FRAG_COORD, "FragCoord"),
            (BUILTIN_FRAG_DEPTH, "FragDepth"),
            (BUILTIN_NUM_WORKGROUPS, "NumWorkgroups"),
            (BUILTIN_WORKGROUP_ID, "WorkgroupId"),
            (BUILTIN_LOCAL_INVOCATION_ID, "LocalInvocationId"),
            (BUILTIN_GLOBAL_INVOCATION_ID, "GlobalInvocationId"),
            (BUILTIN_LOCAL_INVOCATION_INDEX, "LocalInvocationIndex"),
            (BUILTIN_VERTEX_INDEX, "VertexIndex"),
            (BUILTIN_INSTANCE_INDEX, "InstanceIndex"),
        ],
    )
}

fn glsl_inst(v: u32) -> String {
    table(
        v,
        &[
            (GL_F_ABS, "FAbs"),
            (GL_S_ABS, "SAbs"),
            (GL_FLOOR, "Floor"),
            (GL_SQRT, "Sqrt"),
            (GL_F_MIN, "FMin"),
            (GL_U_MIN, "UMin"),
            (GL_S_MIN, "SMin"),
            (GL_F_MAX, "FMax"),
            (GL_U_MAX, "UMax"),
            (GL_S_MAX, "SMax"),
            (GL_F_CLAMP, "FClamp"),
            (GL_U_CLAMP, "UClamp"),
            (GL_S_CLAMP, "SClamp"),
        ],
    )
}

fn ids(words: &[u32]) -> Vec<String> {
    words.iter().map(|w| format!("%{w}")).collect()
}

fn lits(words: &[u32]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// A quoted string operand at the start of `words`, and the words after it.
fn quoted(words: &[u32]) -> (String, &[u32]) {
    match read_string(words) {
        Some((text, used)) => (format!("{text:?}"), &words[used.min(words.len())..]),
        None => ("\"?\"".to_string(), &[]),
    }
}

/// One instruction as text. `operands` are the words after the opcode
/// word.
pub fn format_inst(op: u32, operands: &[u32]) -> String {
    let name = match opcode_name(op) {
        Some(n) => format!("Op{n}"),
        None => format!("Op#{op}"),
    };
    let (has_type, has_result) = result_shape(op);
    let mut rest = operands;
    let mut prefix = String::new();
    let mut parts: Vec<String> = Vec::new();
    if has_type && has_result && rest.len() >= 2 {
        prefix = format!("%{} = ", rest[1]);
        parts.push(format!("%{}", rest[0]));
        rest = &rest[2..];
    } else if has_result && !rest.is_empty() {
        prefix = format!("%{} = ", rest[0]);
        rest = &rest[1..];
    }
    let first = |r: &[u32]| r.first().copied().unwrap_or(0);
    match op {
        OP_CAPABILITY => parts.extend(rest.iter().map(|w| capability(*w))),
        OP_EXTENSION | OP_EXT_INST_IMPORT | OP_STRING => parts.push(quoted(rest).0),
        OP_MEMORY_MODEL => {
            parts.push(table(first(rest), &[(ADDRESSING_LOGICAL, "Logical")]));
            let model = rest.get(1).copied().unwrap_or(0);
            parts.push(table(
                model,
                &[
                    (0, "Simple"),
                    (MEMORY_MODEL_GLSL450, "GLSL450"),
                    (3, "Vulkan"),
                ],
            ));
        }
        OP_ENTRY_POINT if rest.len() >= 2 => {
            parts.push(table(
                rest[0],
                &[
                    (EXEC_MODEL_VERTEX, "Vertex"),
                    (EXEC_MODEL_FRAGMENT, "Fragment"),
                    (EXEC_MODEL_GL_COMPUTE, "GLCompute"),
                ],
            ));
            parts.push(format!("%{}", rest[1]));
            let (text, tail) = quoted(&rest[2..]);
            parts.push(text);
            parts.extend(ids(tail));
        }
        OP_EXECUTION_MODE if rest.len() >= 2 => {
            parts.push(format!("%{}", rest[0]));
            parts.push(table(
                rest[1],
                &[
                    (EXEC_MODE_ORIGIN_UPPER_LEFT, "OriginUpperLeft"),
                    (EXEC_MODE_LOCAL_SIZE, "LocalSize"),
                ],
            ));
            parts.extend(lits(&rest[2..]));
        }
        OP_NAME if !rest.is_empty() => {
            parts.push(format!("%{}", rest[0]));
            parts.push(quoted(&rest[1..]).0);
        }
        OP_MEMBER_NAME if rest.len() >= 2 => {
            parts.push(format!("%{}", rest[0]));
            parts.push(rest[1].to_string());
            parts.push(quoted(&rest[2..]).0);
        }
        OP_DECORATE | OP_MEMBER_DECORATE => {
            let skip = if op == OP_DECORATE { 1 } else { 2 };
            if rest.len() > skip {
                parts.push(format!("%{}", rest[0]));
                parts.extend(lits(&rest[1..skip]));
                let deco = rest[skip];
                parts.push(decoration(deco));
                let args = &rest[skip + 1..];
                if deco == DECO_BUILT_IN {
                    parts.extend(args.iter().map(|w| builtin(*w)));
                } else {
                    parts.extend(lits(args));
                }
            }
        }
        OP_TYPE_INT | OP_TYPE_FLOAT | OP_CONSTANT => parts.extend(lits(rest)),
        OP_COMPOSITE_EXTRACT if !rest.is_empty() => {
            parts.push(format!("%{}", rest[0]));
            parts.extend(lits(&rest[1..]));
        }
        OP_TYPE_VECTOR | OP_TYPE_MATRIX | OP_TYPE_IMAGE if !rest.is_empty() => {
            parts.push(format!("%{}", rest[0]));
            parts.extend(lits(&rest[1..]));
        }
        OP_TYPE_POINTER | OP_VARIABLE if !rest.is_empty() => {
            parts.push(storage_class(rest[0]));
            parts.extend(ids(&rest[1..]));
        }
        OP_FUNCTION if rest.len() >= 2 => {
            parts.push(if rest[0] == 0 {
                "None".to_string()
            } else {
                rest[0].to_string()
            });
            parts.push(format!("%{}", rest[1]));
        }
        OP_EXT_INST if rest.len() >= 2 => {
            parts.push(format!("%{}", rest[0]));
            parts.push(glsl_inst(rest[1]));
            parts.extend(ids(&rest[2..]));
        }
        OP_IMAGE_FETCH if rest.len() >= 3 => {
            parts.extend(ids(&rest[..2]));
            parts.push(if rest[2] == IMAGE_OPERAND_LOD {
                "Lod".to_string()
            } else {
                rest[2].to_string()
            });
            parts.extend(ids(&rest[3..]));
        }
        OP_SELECTION_MERGE | OP_LOOP_MERGE => {
            let n = if op == OP_SELECTION_MERGE { 1 } else { 2 };
            let n = n.min(rest.len());
            parts.extend(ids(&rest[..n]));
            for w in &rest[n..] {
                parts.push(if *w == 0 {
                    "None".to_string()
                } else {
                    w.to_string()
                });
            }
        }
        _ => parts.extend(ids(rest)),
    }
    if parts.is_empty() {
        format!("{prefix}{name}")
    } else {
        format!("{prefix}{name} {}", parts.join(" "))
    }
}

// r[impl shokado.spirv.disasm]
/// The listing of a module: four header comment lines, then one line per
/// instruction.
pub fn disassemble(words: &[u32]) -> Result<String, String> {
    if words.len() < 5 || words[0] != MAGIC {
        return Err("not a SPIR-V module".into());
    }
    let mut lines = vec![
        format!("; SPIR-V {}.{}", words[1] >> 16, (words[1] >> 8) & 0xff),
        format!("; Generator: {}", words[2]),
        format!("; Bound: {}", words[3]),
        format!("; Schema: {}", words[4]),
    ];
    let mut pos = 5;
    while pos < words.len() {
        let wc = (words[pos] >> 16) as usize;
        let op = words[pos] & 0xffff;
        if wc == 0 || pos + wc > words.len() {
            return Err(format!("bad word count at word {pos}"));
        }
        lines.push(format_inst(op, &words[pos + 1..pos + wc]));
        pos += wc;
    }
    Ok(lines.join("\n"))
}

/// The count of instructions with opcode `op` in a module.
pub fn count_op(words: &[u32], op: u32) -> usize {
    let mut n = 0;
    let mut pos = 5;
    while pos < words.len() {
        let wc = (words[pos] >> 16) as usize;
        if wc == 0 {
            break;
        }
        if words[pos] & 0xffff == op {
            n += 1;
        }
        pos += wc;
    }
    n
}
