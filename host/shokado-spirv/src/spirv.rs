//! A SPIR-V 1.3 binary module builder and a word-stream checker.
//!
//! The builder keeps each logical section of a module in its own list.
//! A caller can fill them in any order. [`Builder::finish`] writes them in
//! the order that the specification requires. Types, constants, extension
//! imports and debug strings are interned, so one instruction defines
//! each of them once.
//!
//! The opcode and enumerant numbers are those of the SPIR-V 1.3 unified
//! specification. The design follows `platform/shader/src/spirv.rs` of
//! Makepad (MIT License, Copyright (c) 2023 Makepad B.V.).

use std::collections::HashMap;

/// The first word of every module.
pub const MAGIC: u32 = 0x0723_0203;
/// SPIR-V 1.3 (Vulkan 1.1): the `StorageBuffer` storage class is core.
pub const VERSION_1_3: u32 = 0x0001_0300;
/// Generator 0: a tool that has no registered number.
pub const GENERATOR: u32 = 0;

pub const OP_NOP: u32 = 0;
pub const OP_UNDEF: u32 = 1;
pub const OP_SOURCE: u32 = 3;
pub const OP_NAME: u32 = 5;
pub const OP_MEMBER_NAME: u32 = 6;
pub const OP_STRING: u32 = 7;
pub const OP_LINE: u32 = 8;
pub const OP_EXTENSION: u32 = 10;
pub const OP_EXT_INST_IMPORT: u32 = 11;
pub const OP_EXT_INST: u32 = 12;
pub const OP_MEMORY_MODEL: u32 = 14;
pub const OP_ENTRY_POINT: u32 = 15;
pub const OP_EXECUTION_MODE: u32 = 16;
pub const OP_CAPABILITY: u32 = 17;
pub const OP_TYPE_VOID: u32 = 19;
pub const OP_TYPE_BOOL: u32 = 20;
pub const OP_TYPE_INT: u32 = 21;
pub const OP_TYPE_FLOAT: u32 = 22;
pub const OP_TYPE_VECTOR: u32 = 23;
pub const OP_TYPE_MATRIX: u32 = 24;
pub const OP_TYPE_IMAGE: u32 = 25;
pub const OP_TYPE_SAMPLER: u32 = 26;
pub const OP_TYPE_SAMPLED_IMAGE: u32 = 27;
pub const OP_TYPE_ARRAY: u32 = 28;
pub const OP_TYPE_RUNTIME_ARRAY: u32 = 29;
pub const OP_TYPE_STRUCT: u32 = 30;
pub const OP_TYPE_POINTER: u32 = 32;
pub const OP_TYPE_FUNCTION: u32 = 33;
pub const OP_CONSTANT_TRUE: u32 = 41;
pub const OP_CONSTANT_FALSE: u32 = 42;
pub const OP_CONSTANT: u32 = 43;
pub const OP_CONSTANT_COMPOSITE: u32 = 44;
pub const OP_CONSTANT_NULL: u32 = 46;
pub const OP_FUNCTION: u32 = 54;
pub const OP_FUNCTION_PARAMETER: u32 = 55;
pub const OP_FUNCTION_END: u32 = 56;
pub const OP_FUNCTION_CALL: u32 = 57;
pub const OP_VARIABLE: u32 = 59;
pub const OP_LOAD: u32 = 61;
pub const OP_STORE: u32 = 62;
pub const OP_ACCESS_CHAIN: u32 = 65;
pub const OP_DECORATE: u32 = 71;
pub const OP_MEMBER_DECORATE: u32 = 72;
pub const OP_COMPOSITE_CONSTRUCT: u32 = 80;
pub const OP_COMPOSITE_EXTRACT: u32 = 81;
pub const OP_IMAGE_FETCH: u32 = 95;
pub const OP_CONVERT_F_TO_U: u32 = 109;
pub const OP_CONVERT_F_TO_S: u32 = 110;
pub const OP_CONVERT_S_TO_F: u32 = 111;
pub const OP_CONVERT_U_TO_F: u32 = 112;
pub const OP_BITCAST: u32 = 124;
pub const OP_S_NEGATE: u32 = 126;
pub const OP_F_NEGATE: u32 = 127;
pub const OP_I_ADD: u32 = 128;
pub const OP_F_ADD: u32 = 129;
pub const OP_I_SUB: u32 = 130;
pub const OP_F_SUB: u32 = 131;
pub const OP_I_MUL: u32 = 132;
pub const OP_F_MUL: u32 = 133;
pub const OP_U_DIV: u32 = 134;
pub const OP_S_DIV: u32 = 135;
pub const OP_F_DIV: u32 = 136;
pub const OP_U_MOD: u32 = 137;
pub const OP_S_REM: u32 = 138;
pub const OP_S_MOD: u32 = 139;
pub const OP_F_REM: u32 = 140;
pub const OP_LOGICAL_EQUAL: u32 = 164;
pub const OP_LOGICAL_NOT_EQUAL: u32 = 165;
pub const OP_LOGICAL_OR: u32 = 166;
pub const OP_LOGICAL_AND: u32 = 167;
pub const OP_LOGICAL_NOT: u32 = 168;
pub const OP_SELECT: u32 = 169;
pub const OP_I_EQUAL: u32 = 170;
pub const OP_I_NOT_EQUAL: u32 = 171;
pub const OP_U_GREATER_THAN: u32 = 172;
pub const OP_S_GREATER_THAN: u32 = 173;
pub const OP_U_GREATER_THAN_EQUAL: u32 = 174;
pub const OP_S_GREATER_THAN_EQUAL: u32 = 175;
pub const OP_U_LESS_THAN: u32 = 176;
pub const OP_S_LESS_THAN: u32 = 177;
pub const OP_U_LESS_THAN_EQUAL: u32 = 178;
pub const OP_S_LESS_THAN_EQUAL: u32 = 179;
pub const OP_F_ORD_EQUAL: u32 = 180;
pub const OP_F_UNORD_NOT_EQUAL: u32 = 183;
pub const OP_F_ORD_LESS_THAN: u32 = 184;
pub const OP_F_ORD_GREATER_THAN: u32 = 186;
pub const OP_F_ORD_LESS_THAN_EQUAL: u32 = 188;
pub const OP_F_ORD_GREATER_THAN_EQUAL: u32 = 190;
pub const OP_SHIFT_RIGHT_LOGICAL: u32 = 194;
pub const OP_SHIFT_RIGHT_ARITHMETIC: u32 = 195;
pub const OP_SHIFT_LEFT_LOGICAL: u32 = 196;
pub const OP_BITWISE_OR: u32 = 197;
pub const OP_BITWISE_XOR: u32 = 198;
pub const OP_BITWISE_AND: u32 = 199;
pub const OP_NOT: u32 = 200;
pub const OP_ATOMIC_I_ADD: u32 = 234;
pub const OP_LOOP_MERGE: u32 = 246;
pub const OP_SELECTION_MERGE: u32 = 247;
pub const OP_LABEL: u32 = 248;
pub const OP_BRANCH: u32 = 249;
pub const OP_BRANCH_CONDITIONAL: u32 = 250;
pub const OP_SWITCH: u32 = 251;
pub const OP_KILL: u32 = 252;
pub const OP_RETURN: u32 = 253;
pub const OP_RETURN_VALUE: u32 = 254;
pub const OP_UNREACHABLE: u32 = 255;
pub const OP_NO_LINE: u32 = 317;

// GLSL.std.450 extended instructions.
pub const GLSL_STD_450: &str = "GLSL.std.450";
pub const GL_F_ABS: u32 = 4;
pub const GL_S_ABS: u32 = 5;
pub const GL_FLOOR: u32 = 8;
pub const GL_SQRT: u32 = 31;
pub const GL_F_MIN: u32 = 37;
pub const GL_U_MIN: u32 = 38;
pub const GL_S_MIN: u32 = 39;
pub const GL_F_MAX: u32 = 40;
pub const GL_U_MAX: u32 = 41;
pub const GL_S_MAX: u32 = 42;
pub const GL_F_CLAMP: u32 = 43;
pub const GL_U_CLAMP: u32 = 44;
pub const GL_S_CLAMP: u32 = 45;

// Capabilities.
pub const CAP_MATRIX: u32 = 0;
pub const CAP_SHADER: u32 = 1;
pub const CAP_INT64: u32 = 11;
pub const CAP_IMAGE_QUERY: u32 = 50;

// Addressing and memory models.
pub const ADDRESSING_LOGICAL: u32 = 0;
pub const MEMORY_MODEL_GLSL450: u32 = 1;

// Execution models and modes.
pub const EXEC_MODEL_VERTEX: u32 = 0;
pub const EXEC_MODEL_FRAGMENT: u32 = 4;
pub const EXEC_MODEL_GL_COMPUTE: u32 = 5;
pub const EXEC_MODE_ORIGIN_UPPER_LEFT: u32 = 7;
pub const EXEC_MODE_LOCAL_SIZE: u32 = 17;

// Storage classes.
pub const SC_UNIFORM_CONSTANT: u32 = 0;
pub const SC_INPUT: u32 = 1;
pub const SC_UNIFORM: u32 = 2;
pub const SC_OUTPUT: u32 = 3;
pub const SC_WORKGROUP: u32 = 4;
pub const SC_PRIVATE: u32 = 6;
pub const SC_FUNCTION: u32 = 7;
pub const SC_PUSH_CONSTANT: u32 = 9;
pub const SC_STORAGE_BUFFER: u32 = 12;

// Decorations.
pub const DECO_BLOCK: u32 = 2;
pub const DECO_COL_MAJOR: u32 = 5;
pub const DECO_ARRAY_STRIDE: u32 = 6;
pub const DECO_MATRIX_STRIDE: u32 = 7;
pub const DECO_BUILT_IN: u32 = 11;
pub const DECO_FLAT: u32 = 14;
pub const DECO_NON_WRITABLE: u32 = 24;
pub const DECO_LOCATION: u32 = 30;
pub const DECO_BINDING: u32 = 33;
pub const DECO_DESCRIPTOR_SET: u32 = 34;
pub const DECO_OFFSET: u32 = 35;

// Built-ins.
pub const BUILTIN_POSITION: u32 = 0;
pub const BUILTIN_FRAG_COORD: u32 = 15;
pub const BUILTIN_FRAG_DEPTH: u32 = 22;
pub const BUILTIN_NUM_WORKGROUPS: u32 = 24;
pub const BUILTIN_WORKGROUP_ID: u32 = 26;
pub const BUILTIN_LOCAL_INVOCATION_ID: u32 = 27;
pub const BUILTIN_GLOBAL_INVOCATION_ID: u32 = 28;
pub const BUILTIN_LOCAL_INVOCATION_INDEX: u32 = 29;
pub const BUILTIN_VERTEX_INDEX: u32 = 42;
pub const BUILTIN_INSTANCE_INDEX: u32 = 43;

// Scopes, memory semantics and image operands.
pub const SCOPE_DEVICE: u32 = 1;
pub const SEMANTICS_RELAXED: u32 = 0;
pub const DIM_2D: u32 = 1;
pub const IMAGE_FORMAT_UNKNOWN: u32 = 0;
pub const IMAGE_OPERAND_LOD: u32 = 0x2;

/// Appends one instruction: the word count and opcode, then the operands.
pub fn spv_inst(out: &mut Vec<u32>, op: u32, operands: &[u32]) {
    out.push(((operands.len() as u32 + 1) << 16) | op);
    out.extend_from_slice(operands);
}

/// Appends a literal string operand: UTF-8 bytes, little-endian in each
/// word, with a nul and zero padding to the end of a word. A string whose
/// length is a multiple of four gets a whole zero word.
pub fn spv_string(out: &mut Vec<u32>, text: &str) {
    let mut word = 0u32;
    let mut shift = 0;
    for b in text.as_bytes() {
        word |= (*b as u32) << shift;
        shift += 8;
        if shift == 32 {
            out.push(word);
            word = 0;
            shift = 0;
        }
    }
    out.push(word);
}

/// Reads a literal string operand that starts at `words[0]`. Returns the
/// text and the count of words that it uses.
pub fn read_string(words: &[u32]) -> Option<(String, usize)> {
    let mut bytes = Vec::new();
    for (i, w) in words.iter().enumerate() {
        for k in 0..4u32 {
            let b = ((*w >> (8 * k)) & 0xff) as u8;
            if b == 0 {
                return String::from_utf8(bytes).ok().map(|s| (s, i + 1));
            }
            bytes.push(b);
        }
    }
    None
}

/// The logical sections of a module, in the order of the specification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Capability,
    Extension,
    ExtInstImport,
    MemoryModel,
    EntryPoint,
    ExecutionMode,
    DebugString,
    DebugName,
    Annotation,
    Global,
    Function,
}

impl Section {
    /// The short name that the disassembler and the workbench show.
    pub fn name(self) -> &'static str {
        match self {
            Section::Capability => "capabilities",
            Section::Extension => "extensions",
            Section::ExtInstImport => "ext-inst-imports",
            Section::MemoryModel => "memory-model",
            Section::EntryPoint => "entry-points",
            Section::ExecutionMode => "execution-modes",
            Section::DebugString => "debug-strings",
            Section::DebugName => "debug-names",
            Section::Annotation => "annotations",
            Section::Global => "types-constants-globals",
            Section::Function => "functions",
        }
    }
}

/// The section that an opcode belongs to, before the first function.
/// `None` for an opcode that can appear anywhere (`OpLine`, `OpNoLine`,
/// `OpNop`).
pub fn section_of(op: u32) -> Option<Section> {
    Some(match op {
        OP_NOP | OP_LINE | OP_NO_LINE => return None,
        OP_CAPABILITY => Section::Capability,
        OP_EXTENSION => Section::Extension,
        OP_EXT_INST_IMPORT => Section::ExtInstImport,
        OP_MEMORY_MODEL => Section::MemoryModel,
        OP_ENTRY_POINT => Section::EntryPoint,
        OP_EXECUTION_MODE => Section::ExecutionMode,
        OP_STRING | OP_SOURCE | 2 | 4 => Section::DebugString,
        OP_NAME | OP_MEMBER_NAME => Section::DebugName,
        OP_DECORATE | OP_MEMBER_DECORATE | 73 | 74 | 75 => Section::Annotation,
        OP_UNDEF | 19..=39 | 41..=52 | OP_VARIABLE => Section::Global,
        _ => Section::Function,
    })
}

/// Whether an instruction has a result type word and a result id word.
/// The two words, when present, come first: type, then id. An opcode that
/// this table does not know reports neither.
pub fn result_shape(op: u32) -> (bool, bool) {
    match op {
        OP_STRING | OP_EXT_INST_IMPORT | OP_LABEL => (false, true),
        19..=39 => (false, true),
        OP_UNDEF | 41..=52 | OP_EXT_INST => (true, true),
        OP_FUNCTION | OP_FUNCTION_PARAMETER | OP_FUNCTION_CALL | OP_VARIABLE => (true, true),
        OP_LOAD | OP_ACCESS_CHAIN | OP_COMPOSITE_CONSTRUCT | OP_COMPOSITE_EXTRACT => (true, true),
        OP_IMAGE_FETCH | 109..=124 | 126..=140 | 164..=200 | OP_ATOMIC_I_ADD => (true, true),
        _ => (false, false),
    }
}

/// What [`validate`] learned about a well-formed module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub version: u32,
    pub bound: u32,
    pub instructions: usize,
    /// The highest result id that the module defines.
    pub max_id: u32,
    /// Each section that holds at least one instruction, with its count,
    /// in the order they appear.
    pub sections: Vec<(Section, usize)>,
    pub capabilities: Vec<u32>,
    /// The name of each `OpEntryPoint`.
    pub entry_points: Vec<String>,
    pub functions: usize,
}

// r[impl shokado.spirv.validate]
/// Checks a word stream: the header, word counts, the order of the
/// logical sections, result ids below the bound and defined once, one
/// memory model, entry points that name a function, and a terminator at
/// the end of each block.
pub fn validate(words: &[u32]) -> Result<Summary, String> {
    if words.len() < 5 {
        return Err(format!(
            "module has {} words, less than a header",
            words.len()
        ));
    }
    if words[0] != MAGIC {
        return Err(format!("bad magic {:#010x}", words[0]));
    }
    let version = words[1];
    if version & 0xff00_00ff != 0 || (version >> 16) != 1 || ((version >> 8) & 0xff) > 3 {
        return Err(format!("version {version:#010x} is not SPIR-V 1.0 to 1.3"));
    }
    let bound = words[3];
    if bound == 0 {
        return Err("id bound is 0".into());
    }
    if words[4] != 0 {
        return Err("schema word is not 0".into());
    }
    let mut s = Summary {
        version,
        bound,
        ..Summary::default()
    };
    let mut defined = vec![false; bound as usize];
    let mut entry_fns = Vec::new();
    let mut fn_ids = Vec::new();
    let mut current = Section::Capability;
    let mut memory_models = 0;
    let mut in_function = false;
    let mut in_block = false;
    let mut pos = 5;
    while pos < words.len() {
        let wc = (words[pos] >> 16) as usize;
        let op = words[pos] & 0xffff;
        if wc == 0 {
            return Err(format!("word {pos}: zero word count"));
        }
        if pos + wc > words.len() {
            return Err(format!("word {pos}: instruction runs past the end"));
        }
        let inst = &words[pos..pos + wc];
        let section = if current == Section::Function {
            Some(Section::Function)
        } else {
            section_of(op)
        };
        if let Some(sec) = section {
            if sec < current {
                return Err(format!(
                    "word {pos}: opcode {op} of section {} after section {}",
                    sec.name(),
                    current.name()
                ));
            }
            if s.sections.last().map(|l| l.0) != Some(sec) {
                s.sections.push((sec, 0));
            }
            if let Some(last) = s.sections.last_mut() {
                last.1 += 1;
            }
            current = sec;
        }
        let (has_type, has_result) = result_shape(op);
        if has_result {
            let at = if has_type { 2 } else { 1 };
            let id = *inst
                .get(at)
                .ok_or_else(|| format!("word {pos}: opcode {op} has no result id"))?;
            if id == 0 || id >= bound {
                return Err(format!(
                    "word {pos}: result id {id} is not below the bound {bound}"
                ));
            }
            if defined[id as usize] {
                return Err(format!("word {pos}: result id {id} is defined twice"));
            }
            defined[id as usize] = true;
            s.max_id = s.max_id.max(id);
        }
        match op {
            OP_CAPABILITY if wc == 2 => s.capabilities.push(inst[1]),
            OP_MEMORY_MODEL => memory_models += 1,
            OP_ENTRY_POINT => {
                let fid = *inst.get(2).ok_or("entry point without a function")?;
                let (name, _) =
                    read_string(&inst[3..]).ok_or("entry point without a nul-ended name")?;
                entry_fns.push(fid);
                s.entry_points.push(name);
            }
            OP_NAME | OP_DECORATE | OP_MEMBER_DECORATE | OP_MEMBER_NAME => {
                let target = *inst.get(1).ok_or("name or decoration without a target")?;
                if target == 0 || target >= bound {
                    return Err(format!(
                        "word {pos}: target id {target} is not below the bound"
                    ));
                }
            }
            OP_FUNCTION => {
                if in_function {
                    return Err(format!("word {pos}: OpFunction inside a function"));
                }
                in_function = true;
                s.functions += 1;
                fn_ids.push(inst[2]);
            }
            OP_FUNCTION_END => {
                if !in_function || in_block {
                    return Err(format!("word {pos}: OpFunctionEnd without an ended block"));
                }
                in_function = false;
            }
            OP_LABEL => {
                if !in_function || in_block {
                    return Err(format!("word {pos}: OpLabel before the last block ended"));
                }
                in_block = true;
            }
            OP_BRANCH
            | OP_BRANCH_CONDITIONAL
            | OP_SWITCH
            | OP_KILL
            | OP_RETURN
            | OP_RETURN_VALUE
            | OP_UNREACHABLE => {
                if !in_block {
                    return Err(format!("word {pos}: terminator outside a block"));
                }
                in_block = false;
            }
            _ => {
                if current == Section::Function
                    && in_function
                    && !in_block
                    && op != OP_FUNCTION_PARAMETER
                    && section_of(op).is_some()
                {
                    return Err(format!("word {pos}: opcode {op} outside a block"));
                }
            }
        }
        s.instructions += 1;
        pos += wc;
    }
    if in_function {
        return Err("last function has no OpFunctionEnd".into());
    }
    if memory_models != 1 {
        return Err(format!("{memory_models} OpMemoryModel instructions, not 1"));
    }
    for f in entry_fns {
        if !fn_ids.contains(&f) {
            return Err(format!("entry point names %{f}, which is not a function"));
        }
    }
    Ok(s)
}

/// The sections of a module under construction. Fill them in any order;
/// [`Builder::finish`] writes them in the order of the specification.
#[derive(Debug)]
pub struct Builder {
    bound: u32,
    capabilities: Vec<u32>,
    extensions: Vec<String>,
    ext_imports: Vec<(u32, String)>,
    pub addressing: u32,
    pub memory_model: u32,
    entry_points: Vec<u32>,
    execution_modes: Vec<u32>,
    debug_strings: Vec<u32>,
    debug_names: Vec<u32>,
    annotations: Vec<u32>,
    globals: Vec<u32>,
    functions: Vec<u32>,
    interned: HashMap<Vec<u32>, u32>,
    strings: HashMap<String, u32>,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    /// A builder with the `Shader` capability and the logical GLSL450
    /// memory model, the base of every Vulkan shader module.
    pub fn new() -> Self {
        let mut b = Builder {
            bound: 1,
            capabilities: Vec::new(),
            extensions: Vec::new(),
            ext_imports: Vec::new(),
            addressing: ADDRESSING_LOGICAL,
            memory_model: MEMORY_MODEL_GLSL450,
            entry_points: Vec::new(),
            execution_modes: Vec::new(),
            debug_strings: Vec::new(),
            debug_names: Vec::new(),
            annotations: Vec::new(),
            globals: Vec::new(),
            functions: Vec::new(),
            interned: HashMap::new(),
            strings: HashMap::new(),
        };
        b.capability(CAP_SHADER);
        b
    }

    /// A fresh result id.
    pub fn id(&mut self) -> u32 {
        let id = self.bound;
        self.bound += 1;
        id
    }

    /// One more than the highest id handed out.
    pub fn bound(&self) -> u32 {
        self.bound
    }

    pub fn capability(&mut self, cap: u32) {
        if !self.capabilities.contains(&cap) {
            self.capabilities.push(cap);
        }
    }

    pub fn extension(&mut self, name: &str) {
        if !self.extensions.iter().any(|e| e == name) {
            self.extensions.push(name.to_string());
        }
    }

    /// The id of an extended instruction set, imported once.
    pub fn ext_inst_import(&mut self, name: &str) -> u32 {
        if let Some((id, _)) = self.ext_imports.iter().find(|(_, n)| n == name) {
            return *id;
        }
        let id = self.id();
        self.ext_imports.push((id, name.to_string()));
        id
    }

    // r[impl shokado.spirv.dedup]
    /// A type instruction (`op result operands...`), one id per distinct
    /// instruction.
    pub fn intern_type(&mut self, op: u32, operands: &[u32]) -> u32 {
        let mut key = Vec::with_capacity(operands.len() + 2);
        key.push(op);
        key.push(0);
        key.extend_from_slice(operands);
        if let Some(id) = self.interned.get(&key) {
            return *id;
        }
        let id = self.id();
        let mut words = Vec::with_capacity(operands.len() + 1);
        words.push(id);
        words.extend_from_slice(operands);
        spv_inst(&mut self.globals, op, &words);
        self.interned.insert(key, id);
        id
    }

    /// A constant instruction (`op type result operands...`), one id per
    /// distinct instruction.
    pub fn intern_const(&mut self, op: u32, ty: u32, operands: &[u32]) -> u32 {
        let mut key = Vec::with_capacity(operands.len() + 2);
        key.push(op);
        key.push(ty);
        key.extend_from_slice(operands);
        if let Some(id) = self.interned.get(&key) {
            return *id;
        }
        let id = self.id();
        let mut words = Vec::with_capacity(operands.len() + 2);
        words.push(ty);
        words.push(id);
        words.extend_from_slice(operands);
        spv_inst(&mut self.globals, op, &words);
        self.interned.insert(key, id);
        id
    }

    pub fn type_void(&mut self) -> u32 {
        self.intern_type(OP_TYPE_VOID, &[])
    }
    pub fn type_bool(&mut self) -> u32 {
        self.intern_type(OP_TYPE_BOOL, &[])
    }
    pub fn type_u32(&mut self) -> u32 {
        self.intern_type(OP_TYPE_INT, &[32, 0])
    }
    pub fn type_i32(&mut self) -> u32 {
        self.intern_type(OP_TYPE_INT, &[32, 1])
    }
    pub fn type_f32(&mut self) -> u32 {
        self.intern_type(OP_TYPE_FLOAT, &[32])
    }
    pub fn type_vector(&mut self, component: u32, count: u32) -> u32 {
        self.intern_type(OP_TYPE_VECTOR, &[component, count])
    }
    pub fn type_pointer(&mut self, storage: u32, base: u32) -> u32 {
        self.intern_type(OP_TYPE_POINTER, &[storage, base])
    }
    pub fn type_function(&mut self, ret: u32, params: &[u32]) -> u32 {
        let mut ops = Vec::with_capacity(params.len() + 1);
        ops.push(ret);
        ops.extend_from_slice(params);
        self.intern_type(OP_TYPE_FUNCTION, &ops)
    }
    /// A 2D float image that a shader reads with `OpImageFetch`.
    pub fn type_image_2d(&mut self) -> u32 {
        let f = self.type_f32();
        self.intern_type(
            OP_TYPE_IMAGE,
            &[f, DIM_2D, 0, 0, 0, 1, IMAGE_FORMAT_UNKNOWN],
        )
    }

    /// A runtime array, decorated with its stride when it is made.
    pub fn type_runtime_array(&mut self, element: u32, stride: u32) -> u32 {
        let key = vec![OP_TYPE_RUNTIME_ARRAY, 1, element, stride];
        if let Some(id) = self.interned.get(&key) {
            return *id;
        }
        let id = self.id();
        spv_inst(&mut self.globals, OP_TYPE_RUNTIME_ARRAY, &[id, element]);
        self.decorate(id, DECO_ARRAY_STRIDE, &[stride]);
        self.interned.insert(key, id);
        id
    }

    /// A `Block` struct with explicit member offsets. Two blocks with the
    /// same members, offsets and write access share one id, and its
    /// decorations are written once.
    pub fn type_block(&mut self, members: &[u32], offsets: &[u32], read_only: bool) -> u32 {
        let mut key = vec![OP_TYPE_STRUCT, 2, read_only as u32, members.len() as u32];
        key.extend_from_slice(members);
        key.extend_from_slice(offsets);
        if let Some(id) = self.interned.get(&key) {
            return *id;
        }
        let id = self.id();
        let mut words = vec![id];
        words.extend_from_slice(members);
        spv_inst(&mut self.globals, OP_TYPE_STRUCT, &words);
        self.decorate(id, DECO_BLOCK, &[]);
        for (i, off) in offsets.iter().enumerate() {
            self.member_decorate(id, i as u32, DECO_OFFSET, &[*off]);
            if read_only {
                self.member_decorate(id, i as u32, DECO_NON_WRITABLE, &[]);
            }
        }
        self.interned.insert(key, id);
        id
    }

    pub fn const_u32(&mut self, v: u32) -> u32 {
        let ty = self.type_u32();
        self.intern_const(OP_CONSTANT, ty, &[v])
    }
    pub fn const_i32(&mut self, v: i32) -> u32 {
        let ty = self.type_i32();
        self.intern_const(OP_CONSTANT, ty, &[v as u32])
    }
    pub fn const_f32(&mut self, v: f32) -> u32 {
        let ty = self.type_f32();
        self.intern_const(OP_CONSTANT, ty, &[v.to_bits()])
    }
    pub fn const_bool(&mut self, v: bool) -> u32 {
        let ty = self.type_bool();
        let op = if v {
            OP_CONSTANT_TRUE
        } else {
            OP_CONSTANT_FALSE
        };
        self.intern_const(op, ty, &[])
    }
    pub fn const_composite(&mut self, ty: u32, parts: &[u32]) -> u32 {
        self.intern_const(OP_CONSTANT_COMPOSITE, ty, parts)
    }

    /// An `OpString`, one id per distinct text.
    pub fn string(&mut self, text: &str) -> u32 {
        if let Some(id) = self.strings.get(text) {
            return *id;
        }
        let id = self.id();
        let mut words = vec![id];
        spv_string(&mut words, text);
        spv_inst(&mut self.debug_strings, OP_STRING, &words);
        self.strings.insert(text.to_string(), id);
        id
    }

    pub fn name(&mut self, id: u32, text: &str) {
        let mut words = vec![id];
        spv_string(&mut words, text);
        spv_inst(&mut self.debug_names, OP_NAME, &words);
    }

    pub fn member_name(&mut self, id: u32, member: u32, text: &str) {
        let mut words = vec![id, member];
        spv_string(&mut words, text);
        spv_inst(&mut self.debug_names, OP_MEMBER_NAME, &words);
    }

    pub fn decorate(&mut self, id: u32, decoration: u32, operands: &[u32]) {
        let mut words = vec![id, decoration];
        words.extend_from_slice(operands);
        spv_inst(&mut self.annotations, OP_DECORATE, &words);
    }

    pub fn member_decorate(&mut self, id: u32, member: u32, decoration: u32, operands: &[u32]) {
        let mut words = vec![id, member, decoration];
        words.extend_from_slice(operands);
        spv_inst(&mut self.annotations, OP_MEMBER_DECORATE, &words);
    }

    /// A global `OpVariable` with no initializer.
    pub fn global_variable(&mut self, ptr_ty: u32, storage: u32) -> u32 {
        let id = self.id();
        spv_inst(&mut self.globals, OP_VARIABLE, &[ptr_ty, id, storage]);
        id
    }

    pub fn entry_point(&mut self, model: u32, function: u32, name: &str, interface: &[u32]) {
        let mut words = vec![model, function];
        spv_string(&mut words, name);
        words.extend_from_slice(interface);
        spv_inst(&mut self.entry_points, OP_ENTRY_POINT, &words);
    }

    pub fn execution_mode(&mut self, function: u32, mode: u32, args: &[u32]) {
        let mut words = vec![function, mode];
        words.extend_from_slice(args);
        spv_inst(&mut self.execution_modes, OP_EXECUTION_MODE, &words);
    }

    /// Appends the words of one whole function, `OpFunction` to
    /// `OpFunctionEnd`.
    pub fn push_function(&mut self, words: &[u32]) {
        self.functions.extend_from_slice(words);
    }

    // r[impl shokado.spirv.header]
    // r[impl shokado.spirv.sections]
    /// The finished module: the header, then each section in order.
    pub fn finish(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(
            64 + self.annotations.len() + self.globals.len() + self.functions.len(),
        );
        out.extend_from_slice(&[MAGIC, VERSION_1_3, GENERATOR, self.bound, 0]);
        for cap in &self.capabilities {
            spv_inst(&mut out, OP_CAPABILITY, &[*cap]);
        }
        for ext in &self.extensions {
            let mut words = Vec::new();
            spv_string(&mut words, ext);
            spv_inst(&mut out, OP_EXTENSION, &words);
        }
        for (id, name) in &self.ext_imports {
            let mut words = vec![*id];
            spv_string(&mut words, name);
            spv_inst(&mut out, OP_EXT_INST_IMPORT, &words);
        }
        spv_inst(
            &mut out,
            OP_MEMORY_MODEL,
            &[self.addressing, self.memory_model],
        );
        out.extend_from_slice(&self.entry_points);
        out.extend_from_slice(&self.execution_modes);
        out.extend_from_slice(&self.debug_strings);
        out.extend_from_slice(&self.debug_names);
        out.extend_from_slice(&self.annotations);
        out.extend_from_slice(&self.globals);
        out.extend_from_slice(&self.functions);
        out
    }
}
