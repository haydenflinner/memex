#ifndef SHOKADO_SHIM_H
#define SHOKADO_SHIM_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef void (*SkdDiagCb)(
    void* udata,
    const char* severity,
    uint32_t line,
    uint32_t col,
    const char* msg,
    size_t msg_len
);

typedef void (*SkdSpvCb)(
    void* udata,
    const char* entry_name,
    size_t entry_name_len,
    const char* stage,
    uint32_t wg_x,
    uint32_t wg_y,
    uint32_t wg_z,
    const char* meta_json,
    size_t meta_json_len,
    const uint8_t* spv_bytes,
    size_t spv_len
);

typedef void (*SkdFnCb)(
    void* udata,
    const char* meta_json,
    size_t meta_json_len
);

typedef void (*SkdEvalCb)(
    void* udata,
    int ok,
    const char* value_json,
    size_t value_json_len,
    const char* type_str,
    size_t type_str_len,
    uint64_t steps_used
);

// Compile Bento source -> SPIR-V for every stage entry point + reflection metadata for all entry points and pure functions.
// Returns 0 on success, non-zero on error (diagnostics delivered via diag_cb).
int skd_shim_compile(
    const char* src, size_t src_len,
    const char* name, size_t name_len,
    const char* std_src, size_t std_src_len,
    int optimize,
    SkdDiagCb diag_cb,
    SkdSpvCb spv_cb,
    SkdFnCb fn_cb,
    void* udata
);

// Evaluate a Bento function on Shokado's checked CPU VM.
// args_lanes: flattened f64/i64/u64 lane array and per-lane kind tags:
//   kind 0 = float (bits of f32 stored in low 32 bits of lane),
//   kind 1 = sint (i64),
//   kind 2 = uint/bool (u64).
// Returns 0 on success, non-zero on error/VM fault (details via diag_cb).
int skd_shim_eval_vm(
    const char* src, size_t src_len,
    const char* name, size_t name_len,
    const char* std_src, size_t std_src_len,
    const char* fn_name, size_t fn_name_len,
    const uint64_t* arg_lanes,
    const uint8_t* arg_kinds,
    size_t n_arg_lanes,
    uint64_t step_limit,
    SkdDiagCb diag_cb,
    SkdEvalCb eval_cb,
    void* udata
);

typedef void (*SkdPreflightCb)(
    void* udata,
    int ok,
    uint64_t steps_used,
    uint32_t threads_tested
);

// Preflight dry-run of a Bento [[stage(.Compute)]] entry point on Shokado's checked CPU VM
// using the ACTUAL Std140 uniform bytes being uploaded and bounded storage buffer lengths.
// Aborts on fuel/step exhaustion, endless loop detection, OOB array index, div-by-zero, or
// uninitialized memory read. Returns 0 on pass, non-zero on fault/error (details via diag_cb).
int skd_shim_preflight_compute_vm(
    const char* src, size_t src_len,
    const char* name, size_t name_len,
    const char* std_src, size_t std_src_len,
    const char* entry_name, size_t entry_name_len,
    const uint32_t* uniform_bindings,
    const uint8_t* const* uniform_ptrs,
    const size_t* uniform_lens,
    size_t n_uniforms,
    const uint32_t* storage_bindings,
    const uint64_t* storage_elem_counts,
    size_t n_storages,
    uint32_t wg_count_x,
    uint32_t wg_count_y,
    uint32_t wg_count_z,
    uint64_t step_limit,
    SkdDiagCb diag_cb,
    SkdPreflightCb preflight_cb,
    void* udata
);

// Returns Shokado version string (e.g. "0.1.1-alpha").
const char* skd_shim_version(void);

// ---------------------------------------------------------------------------
// Direct Shokado IR Builder FFI (for Mimas AST -> Shokado IR lowering)
// ---------------------------------------------------------------------------
typedef struct SkdIrb SkdIrb;

// Scalar type tags for the IR builder
#define SKD_IRB_VOID 0
#define SKD_IRB_U32  1
#define SKD_IRB_I32  2
#define SKD_IRB_F32  3
#define SKD_IRB_B32  4

// Binary/unary operator tags (mapped via skd_ir_pick)
#define SKD_IRB_OP_ADD  1
#define SKD_IRB_OP_SUB  2
#define SKD_IRB_OP_MUL  3
#define SKD_IRB_OP_DIV  4
#define SKD_IRB_OP_REM  5
#define SKD_IRB_OP_BAND 6
#define SKD_IRB_OP_BOR  7
#define SKD_IRB_OP_BXOR 8
#define SKD_IRB_OP_SHL  9
#define SKD_IRB_OP_SHR  10
#define SKD_IRB_OP_EQ   11
#define SKD_IRB_OP_NEQ  12
#define SKD_IRB_OP_LT   13
#define SKD_IRB_OP_LEQ  14
#define SKD_IRB_OP_GT   15
#define SKD_IRB_OP_GEQ  16
#define SKD_IRB_OP_LAND 17
#define SKD_IRB_OP_LOR  18
#define SKD_IRB_OP_NEG  19
#define SKD_IRB_OP_NOT  20
#define SKD_IRB_OP_BNOT 21

// Opaque encoded SKDIROperand (bits 0..31 = word, bit 32 = literal flag)
typedef uint64_t SkdIrbVal;

typedef void (*SkdBlobCb)(
    void* udata,
    const char* entry_name,
    size_t entry_name_len,
    const char* target,
    const uint8_t* bytes,
    size_t len
);

typedef void (*SkdTextCb)(
    void* udata,
    const char* text,
    size_t len
);

SkdIrb* skd_irb_new(SkdDiagCb diag_cb, void* udata);
void    skd_irb_free(SkdIrb* irb);

// Bind a runtime-sized storage array: [[storage(binding)]] name: [array; _]elem_ty
// Returns global id (>= 0) or -1 on error.
int32_t skd_irb_bind_storage(SkdIrb* irb, const char* name, size_t name_len,
                             uint32_t binding, uint32_t elem_ty);

// Bind a Std140 uniform struct: [[constant(binding)]] name: struct { field0, ... }
// Returns global id (>= 0) or -1 on error.
int32_t skd_irb_bind_uniform_struct(SkdIrb* irb, const char* name, size_t name_len,
                                    uint32_t binding,
                                    const char* const* field_names,
                                    const size_t* field_name_lens,
                                    const uint32_t* field_tys,
                                    size_t n_fields);

// Begin building a function (pure helper when is_compute == 0, compute entry point when 1).
// Returns function id (>= 0) or -1 on error.
int32_t skd_irb_fn_begin(SkdIrb* irb, const char* name, size_t name_len,
                         const uint32_t* param_tys, size_t n_params,
                         uint32_t ret_ty,
                         int is_compute, uint32_t wg_x, uint32_t wg_y, uint32_t wg_z);
void    skd_irb_fn_end(SkdIrb* irb);

// Parameter SSA value (0-indexed regular parameter of current function)
SkdIrbVal skd_irb_param(SkdIrb* irb, uint32_t index);

// Constants
SkdIrbVal skd_irb_const_u32(SkdIrb* irb, uint32_t v);
SkdIrbVal skd_irb_const_i32(SkdIrb* irb, int32_t v);
SkdIrbVal skd_irb_const_f32(SkdIrb* irb, float v);
SkdIrbVal skd_irb_const_bool(SkdIrb* irb, int v);

// Mutable local slots (promoted to pure SSA by skd_opt mem2reg)
SkdIrbVal skd_irb_alloca(SkdIrb* irb, uint32_t ty);
SkdIrbVal skd_irb_load(SkdIrb* irb, SkdIrbVal ptr, uint32_t ty);
void      skd_irb_store(SkdIrb* irb, SkdIrbVal ptr, SkdIrbVal val);

// Bound storage buffer & uniform struct access
SkdIrbVal skd_irb_storage_elem_ptr(SkdIrb* irb, int32_t global_id, SkdIrbVal index_u32, uint32_t elem_ty);
SkdIrbVal skd_irb_uniform_field_load(SkdIrb* irb, int32_t global_id, uint32_t field_idx, uint32_t field_ty);
SkdIrbVal skd_irb_atomic_add_u32(SkdIrb* irb, SkdIrbVal elem_ptr, SkdIrbVal delta_u32);

// Compute builtins
SkdIrbVal skd_irb_dispatch_tid_x(SkdIrb* irb);
SkdIrbVal skd_irb_wg_id_x(SkdIrb* irb);
SkdIrbVal skd_irb_wg_local_idx(SkdIrb* irb);
SkdIrbVal skd_irb_wg_count_x(SkdIrb* irb);

// ALU, casts, calls
SkdIrbVal skd_irb_binary(SkdIrb* irb, uint32_t op, uint32_t operand_ty, uint32_t res_ty,
                         SkdIrbVal a, SkdIrbVal b);
SkdIrbVal skd_irb_unary(SkdIrb* irb, uint32_t op, uint32_t operand_ty, uint32_t res_ty,
                        SkdIrbVal a);
SkdIrbVal skd_irb_convert(SkdIrb* irb, SkdIrbVal val, uint32_t from_ty, uint32_t to_ty);
SkdIrbVal skd_irb_call(SkdIrb* irb, int32_t fn_id, const SkdIrbVal* args, size_t n_args, uint32_t ret_ty);

// Structured control flow
uint32_t  skd_irb_if_begin(SkdIrb* irb, SkdIrbVal cond_b32);
void      skd_irb_if_else(SkdIrb* irb, uint32_t if_base);
void      skd_irb_if_end(SkdIrb* irb);
void      skd_irb_yield(SkdIrb* irb);
uint32_t  skd_irb_loop_begin(SkdIrb* irb);
void      skd_irb_loop_end(SkdIrb* irb);
void      skd_irb_break(SkdIrb* irb, uint32_t edge);
void      skd_irb_continue(SkdIrb* irb, uint32_t edge);
void      skd_irb_return(SkdIrb* irb, int has_val, SkdIrbVal val);

// Finalize, run skd_ir_verify, print IR text, optimize via skd_opt, and emit SPIR-V (+ AIR & DXIL natively).
int skd_irb_finish_and_compile(
    SkdIrb* irb,
    int optimize,
    int emit_native_backends,
    SkdTextCb ir_cb,
    SkdSpvCb spv_cb,
    SkdBlobCb native_cb,
    SkdFnCb fn_cb,
    void* udata
);

// Finalize, verify, and execute a pure function on Shokado's checked CPU VM!
int skd_irb_finish_and_eval_vm(
    SkdIrb* irb,
    const char* fn_name, size_t fn_name_len,
    const uint64_t* arg_lanes,
    const uint8_t* arg_kinds,
    size_t n_arg_lanes,
    uint64_t step_limit,
    SkdEvalCb eval_cb,
    void* udata
);

#ifdef __cplusplus
}
#endif

#endif
