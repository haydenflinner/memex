#define BENTO_IMPLEMENTATION
#include "bento.h"
#include "shokado_shim.h"

// ---------------------------------------------------------------------------
// Host allocator backed by Rust's global allocator (zero libc required!)
// ---------------------------------------------------------------------------
extern void* skd_rust_alloc(size_t size, size_t alignment);
extern void* skd_rust_realloc(void* ptr, size_t old_size, size_t new_size, size_t alignment);
extern void  skd_rust_free(void* ptr, size_t size, size_t alignment);

static void* shim_alloc(void* udata, SKDLength size, SKDLength alignment) {
	(void)udata;
	return skd_rust_alloc((size_t)size, (size_t)alignment);
}

static void* shim_realloc(void* udata, void* data, SKDLength old_size, SKDLength new_size,
                          SKDLength alignment)
{
	(void)udata;
	return skd_rust_realloc(data, (size_t)old_size, (size_t)new_size, (size_t)alignment);
}

static void shim_free(void* udata, void* data, SKDLength size, SKDLength alignment) {
	(void)udata;
	skd_rust_free(data, (size_t)size, (size_t)alignment);
}

static const SKDAllocator SHIM_ALLOCATOR = {
	shim_alloc,
	shim_realloc,
	shim_free,
	SKD_NULLPTR
};

// ---------------------------------------------------------------------------
// Deterministic SplitMix64 random source for Shokado hash table seeding
// ---------------------------------------------------------------------------
typedef struct ShimRandomState {
	uint64_t state;
} ShimRandomState;

static SKDBool shim_random_fill(void* udata, void* data, SKDLength size) {
	ShimRandomState* rng = (ShimRandomState*)udata;
	uint8_t* out = (uint8_t*)data;
	for (SKDLength i = 0; i < size; i++) {
		if ((i & 7) == 0) {
			rng->state += 0x9e3779b97f4a7c15ull;
		}
		uint64_t z = rng->state;
		z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
		z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
		z = z ^ (z >> 31);
		out[i] = (uint8_t)(z >> ((i & 7) * 8));
	}
	return true;
}

// ---------------------------------------------------------------------------
// Exception handling: native uses skd_except_builtin(); wasm32 uses JS try/catch
// trampoline while preserving & restoring LLVM's shadow $__stack_pointer.
// ---------------------------------------------------------------------------
#if defined(__wasm__)

extern int  skd_js_try(void (*fn)(void*), void* udata, void* env);
extern void skd_js_throw(void* env);

__attribute__((noinline))
static SKDBool skd_wasm_except_execute(SKDExcept* env, void (*fn)(void* udata), void* udata) {
	// Taking the address of a volatile stack anchor forces LLVM to save $__stack_pointer
	// into a Wasm local in the prologue and restore it in the epilogue, even if skd_js_throw
	// unwound inner Wasm frames via JS exception handling.
	volatile uint32_t sp_anchor[4];
	sp_anchor[0] = (uint32_t)(uintptr_t)&sp_anchor;
	int ok = skd_js_try(fn, udata, (void*)env);
	(void)sp_anchor[0];
	return ok != 0;
}

__attribute__((noinline))
static void skd_wasm_except_raise(SKDExcept* env) {
	skd_js_throw((void*)env);
}

static const SKDExceptHandling SHIM_WASM_EXCEPT = {
	skd_wasm_except_execute,
	skd_wasm_except_raise
};

#endif

// ---------------------------------------------------------------------------
// Diagnostic reporter forwarding to Rust callback
// ---------------------------------------------------------------------------
typedef struct ShimReportCtx {
	SkdDiagCb diag_cb;
	void*     udata;
	int       error_count;
} ShimReportCtx;

static const char* diag_severity_str(SKDDiagnosticKind kind) {
	switch (kind) {
	case SKD_DIAGNOSTIC_ERROR:   return "error";
	case SKD_DIAGNOSTIC_WARNING: return "warning";
	case SKD_DIAGNOSTIC_REMARK:  return "remark";
	case SKD_DIAGNOSTIC_HELP:    return "help";
	case SKD_DIAGNOSTIC_NOTE:    return "note";
	default:                     return "error";
	}
}

static void shim_report_display(void* udata, const SKDDiagnostic* diag) {
	ShimReportCtx* r = (ShimReportCtx*)udata;
	if (diag->kind == SKD_DIAGNOSTIC_ERROR) {
		r->error_count++;
	}
	if (r->diag_cb) {
		const char* msg = (const char*)skd_slice_data(diag->message);
		size_t msg_len = (size_t)skd_string_length(diag->message);
		r->diag_cb(
			r->udata,
			diag_severity_str(diag->kind),
			diag->line,
			diag->column,
			msg ? msg : "",
			msg_len
		);
	}
}

// ---------------------------------------------------------------------------
// In-memory `import std;` support
// ---------------------------------------------------------------------------
typedef struct ShimStdImporter {
	SKDContext*   ctx;
	const char*   std_src;
	size_t        std_src_len;
	SKDIRModule   std_mod;
	SKDBool       std_loaded;
	SKDEvalOptions eval;
} ShimStdImporter;

static SKDStatus shim_import_cb(void* udata, SKDString name, SKDDiagnostic at,
                                const SKDIRModule** out)
{
	ShimStdImporter* imp = (ShimStdImporter*)udata;
	if (!skd_string_equal(name, SKD_STRING("std"))) {
		skd_report(imp->ctx, at, "unknown module '{}' (only 'std' is embedded)", name);
		return SKD_STATUS_NOT_FOUND;
	}
	if (!imp->std_loaded) {
		BTOParseOptions popts = bto_parse_default_options();
		popts.name = SKD_STRING("std.bento");
		popts.source = skd_string_make((const SKDUint8*)imp->std_src, (SKDLength)imp->std_src_len);
		popts.eval = imp->eval;
		BTOAST std_ast;
		SKDStatus st = bto_parse(&popts, &std_ast, imp->ctx);
		if (st == SKD_STATUS_OK) {
			BTOCompileOptions copts = bto_compile_default_options();
			copts.ast = &std_ast;
			copts.eval = imp->eval;
			st = bto_compile(&copts, &imp->std_mod, imp->ctx);
			if (st == SKD_STATUS_OK) {
				imp->std_loaded = true;
			}
		}
		bto_ast_fini(&std_ast);
		if (st != SKD_STATUS_OK) {
			return st;
		}
	}
	*out = &imp->std_mod;
	return SKD_STATUS_OK;
}

// ---------------------------------------------------------------------------
// JSON serialization helpers (freestanding, using SKDBufferStream)
// ---------------------------------------------------------------------------
static void json_write_escaped(SKDStream* s, SKDString str) {
	skd_stream_write(s, "\"", 1);
	const SKDUint8* data = skd_slice_data(str);
	const SKDLength len = skd_string_length(str);
	for (SKDLength i = 0; i < len; i++) {
		SKDUint8 c = data[i];
		if (c == '"')       skd_stream_write(s, "\\\"", 2);
		else if (c == '\\') skd_stream_write(s, "\\\\", 2);
		else if (c == '\n') skd_stream_write(s, "\\n", 2);
		else if (c == '\r') skd_stream_write(s, "\\r", 2);
		else if (c == '\t') skd_stream_write(s, "\\t", 2);
		else if (c >= 0x20) skd_stream_write(s, &c, 1);
	}
	skd_stream_write(s, "\"", 1);
}

static void json_write_type_name(SKDStream* s, const SKDType* type) {
	SKDBufferStream tmp;
	skd_buffer_stream_init(&tmp, SKD_NULLPTR, &SHIM_ALLOCATOR);
	skd_type_print(&tmp.stream, type);
	SKDString out;
	if (skd_buffer_stream_result(&tmp, &out) == SKD_STATUS_OK) {
		json_write_escaped(s, out);
	} else {
		skd_stream_write(s, "\"?\"", 3);
	}
	skd_buffer_stream_fini(&tmp);
}

static void json_write_f32(SKDStream* s, float f) {
	// Handle non-finite cleanly for JSON
	uint32_t bits = skd_f32_bits(f);
	uint32_t exp = (bits >> 23) & 0xff;
	if (exp == 0xff) {
		skd_stream_print(s, SKD_STRING("null"));
		return;
	}
	skd_fmt(s, "{}", (SKDFloat64)f);
}

static void json_write_const_value(SKDStream* s, const SKDType* type, const SKDUint64* lanes,
                                   SKDLength* idx)
{
	const SKDType* under = skd_type_underlying(type);
	if (under->kind == SKD_TYPE_KIND_SCALAR) {
		SKDScalarType sc = skd_type_scalar_of(under);
		SKDUint64 lane = lanes[(*idx)++];
		if (sc.kind == SKD_SCALAR_KIND_FLOAT) {
			float f = skd_f32_from_bits((SKDUint32)lane);
			json_write_f32(s, f);
		} else if (sc.kind == SKD_SCALAR_KIND_BOOL) {
			skd_stream_print(s, lane ? SKD_STRING("true") : SKD_STRING("false"));
		} else if (sc.kind == SKD_SCALAR_KIND_SINT) {
			skd_fmt(s, "{}", (SKDSint64)lane);
		} else {
			skd_fmt(s, "{}", (SKDUint64)lane);
		}
		return;
	}
	if (under->kind == SKD_TYPE_KIND_STRUCT) {
		const SKDTypeStruct* st = skd_type_as_struct(under);
		const SKDTypeFields fields = skd_type_fields_(st);
		skd_stream_write(s, "{", 1);
		for (SKDLength k = 0; k < skd_slice_length(fields); k++) {
			if (k > 0) skd_stream_write(s, ",", 1);
			const SKDTypeField* f = &skd_slice_data(fields)[k];
			json_write_escaped(s, f->name);
			skd_stream_write(s, ":", 1);
			json_write_const_value(s, f->type, lanes, idx);
		}
		skd_stream_write(s, "}", 1);
		return;
	}
	// Vector, matrix, array, tuple -> JSON array
	const SKDLength n = skd_type_length(under);
	skd_stream_write(s, "[", 1);
	for (SKDLength k = 0; k < n; k++) {
		if (k > 0) skd_stream_write(s, ",", 1);
		json_write_const_value(s, skd_type_member(under, k), lanes, idx);
	}
	skd_stream_write(s, "]", 1);
}

static const char* stage_name(SKDUint8 stage) {
	switch (stage) {
	case SKD_IR_STAGE_VERTEX:   return "vertex";
	case SKD_IR_STAGE_FRAGMENT: return "fragment";
	case SKD_IR_STAGE_COMPUTE:  return "compute";
	default:                    return "none";
	}
}

static SKDBool type_is_vm_friendly(const SKDType* type) {
	if (!type || skd_type_is_generic(type) || skd_type_has_handles(type) || skd_type_is_unsized(type)) {
		return false;
	}
	return skd_const_bounded(type);
}

// Helper: init context & compile Bento source to SKDIRModule
typedef struct ShimSession {
	ShimRandomState rng_state;
	SKDRandom       random;
	SKDSystem       system;
	ShimReportCtx   report_ctx;
	SKDReporter     reporter;
	SKDContext      ctx;
	ShimStdImporter importer;
	SKDEvalOptions  eval_opts;
} ShimSession;

static SKDBool shim_session_init(ShimSession* sess, const char* std_src, size_t std_src_len,
                                 uint64_t step_limit, SkdDiagCb diag_cb, void* udata)
{
	skd_memory_fill(sess, 0, sizeof *sess);
	sess->rng_state.state = 0x517cc1b727220a95ull;
	sess->random.fill = shim_random_fill;
	sess->random.udata = &sess->rng_state;

	sess->system.allocator = &SHIM_ALLOCATOR;
	sess->system.random = &sess->random;
#if defined(__wasm__)
	sess->system.except = &SHIM_WASM_EXCEPT;
#else
	sess->system.except = SKD_NULLPTR; // uses skd_except_builtin()
#endif

	sess->report_ctx.diag_cb = diag_cb;
	sess->report_ctx.udata = udata;
	sess->report_ctx.error_count = 0;

	sess->reporter.display = shim_report_display;
	sess->reporter.udata = &sess->report_ctx;

	if (!skd_context_init(&sess->ctx, &sess->system, &sess->reporter)) {
		return false;
	}

	sess->eval_opts = skd_eval_default_options();
	sess->eval_opts.vm.memory = 4ull << 20; // 4 MiB checked VM memory (safe for wasm32!)
	if (step_limit > 0) {
		sess->eval_opts.steps = step_limit;
	}

	sess->importer.ctx = &sess->ctx;
	sess->importer.std_src = std_src;
	sess->importer.std_src_len = std_src_len;
	sess->importer.std_loaded = false;
	sess->importer.eval = sess->eval_opts;
	return true;
}

static void shim_session_fini(ShimSession* sess) {
	if (sess->importer.std_loaded) {
		skd_ir_module_fini(&sess->importer.std_mod);
	}
	skd_context_fini(&sess->ctx);
}

static SKDStatus shim_parse_and_compile(ShimSession* sess, const char* src, size_t src_len,
                                        const char* name, size_t name_len, SKDIRModule* module)
{
	BTOParseOptions popts = bto_parse_default_options();
	popts.name = skd_string_make((const SKDUint8*)name, (SKDLength)name_len);
	popts.source = skd_string_make((const SKDUint8*)src, (SKDLength)src_len);
	popts.eval = sess->eval_opts;
	popts.import = skd_agg(BTOImport){ shim_import_cb, &sess->importer };

	BTOAST ast;
	SKDStatus st = bto_parse(&popts, &ast, &sess->ctx);
	if (st == SKD_STATUS_OK) {
		BTOCompileOptions copts = bto_compile_default_options();
		copts.ast = &ast;
		copts.eval = sess->eval_opts;
		st = bto_compile(&copts, module, &sess->ctx);
	}
	bto_ast_fini(&ast);
	return st;
}

static const char* bind_kind_str(SKDUint8 bk) {
	switch (bk) {
	case SKD_IR_BIND_CONSTANT: return "constant";
	case SKD_IR_BIND_STORAGE:  return "storage";
	case SKD_IR_BIND_IMAGE:    return "image";
	case SKD_IR_BIND_TEXTURE:  return "texture";
	case SKD_IR_BIND_SAMPLER:  return "sampler";
	default:                   return "binding";
	}
}

static SKDBool types_printed_equal(const SKDType* a, const SKDType* b) {
	if (a == b) return true;
	if (!a || !b) return false;
	SKDBufferStream sa, sb;
	skd_buffer_stream_init(&sa, SKD_NULLPTR, &SHIM_ALLOCATOR);
	skd_buffer_stream_init(&sb, SKD_NULLPTR, &SHIM_ALLOCATOR);
	skd_type_print(&sa.stream, a);
	skd_type_print(&sb.stream, b);
	SKDString out_a = skd_string_make(SKD_NULLPTR, 0);
	SKDString out_b = skd_string_make(SKD_NULLPTR, 0);
	SKDBool eq = false;
	if (skd_buffer_stream_result(&sa, &out_a) == SKD_STATUS_OK &&
	    skd_buffer_stream_result(&sb, &out_b) == SKD_STATUS_OK) {
		eq = skd_string_equal(out_a, out_b);
	}
	skd_buffer_stream_fini(&sa);
	skd_buffer_stream_fini(&sb);
	return eq;
}

// Guard 1: Detect duplicate/colliding bound globals in the same Bento card whose layouts
// are incompatible (e.g., SeedParams vs QueryParams both bound to [[constant(0)]]).
// Identical shared layouts (like two entry points sharing `Params` or `games: [array; _]u32`)
// are allowed; any mismatch in struct size, field count, field names, field types, or byte
// offsets is rejected at compile time with a clear diagnostic.
static SKDBool check_module_binding_collisions(SKDContext* ctx, const SKDIRModule* module) {
	const SKDLength n = skd_slice_length(module->globals);
	SKDBool ok = true;
	for (SKDLength i = 0; i < n; i++) {
		const SKDIRGlobal* gi = skd_slice_load(module->globals, i);
		if (!gi || gi->storage != SKD_IR_STORAGE_BOUND) continue;
		const SKDUint8 bi = gi->binding.kind;
		if (bi != SKD_IR_BIND_CONSTANT && bi != SKD_IR_BIND_STORAGE &&
		    bi != SKD_IR_BIND_IMAGE && bi != SKD_IR_BIND_TEXTURE &&
		    bi != SKD_IR_BIND_SAMPLER) {
			continue;
		}
		for (SKDLength j = i + 1; j < n; j++) {
			const SKDIRGlobal* gj = skd_slice_load(module->globals, j);
			if (!gj || gj->storage != SKD_IR_STORAGE_BOUND) continue;
			if (gi->binding.kind != gj->binding.kind || gi->binding.number != gj->binding.number) {
				continue;
			}
			const SKDType* ti = skd_type_underlying(gi->symbol.type);
			const SKDType* tj = skd_type_underlying(gj->symbol.type);
			const char* bkind = bind_kind_str(bi);
			const SKDString bkind_s = skd_string_make((const SKDUint8*)bkind,
			                                          (SKDLength)__builtin_strlen(bkind));

			if (ti && tj && ti->kind == SKD_TYPE_KIND_STRUCT && tj->kind == SKD_TYPE_KIND_STRUCT) {
				const SKDTypeFields fi = skd_type_fields_(skd_type_as_struct(ti));
				const SKDTypeFields fj = skd_type_fields_(skd_type_as_struct(tj));
				const SKDLength nfi = skd_slice_length(fi);
				const SKDLength nfj = skd_slice_length(fj);
				SKDBool mismatch = (ti->size != tj->size) || (nfi != nfj);
				SKDLength bad_k = 0;
				if (!mismatch) {
					for (SKDLength k = 0; k < nfi; k++) {
						const SKDTypeField* a = &skd_slice_data(fi)[k];
						const SKDTypeField* b = &skd_slice_data(fj)[k];
						const SKDUint64 off_a = skd_layout_offset(ti, k);
						const SKDUint64 off_b = skd_layout_offset(tj, k);
						if (!skd_string_equal(a->name, b->name) ||
						    off_a != off_b ||
						    !types_printed_equal(a->type, b->type))
						{
							mismatch = true;
							bad_k = k;
							break;
						}
					}
				}
				if (mismatch) {
					SKDBufferStream msg;
					skd_buffer_stream_init(&msg, SKD_NULLPTR, &SHIM_ALLOCATOR);
					skd_fmt(&msg.stream,
					        "binding collision on {}({}): incompatible struct layouts '{}' vs '{}'",
					        bkind_s, (SKDUint64)gi->binding.number,
					        gi->symbol.type, gj->symbol.type);
					if (nfi == nfj && bad_k < nfi) {
						const SKDTypeField* a = &skd_slice_data(fi)[bad_k];
						const SKDTypeField* b = &skd_slice_data(fj)[bad_k];
						skd_fmt(&msg.stream,
						        " (field {}: '{}' @{} vs '{}' @{}). Share one struct type or use distinct binding slots",
						        (SKDUint64)bad_k,
						        a->name, (SKDUint64)skd_layout_offset(ti, bad_k),
						        b->name, (SKDUint64)skd_layout_offset(tj, bad_k));
					} else {
						skd_fmt(&msg.stream,
						        " ({} B / {} fields vs {} B / {} fields). Share one struct type or use distinct binding slots",
						        (SKDUint64)ti->size, (SKDUint64)nfi,
						        (SKDUint64)tj->size, (SKDUint64)nfj);
					}
					SKDString out_msg = SKD_STRING("binding collision");
					skd_buffer_stream_result(&msg, &out_msg);
					skd_report(ctx, skd_diagnostic_bare(SKD_STATUS_INVALID), "{}", out_msg);
					skd_buffer_stream_fini(&msg);
					ok = false;
				}
			} else if (!types_printed_equal(gi->symbol.type, gj->symbol.type)) {
				skd_report(
					ctx,
					skd_diagnostic_bare(SKD_STATUS_INVALID),
					"binding collision on {}({}): incompatible types '{}' vs '{}'. Use identical layouts or assign distinct binding slots",
					bkind_s, (SKDUint64)gi->binding.number,
					gi->symbol.type, gj->symbol.type
				);
				ok = false;
			}
		}
	}
	return ok;
}

static void mark_block_globals(const SKDIRFunction* fn, const SKDIRBlock* block,
                               SKDUint8* used, SKDLength n_globals)
{
	if (!block) return;
	for (SKDLength i = 0; i < skd_slice_length(block->insts); i++) {
		const SKDIRInst* inst = skd_slice_load(block->insts, i).inst;
		const SKDIROpcode op = skd_ir_opcode(inst);
		if (op == SKD_IR_GLOBAL) {
			const SKDUint32 gid = skd_ir_index(inst, 0);
			if (gid < n_globals) used[gid] = 1;
		}
		for (SKDUint32 m = skd_ir_opcode_blocks(op), j = 0; j < m; j++) {
			mark_block_globals(fn, skd_ir_block(fn, inst, j), used, n_globals);
		}
	}
}

static void write_globals_meta_json_for(SKDStream* s, const SKDIRModule* module,
                                        const SKDIRFunction* only_fn)
{
	const SKDLength n_globals = skd_slice_length(module->globals);
	SKDUint8* used = SKD_NULLPTR;
	if (only_fn && n_globals > 0) {
		used = (SKDUint8*)skd_rust_alloc((size_t)n_globals, 1);
		if (used) {
			skd_memory_fill(used, 0, (size_t)n_globals);
			mark_block_globals(only_fn, skd_ir_body(only_fn), used, n_globals);
		}
	}
	SKDIRBindCounts vk_counts = skd_ir_bind_counts(module);
	vk_counts.immediates = 0;
	skd_stream_write(s, "[", 1);
	SKDBool first = true;
	for (SKDLength i = 0; i < n_globals; i++) {
		if (used && !used[i]) continue;
		const SKDIRGlobal* g = skd_slice_load(module->globals, i);
		if (!g) continue;
		const SKDUint8 bk = g->binding.kind;
		if (bk != SKD_IR_BIND_CONSTANT && bk != SKD_IR_BIND_STORAGE &&
		    bk != SKD_IR_BIND_IMAGE && bk != SKD_IR_BIND_TEXTURE &&
		    bk != SKD_IR_BIND_SAMPLER) {
			continue;
		}
		if (!first) skd_stream_write(s, ",", 1);
		first = false;
		const SKDString kind_s = bk == SKD_IR_BIND_CONSTANT ? SKD_STRING("uniform")
			: bk == SKD_IR_BIND_STORAGE ? SKD_STRING("storage")
			: bk == SKD_IR_BIND_SAMPLER ? SKD_STRING("sampler") : SKD_STRING("texture");
		skd_stream_print(s, SKD_STRING("{\"name\":"));
		json_write_escaped(s, g->symbol.name);
		skd_fmt(s, ",\"binding\":{},\"kind\":\"{}\",\"type\":",
		        (SKDUint64)skd_ir_bind_slot(vk_counts, g->binding), kind_s);
		json_write_type_name(s, g->symbol.type);
		skd_fmt(s, ",\"size\":{},\"fields\":[", (SKDUint64)g->symbol.type->size);
		const SKDType* ty = skd_type_underlying(g->symbol.type);
		if (ty && ty->kind == SKD_TYPE_KIND_STRUCT) {
			const SKDTypeFields fields = skd_type_fields_(skd_type_as_struct(ty));
			for (SKDLength k = 0; k < skd_slice_length(fields); k++) {
				if (k > 0) skd_stream_write(s, ",", 1);
				json_write_escaped(s, skd_slice_data(fields)[k].name);
			}
		}
		skd_stream_print(s, SKD_STRING("]}"));
	}
	skd_stream_write(s, "]", 1);
	if (used) {
		skd_rust_free(used, (size_t)n_globals, 1);
	}
}

static void write_globals_meta_json(SKDStream* s, const SKDIRModule* module) {
	write_globals_meta_json_for(s, module, SKD_NULLPTR);
}

// ---------------------------------------------------------------------------
// Public C entry point 1: skd_shim_compile
// ---------------------------------------------------------------------------
int skd_shim_compile(
    const char* src, size_t src_len,
    const char* name, size_t name_len,
    const char* std_src, size_t std_src_len,
    int optimize,
    SkdDiagCb diag_cb,
    SkdSpvCb spv_cb,
    SkdFnCb fn_cb,
    void* udata)
{
	ShimSession sess;
	if (!shim_session_init(&sess, std_src, std_src_len, 1ull << 20, diag_cb, udata)) {
		return 1;
	}

	SKDIRModule module;
	SKDBool compiled = false;
	SKDStatus st = shim_parse_and_compile(&sess, src, src_len, name, name_len, &module);
	if (st == SKD_STATUS_OK) {
		compiled = true;
		// 1. Report pure VM-callable functions BEFORE skd_opt inlines/eliminates helpers.
		for (SKDLength i = 0; i < skd_slice_length(module.functions); i++) {
			const SKDIRFunction* fn = skd_slice_load(module.functions, i);
			if (!fn || fn->stage != SKD_IR_STAGE_NONE || !skd_ir_body(fn)) {
				continue;
			}
			const SKDType* sig_ty = fn->symbol.type;
			if (!sig_ty || sig_ty->kind != SKD_TYPE_KIND_SIG) continue;
			const SKDTypeSig* sig = skd_type_as_sig(sig_ty);
			if (sig->contexts != 0 || sig->implicits != 0) continue;
			if (!sig->result || skd_type_is_void(sig->result) || !type_is_vm_friendly(sig->result)) continue;
			SKDTypes params = skd_type_params_(sig);
			SKDBool ok_params = true;
			for (SKDLength p = 0; p < skd_slice_length(params); p++) {
				if (!type_is_vm_friendly(skd_slice_load(params, p))) {
					ok_params = false;
					break;
				}
			}
			if (!ok_params) continue;

			if (fn_cb) {
				SKDBufferStream js;
				skd_buffer_stream_init(&js, SKD_NULLPTR, &SHIM_ALLOCATOR);
				skd_stream_print(&js.stream, SKD_STRING("{\"name\":"));
				json_write_escaped(&js.stream, fn->symbol.name);
				skd_stream_print(&js.stream, SKD_STRING(",\"params\":["));
				for (SKDLength p = 0; p < skd_slice_length(params); p++) {
					if (p > 0) skd_stream_write(&js.stream, ",", 1);
					const SKDType* pt = skd_slice_load(params, p);
					skd_stream_print(&js.stream, SKD_STRING("{\"type\":"));
					json_write_type_name(&js.stream, pt);
					skd_fmt(&js.stream, ",\"lanes\":{}", (SKDUint64)skd_const_count(pt));
					skd_stream_write(&js.stream, "}", 1);
				}
				skd_stream_print(&js.stream, SKD_STRING("],\"ret\":"));
				json_write_type_name(&js.stream, sig->result);
				skd_stream_write(&js.stream, "}", 1);

				SKDString jstr;
				if (skd_buffer_stream_result(&js, &jstr) == SKD_STATUS_OK) {
					fn_cb(udata, (const char*)skd_slice_data(jstr), (size_t)skd_string_length(jstr));
				}
				skd_buffer_stream_fini(&js);
			}
		}

		if (optimize) {
			st = skd_opt(SKD_NULLPTR, &module, SKD_NULLPTR, &sess.ctx);
		}
	}

	if (st == SKD_STATUS_OK) {
		if (!check_module_binding_collisions(&sess.ctx, &module)) {
			st = SKD_STATUS_INVALID;
		}
	}

	if (st == SKD_STATUS_OK) {
		// 2. Emit SPIR-V for every shader stage entry point (cloning module per entry so
		//    skd_gen's in-place lowering doesn't affect subsequent entries).
		for (SKDLength i = 0; i < skd_slice_length(module.functions); i++) {
			const SKDIRFunction* fn = skd_slice_load(module.functions, i);
			if (!fn || fn->stage == SKD_IR_STAGE_NONE || !skd_ir_body(fn)) {
				continue;
			}
			SKDBufferStream entry_meta;
			skd_buffer_stream_init(&entry_meta, SKD_NULLPTR, &SHIM_ALLOCATOR);
			write_globals_meta_json_for(&entry_meta.stream, &module, fn);
			SKDString gmeta_str = SKD_STRING("[]");
			skd_buffer_stream_result(&entry_meta, &gmeta_str);

			SKDIRModule clone;
			skd_ir_module_init(&clone, &sess.ctx);
			SKDStatus cst = skd_ir_module_clone(&clone, &module, &sess.ctx);
			if (cst != SKD_STATUS_OK) {
				skd_buffer_stream_fini(&entry_meta);
				st = cst;
				break;
			}
			SKDBufferStream spv_out;
			skd_buffer_stream_init(&spv_out, SKD_NULLPTR, &SHIM_ALLOCATOR);
			SKDGenOptions gopts = skd_gen_default_options();
			gopts.target = SKD_STRING("spirv");
			gopts.environment = SKD_STRING("vulkan1.0");
			gopts.entry = fn->symbol.name;
			gopts.opt = optimize ? SKD_OPT_ALL : 0;

			cst = skd_gen(&gopts, &clone, &spv_out.stream, &sess.ctx);
			SKDString spv_bytes = skd_string_make(SKD_NULLPTR, 0);
			if (cst == SKD_STATUS_OK) {
				cst = skd_buffer_stream_result(&spv_out, &spv_bytes);
			}
			if (cst == SKD_STATUS_OK && spv_cb) {
				spv_cb(
					udata,
					(const char*)skd_slice_data(fn->symbol.name),
					(size_t)skd_string_length(fn->symbol.name),
					stage_name(fn->stage),
					fn->workgroup[0],
					fn->workgroup[1],
					fn->workgroup[2],
					(const char*)skd_slice_data(gmeta_str),
					(size_t)skd_string_length(gmeta_str),
					skd_slice_data(spv_bytes),
					(size_t)skd_string_length(spv_bytes)
				);
			} else if (cst != SKD_STATUS_OK) {
				st = cst;
			}
			skd_buffer_stream_fini(&spv_out);
			skd_ir_module_fini(&clone);
			skd_buffer_stream_fini(&entry_meta);
			if (st != SKD_STATUS_OK) break;
		}
	}

	if (compiled) {
		skd_ir_module_fini(&module);
	}
	int ret = (st == SKD_STATUS_OK && sess.report_ctx.error_count == 0) ? 0 : 1;
	shim_session_fini(&sess);
	return ret;
}

// ---------------------------------------------------------------------------
// Public C entry point 2: skd_shim_eval_vm
// ---------------------------------------------------------------------------
static SKDBool fill_const_lanes(const SKDType* type, const uint64_t* in_lanes,
                                const uint8_t* in_kinds, size_t total_in,
                                size_t* in_idx, SKDUint64* out_lanes, SKDLength* out_idx)
{
	const SKDType* under = skd_type_underlying(type);
	if (under->kind == SKD_TYPE_KIND_SCALAR) {
		if (*in_idx >= total_in) return false;
		SKDScalarType sc = skd_type_scalar_of(under);
		uint64_t raw = in_lanes[*in_idx];
		uint8_t kind = in_kinds[*in_idx];
		(*in_idx)++;

		if (sc.kind == SKD_SCALAR_KIND_FLOAT) {
			float f = 0.0f;
			if (kind == 0) {
				f = skd_f32_from_bits((uint32_t)raw);
			} else if (kind == 1) {
				f = (float)(int64_t)raw;
			} else {
				f = (float)raw;
			}
			out_lanes[(*out_idx)++] = (SKDUint64)skd_f32_bits(f);
		} else if (sc.kind == SKD_SCALAR_KIND_BOOL) {
			uint64_t b = 0;
			if (kind == 0) b = skd_f32_from_bits((uint32_t)raw) != 0.0f;
			else b = raw != 0;
			out_lanes[(*out_idx)++] = b;
		} else if (sc.kind == SKD_SCALAR_KIND_SINT) {
			int64_t v = 0;
			if (kind == 0) v = (int64_t)skd_f32_from_bits((uint32_t)raw);
			else v = (int64_t)raw;
			out_lanes[(*out_idx)++] = (SKDUint64)v;
		} else {
			uint64_t v = 0;
			if (kind == 0) v = (uint64_t)skd_f32_from_bits((uint32_t)raw);
			else v = raw;
			out_lanes[(*out_idx)++] = v;
		}
		return true;
	}
	const SKDLength n = skd_type_length(under);
	for (SKDLength k = 0; k < n; k++) {
		if (!fill_const_lanes(skd_type_member(under, k), in_lanes, in_kinds, total_in, in_idx,
		                      out_lanes, out_idx))
		{
			return false;
		}
	}
	return true;
}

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
    void* udata)
{
	ShimSession sess;
	if (!shim_session_init(&sess, std_src, std_src_len, step_limit ? step_limit : (1ull << 20),
	                       diag_cb, udata))
	{
		return 1;
	}

	SKDIRModule module;
	SKDBool compiled = false;
	SKDStatus st = shim_parse_and_compile(&sess, src, src_len, name, name_len, &module);
	if (st == SKD_STATUS_OK) {
		compiled = true;
	}

	SKDString target = skd_string_make((const SKDUint8*)fn_name, (SKDLength)fn_name_len);
	SKDUint32 fn_idx = 0xffffffffu;
	if (st == SKD_STATUS_OK) {
		for (SKDLength i = 0; i < skd_slice_length(module.functions); i++) {
			const SKDIRFunction* fn = skd_slice_load(module.functions, i);
			if (fn && skd_ir_body(fn) && skd_string_equal(fn->symbol.name, target)) {
				fn_idx = (SKDUint32)i;
				break;
			}
		}
		if (fn_idx == 0xffffffffu) {
			skd_report(&sess.ctx, skd_diagnostic_bare(SKD_STATUS_NOT_FOUND),
			           "function '{}' not found (or has no body)", target);
			st = SKD_STATUS_NOT_FOUND;
		}
	}

	if (st == SKD_STATUS_OK) {
		const SKDIRFunction* fn = skd_slice_load(module.functions, fn_idx);
		const SKDType* sig_ty = fn->symbol.type;
		const SKDTypeSig* sig = skd_type_as_sig(sig_ty);
		const SKDTypes params = skd_type_params_(sig);
		const SKDLength n_params = skd_slice_length(params);

		if (sig->contexts != 0 || sig->implicits != 0) {
			skd_report(&sess.ctx, skd_diagnostic_bare(SKD_STATUS_INVALID),
			           "function '{}' requires GPU stage/context inputs and cannot be called directly on CPU VM; call a pure helper function instead",
			           target);
			st = SKD_STATUS_INVALID;
		} else {
			SKDArena arg_arena;
			skd_arena_init(&arg_arena, &SHIM_ALLOCATOR, 0);
			SKDConst* args = n_params > 0
				? SKD_ALLOC_ARRAY(&sess.ctx, &arg_arena.allocator, SKDConst, n_params, true)
				: SKD_NULLPTR;

			size_t in_cursor = 0;
			SKDBool args_ok = true;
			for (SKDLength p = 0; p < n_params; p++) {
				const SKDType* pt = skd_slice_load(params, p);
				if (!type_is_vm_friendly(pt) ||
				    !skd_const_init(&sess.ctx, &args[p], &arg_arena.allocator, pt))
				{
					skd_report(&sess.ctx, skd_diagnostic_bare(SKD_STATUS_INVALID),
					           "parameter {} of '{}' is not representable as a VM value", p, target);
					args_ok = false;
					break;
				}
				SKDLength out_cursor = 0;
				if (!fill_const_lanes(pt, arg_lanes, arg_kinds, n_arg_lanes, &in_cursor,
				                      skd_slice_data(args[p].values), &out_cursor))
				{
					skd_report(&sess.ctx, skd_diagnostic_bare(SKD_STATUS_INVALID),
					           "not enough scalar arguments supplied to '{}'", target);
					args_ok = false;
					break;
				}
			}

			if (args_ok && in_cursor != n_arg_lanes) {
				skd_report(&sess.ctx, skd_diagnostic_bare(SKD_STATUS_INVALID),
				           "too many scalar arguments supplied to '{}' (got {}, expected {})",
				           target, (SKDUint64)n_arg_lanes, (SKDUint64)in_cursor);
				args_ok = false;
			}

			SKDConst result;
			skd_memory_fill(&result, 0, sizeof result);
			if (args_ok && sig->result && !skd_type_is_void(sig->result)) {
				if (!type_is_vm_friendly(sig->result) ||
				    !skd_const_init(&sess.ctx, &result, &arg_arena.allocator, sig->result))
				{
					skd_report(&sess.ctx, skd_diagnostic_bare(SKD_STATUS_INVALID),
					           "return type of '{}' is not representable as a VM value", target);
					args_ok = false;
				}
			}

			if (!args_ok) {
				st = SKD_STATUS_INVALID;
			} else {
				SKDEval evaluator;
				skd_eval_init(&sess.eval_opts, &evaluator, &sess.ctx);
				skd_eval_acquire(&evaluator);

				const SKDUint64 start_steps = evaluator.steps;
				st = skd_eval_call(&evaluator, &module, fn_idx, args, &result, SKD_LOCATION_NONE);
				const SKDUint64 used_steps = start_steps >= evaluator.steps
					? (start_steps - evaluator.steps)
					: 0;

				if (st == SKD_STATUS_OK && eval_cb) {
					SKDBufferStream val_js;
					SKDBufferStream ty_buf;
					skd_buffer_stream_init(&val_js, SKD_NULLPTR, &SHIM_ALLOCATOR);
					skd_buffer_stream_init(&ty_buf, SKD_NULLPTR, &SHIM_ALLOCATOR);
					if (sig->result && !skd_type_is_void(sig->result)) {
						SKDLength idx = 0;
						json_write_const_value(&val_js.stream, sig->result,
						                       skd_slice_data(result.values), &idx);
						skd_type_print(&ty_buf.stream, sig->result);
					} else {
						skd_stream_print(&val_js.stream, SKD_STRING("null"));
						skd_stream_print(&ty_buf.stream, SKD_STRING("void"));
					}
					SKDString vstr, tstr;
					if (skd_buffer_stream_result(&val_js, &vstr) == SKD_STATUS_OK &&
					    skd_buffer_stream_result(&ty_buf, &tstr) == SKD_STATUS_OK)
					{
						eval_cb(
							udata,
							1,
							(const char*)skd_slice_data(vstr),
							(size_t)skd_string_length(vstr),
							(const char*)skd_slice_data(tstr),
							(size_t)skd_string_length(tstr),
							used_steps
						);
					}
					skd_buffer_stream_fini(&val_js);
					skd_buffer_stream_fini(&ty_buf);
				}

				skd_eval_release(&evaluator);
				skd_eval_fini(&evaluator);
			}

			skd_arena_fini(&arg_arena);
		}
	}

	if (compiled) {
		skd_ir_module_fini(&module);
	}
	int ret = (st == SKD_STATUS_OK && sess.report_ctx.error_count == 0) ? 0 : 1;
	shim_session_fini(&sess);
	return ret;
}

// ---------------------------------------------------------------------------
// Public C entry point 3: skd_shim_preflight_compute_vm (Guard 2)
// ---------------------------------------------------------------------------
#define PREFLIGHT_STORAGE_CAP 256u

typedef struct PreflightPass {
	SKDIRPass        pass;
	uint32_t         tid_x, tid_y, tid_z;
	uint32_t         wg_id_x, wg_id_y, wg_id_z;
	uint32_t         local_x, local_y, local_z, local_idx;
	uint32_t         wg_count_x, wg_count_y, wg_count_z;
	uint32_t         wg_size_x, wg_size_y, wg_size_z;
	SKDLength        n_globals;
	const uint64_t*  global_actual_len;
	const uint32_t*  global_backing_len;
	const SKDType* const* global_new_ref_ty;
	uint32_t*        val_global_plus1;
	SKDLength        val_global_cap;
} PreflightPass;

static void preflight_scan_globals_block(PreflightPass* pp, const SKDIRFunction* fn,
                                         const SKDIRBlock* block)
{
	if (!block) return;
	for (SKDLength i = 0; i < skd_slice_length(block->insts); i++) {
		const SKDIRInst* inst = skd_slice_load(block->insts, i).inst;
		const SKDIROpcode op = skd_ir_opcode(inst);
		if (op == SKD_IR_GLOBAL) {
			const SKDIRValue res = skd_ir_result(inst);
			const SKDUint32 gid = skd_ir_index(inst, 0);
			if (res < pp->val_global_cap && gid < pp->n_globals) {
				pp->val_global_plus1[res] = gid + 1u;
			}
		}
		for (SKDUint32 m = skd_ir_opcode_blocks(op), j = 0; j < m; j++) {
			preflight_scan_globals_block(pp, fn, skd_ir_block(fn, inst, j));
		}
	}
}

static void preflight_rewrite_block(SKDIRPass* pass, SKDIRBlock* block) {
	PreflightPass* pp = (PreflightPass*)pass;
	SKDContext* const ctx = pass->ctx;
	const SKDIRSlot* const list = skd_slice_data(block->insts);
	const SKDLength n_insts = skd_slice_length(block->insts);
	SKDVec(SKDIRSlot) out = skd_acquire_scratch_vec(ctx, SKDIRSlot, n_insts + 16);
	SKDBool changed = false;

	for (SKDLength i = 0; i < n_insts; i++) {
		SKDIRSlot slot = list[i];
		SKDIRInst* const inst = slot.inst;
		const SKDIROpcode op = skd_ir_opcode(inst);

		for (SKDUint32 m = skd_ir_opcode_blocks(op), j = 0; j < m; j++) {
			skd_ir_pass_each_block(pass, skd_ir_block(pass->function, inst, j),
			                       preflight_rewrite_block);
		}

		if (op == SKD_IR_GLOBAL) {
			const SKDIRValue res = skd_ir_result(inst);
			const SKDUint32 gid = skd_ir_index(inst, 0);
			if (gid < pp->n_globals && pp->global_new_ref_ty[gid] != SKD_NULLPTR) {
				skd_slice_addr(pass->function->values, res)->type = pp->global_new_ref_ty[gid];
				pass->changed++;
				changed = true;
			}
			skd_vec_push(ctx, out, slot);
			continue;
		}

		if (op == SKD_IR_INPUT) {
			const SKDIRValue res = skd_ir_result(inst);
			const SKDUint32 context = skd_ir_index(inst, 0);
			const SKDType* const rty = skd_slice_load(pass->function->values, res).type;
			SKDUint32 vals[4] = { 0, 0, 0, 0 };
			SKDLength lanes = 1;
			switch (context) {
			case SKD_IR_CONTEXT_DISPATCHTHREADID:
				vals[0] = pp->tid_x; vals[1] = pp->tid_y; vals[2] = pp->tid_z; lanes = 3;
				break;
			case SKD_IR_CONTEXT_WORKGROUPID:
				vals[0] = pp->wg_id_x; vals[1] = pp->wg_id_y; vals[2] = pp->wg_id_z; lanes = 3;
				break;
			case SKD_IR_CONTEXT_WORKGROUPTHREADID:
				vals[0] = pp->local_x; vals[1] = pp->local_y; vals[2] = pp->local_z; lanes = 3;
				break;
			case SKD_IR_CONTEXT_WORKGROUPTHREADINDEX:
				vals[0] = pp->local_idx; lanes = 1;
				break;
			case SKD_IR_CONTEXT_WORKGROUPCOUNT:
				vals[0] = pp->wg_count_x; vals[1] = pp->wg_count_y; vals[2] = pp->wg_count_z; lanes = 3;
				break;
			case SKD_IR_CONTEXT_WORKGROUPSIZE:
				vals[0] = pp->wg_size_x; vals[1] = pp->wg_size_y; vals[2] = pp->wg_size_z; lanes = 3;
				break;
			case SKD_IR_CONTEXT_SIMDGROUPSIZE:
				vals[0] = 32u; lanes = 1;
				break;
			case SKD_IR_CONTEXT_SIMDGROUPCOUNT:
				vals[0] = 1u; lanes = 1;
				break;
			case SKD_IR_CONTEXT_SIMDGROUPEQMASK:
			case SKD_IR_CONTEXT_SIMDGROUPGEMASK:
			case SKD_IR_CONTEXT_SIMDGROUPLEMASK:
				vals[0] = 1u; lanes = 4;
				break;
			case SKD_IR_CONTEXT_SIMDGROUPGTMASK:
			case SKD_IR_CONTEXT_SIMDGROUPLTMASK:
				lanes = 4;
				break;
			default:
				lanes = skd_type_lanes(rty);
				if (lanes == 0 || lanes > 4) lanes = 1;
				break;
			}
			const SKDType* const under = skd_type_underlying(rty);
			if (under->kind == SKD_TYPE_KIND_SCALAR) {
				skd_ir_pass_remove(pass, inst, skd_ir_literal_of(rty, vals[0]));
				changed = true;
			} else {
				const SKDType* const elem = skd_type_member(under, 0);
				SKDIROperand ops[4];
				const SKDLength n_lanes = skd_type_length(under);
				const SKDLength use_n = n_lanes <= 4 ? n_lanes : 4;
				for (SKDLength k = 0; k < use_n; k++) {
					ops[k] = skd_ir_literal_of(elem, vals[k < lanes ? k : 0]);
				}
				const SKDIRSlot ctor = skd_ir_pass_new_inst(
					pass, SKD_IR_CONSTRUCT, 0, res, ops, (SKDUint32)use_n, slot.location);
				skd_slice_addr(pass->function->values, res)->def = ctor.inst;
				skd_vec_push(ctx, out, ctor);
				pass->changed++;
				changed = true;
			}
			continue;
		}

		if (op == SKD_IR_ACCESS && !skd_ir_is_literal_at(inst, 0)) {
			const SKDIRValue base_val = skd_ir_index(inst, 0);
			if (base_val < pp->val_global_cap && pp->val_global_plus1[base_val] != 0) {
				const SKDUint32 gid = pp->val_global_plus1[base_val] - 1u;
				const uint64_t actual_len = pp->global_actual_len[gid];
				const uint32_t cap = pp->global_backing_len[gid];
				if (actual_len > cap && cap > 0) {
					const SKDIRValue res = skd_ir_result(inst);
					const SKDIROperand base_op = skd_ir_operand(inst, 0);
					const uint32_t actual_u32 = actual_len > 0xffffffffull
						? 0xffffffffu
						: (uint32_t)actual_len;
					if (skd_ir_is_literal_at(inst, 1)) {
						const SKDUint32 c = skd_ir_index(inst, 1);
						const SKDUint32 mapped = (c < actual_u32) ? (c & (cap - 1u)) : cap;
						const SKDIROperand acc_ops[2] = { base_op, skd_ir_literal(mapped) };
						const SKDIRSlot acc = skd_ir_pass_new_inst(
							pass, SKD_IR_ACCESS, 0, res, acc_ops, 2, slot.location);
						skd_slice_addr(pass->function->values, res)->def = acc.inst;
						skd_vec_push(ctx, out, acc);
						pass->changed++;
						changed = true;
						continue;
					} else {
						SKDIROperand idx_op = skd_ir_operand(inst, 1);
						const SKDType* const idx_ty = skd_type_underlying(
							skd_slice_load(pass->function->values, idx_op.word).type);
						SKDIROperand idx_u32 = idx_op;
						if (idx_ty->kind == SKD_TYPE_KIND_SCALAR &&
						    skd_type_scalar_of(idx_ty).kind == SKD_SCALAR_KIND_SINT)
						{
							const SKDIROperand cast_ops[2] = {
								skd_lower_named(pass, idx_ty), idx_op
							};
							const SKDIRSlot cast_slot = skd_ir_pass_new_value(
								pass, SKD_IR_BITCAST, &SKD_TYPE_U32, cast_ops, 2, slot.location);
							skd_vec_push(ctx, out, cast_slot);
							idx_u32 = skd_ir_value(skd_ir_result(cast_slot.inst));
						}
						// Exact OOB check against actual_len, folded into [0, cap-1] when in-bounds,
						// or `cap` (guaranteed VM INDEX fault) when idx >= actual_len!
						const SKDIROperand ult_ops[3] = {
							skd_lower_named(pass, &SKD_TYPE_U32),
							idx_u32,
							skd_ir_literal_of(&SKD_TYPE_U32, actual_u32)
						};
						const SKDIRSlot inb_slot = skd_ir_pass_new_value(
							pass, SKD_IR_ULT, &SKD_TYPE_B32, ult_ops, 3, slot.location);
						skd_vec_push(ctx, out, inb_slot);

						const SKDIROperand mask_ops[2] = {
							idx_u32,
							skd_ir_literal_of(&SKD_TYPE_U32, cap - 1u)
						};
						const SKDIRSlot wrap_slot = skd_ir_pass_new_value(
							pass, SKD_IR_BAND, &SKD_TYPE_U32, mask_ops, 2, slot.location);
						skd_vec_push(ctx, out, wrap_slot);

						const SKDIROperand sel_ops[3] = {
							skd_ir_value(skd_ir_result(inb_slot.inst)),
							skd_ir_value(skd_ir_result(wrap_slot.inst)),
							skd_ir_literal_of(&SKD_TYPE_U32, cap)
						};
						const SKDIRSlot safe_slot = skd_ir_pass_new_value(
							pass, SKD_IR_SELECT, &SKD_TYPE_U32, sel_ops, 3, slot.location);
						skd_vec_push(ctx, out, safe_slot);

						const SKDIROperand acc_ops[2] = {
							base_op,
							skd_ir_value(skd_ir_result(safe_slot.inst))
						};
						const SKDIRSlot acc = skd_ir_pass_new_inst(
							pass, SKD_IR_ACCESS, 0, res, acc_ops, 2, slot.location);
						skd_slice_addr(pass->function->values, res)->def = acc.inst;
						skd_vec_push(ctx, out, acc);
						pass->changed++;
						changed = true;
						continue;
					}
				}
			}
		}

		skd_vec_push(ctx, out, slot);
	}

	skd_ir_pass_store(pass, block, out, changed);
}

static void preflight_rewrite_fn(SKDIRPass* pass) {
	PreflightPass* pp = (PreflightPass*)pass;
	const SKDLength n_vals = skd_slice_length(pass->function->values);
	pp->val_global_cap = n_vals;
	pp->val_global_plus1 = n_vals > 0
		? (uint32_t*)skd_rust_alloc((size_t)n_vals * sizeof(uint32_t), 4)
		: SKD_NULLPTR;
	if (pp->val_global_plus1) {
		skd_memory_fill(pp->val_global_plus1, 0, (size_t)n_vals * sizeof(uint32_t));
		preflight_scan_globals_block(pp, pass->function, skd_ir_body(pass->function));
	}
	skd_ir_pass_each_block(pass, skd_ir_body(pass->function), preflight_rewrite_block);
	if (pp->val_global_plus1) {
		skd_rust_free(pp->val_global_plus1, (size_t)n_vals * sizeof(uint32_t), 4);
		pp->val_global_plus1 = SKD_NULLPTR;
		pp->val_global_cap = 0;
	}
}

static SKDStatus preflight_run_one_thread(
	const SKDIRModule* base_module,
	SKDContext* ctx,
	const SKDVMOptions* vm_opts,
	SKDUint32 fn_idx,
	const uint32_t* uniform_bindings,
	const uint8_t* const* uniform_ptrs,
	const size_t* uniform_lens,
	size_t n_uniforms,
	const uint32_t* storage_bindings,
	const uint64_t* storage_elem_counts,
	size_t n_storages,
	uint32_t tid_x, uint32_t wg_id_x, uint32_t local_x,
	uint32_t wg_count_x, uint32_t wg_count_y, uint32_t wg_count_z,
	uint32_t wg_size_x, uint32_t wg_size_y, uint32_t wg_size_z,
	uint64_t step_limit,
	uint64_t* out_steps_used)
{
	SKDIRModule work;
	skd_ir_module_init(&work, ctx);
	SKDStatus st = skd_ir_module_clone(&work, base_module, ctx);
	if (st != SKD_STATUS_OK) {
		skd_ir_module_fini(&work);
		return st;
	}

	const SKDLength n_globals = skd_slice_length(work.globals);
	uint64_t* actual_lens = n_globals > 0
		? (uint64_t*)skd_rust_alloc((size_t)n_globals * sizeof(uint64_t), 8)
		: SKD_NULLPTR;
	uint32_t* backing_lens = n_globals > 0
		? (uint32_t*)skd_rust_alloc((size_t)n_globals * sizeof(uint32_t), 4)
		: SKD_NULLPTR;
	const SKDType** new_ref_tys = n_globals > 0
		? (const SKDType**)skd_rust_alloc((size_t)n_globals * sizeof(const SKDType*), 8)
		: SKD_NULLPTR;
	if (n_globals > 0) {
		skd_memory_fill(actual_lens, 0, (size_t)n_globals * sizeof(uint64_t));
		skd_memory_fill(backing_lens, 0, (size_t)n_globals * sizeof(uint32_t));
		skd_memory_fill(new_ref_tys, 0, (size_t)n_globals * sizeof(const SKDType*));
	}

	// Materialize bound globals into checked VM globals with the ACTUAL uniform bytes
	// and bounded storage arrays.
	for (SKDLength gid = 0; gid < n_globals; gid++) {
		SKDIRGlobal* g = skd_slice_load(work.globals, gid);
		if (!g || g->storage != SKD_IR_STORAGE_BOUND) continue;
		const SKDUint8 bk = g->binding.kind;
		if (bk == SKD_IR_BIND_CONSTANT) {
			const uint8_t* uptr = SKD_NULLPTR;
			size_t ulen = 0;
			for (size_t u = 0; u < n_uniforms; u++) {
				if (uniform_bindings[u] == g->binding.number) {
					uptr = uniform_ptrs[u];
					ulen = uniform_lens[u];
					break;
				}
			}
			const SKDType* ty = g->symbol.type;
			const size_t sz = (size_t)(ty->size > 16 ? ty->size : 16);
			uint8_t* padded = (uint8_t*)skd_rust_alloc(sz, 16);
			skd_memory_fill(padded, 0, sz);
			if (uptr && ulen > 0) {
				const size_t copy_n = ulen < sz ? ulen : sz;
				skd_memory_copy(padded, uptr, copy_n);
			}
			const SKDLength n_lanes = skd_const_count(ty);
			SKDUint64* lanes = SKD_ALLOC_ARRAY(ctx, &work.arena.allocator, SKDUint64,
			                                   n_lanes > 0 ? n_lanes : 1, true);
			SKDLength at = 0;
			skd_const_load(ty, padded, lanes, &at);
			skd_rust_free(padded, sz, 16);
			g->storage = SKD_IR_STORAGE_CONSTANT;
			g->data = skd_agg(SKDIRImms){ lanes, n_lanes };
			const SKDType* ref_ty = SKD_NULLPTR;
			if (skd_type_intern_ref(&work.types, ctx, ty, SKD_SPACE_CONSTANT, &ref_ty)) {
				new_ref_tys[gid] = ref_ty;
			}
		} else if (bk == SKD_IR_BIND_STORAGE) {
			uint64_t actual_len = PREFLIGHT_STORAGE_CAP;
			for (size_t s = 0; s < n_storages; s++) {
				if (storage_bindings[s] == g->binding.number) {
					actual_len = storage_elem_counts[s];
					break;
				}
			}
			if (actual_len == 0) actual_len = 1;
			const SKDType* ty = skd_type_underlying(g->symbol.type);
			if (ty && ty->kind == SKD_TYPE_KIND_ARRAY && skd_type_is_unsized(ty)) {
				const SKDType* elem_ty = skd_type_member(ty, 0);
				const uint32_t backing = actual_len > PREFLIGHT_STORAGE_CAP
					? PREFLIGHT_STORAGE_CAP
					: (uint32_t)actual_len;
				const SKDType* fixed_ty = SKD_NULLPTR;
				if (!skd_type_intern_array(&work.types, ctx, elem_ty, backing, &fixed_ty)) {
					st = SKD_STATUS_INVALID;
					break;
				}
				g->symbol.type = fixed_ty;
				actual_lens[gid] = actual_len;
				backing_lens[gid] = backing;
			}
			const SKDType* final_ty = g->symbol.type;
			const SKDLength n_lanes = skd_const_bounded(final_ty) ? skd_const_count(final_ty) : 0;
			if (n_lanes > 0 && n_lanes <= 2048) {
				SKDUint64* zeros = SKD_ALLOC_ARRAY(ctx, &work.arena.allocator, SKDUint64, n_lanes, true);
				g->storage = SKD_IR_STORAGE_CONSTANT;
				g->data = skd_agg(SKDIRImms){ zeros, n_lanes };
			} else {
				g->storage = SKD_IR_STORAGE_WORKGROUP;
			}
			const SKDType* ref_ty = SKD_NULLPTR;
			if (skd_type_intern_ref(&work.types, ctx, final_ty, SKD_SPACE_WORKGROUP, &ref_ty)) {
				new_ref_tys[gid] = ref_ty;
			}
		}
	}

	if (st == SKD_STATUS_OK) {
		SKDIRFunction* fn = skd_slice_load(work.functions, fn_idx);
		// Rewrite SKD_IR_GLOBAL ref types, SKD_IR_INPUT builtins, and folded storage accesses.
		PreflightPass pp;
		skd_memory_fill(&pp, 0, sizeof pp);
		skd_ir_pass_init(&pp.pass, &work, ctx);
		pp.tid_x = tid_x; pp.tid_y = 0; pp.tid_z = 0;
		pp.wg_id_x = wg_id_x; pp.wg_id_y = 0; pp.wg_id_z = 0;
		pp.local_x = local_x; pp.local_y = 0; pp.local_z = 0; pp.local_idx = local_x;
		pp.wg_count_x = wg_count_x; pp.wg_count_y = wg_count_y; pp.wg_count_z = wg_count_z;
		pp.wg_size_x = wg_size_x; pp.wg_size_y = wg_size_y; pp.wg_size_z = wg_size_z;
		pp.n_globals = n_globals;
		pp.global_actual_len = actual_lens;
		pp.global_backing_len = backing_lens;
		pp.global_new_ref_ty = new_ref_tys;
		skd_ir_pass_run_function(&pp.pass, fn, preflight_rewrite_fn);
		skd_ir_pass_fini(&pp.pass);

		// Convert compute entry point into a 0-arg void VM-callable function.
		fn->stage = SKD_IR_STAGE_NONE;
		SKDSigSpec sig_spec;
		skd_memory_fill(&sig_spec, 0, sizeof sig_spec);
		sig_spec.result = &SKD_TYPE_VOID;
		const SKDType* void_sig = SKD_NULLPTR;
		if (!skd_type_make_sig(&work.types, ctx, &sig_spec, &void_sig)) {
			st = SKD_STATUS_INVALID;
		} else {
			fn->symbol.type = void_sig;
		}

		// Drop other stage entry points' bodies so unused bound globals don't fail VM codegen.
		for (SKDLength fi = 0; fi < skd_slice_length(work.functions); fi++) {
			if (fi == fn_idx) continue;
			SKDIRFunction* other = skd_slice_load(work.functions, fi);
			if (other && other->stage != SKD_IR_STAGE_NONE) {
				other->blocks = skd_agg(SKDIRBlocks){ SKD_NULLPTR, 0 };
			}
		}

		if (st == SKD_STATUS_OK) {
			SKDVMLoader loader;
			skd_vm_loader_init(vm_opts, &loader, ctx);
			SKDWords empty_externs = { SKD_NULLPTR, 0 };
			SKDWords entries = { SKD_NULLPTR, 0 };
			st = skd_vm_loader_compile(&loader, &work, empty_externs, &entries, SKD_LOCATION_NONE);
			if (st == SKD_STATUS_OK) {
				SKDConst dummy_res;
				skd_memory_fill(&dummy_res, 0, sizeof dummy_res);
				const SKDUint32 entry_addr = skd_slice_load(entries, fn_idx);
				st = skd_vm_loader_call(&loader, entry_addr, fn->symbol.type,
				                        SKD_NULLPTR, &dummy_res, step_limit, SKD_LOCATION_NONE);
				if (out_steps_used) {
					*out_steps_used = step_limit >= loader.vm.steps
						? (step_limit - loader.vm.steps)
						: step_limit;
				}
			}
			skd_vm_loader_fini(&loader);
		}
	}

	if (actual_lens) skd_rust_free(actual_lens, (size_t)n_globals * sizeof(uint64_t), 8);
	if (backing_lens) skd_rust_free(backing_lens, (size_t)n_globals * sizeof(uint32_t), 4);
	if (new_ref_tys) skd_rust_free(new_ref_tys, (size_t)n_globals * sizeof(const SKDType*), 8);
	skd_ir_module_fini(&work);
	return st;
}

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
    void* udata)
{
	const uint64_t limit = step_limit > 0 ? step_limit : 50000ull;
	ShimSession sess;
	if (!shim_session_init(&sess, std_src, std_src_len, limit, diag_cb, udata)) {
		return 1;
	}

	SKDIRModule module;
	SKDBool compiled = false;
	SKDStatus st = shim_parse_and_compile(&sess, src, src_len, name, name_len, &module);
	if (st == SKD_STATUS_OK) {
		compiled = true;
		st = skd_opt(SKD_NULLPTR, &module, SKD_NULLPTR, &sess.ctx);
	}
	if (st == SKD_STATUS_OK) {
		if (!check_module_binding_collisions(&sess.ctx, &module)) {
			st = SKD_STATUS_INVALID;
		}
	}

	SKDString target = skd_string_make((const SKDUint8*)entry_name, (SKDLength)entry_name_len);
	SKDUint32 fn_idx = 0xffffffffu;
	uint32_t wg_size_x = 1, wg_size_y = 1, wg_size_z = 1;
	if (st == SKD_STATUS_OK) {
		for (SKDLength i = 0; i < skd_slice_length(module.functions); i++) {
			const SKDIRFunction* fn = skd_slice_load(module.functions, i);
			if (fn && fn->stage == SKD_IR_STAGE_COMPUTE && skd_ir_body(fn) &&
			    skd_string_equal(fn->symbol.name, target))
			{
				fn_idx = (SKDUint32)i;
				wg_size_x = fn->workgroup[0] ? fn->workgroup[0] : 1u;
				wg_size_y = fn->workgroup[1] ? fn->workgroup[1] : 1u;
				wg_size_z = fn->workgroup[2] ? fn->workgroup[2] : 1u;
				break;
			}
		}
		if (fn_idx == 0xffffffffu) {
			skd_report(&sess.ctx, skd_diagnostic_bare(SKD_STATUS_NOT_FOUND),
			           "compute entry point '{}' not found for Checked-VM preflight", target);
			st = SKD_STATUS_NOT_FOUND;
		}
	}

	uint64_t total_steps = 0;
	uint32_t threads_tested = 0;
	if (st == SKD_STATUS_OK) {
		const uint32_t wcx = wg_count_x ? wg_count_x : 1u;
		const uint32_t wcy = wg_count_y ? wg_count_y : 1u;
		const uint32_t wcz = wg_count_z ? wg_count_z : 1u;

		// Test representative threads:
		//   1) (wg=0, local=0)               -> tid 0 (start of dispatch)
		//   2) (wg=0, local=1)               -> tid 1 (adjacent thread, if wg_size_x > 1)
		//   3) (wg=wcx-1, local=wg_size_x-1) -> last thread in dispatch (boundary check!)
		uint32_t sample_wg[3] = { 0, 0, wcx - 1u };
		uint32_t sample_loc[3] = { 0, 1u, wg_size_x - 1u };
		size_t n_samples = 1;
		if (wg_size_x > 1) {
			n_samples = 2;
		}
		if (wcx > 1 || wg_size_x > 2) {
			sample_wg[n_samples] = wcx - 1u;
			sample_loc[n_samples] = wg_size_x - 1u;
			n_samples++;
		}

		for (size_t s = 0; s < n_samples; s++) {
			const uint32_t wg_id = sample_wg[s];
			const uint32_t loc = sample_loc[s];
			const uint32_t tid = wg_id * wg_size_x + loc;
			uint64_t used = 0;
			st = preflight_run_one_thread(
				&module, &sess.ctx, &sess.eval_opts.vm, fn_idx,
				uniform_bindings, uniform_ptrs, uniform_lens, n_uniforms,
				storage_bindings, storage_elem_counts, n_storages,
				tid, wg_id, loc,
				wcx, wcy, wcz,
				wg_size_x, wg_size_y, wg_size_z,
				limit, &used
			);
			total_steps += used;
			threads_tested++;
			if (st != SKD_STATUS_OK) {
				break;
			}
		}
	}

	const int ok = (st == SKD_STATUS_OK && sess.report_ctx.error_count == 0) ? 1 : 0;
	if (preflight_cb) {
		preflight_cb(udata, ok, total_steps, threads_tested);
	}
	if (compiled) {
		skd_ir_module_fini(&module);
	}
	shim_session_fini(&sess);
	return ok ? 0 : 1;
}

const char* skd_shim_version(void) {
	return "0.1.1-alpha";
}

// ---------------------------------------------------------------------------
// Direct Shokado IR Builder FFI (for Mimas AST -> Shokado IR lowering)
// ---------------------------------------------------------------------------
struct SkdIrb {
	ShimSession    sess;
	SKDIRModule    module;
	SKDIRBuilder   builder;
	SKDBool        finished;
	SKDIRFunction* current_fn;
	SKDUint32      n_globals;
	SKDUint32      n_functions;
};

static SkdIrbVal irb_encode(SKDIROperand op) {
	return (uint64_t)op.word | ((uint64_t)(op.literal ? 1u : 0u) << 32);
}

static SKDIROperand irb_decode(SkdIrbVal v) {
	SKDIROperand op;
	op.word = (SKDUint32)(v & 0xffffffffu);
	op.high = 0;
	op.literal = ((v >> 32) & 1u) != 0;
	op.wide = false;
	return op;
}

static const SKDType* irb_scalar_type(uint32_t tag) {
	switch (tag) {
	case SKD_IRB_U32:  return &SKD_TYPE_U32;
	case SKD_IRB_I32:  return &SKD_TYPE_I32;
	case SKD_IRB_F32:  return &SKD_TYPE_F32;
	case SKD_IRB_B32:  return &SKD_TYPE_B32;
	default:           return &SKD_TYPE_VOID;
	}
}

static SKDString irb_copy_str(SkdIrb* irb, const char* s, size_t len) {
	SKDUint8* buf = SKD_ALLOC_ARRAY(&irb->sess.ctx, &irb->module.arena.allocator, SKDUint8, len + 1, false);
	if (len > 0) {
		skd_memory_copy(buf, s, len);
	}
	buf[len] = 0;
	return skd_string_make(buf, (SKDLength)len);
}

SkdIrb* skd_irb_new(SkdDiagCb diag_cb, void* udata) {
	SkdIrb* irb = (SkdIrb*)skd_rust_alloc(sizeof(SkdIrb), 16);
	if (!irb) return SKD_NULLPTR;
	skd_memory_fill(irb, 0, sizeof *irb);
	if (!shim_session_init(&irb->sess, "", 0, 1ull << 20, diag_cb, udata)) {
		skd_rust_free(irb, sizeof(SkdIrb), 16);
		return SKD_NULLPTR;
	}
	skd_ir_module_init(&irb->module, &irb->sess.ctx);
	skd_ir_builder_init(&irb->builder, &irb->module, &irb->sess.ctx);
	return irb;
}

void skd_irb_free(SkdIrb* irb) {
	if (!irb) return;
	skd_ir_builder_fini(&irb->builder);
	skd_ir_module_fini(&irb->module);
	shim_session_fini(&irb->sess);
	skd_rust_free(irb, sizeof(SkdIrb), 16);
}

int32_t skd_irb_bind_storage(SkdIrb* irb, const char* name, size_t name_len,
                             uint32_t binding, uint32_t elem_ty)
{
	const SKDType* elem = irb_scalar_type(elem_ty);
	const SKDType* arr = SKD_NULLPTR;
	if (!skd_type_intern_array(&irb->module.types, &irb->sess.ctx, elem, 0, &arr)) {
		return -1;
	}
	SKDIRBinding b;
	skd_memory_fill(&b, 0, sizeof b);
	b.number = binding;
	b.kind = SKD_IR_BIND_STORAGE;
	SKDString sname = irb_copy_str(irb, name, name_len);
	SKDIRGlobal* g = skd_ir_global_bind(&irb->builder, sname, arr, b);
	if (!g) return -1;
	return (int32_t)(irb->n_globals++);
}

int32_t skd_irb_bind_uniform_struct(SkdIrb* irb, const char* name, size_t name_len,
                                    uint32_t binding,
                                    const char* const* field_names,
                                    const size_t* field_name_lens,
                                    const uint32_t* field_tys,
                                    size_t n_fields)
{
	SKDArena* scratch = skd_acquire_scratch(&irb->sess.ctx);
	const SKDType** ftypes = SKD_ALLOC_ARRAY(&irb->sess.ctx, &scratch->allocator, const SKDType*, n_fields, false);
	SKDString* fnames = SKD_ALLOC_ARRAY(&irb->sess.ctx, &scratch->allocator, SKDString, n_fields, false);
	for (size_t i = 0; i < n_fields; i++) {
		ftypes[i] = irb_scalar_type(field_tys[i]);
		fnames[i] = irb_copy_str(irb, field_names[i], field_name_lens[i]);
	}
	SKDStructSpec spec;
	skd_memory_fill(&spec, 0, sizeof spec);
	spec.name = irb_copy_str(irb, name, name_len);
	spec.fields.buffer = ftypes;
	spec.fields.length = (SKDLength)n_fields;
	spec.names = fnames;
	spec.layout = SKD_LAYOUT_STD140;

	const SKDType* st = SKD_NULLPTR;
	SKDBool ok = skd_type_make_struct(&irb->module.types, &irb->sess.ctx,
	                                  &irb->module.arena.allocator, &spec, &st);
	skd_release_scratch(&irb->sess.ctx, scratch);
	if (!ok || !st) return -1;

	SKDIRBinding b;
	skd_memory_fill(&b, 0, sizeof b);
	b.number = binding;
	b.kind = SKD_IR_BIND_CONSTANT;
	SKDIRGlobal* g = skd_ir_global_bind(&irb->builder, irb_copy_str(irb, name, name_len), st, b);
	if (!g) return -1;
	return (int32_t)(irb->n_globals++);
}

int32_t skd_irb_fn_begin(SkdIrb* irb, const char* name, size_t name_len,
                         const uint32_t* param_tys, size_t n_params,
                         uint32_t ret_ty,
                         int is_compute, uint32_t wg_x, uint32_t wg_y, uint32_t wg_z)
{
	SKDArena* scratch = skd_acquire_scratch(&irb->sess.ctx);
	const SKDType** params = n_params > 0
		? SKD_ALLOC_ARRAY(&irb->sess.ctx, &scratch->allocator, const SKDType*, n_params, false)
		: SKD_NULLPTR;
	for (size_t i = 0; i < n_params; i++) {
		params[i] = irb_scalar_type(param_tys[i]);
	}
	SKDSigSpec spec;
	skd_memory_fill(&spec, 0, sizeof spec);
	spec.result = irb_scalar_type(ret_ty);
	spec.params.buffer = params;
	spec.params.length = (SKDLength)n_params;

	const SKDType* sig = SKD_NULLPTR;
	SKDBool ok = skd_type_make_sig(&irb->module.types, &irb->sess.ctx, &spec, &sig);
	skd_release_scratch(&irb->sess.ctx, scratch);
	if (!ok || !sig) return -1;

	SKDString sname = irb_copy_str(irb, name, name_len);
	SKDIRFunction* fn = skd_ir_function_begin(&irb->builder, sname, sig, SKD_IR_LINKAGE_EXPORT, false);
	if (!fn) return -1;
	if (is_compute) {
		fn->stage = SKD_IR_STAGE_COMPUTE;
		fn->workgroup[0] = wg_x ? wg_x : 64;
		fn->workgroup[1] = wg_y ? wg_y : 1;
		fn->workgroup[2] = wg_z ? wg_z : 1;
		fn->stages = 1u << SKD_IR_STAGE_COMPUTE;
	} else {
		fn->stage = SKD_IR_STAGE_NONE;
		fn->stages = (1u << SKD_IR_STAGE_COMPUTE) | (1u << SKD_IR_STAGE_FRAGMENT) | (1u << SKD_IR_STAGE_VERTEX);
	}
	fn->scope = SKD_IR_SCOPE_THREAD;
	irb->current_fn = fn;
	return (int32_t)(irb->n_functions++);
}

void skd_irb_fn_end(SkdIrb* irb) {
	if (!irb) return;
	skd_ir_function_end(&irb->builder);
	irb->current_fn = SKD_NULLPTR;
}

SkdIrbVal skd_irb_param(SkdIrb* irb, uint32_t index) {
	(void)irb;
	// Shokado IR assigns parameter SSA values 1..=n_params
	return irb_encode(skd_ir_value(index + 1));
}

SkdIrbVal skd_irb_const_u32(SkdIrb* irb, uint32_t v) {
	return irb_encode(skd_ir_build_u32(&irb->builder, v));
}

SkdIrbVal skd_irb_const_i32(SkdIrb* irb, int32_t v) {
	return irb_encode(skd_ir_build_i32(&irb->builder, v));
}

SkdIrbVal skd_irb_const_f32(SkdIrb* irb, float v) {
	return irb_encode(skd_ir_build_f32(&irb->builder, v));
}

SkdIrbVal skd_irb_const_bool(SkdIrb* irb, int v) {
	return irb_encode(skd_ir_build_literal(&irb->builder, &SKD_TYPE_B32, v ? 1u : 0u));
}

SkdIrbVal skd_irb_alloca(SkdIrb* irb, uint32_t ty) {
	const SKDType* t = irb_scalar_type(ty);
	const SKDType* ref = SKD_NULLPTR;
	skd_type_intern_ref(&irb->module.types, &irb->sess.ctx, t, SKD_SPACE_THREAD, &ref);
	return irb_encode(skd_ir_build_typed(&irb->builder, SKD_IR_ALLOCA, ref, t, SKD_NULLPTR, 0));
}

SkdIrbVal skd_irb_load(SkdIrb* irb, SkdIrbVal ptr, uint32_t ty) {
	const SKDType* t = irb_scalar_type(ty);
	SKDIROperand p = irb_decode(ptr);
	return irb_encode(skd_ir_build_value(&irb->builder, SKD_IR_LOAD, t, &p, 1));
}

void skd_irb_store(SkdIrb* irb, SkdIrbVal ptr, SkdIrbVal val) {
	SKDIROperand ops[2] = { irb_decode(ptr), irb_decode(val) };
	skd_ir_build(&irb->builder, SKD_IR_STORE, ops, 2, SKD_NULLPTR, 0);
}

SkdIrbVal skd_irb_storage_elem_ptr(SkdIrb* irb, int32_t global_id, SkdIrbVal index_u32, uint32_t elem_ty) {
	const SKDIRGlobal* g = skd_ir_builder_global(&irb->builder, (SKDUint32)global_id);
	const SKDType* arr_ref = SKD_NULLPTR;
	skd_type_intern_ref(&irb->module.types, &irb->sess.ctx, g->symbol.type, SKD_SPACE_STORAGE, &arr_ref);
	SKDIROperand gid = skd_ir_literal((SKDUint32)global_id);
	SKDIROperand base = skd_ir_build_value(&irb->builder, SKD_IR_GLOBAL, arr_ref, &gid, 1);

	const SKDType* elem = irb_scalar_type(elem_ty);
	const SKDType* elem_ref = SKD_NULLPTR;
	skd_type_intern_ref(&irb->module.types, &irb->sess.ctx, elem, SKD_SPACE_STORAGE, &elem_ref);
	return irb_encode(skd_ir_build_binary(&irb->builder, SKD_IR_ACCESS, elem_ref, base, irb_decode(index_u32)));
}

SkdIrbVal skd_irb_uniform_field_load(SkdIrb* irb, int32_t global_id, uint32_t field_idx, uint32_t field_ty) {
	const SKDIRGlobal* g = skd_ir_builder_global(&irb->builder, (SKDUint32)global_id);
	const SKDType* st_ref = SKD_NULLPTR;
	skd_type_intern_ref(&irb->module.types, &irb->sess.ctx, g->symbol.type, SKD_SPACE_CONSTANT, &st_ref);
	SKDIROperand gid = skd_ir_literal((SKDUint32)global_id);
	SKDIROperand base = skd_ir_build_value(&irb->builder, SKD_IR_GLOBAL, st_ref, &gid, 1);

	const SKDType* ft = irb_scalar_type(field_ty);
	const SKDType* f_ref = SKD_NULLPTR;
	skd_type_intern_ref(&irb->module.types, &irb->sess.ctx, ft, SKD_SPACE_CONSTANT, &f_ref);
	SKDIROperand fptr = skd_ir_build_binary(&irb->builder, SKD_IR_ACCESS, f_ref, base, skd_ir_literal(field_idx));
	return irb_encode(skd_ir_build_value(&irb->builder, SKD_IR_LOAD, ft, &fptr, 1));
}

SkdIrbVal skd_irb_atomic_add_u32(SkdIrb* irb, SkdIrbVal elem_ptr, SkdIrbVal delta_u32) {
	SKDIROperand ops[4] = {
		irb_decode(elem_ptr),
		irb_decode(delta_u32),
		skd_ir_literal(SKD_IR_SCOPE_DISPATCH),
		skd_ir_literal(0)
	};
	return irb_encode(skd_ir_build_value(&irb->builder, SKD_IR_ATOMICIADD, &SKD_TYPE_U32, ops, 4));
}

static SkdIrbVal irb_read_u32x3_x(SkdIrb* irb, SKDIRContext ctx_id) {
	const SKDType* u32x3 = SKD_NULLPTR;
	skd_type_intern_vector(&irb->module.types, &irb->sess.ctx, SKD_TYPE_U32_.scalar, 3, &u32x3);
	SKDIROperand cid = skd_ir_literal((SKDUint32)ctx_id);
	SKDIROperand vec = skd_ir_build_value(&irb->builder, SKD_IR_INPUT, u32x3, &cid, 1);
	SKDIROperand eops[2] = { vec, skd_ir_literal(0) };
	return irb_encode(skd_ir_build_value(&irb->builder, SKD_IR_EXTRACT, &SKD_TYPE_U32, eops, 2));
}

SkdIrbVal skd_irb_dispatch_tid_x(SkdIrb* irb) {
	return irb_read_u32x3_x(irb, SKD_IR_CONTEXT_DISPATCHTHREADID);
}

SkdIrbVal skd_irb_wg_id_x(SkdIrb* irb) {
	return irb_read_u32x3_x(irb, SKD_IR_CONTEXT_WORKGROUPID);
}

SkdIrbVal skd_irb_wg_count_x(SkdIrb* irb) {
	return irb_read_u32x3_x(irb, SKD_IR_CONTEXT_WORKGROUPCOUNT);
}

SkdIrbVal skd_irb_wg_local_idx(SkdIrb* irb) {
	SKDIROperand cid = skd_ir_literal((SKDUint32)SKD_IR_CONTEXT_WORKGROUPTHREADINDEX);
	return irb_encode(skd_ir_build_value(&irb->builder, SKD_IR_INPUT, &SKD_TYPE_U32, &cid, 1));
}

static SKDOperator irb_to_operator(uint32_t op) {
	switch (op) {
	case SKD_IRB_OP_ADD:  return SKD_OPERATOR_ADD;
	case SKD_IRB_OP_SUB:  return SKD_OPERATOR_SUB;
	case SKD_IRB_OP_MUL:  return SKD_OPERATOR_MUL;
	case SKD_IRB_OP_DIV:  return SKD_OPERATOR_DIV;
	case SKD_IRB_OP_REM:  return SKD_OPERATOR_MOD;
	case SKD_IRB_OP_BAND: return SKD_OPERATOR_BAND;
	case SKD_IRB_OP_BOR:  return SKD_OPERATOR_BOR;
	case SKD_IRB_OP_BXOR: return SKD_OPERATOR_BXOR;
	case SKD_IRB_OP_SHL:  return SKD_OPERATOR_LSHIFT;
	case SKD_IRB_OP_SHR:  return SKD_OPERATOR_RSHIFT;
	case SKD_IRB_OP_EQ:   return SKD_OPERATOR_EQ;
	case SKD_IRB_OP_NEQ:  return SKD_OPERATOR_NE;
	case SKD_IRB_OP_LT:   return SKD_OPERATOR_LT;
	case SKD_IRB_OP_LEQ:  return SKD_OPERATOR_LEQ;
	case SKD_IRB_OP_GT:   return SKD_OPERATOR_GT;
	case SKD_IRB_OP_GEQ:  return SKD_OPERATOR_GEQ;
	case SKD_IRB_OP_LAND: return SKD_OPERATOR_LAND;
	case SKD_IRB_OP_LOR:  return SKD_OPERATOR_LOR;
	case SKD_IRB_OP_NEG:  return SKD_OPERATOR_SUB;
	case SKD_IRB_OP_NOT:  return SKD_OPERATOR_LNOT;
	case SKD_IRB_OP_BNOT: return SKD_OPERATOR_BNOT;
	default:              return SKD_OPERATOR_NONE;
	}
}

SkdIrbVal skd_irb_binary(SkdIrb* irb, uint32_t op, uint32_t operand_ty, uint32_t res_ty,
                         SkdIrbVal a, SkdIrbVal b)
{
	const SKDType* oty = irb_scalar_type(operand_ty);
	const SKDType* rty = irb_scalar_type(res_ty);
	SKDIROpcode opcode = skd_ir_pick(irb_to_operator(op), skd_type_scalar_of(oty).kind, 2);
	SKDIROperand ops[2] = { irb_decode(a), irb_decode(b) };
	if (skd_ir_names_type(opcode)) {
		return irb_encode(skd_ir_build_typed(&irb->builder, opcode, rty, oty, ops, 2));
	}
	return irb_encode(skd_ir_build_value(&irb->builder, opcode, rty, ops, 2));
}

SkdIrbVal skd_irb_unary(SkdIrb* irb, uint32_t op, uint32_t operand_ty, uint32_t res_ty,
                        SkdIrbVal a)
{
	const SKDType* oty = irb_scalar_type(operand_ty);
	const SKDType* rty = irb_scalar_type(res_ty);
	SKDIROpcode opcode = skd_ir_pick(irb_to_operator(op), skd_type_scalar_of(oty).kind, 1);
	SKDIROperand opa = irb_decode(a);
	if (skd_ir_names_type(opcode)) {
		return irb_encode(skd_ir_build_typed(&irb->builder, opcode, rty, oty, &opa, 1));
	}
	return irb_encode(skd_ir_build_value(&irb->builder, opcode, rty, &opa, 1));
}

SkdIrbVal skd_irb_convert(SkdIrb* irb, SkdIrbVal val, uint32_t from_ty, uint32_t to_ty) {
	if (from_ty == to_ty) return val;
	return irb_encode(skd_ir_build_convert(&irb->builder, irb_decode(val),
	                                       irb_scalar_type(from_ty), irb_scalar_type(to_ty)));
}

SkdIrbVal skd_irb_call(SkdIrb* irb, int32_t fn_id, const SkdIrbVal* args, size_t n_args, uint32_t ret_ty) {
	SKDIROperand ops[32];
	size_t count = n_args < 31 ? n_args : 31;
	ops[0] = skd_ir_literal((SKDUint32)fn_id);
	for (size_t i = 0; i < count; i++) {
		ops[i + 1] = irb_decode(args[i]);
	}
	const SKDType* rty = irb_scalar_type(ret_ty);
	if (ret_ty == SKD_IRB_VOID) {
		skd_ir_build(&irb->builder, SKD_IR_CALL, ops, (SKDUint32)(count + 1), SKD_NULLPTR, 0);
		return 0;
	}
	SKDIRInst* inst = skd_ir_build(&irb->builder, SKD_IR_CALL, ops, (SKDUint32)(count + 1), &rty, 1);
	return irb_encode(skd_ir_value(skd_ir_result(inst)));
}

uint32_t skd_irb_if_begin(SkdIrb* irb, SkdIrbVal cond_b32) {
	SKDUint32 then_blk = skd_ir_build_if(&irb->builder, irb_decode(cond_b32), SKD_IR_SCOPE_THREAD);
	skd_ir_block_begin(&irb->builder, then_blk);
	return then_blk;
}

void skd_irb_if_else(SkdIrb* irb, uint32_t if_base) {
	skd_ir_block_end(&irb->builder);
	skd_ir_block_begin(&irb->builder, if_base + 1);
}

void skd_irb_if_end(SkdIrb* irb) {
	skd_ir_block_end(&irb->builder);
}

void skd_irb_yield(SkdIrb* irb) {
	skd_ir_build_terminator(&irb->builder, SKD_IR_YIELD, SKD_NULLPTR, 0);
}

uint32_t skd_irb_loop_begin(SkdIrb* irb) {
	SKDUint32 body_blk = skd_ir_build_loop(&irb->builder, SKD_IR_SCOPE_THREAD);
	skd_ir_block_begin(&irb->builder, body_blk);
	return body_blk;
}

void skd_irb_loop_end(SkdIrb* irb) {
	skd_ir_block_end(&irb->builder);
}

void skd_irb_break(SkdIrb* irb, uint32_t edge) {
	(void)edge;
	skd_ir_build_terminator(&irb->builder, SKD_IR_BREAK, SKD_NULLPTR, 0);
}

void skd_irb_continue(SkdIrb* irb, uint32_t edge) {
	(void)edge;
	skd_ir_build_terminator(&irb->builder, SKD_IR_CONTINUE, SKD_NULLPTR, 0);
}

void skd_irb_return(SkdIrb* irb, int has_val, SkdIrbVal val) {
	if (has_val) {
		SKDIROperand op = irb_decode(val);
		skd_ir_build_terminator(&irb->builder, SKD_IR_RETURN, &op, 1);
	} else {
		skd_ir_build_terminator(&irb->builder, SKD_IR_RETURN, SKD_NULLPTR, 0);
	}
}

static SKDLength irb_cstr_len(const char* s) {
	SKDLength n = 0;
	while (s && s[n]) n++;
	return n;
}

static void irb_emit_backend_blob(SkdIrb* irb, const SKDIRModule* module,
                                  SKDString entry_name, const char* target_cstr,
                                  int optimize, SkdBlobCb cb, void* udata)
{
	if (!cb) return;
	SKDIRModule clone;
	skd_ir_module_init(&clone, &irb->sess.ctx);
	SKDStatus st = skd_ir_module_clone(&clone, module, &irb->sess.ctx);
	if (st == SKD_STATUS_OK) {
		SKDBufferStream out;
		skd_buffer_stream_init(&out, SKD_NULLPTR, &SHIM_ALLOCATOR);
		SKDGenOptions gopts = skd_gen_default_options();
		gopts.target = skd_string_make((const SKDUint8*)target_cstr, irb_cstr_len(target_cstr));
		gopts.entry = entry_name;
		gopts.opt = optimize ? SKD_OPT_ALL : 0;
		st = skd_gen(&gopts, &clone, &out.stream, &irb->sess.ctx);
		SKDString bytes = skd_string_make(SKD_NULLPTR, 0);
		if (st == SKD_STATUS_OK && skd_buffer_stream_result(&out, &bytes) == SKD_STATUS_OK) {
			cb(udata,
			   (const char*)skd_slice_data(entry_name), (size_t)skd_string_length(entry_name),
			   target_cstr,
			   skd_slice_data(bytes), (size_t)skd_string_length(bytes));
		}
		skd_buffer_stream_fini(&out);
	}
	skd_ir_module_fini(&clone);
}

int skd_irb_finish_and_compile(
    SkdIrb* irb,
    int optimize,
    int emit_native_backends,
    SkdTextCb ir_cb,
    SkdSpvCb spv_cb,
    SkdBlobCb native_cb,
    SkdFnCb fn_cb,
    void* udata)
{
	if (!irb) return 1;
	SKDStatus st = SKD_STATUS_OK;
	if (!irb->finished) {
		st = skd_ir_builder_finish(&irb->builder);
		irb->finished = true;
	}
	if (st == SKD_STATUS_OK) {
		st = skd_ir_verify(&irb->module, &irb->sess.ctx);
	}

	// Report pure VM-callable functions before skd_opt inlines/DCEs them
	if (st == SKD_STATUS_OK && fn_cb) {
		for (SKDLength i = 0; i < skd_slice_length(irb->module.functions); i++) {
			const SKDIRFunction* fn = skd_slice_load(irb->module.functions, i);
			if (!fn || fn->stage != SKD_IR_STAGE_NONE || !skd_ir_body(fn)) continue;
			const SKDType* sig_ty = fn->symbol.type;
			if (!sig_ty || sig_ty->kind != SKD_TYPE_KIND_SIG) continue;
			const SKDTypeSig* sig = skd_type_as_sig(sig_ty);
			if (!sig->result || skd_type_is_void(sig->result)) continue;
			SKDTypes params = skd_type_params_(sig);
			SKDBufferStream js;
			skd_buffer_stream_init(&js, SKD_NULLPTR, &SHIM_ALLOCATOR);
			skd_stream_print(&js.stream, SKD_STRING("{\"name\":"));
			json_write_escaped(&js.stream, fn->symbol.name);
			skd_stream_print(&js.stream, SKD_STRING(",\"params\":["));
			for (SKDLength p = 0; p < skd_slice_length(params); p++) {
				if (p > 0) skd_stream_write(&js.stream, ",", 1);
				const SKDType* pt = skd_slice_load(params, p);
				skd_stream_print(&js.stream, SKD_STRING("{\"type\":"));
				json_write_type_name(&js.stream, pt);
				skd_fmt(&js.stream, ",\"lanes\":{}", (SKDUint64)skd_const_count(pt));
				skd_stream_write(&js.stream, "}", 1);
			}
			skd_stream_print(&js.stream, SKD_STRING("],\"ret\":"));
			json_write_type_name(&js.stream, sig->result);
			skd_stream_write(&js.stream, "}", 1);
			SKDString jstr;
			if (skd_buffer_stream_result(&js, &jstr) == SKD_STATUS_OK) {
				fn_cb(udata, (const char*)skd_slice_data(jstr), (size_t)skd_string_length(jstr));
			}
			skd_buffer_stream_fini(&js);
		}
	}

	if (st == SKD_STATUS_OK && optimize) {
		st = skd_opt(SKD_NULLPTR, &irb->module, SKD_NULLPTR, &irb->sess.ctx);
	}

	// Print the verified & optimized Shokado IR disassembly!
	if (st == SKD_STATUS_OK && ir_cb) {
		SKDBufferStream ir_out;
		skd_buffer_stream_init(&ir_out, SKD_NULLPTR, &SHIM_ALLOCATOR);
		skd_ir_print(&ir_out.stream, &irb->module);
		SKDString ir_str;
		if (skd_buffer_stream_result(&ir_out, &ir_str) == SKD_STATUS_OK) {
			ir_cb(udata, (const char*)skd_slice_data(ir_str), (size_t)skd_string_length(ir_str));
		}
		skd_buffer_stream_fini(&ir_out);
	}

	if (st == SKD_STATUS_OK) {
		SKDBufferStream globals_meta;
		skd_buffer_stream_init(&globals_meta, SKD_NULLPTR, &SHIM_ALLOCATOR);
		write_globals_meta_json(&globals_meta.stream, &irb->module);
		SKDString gmeta_str = SKD_STRING("[]");
		skd_buffer_stream_result(&globals_meta, &gmeta_str);

		for (SKDLength i = 0; i < skd_slice_length(irb->module.functions); i++) {
			const SKDIRFunction* fn = skd_slice_load(irb->module.functions, i);
			if (!fn || fn->stage == SKD_IR_STAGE_NONE || !skd_ir_body(fn)) continue;

			SKDIRModule clone;
			skd_ir_module_init(&clone, &irb->sess.ctx);
			SKDStatus cst = skd_ir_module_clone(&clone, &irb->module, &irb->sess.ctx);
			if (cst != SKD_STATUS_OK) {
				skd_ir_module_fini(&clone);
				st = cst;
				break;
			}
			SKDBufferStream spv_out;
			skd_buffer_stream_init(&spv_out, SKD_NULLPTR, &SHIM_ALLOCATOR);
			SKDGenOptions gopts = skd_gen_default_options();
			gopts.target = SKD_STRING("spirv");
			gopts.environment = SKD_STRING("vulkan1.0");
			gopts.entry = fn->symbol.name;
			gopts.opt = optimize ? SKD_OPT_ALL : 0;

			cst = skd_gen(&gopts, &clone, &spv_out.stream, &irb->sess.ctx);
			SKDString spv_bytes = skd_string_make(SKD_NULLPTR, 0);
			if (cst == SKD_STATUS_OK) {
				cst = skd_buffer_stream_result(&spv_out, &spv_bytes);
			}
			if (cst == SKD_STATUS_OK && spv_cb) {
				spv_cb(
					udata,
					(const char*)skd_slice_data(fn->symbol.name),
					(size_t)skd_string_length(fn->symbol.name),
					stage_name(fn->stage),
					fn->workgroup[0], fn->workgroup[1], fn->workgroup[2],
					(const char*)skd_slice_data(gmeta_str), (size_t)skd_string_length(gmeta_str),
					skd_slice_data(spv_bytes), (size_t)skd_string_length(spv_bytes)
				);
			} else if (cst != SKD_STATUS_OK) {
				st = cst;
			}
			skd_buffer_stream_fini(&spv_out);
			skd_ir_module_fini(&clone);

#ifndef SKD_WASM_SLIM
			if (st == SKD_STATUS_OK && emit_native_backends && native_cb) {
				irb_emit_backend_blob(irb, &irb->module, fn->symbol.name, "air", optimize, native_cb, udata);
				irb_emit_backend_blob(irb, &irb->module, fn->symbol.name, "dxil", optimize, native_cb, udata);
			}
#else
			(void)emit_native_backends;
			(void)native_cb;
#endif
			if (st != SKD_STATUS_OK) break;
		}
		skd_buffer_stream_fini(&globals_meta);
	}

	return (st == SKD_STATUS_OK && irb->sess.report_ctx.error_count == 0) ? 0 : 1;
}

int skd_irb_finish_and_eval_vm(
    SkdIrb* irb,
    const char* fn_name, size_t fn_name_len,
    const uint64_t* arg_lanes,
    const uint8_t* arg_kinds,
    size_t n_arg_lanes,
    uint64_t step_limit,
    SkdEvalCb eval_cb,
    void* udata)
{
	if (!irb) return 1;
	SKDStatus st = SKD_STATUS_OK;
	if (!irb->finished) {
		st = skd_ir_builder_finish(&irb->builder);
		irb->finished = true;
	}
	if (st == SKD_STATUS_OK) {
		st = skd_ir_verify(&irb->module, &irb->sess.ctx);
	}
	SKDString target = skd_string_make((const SKDUint8*)fn_name, (SKDLength)fn_name_len);
	SKDUint32 fn_idx = 0xffffffffu;
	if (st == SKD_STATUS_OK) {
		for (SKDLength i = 0; i < skd_slice_length(irb->module.functions); i++) {
			const SKDIRFunction* fn = skd_slice_load(irb->module.functions, i);
			if (fn && skd_ir_body(fn) && skd_string_equal(fn->symbol.name, target)) {
				fn_idx = (SKDUint32)i;
				break;
			}
		}
		if (fn_idx == 0xffffffffu) {
			skd_report(&irb->sess.ctx, skd_diagnostic_bare(SKD_STATUS_NOT_FOUND),
			           "function '{}' not found in lowered Mimas IR", target);
			st = SKD_STATUS_NOT_FOUND;
		}
	}
	if (st == SKD_STATUS_OK) {
		const SKDIRFunction* fn = skd_slice_load(irb->module.functions, fn_idx);
		const SKDTypeSig* sig = skd_type_as_sig(fn->symbol.type);
		const SKDTypes params = skd_type_params_(sig);
		const SKDLength n_params = skd_slice_length(params);

		SKDArena arg_arena;
		skd_arena_init(&arg_arena, &SHIM_ALLOCATOR, 0);
		SKDConst* args = n_params > 0
			? SKD_ALLOC_ARRAY(&irb->sess.ctx, &arg_arena.allocator, SKDConst, n_params, true)
			: SKD_NULLPTR;

		size_t in_cursor = 0;
		SKDBool args_ok = true;
		for (SKDLength p = 0; p < n_params; p++) {
			const SKDType* pt = skd_slice_load(params, p);
			if (!skd_const_init(&irb->sess.ctx, &args[p], &arg_arena.allocator, pt)) {
				args_ok = false;
				break;
			}
			SKDLength out_cursor = 0;
			if (!fill_const_lanes(pt, arg_lanes, arg_kinds, n_arg_lanes, &in_cursor,
			                      skd_slice_data(args[p].values), &out_cursor))
			{
				args_ok = false;
				break;
			}
		}
		SKDConst result;
		skd_memory_fill(&result, 0, sizeof result);
		if (args_ok && sig->result && !skd_type_is_void(sig->result)) {
			if (!skd_const_init(&irb->sess.ctx, &result, &arg_arena.allocator, sig->result)) {
				args_ok = false;
			}
		}
		if (!args_ok) {
			st = SKD_STATUS_INVALID;
		} else {
			SKDEvalOptions eopts = irb->sess.eval_opts;
			if (step_limit > 0) eopts.steps = step_limit;
			SKDEval evaluator;
			skd_eval_init(&eopts, &evaluator, &irb->sess.ctx);
			skd_eval_acquire(&evaluator);
			const SKDUint64 start_steps = evaluator.steps;
			st = skd_eval_call(&evaluator, &irb->module, fn_idx, args, &result, SKD_LOCATION_NONE);
			const SKDUint64 used_steps = start_steps >= evaluator.steps ? (start_steps - evaluator.steps) : 0;
			if (st == SKD_STATUS_OK && eval_cb) {
				SKDBufferStream val_js, ty_buf;
				skd_buffer_stream_init(&val_js, SKD_NULLPTR, &SHIM_ALLOCATOR);
				skd_buffer_stream_init(&ty_buf, SKD_NULLPTR, &SHIM_ALLOCATOR);
				SKDLength idx = 0;
				json_write_const_value(&val_js.stream, sig->result, skd_slice_data(result.values), &idx);
				skd_type_print(&ty_buf.stream, sig->result);
				SKDString vstr, tstr;
				if (skd_buffer_stream_result(&val_js, &vstr) == SKD_STATUS_OK &&
				    skd_buffer_stream_result(&ty_buf, &tstr) == SKD_STATUS_OK)
				{
					eval_cb(udata, 1,
					        (const char*)skd_slice_data(vstr), (size_t)skd_string_length(vstr),
					        (const char*)skd_slice_data(tstr), (size_t)skd_string_length(tstr),
					        used_steps);
				}
				skd_buffer_stream_fini(&val_js);
				skd_buffer_stream_fini(&ty_buf);
			}
			skd_eval_release(&evaluator);
			skd_eval_fini(&evaluator);
		}
		skd_arena_fini(&arg_arena);
	}
	return (st == SKD_STATUS_OK && irb->sess.report_ctx.error_count == 0) ? 0 : 1;
}
