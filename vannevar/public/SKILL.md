# Lina & `.memex` Pages — Single-File LLM Skill

> **Vannevar Memex & Lina:** **Lina** (`.lina`) is the statically typed language powering executable **Memex** (`.memex`) documents from [Vannevar](https://vannevar.tech/).

> **Lina is the lingua franca of this repo.** Write ALL new scripts, tools, tests, E2E checks, probes, and app logic in **Lina (`.lina` / `.memex`)**. NEVER write new `.js`, `.mjs`, `.cjs`, or `.ts` scripts or tests (use `tools/lib/cdp.lina` for Chrome E2E, `@test`/`check` in `.lina` for unit tests, and `host/web/memex/*.lina` + `tsgen` for browser code).

- Chrome E2E in Lina: `use "drive";` from `host/web/e2e/` (it includes `tools/lib/cdp.lina`), then `tools/lina run host/web/e2e/<suite>.lina`. `std::ws` carries the DevTools Protocol, `std::http::serve_dir` serves fixtures, so no Node.js process runs.
- Binary data is `std::bytes::Bytes`, never a `str` (a `str` is UTF-8 only): `bytes::from_list`/`to_list`, `to_hex`/`from_hex`, `to_base64`/`from_base64`, `b.slice(a, z)`, `b.find(needle, from)`, `bytes::join([..])`, `b.read_u32_le(off)!` / `bytes::u32_le(v)!` framing. `fs::read_bytes`/`write_bytes`/`read_range(path, off, len)`, `http::get_bytes(url, ["Range: bytes=0-7"])!` (status, lower-case headers, `body: Bytes`; `serve_dir` answers `206`, `http::served` logs each request), `process::output_bytes(cmd, args, stdin)` and `.stdout("bytes")` + `child.read_stdout_bytes(ms)` for binary pipes, `crypto::blake3_bytes`/`blake3_file`/`blake3_group_cvs`, `archive::gzip_*`/`zstd_*`.
- `lina run` resolves `use "./path";` to a file relative to the including file (`lina.use.file`).
- Ratchet 7 (`no-new-js-ts`, `tools/memex bg ratchets`) fails on a hand-written `.js`/`.mjs`/`.cjs`/`.ts`/`.tsx` file outside the shrinking `tools/js-ts-ceiling.txt`.

## 1. Quick-Start Syntax (Lina `.lina` & Executable `.memex` Pages)

### Standalone `.lina` Module

```lina
needs { inference }; // explicit effect authority (`needs {}` = pure module)
use std::inference;

// Typed dimensional quantities (`dims.rs`), exact decimals (`dec<unit>`), and fixed-size arrays `[T; n]`
let power = 25kW;
let energy = power * 4h; // 100kWh (dimensions checked statically)
let tariff: dec<usd/kWh> = 0.24usd/kWh;
let billed: dec<kWh> = 100kWh;
let cost = tariff * billed; // 24.00usd (exact decimal, no float cent drift)
let grid: [int; 3] = [10, 20, 30];

// Contracts: `where` preconditions + `ensures` postconditions (with implicit `result`)
fn clamp_nonneg(x: int) -> int ensures result >= 0 {
    if x < 0 { -x } else { x } // statically discharged by linear-interval analysis
}

// Deterministic offline testing of the `inference` effect (zero network calls)
let summary = with inference = ["ok"] {
    inference::complete("summarize contract status")
};

// Live inline verification
check clamp_nonneg(-7) == 7;
check energy == 100kWh;
check cost == 24.00usd;
check summary == "ok";
```

### Executable `.memex` Page (Typst Prose + `data` Table + `lina` + `Draw` / `#fig` Figure)

A `.memex` file mixes bare Typst prose (`= Title`, `== Heading`, `#m.<binding>` interpolation, `#fig("<binding>", height: 110pt)` inline figures) with fenced cards (`data`, `widget`, `lina`). Every `data` card declares its table name on line 1 and CSV or whitespace-aligned headers on line 2; its columns bind directly as lists (or load typed structs via `data("name")!.rows()!`). To draw a live vector figure, implement `Draw` (`fn draw(self) -> [Img]`) on a struct or bind a `[Img]` list to a top-level `let`, then mount it in prose with `#fig("<name>")` (`program.picture`, `prose.fig`); implement `Respond` (`fn respond(self, ev: LitEv) -> Self`) for interactive `Img::Poke` regions.

````memex
= Microgrid Summary

Peak array rating is #m.array_peak across #m.circuit.len() circuits.
Daily avoided cost is #m.daily_cost.

#fig("chart", height: 110pt)

```data
loads
circuit,watts,hours
fridge,150,24
lights,120,5
```

```lina
fn surplus_wh(gen: int, load: int) -> int ensures result >= 0 {
    if gen > load { gen - load } else { 0 }
}

let array_peak = 400W * 10.0; // 4kW
let total_wh = sum([watts[i] * hours[i] for i in 0..circuit.len()]);
let rate: dec<usd/kWh> = 0.25usd/kWh;
let daily_kwh: dec<kWh> = 20kWh;
let daily_cost = (rate * daily_kwh).round(2);

struct LoadBars { title: str }
impl Draw for LoadBars {
    fn draw(self) -> [Img] {
        let kids: [Img] = [
            Img::Rect { x = 0px, y = 0px, w = 320px, h = 90px, fill = "#faf8f5", stroke = "#d6d1c4", stroke_w = 1px },
            Img::Text { x = 12px, y = 20px, text = self.title, size = 12px, fill = "#1c1917" },
        ];
        for i in 0..circuit.len() {
            let y = (34.0 + i.to_float() * 22.0) * 1px;
            let bw = ((watts[i] * hours[i]).to_float() / 3600.0 * 180.0) * 1px;
            kids.push(Img::Text { x = 12px, y = y + 12px, text = circuit[i], size = 11px, fill = "#44403c" });
            kids.push(Img::Rect { x = 90px, y = y, w = bw, h = 14px, fill = "#d97706", stroke = "", stroke_w = 0px });
        }
        kids
    }
}

let chart = LoadBars { title = "Daily Loads (Wh)" };

check array_peak == 4kW;
check total_wh == 4200;
check surplus_wh(20000, total_wh) == 15800;
check daily_cost == 5.00usd;
check chart.draw().len() == 2 + 2 * circuit.len();
```
````

### Core Language Rules to Remember
- **Statements & Checks:** Statements and top-level `check <bool_expr>;` lines end with `;`; the final expression in a block (without `;`) is its yielded value (`lina.block.semicolon`). Checks run automatically under `tools/lina run` and `tools/memex page check`.
- **Division:** `/` always returns `float`. Use `div` or `÷` for integer floor division (`lina.num.div`). Use `≈` (ASCII `~=`) for approximate float equality.
- **Numbers, Units & Exact Decimals:** No silent int/float coercion (`.to_float()`, `.to_int()`). Physical quantities (`12m`, `3.5s`, `25kW`, `100kWh`, `12px`) are checked by `dims.rs` (`lina.unit.dimension`). Annotate decimal currency or quantities explicitly with `dec` / `dec<usd>` / `dec<usd/kWh>`; mixing a `dec` quantity with a `float` quantity in arithmetic is a compile error (`lina.dec.units`).
- **Optionals & Unions:** `T?` is `T | null`; unwrap with `??` default or `?` propagation. Match arms are checked for exhaustiveness (`lina.union.exhaustive`).
- **Contracts (`where` + `ensures`):** `where` gates entry; `ensures` checks `result` on every return path — statically discharged when decidable, checked with `Arbitrary` counterexamples during `tools/lina check`, and trapped with `LocatedRtErr` + backtrace + `spec_ref` at runtime (`lina.contract.ensures`).
- **Effects (`Fx`):** `{doc, net, rng, yield, io, time, inference}`. Inferred transitively across call graphs and pacts (`lina.fx.infer`). Pure pages (`needs {}`) and `const` items reject effectful calls. Scope deterministic test handlers with `with rng = 42 { ... }` or `with inference = [...] { ... }` (`lina.fx.with`, `lina.fx.inference`).
- **Pacts & Laws:** Define `pact Name { fn op(self) -> Self; check |x| ... }` and `impl Name for T { ... }`; laws auto-test via `Arbitrary` + shrinking (`lina.pact.law`).
- **`.memex` Cards & Drawable Figures:** Combine Typst prose (`#m.<binding>`, `#fig("<binding>")`), `data` tables, `widget` controls, `lina` code blocks, `check` lines, `query { }` relational frames, and drawable bindings (`impl Draw` or top-level `[Img]` with `Img::Rect`, `Img::Text`, `Img::Line`, `Img::Ellipse`, `Img::Dashed`, `Img::Group`, `Img::Poke` using `px` units) in one executable printable document (`program.picture`, `program.picture.scene`, `prose.fig`).

## 2. Agent CLI, Structured JSON Diagnostics & Self-Repair Loop

In a repo checkout, invoke the worktree-first Lina CLI via `tools/lina` (or `tools/memex lina`; use bare `lina` if installed on `PATH`):

- `tools/lina check --json <file.lina>` (or `--format json`): emits `{ ok, error_count, warning_count, lines_parsed, diagnostics: [{ code, severity, span, message, rationale, spec_ref, suggested_fix }] }` (`lina.diag.json`).
- `tools/lina run <file.lina> -- [args...]`: runs a `.lina` script and executes all `check` items; prints deterministic op count.
- `tools/memex page check --json <file.memex>`: headless `.memex` compiler & check runner emitting structured diagnostics (`{ ok, error_count, warning_count, lines_parsed, diagnostics: [{ code, severity, span, message, rationale, spec_ref, suggested_fix }], checks_passed, checks_total, ops, summary }`) matching `tools/lina check --json` (works on any file path without booting Chrome; omit `--json` for the raw check report).
- `tools/memex page env <file.memex>` / `tools/memex page typeset <file.memex> --card 0` / `tools/memex page source <file.memex>`: inspect top-level `#m.*` / `#fig(...)` bindings, bake Typst prose cards, or print exact spliced Lina source.
- `tools/memex tracey <req.id>`: print the full specification body, implementation locations, and verify tests for any `#r(...)` `spec_ref`.
- `tools/memex test --affected [--include-e2e] [--dry-run --json]`: runs only the tests and checks your diff reaches through the build graph (against `origin/master`, plus uncommitted and untracked files). Run it instead of guessing which tests to run; add `--include-e2e` after UI or sync edits.
- `tools/memex list` / `tools/memex find <words>`: browse all repo tasks registered in `tools/memex-cli.memex`.
- `tools/memex skill-export [--check] [--json]`: regenerates (or verifies) `vannevar/public/SKILL.md` and `vannevar/public/llms.txt` directly from the rule pages and `lina/crates/library/src/`.

### Agent Self-Repair Loop
1. Run `tools/lina check --json <file.lina>` (for `.lina` modules) or `tools/memex page check --json <file.memex>` (for `.memex` pages).
2. On any diagnostic (`ok: false`), read `code`, `span`, `message`, `rationale`, `spec_ref`, and `suggested_fix`.
3. Run `tools/memex tracey <spec_ref>` whenever a rule needs deeper semantics.
4. Apply the fix and re-run `tools/lina check --json` + `tools/lina run` (or `tools/memex page check --json` + `tools/memex page env`) until `ok: true` and all checks pass.

## 3. Standard Library Surface (Auto-Extracted from `lina/crates/library/src/`)

- **Prelude natives (14):** `filled, print [io], warn [io], panic, todo, unimplemented, echo, sum, avg, count, sum_by, avg_by, count_by, dbg [io]`
- **Shipped `.lina` pacts & types (112):** `pact Approx, pact Arbitrary, struct Columns, struct Dual, struct Dsu, struct Checkpoint, struct RollbackDsu, struct Entity, struct Res, struct Events, struct View, struct Cell, struct World, struct WorldView, struct Cmd, struct Slot, struct Column, struct Node, struct SystemDesc, struct Edge, struct Schedule, struct Request, struct Graph, struct Plan, struct Run, struct StepResult, struct Loan, struct Frame, struct Mark, struct Scene, struct Anchor, pact AbelianGroup, struct Stream, struct Post, struct Posts, struct Tally, struct Integrator, struct Differentiator, struct Delayer, struct Linear, struct ZMap, struct ZFilter, struct ZFlatMap, struct ZJoin, struct ZDistinct, struct ZGroupSum, struct ZFixpoint, struct LogRecord, pact Log, struct MemLog, struct HostLog, struct ModuleRow, struct FnRow, struct TypeRow, struct FieldRow, struct CallRow, struct EffectRow, struct AttrRow, struct MachineRow, struct MachineMemberRow, struct Meta, struct Rule, struct Finding, pact Show, enum ZipPolicy, pact Iter, pact Ord, struct Range, pact Add, pact Sub, pact Mul, pact Div, pact Rem, pact Neg, pact Pow, pact Callable, enum Relation, enum Predicate, struct Scoped, struct Metric, pact Face, struct Props, struct BoxModel, pact Cyclic, enum Ordering, enum Sign, enum Rounding, enum Either, enum ControlFlow, enum Side, enum Corner, enum Align, enum Orientation, enum Cardinal, enum Compass, enum Turn, enum FillRule, enum SortDir, enum NullsOrder, enum JoinKind, enum Bound, enum DiffOp, enum HttpMethod, enum Endian, enum Os, enum Arch, enum FileKind, enum PaperSize, enum PageOrientation, enum PitchClass, enum Accidental, enum MoonPhase`

| Module | Effects | Natives |
|---|---|---|
| `std::actor` | `pure` | `spawn, is_alive, send_text, recv_text, charge_reductions, crash, monitor, advance_virtual_ms, now_ms, heap_live_bytes, backend_count` |
| `std::archive` | `io` | `zip_list [io], zip_read [io], zip_read_text [io], zip_write [io], zstd_decompress, zstd_compress, gzip_compress, gzip_decompress` |
| `std::bits` | `pure` | `wrapping_add, wrapping_sub, wrapping_mul, wrapping_neg, ushr, shl, rotl, rotr, ctz, clz, popcnt, bswap, bit_reverse, mul_wide_lo, mul_wide_hi, mul_wide, add_carry, sub_borrow, f64_to_bits, f64_from_bits, f32_to_bits, f32_from_bits` |
| `std::bytes` | `pure` | `from_utf8, to_utf8, to_utf8_lossy, from_list, to_list, zeros, len, get, index, slice, concat, join, find, starts_with, ends_with, patch, to_hex, from_hex, to_base64, from_base64, read_u16_le, read_u16_be, read_u32_le, read_u32_be, read_i32_le, read_u64_le, read_u64_be, read_i64_le, read_f32_le, read_f64_le, write_u32_le, u16_le, u32_le, u32_be, u64_le, u64_be, i64_le, f32_le, f64_le, view_offset, view_len, backing_len, shares_backing, bit_has_bits, bit_eq_int, bit_eq_utf8, bit_is_utf8, bit_is_utf8_rest, bit_extract_int, bit_extract_float, bit_extract_utf8, bit_extract_utf8_rest, bit_extract_bytes, bit_extract_rest, bit_read_int, bit_read_float, bit_read_utf8, bit_pack_int, bit_pack_int_checked, bit_pack_float, bit_pack_float_checked, bit_pack_utf8, bit_pack_bytes, bit_build, bit_append_int, bit_append_bytes` |
| `std` | `io` | `empty_bytes_tree, from_bytes_fn, from_str_bytes_fn, bytes_tree_from_list, concat_bytes_trees, bytes_tree_append, bytes_tree_prepend, bytes_tree_append_bytes, bytes_tree_prepend_bytes, bytes_tree_append_str, bytes_tree_prepend_str, bytes_tree_byte_size, bytes_tree_chunk_count, bytes_tree_is_empty, bytes_tree_to_bytes, bytes_tree_flatten_to_iovecs, empty_string_tree, from_str_fn, string_tree_from_list, concat_string_trees, string_tree_append, string_tree_prepend, string_tree_append_str, string_tree_prepend_str, string_tree_byte_size, string_tree_chunk_count, string_tree_is_empty, string_tree_to_str, string_tree_to_bytes_tree, now [io], parse_moment, from_unix_seconds, from_unix_ms, unix_seconds, unix_ms, nanosecond, iso, in_zone, wall_time, shift_ns, after, since, parse_wall, local_iso, add_days, resolve, wall_month, wall_weekday, wall_quarter, wall_meridiem, wall_season, path_new, path_here [io], path_cwd [io], path_home [io], path_temp [io], path_mkdtemp [io], path_parent, path_name, path_stem, path_suffix, path_with_name, path_with_suffix, path_is_absolute, path_relative_to, path_to_string, path_resolve [io], path_exists [io], path_is_file [io], path_is_dir [io], path_read_text [io], path_write_text [io], path_append_text [io], path_copy_to [io], path_mtime_ms [io], path_size [io], path_read_base64 [io], path_sha256 [io], path_mkdir [io], path_remove [io], path_list_dir [io], path_glob_static [io], path_glob [io], path_lines [io], path_grep [io], path_sed [io], path_sed_first [io], path_lock_exclusive [io], path_try_lock_exclusive [io], path_try_lock_shared [io], lock_unlock [io], parse_uuid, uuid_text, v4 [io], v7 [io], to_ulid, from_ulid, parse_decimal, decimal_text, fixed, sqlite_open [io], sqlite_open_rw [io], sqlite_memory, sqlite_from_bytes, sqlite_tables, sqlite_schema, sqlite_indexes, sqlite_foreign_keys, sqlite_query, sqlite_query_one, sqlite_scalar, sqlite_exec, sqlite_exec_batch, sqlite_to_bytes, sqlite_is_read_only, sqlite_path, sqlite_close, sqlval_as_int, sqlval_as_float, sqlval_as_str, sqlval_as_blob, sqlval_as_hex, sqlval_blob_len, sqlval_is_null, sqlval_int_or, sqlval_float_or, sqlval_str_or, sqlval_blob_or, sqlval_to_string` |
| `std::vm` | `io` | `options, run_source [io], run_file [io]` |
| `std::cli` | `io` | `parse [io], parse_with [io], parse_or_exit [io], to_args, help, schema` |
| `colrow` | `pure` | `new, t, arr, dot, len, norm, dist, lerp, neg, outer, inner, other, name` |
| `std::crypto` | `io` | `sha256, hmac_sha256, hex_encode, hex_decode, base64_encode, base64_decode, constant_time_eq, sha256_bytes, blake3_bytes, blake3_file [io], blake3_group_cvs, random_bytes, pbkdf2_sha256, aes_gcm_encrypt, aes_gcm_decrypt, ed25519_public_key, ed25519_sign, ed25519_verify` |
| `std::darkly` | `io` | `width, height, open [io]` |
| `std::polars` | `io` | `col, n, filter, select, sort, select_names, arrange, mutate, distinct, drop_nulls, head, tail, take, slice, rename, col_names, pull, row, rows, pull_as, schema, group_by, agg, join, pivot, alias, shift, diff, to_dataframe, from_csv, from_json, lit, when, is_null, is_not_null, fill_null, unpivot, str_to_upper, str_to_lower, str_contains, str_starts_with, str_ends_with, str_len, cast, is_in, to_datetime, dt_epoch_ms, dt_strftime, dt_truncate, dt_round, list_len, list_get, explode, added, removed, size, item, union, intersect, uplus, unweighted, as_set, integrate, delay, differentiate, weighted, counts, expand, weights_as, contains, natural_join, dot, rdot, changes, from_parquet [io], to_parquet [io], from_xlsx [io], to_xlsx [io]` |
| `std::debug` | `pure` | `caller_line, srcfile` |
| `std::fmt` | `pure` | `spec` |
| `std::fs` | `io` | `read [io], write [io], read_bytes [io], write_bytes [io], append_bytes [io], read_range [io], size [io], write_base64 [io], remove [io], rename [io], remove_dir [io], make_dir [io], list_dir [io], walk [io], cwd [io], exists [io], is_dir [io], is_file [io], realpath [io], mkdtemp [io], lock_exclusive [io], try_lock_exclusive [io], try_lock_shared [io], sha256, sha256_manifest [io]` |
| `std::http` | `net, io` | `get_bytes [net], request_bytes [net], get [net], post [net], request [net], get_text [net], serve_dir [net, io], served [net], stop [net], listen [net], accept [net], reply [net], stream [net], send [net], flush [net], finish [net], unlisten [net]` |
| `std::inference` | `inference, net` | `complete [inference], complete_with [inference], complete_json [inference], connect_openai [inference, net], disconnect_backend [inference], has_live_backend, replay_responses [inference], replay_map [inference], recorded_prompts [inference], clear_handler [inference]` |
| `interval` | `pure` | `tol, pm, within, span, of, exact, width, contains, rapprox, sample, pow, exp, ln, sqrt, min, max, overlaps` |
| `iso` | `pure` | `iso, lens, un, deep_clone, under, at` |
| `std::json` | `pure` | `quote, encode, decode` |
| `std::log` | `io` | `log [io], trace [io], debug [io], info [io], warn [io], error [io], fatal [io], fallback [io], emit_default [io], enabled [io], set_level [io], level [io], set_default_level [io], default_level [io]` |
| `std::math` | `pure` | `vec2_new, vec2_from_angle, vec2_length, vec2_normalize, vec2_scale, vec2_neg, vec3_scale, vec3_neg, vec2_dot, vec2_distance, vec2_angle, vec2_lerp, vec3_length, vec3_normalize, quat_from_rotation_x, quat_from_rotation_y, quat_from_rotation_z, quat_from_axis_angle, quat_rotate_z, quat_mul, quat_conj, quat_inverse, quat_slerp, quat_angle, quat_axis, quat_rotate_vec3, vec3_new, vec3_dot, vec3_cross, vec3_distance, vec3_angle, vec3_lerp, vec2_cmul, vec2_conj, vec2_from_polar, vec2_exp` |
| `std::net` | `net` | `free_port [net], tcp_reachable [net], tcp_connect [net], tcp_connect_tls [net], tcp_write [net], tcp_read [net], tcp_close [net], tcp_listen [net], tcp_accept [net], tcp_unlisten [net], udp_bind [net], udp_send_to [net], udp_recv_from [net], udp_close [net]` |
| `std::parse` | `pure` | `from_json, from_json_strict, to_json, as_dict, as_array, as_str, as_float, get, at, str_or, float_or, int_or, bool_or` |
| `percent` | `pure` | `of, from_ratio, ratio, abs, to_str` |
| `std::process` | `io` | `opts_new, opts_cwd, opts_env, opts_detached, opts_stdin, opts_stdout, opts_stderr, run [io], output [io], output_bytes [io], run_attached [io], spawn [io], poll_events [io], child_pid [io], child_kill [io], child_try_wait [io], child_wait [io], child_write_stdin [io], child_close_stdin [io], child_write_stdin_bytes [io], child_read_stdout_bytes [io], child_read_stderr_bytes [io], kill_pid [io], group_cpu_ms [io], pid_alive [io]` |
| `std::proto` | `pure` | `decode_wire, decode_wire_hex, decode_packed_varints` |
| `std::regex` | `pure` | `new, re_is_match, re_find, re_find_all, re_captures, re_captures_all, re_replace, re_replace_all, re_split, re_source, is_match, find, find_all, captures, captures_all, replace_all, split` |
| `std::sys` | `io` | `arg [io], args [io], env [io], envs [io], exit [io], stdin [io], stdin_lines [io], pid [io], os, eprint [io], trap_signals [io], file` |
| `template` | `pure` | `of, hole, render, strings, holes, exprs, values, len, is_plain, hole_render` |
| `std::tensor` | `pure` | `tensor, zeros, ones, full, randn, eye, arange, iota, cat, stack, shape, rank, numel, reshape, t, swap_dims, permute, unsqueeze, squeeze, flatten, matmul, dot, sum, mean, sum_dim, mean_dim, max, min, argmax, relu, sigmoid, gelu, tanh, exp, log, sqrt, abs, neg, sin, cos, powf, softmax, log_softmax, slice, select, rows, unfold, argsort, topk, mask_fill, mask_where, nonzero, all, any, inf, sup, cumsum, cumprod, reverse, repeat, expand, sort, floor, ceil, round, sign, erf, to_list, item, differentiate, diff, grad_mag, laplacian, div, fft, ifft, spectrum, kron, outer, product, prod_dim` |
| `std::time` | `io` | `now_ms [io], sleep_ms [io], utc_iso [io]` |
| `std::ws` | `net` | `connect [net], send_text [net], send_binary [net], recv [net], close [net], is_open [net], listen [net], accept [net], unlisten [net]` |
| `std::zc` | `io` | `schema, schema_json, encode_rows, open_bytes, open_bytes_strict, open_bytes_evolved, open_file [io], open_file_shared [io], writer_open [io], reader_open [io], bytes_backing_kind, bytes_shares_backing, schema_name, schema_version, schema_hash_hex, schema_field_count, schema_field_names, schema_to_json, view_row_count, view_layout, view_backing_kind, view_schema_version, view_bytes_len, view_writer_field_count, view_shares_backing, view_is_null, view_get_bool, view_get_int, view_get_float, view_get_str, view_get_str_bytes, view_get_bytes, view_sum_int, view_sum_float, view_find_int, view_materialize_row, view_stats, view_close, writer_publish [io], writer_active_generation [io], writer_slot_state [io], writer_close [io], reader_snapshot [io], reader_close [io], snapshot_view, snapshot_generation, snapshot_slot, snapshot_close` |

## 4. Formal Specification Rule Index (1629 `#r(...)` Rules Auto-Extracted)

Every `spec_ref` emitted by `tools/lina check --json` cites one of these canonical rules from `spec/chapters/*.memex` and `spec/lina/language.memex`:

### Contracts & Checks (15)
- `check.line`: A check is a line (`lina/language.memex`)
- `check.world`: Checks read the top level (`lina/language.memex`)
- `check.run.fails`: A failing check fails the run (`lina/language.memex`)
- `check.contextual`: check stays an identifier (`lina/language.memex`)
- `check.spaced`: A blank makes the parenthesis a check (`lina/language.memex`)
- `check.report.call`: A failed predicate shows what it was given (`lina/language.memex`)
- `check.report.units`: A failing check says its units (`lina/language.memex`)
- `check.tape`: A failed check replays onto a tape (`lina/language.memex`)
- `check.retired`: Retired forms are errors (`lina/language.memex`)
- `check.block`: A check in a block runs where it stands (`lina/language.memex`)
- `check.block.unreached`: A block check no run reached is not reached (`lina/language.memex`)
- `check.test.impl`: @test may sit on an impl member (`lina/language.memex`)
- `check.ops`: A run's report says what it cost, in ops (`lina/language.memex`)
- `lina.contract.where`: Preconditions gate function entry (`lina/language.memex`)
- `lina.contract.ensures`: Postconditions verify function return values (`lina/language.memex`)

### Effects, Capabilities & Inference (18)
- `lina.use.page.embed`: An embed line is a host include too (`lina/language.memex`)
- `lina.use.page.target`: An include name carries a version tail (`lina/language.memex`)
- `lina.use.page.granting`: An include accepts a granting clause (`lina/language.memex`)
- `lina.use.page.grant-check`: A grant must cover what the code needs (`lina/language.memex`)
- `lina.fx.infer`: Every caller's effect set is inferred (`lina/language.memex`)
- `lina.fx.pact-call`: A pact call inherits every reachable impl's effects (`lina/language.memex`)
- `lina.fx.needs`: A page may declare its effect authority (`lina/language.memex`)
- `lina.use.page.grant-narrow`: Grants narrow, never widen (`lina/language.memex`)
- `lina.fx.with`: An effect's state may be installed for a region (`lina/language.memex`)
- `lina.fx.with.restore`: The enclosing effect state is restored (`lina/language.memex`)
- `lina.fx.with.exits`: A silent escape from a region is refused (`lina/language.memex`)
- `lina.fx.fn-needs`: A fn may declare its own effects (`lina/language.memex`)
- `lina.fx.pact-effect`: A pact in needs is an effect with a handler (`lina/language.memex`)
- `lina.fx.with-discharge`: A with region installs pact handlers (`lina/language.memex`)
- `lina.fx.mono`: A static handler compiles to direct calls (`lina/language.memex`)
- `lina.fx.grant-pact`: A grant may hand a pact to a kit (`lina/language.memex`)
- `lina.use.page.as`: A page includes a kit as a module (`lina/language.memex`)
- `lina.fx.inference`: Model inference is a tracked effect with offline replay (`lina/language.memex`)

### Diagnostics & WASI Preview 2 (2)
- `lina.diag.json`: Structured JSON diagnostics (`lina/language.memex`)
- `lina.wasm.wasi-p2`: WASM codegen exports WASI Preview 2 components (`lina/language.memex`)

### Numbers, Units & Dimensions (54)
- `lina.int.range`: Integers (`lina/language.memex`)
- `lina.int.checked`: Integer arithmetic is checked (`lina/language.memex`)
- `lina.num.promotion`: Mixed arithmetic is float (`lina/language.memex`)
- `lina.num.exponent`: Exponents ride either mantissa (`lina/language.memex`)
- `lina.num.literal`: A whole-number literal fills a float slot (`lina/language.memex`)
- `lina.num.widen`: An int widens at every float slot (`lina/language.memex`)
- `lina.num.text`: A float prints as a float literal (`lina/language.memex`)
- `lina.num.div`: Two kinds of division (`lina/language.memex`)
- `lina.num.percent`: Percent and modulo share % (`lina/language.memex`)
- `lina.num.convert`: Conversion is explicit (`lina/language.memex`)
- `lina.decl.source-order`: Reading order compares positions within one source (`lina/language.memex`)
- `lina.unit.literal`: Quantities are base-unit floats (`lina/language.memex`)
- `lina.unit.dimension`: Dimensions must agree (`lina/language.memex`)
- `lina.unit.generic`: A type parameter carries one unit (`lina/language.memex`)
- `lina.unit.generic-native`: A native generic keeps its argument's unit (`lina/language.memex`)
- `lina.unit.combinator`: Std combinators keep units (`lina/language.memex`)
- `lina.unit.dict`: Dict values keep their unit (`lina/language.memex`)
- `lina.unit.generator`: A generator's items keep its unit (`lina/language.memex`)
- `lina.unit.closure`: Units pass through closures (`lina/language.memex`)
- `lina.unit.declared`: Declared dimensions are enforced (`lina/language.memex`)
- `lina.unit.axis`: A quantity is along an axis (`lina/language.memex`)
- `lina.unit.direction.postfix`: A direction follows the value it signs (`lina/language.memex`)
- `lina.unit.direction.signed`: A direction is a convention claim (`lina/language.memex`)
- `lina.unit.direction.refuse`: Opposite directions never mix by themselves (`lina/language.memex`)
- _(+30 additional rules in `spec/` — query any rule with `tools/memex tracey <id>`)_

### Grades, Ownership & Places (72)
- `lina.consumes.user-fn`: A user function may consume a parameter (`lina/language.memex`)
- `lina.consumes.user-method`: A method may consume its receiver (`lina/language.memex`)
- `lina.consumes.pact`: Pact dispatch takes the implementers' consumption union (`lina/language.memex`)
- `lina.consumes.alias`: Direct aliases share consumption (`lina/language.memex`)
- `lina.consumes.user-must-use`: A user function may mark its result must_use (`lina/language.memex`)
- `lina.consumes.protocol`: State-indexed types may model resource protocols (`lina/language.memex`)
- `lina.inout.param`: inout lends a place across a call (`lina/language.memex`)
- `lina.inout.exclusive`: Lent places do not overlap (`lina/language.memex`)
- `lina.inout.escape`: A lent place stays lent (`lina/language.memex`)
- `lina.inout.binding`: A whole binding lends through a cell (`lina/language.memex`)
- `lina.inout.self`: inout self (`lina/language.memex`)
- `grade.scope`: Grading is a layer, not a replacement for Lina (`18-grades.memex`)
- `grade.optin`: Discipline is written where it is wanted (`18-grades.memex`)
- `grade.value-binding`: A grade governs use of a binding (`18-grades.memex`)
- `grade.surface.unrestricted`: Unannotated code elaborates as unrestricted (`18-grades.memex`)
- `grade.two-modalities`: Necessity and possibility stay distinct (`18-grades.memex`)
- `grade.honesty`: Unimplemented grades are explicit (`18-grades.memex`)
- `grade.semiring`: Usage grades form a preordered semiring (`18-grades.memex`)
- `grade.context`: Contexts carry linear and graded assumptions (`18-grades.memex`)
- `grade.scalar`: Promotion scales the whole captured context (`18-grades.memex`)
- `grade.join`: Branches join by approximation (`18-grades.memex`)
- `grade.constraints`: Symbolic grades discharge as predicates (`18-grades.memex`)
- `grade.product`: Independent grade facts form product domains (`18-grades.memex`)
- `grade.approx.explicit`: Approximation is anchored at signatures (`18-grades.memex`)
- _(+48 additional rules in `spec/` — query any rule with `tools/memex tracey <id>`)_

### Pacts, Laws & Multimethods (36)
- `lina.pact.operator`: Operators through a pact (`lina/language.memex`)
- `lina.pact.law.named`: A law may have a name (`lina/language.memex`)
- `lina.pact.law.skip`: An impl skips a named law only with a reason (`lina/language.memex`)
- `lina.pact.law.float`: A law compares floats up to rounding (`lina/language.memex`)
- `lina.pact.law.assoc`: A law speaks of the closed case (`lina/language.memex`)
- `lina.pact.binary`: Binary operators through a pact (`lina/language.memex`)
- `lina.pact.unary`: Unary operators through a pact (`lina/language.memex`)
- `lina.pact.overload`: A pact function may be overloaded by operand (`lina/language.memex`)
- `lina.pact.primitive`: A primitive may implement a pact (`lina/language.memex`)
- `lina.pact.law`: A pact's laws are checked on every impl (`lina/language.memex`)
- `lina.pact.law.impl`: Each impl carries one check per law (`lina/language.memex`)
- `lina.pact.samples`: A type's samples feed its laws (`lina/language.memex`)
- `lina.pact.samples.arb`: Arbitrary draws and shrinks the samples (`lina/language.memex`)
- `lina.pact.requires`: A pact may require other pacts (`lina/language.memex`)
- `lina.pact.requires.reach`: A bound reaches the required pacts' members (`lina/language.memex`)
- `lina.pact.params`: A pact takes type parameters (`lina/language.memex`)
- `lina.pact.params.default`: A missing argument takes its default (`lina/language.memex`)
- `lina.pact.params.impls`: One pact, several impls by argument (`lina/language.memex`)
- `lina.pact.params.generic-target`: A generic target restates its parameters (`lina/language.memex`)
- `lina.pact.params.bound`: A bound names the arguments (`lina/language.memex`)
- `lina.pact.assoc-bound`: A bound pins an associated type (`lina/language.memex`)
- `lina.pact.params.pick`: The argument's type picks the impl (`lina/language.memex`)
- `lina.pact.member-key`: Impl members are keyed by pact and name (`lina/language.memex`)
- `lina.pact.member-self`: A pact call answers the receiver's type for Self (`lina/language.memex`)
- _(+12 additional rules in `spec/` — query any rule with `tools/memex tracey <id>`)_

### Functions, Data & Unions (66)
- `lina.struct.update`: Struct update (`lina/language.memex`)
- `lina.struct.shorthand`: Field shorthand (`lina/language.memex`)
- `lina.struct.pattern-eq`: A pattern renames a field with = or : (`lina/language.memex`)
- `lina.struct.let-pattern`: A struct pattern binds in let (`lina/language.memex`)
- `lina.struct.field-default`: A field may have a default (`lina/language.memex`)
- `lina.enum.field-default`: A variant field may have a default (`lina/language.memex`)
- `lina.fn.pattern-param`: A fn parameter may be a pattern (`lina/language.memex`)
- `lina.struct.positional`: A struct without naming its fields (`lina/language.memex`)
- `lina.enum.positional`: A variant without naming its fields (`lina/language.memex`)
- `lina.struct.default`: Default values (`lina/language.memex`)
- `lina.struct.members`: Members inside a struct body (`lina/language.memex`)
- `lina.struct.alias`: class and record spell struct (`lina/language.memex`)
- `lina.fn.type-spelling`: A fn( type names the bare spelling (`lina/language.memex`)
- `lina.closure.pattern-param`: A closure parameter may be a pattern (`lina/language.memex`)
- `lina.closure.capture-ref`: A closure captures by reference (`lina/language.memex`)
- `lina.closure.capture-shared`: Closures made in one scope share a captured local (`lina/language.memex`)
- `lina.closure.capture-cell`: Only a capture a write can follow lives in a cell (`lina/language.memex`)
- `lina.closure.capture-loop`: A loop variable is a fresh cell each pass (`lina/language.memex`)
- `lina.closure.capture-generator`: A generator body keeps its locals plain (`lina/language.memex`)
- `lina.closure.capture-inout`: A captured binding lends the shared binding (`lina/language.memex`)
- `lina.closure.expected`: A closure learns its parameter types from its slot (`lina/language.memex`)
- `lina.enum.text`: A data-free enum converts to and from text (`lina/language.memex`)
- `lina.enum.bare`: A bare name is a variant of the expected enum (`lina/language.memex`)
- `lina.enum.bare.clash`: A bare variant that also names something is an error (`lina/language.memex`)
- _(+42 additional rules in `spec/` — query any rule with `tools/memex tracey <id>`)_

### Language & Page Model (1366)
- `model.page`: The page is the unit (`01-model.memex`)
- `model.sheet`: One coordinate system (`01-model.memex`)
- `model.card`: Content lives in cards (`01-model.memex`)
- `model.card-migration`: The old cell map folds in (`01-model.memex`)
- `model.kind`: The kind decides (`01-model.memex`)
- `model.program`: The program is derived (`01-model.memex`)
- `model.language`: Programs are written in Lina (`01-model.memex`)
- `model.name`: A name resolves to one page (`01-model.memex`)
- `model.spot`: A page may stand at one spot on Earth (`01-model.memex`)
- `model.geography`: Geography is document data (`01-model.memex`)
- `model.history`: The making is kept (`01-model.memex`)
- `model.person`: A person is devices plus a keycard (`01-model.memex`)
- `model.roster`: A roster decides access (`01-model.memex`)
- `model.host.blind`: Network hosts cannot read pages (`01-model.memex`)
- `model.sync`: Sync converges (`01-model.memex`)
- `model.live`: Live links are direct (`01-model.memex`)
- `model.ledger`: A network host may keep the jacks ledger (`01-model.memex`)
- `model.chan`: A #channel is the commons (`01-model.memex`)
- `model.outbox`: Nothing made waits on the network (`01-model.memex`)
- `model.device-data`: The device's holdings are the person's to manage (`01-model.memex`)
- `model.budget`: An envelope is consent given ahead (`01-model.memex`)
- `model.durable`: An action happens once, whatever crashes (`01-model.memex`)
- `model.trace`: A run can be read back as its spacetime (`01-model.memex`)
- `model.vocab`: One word, one idea (`01-model.memex`)
- _(+1342 additional rules in `spec/` — query any rule with `tools/memex tracey <id>`)_

