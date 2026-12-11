import { parse } from "acorn";
import { fromJson } from "../data.js";
import { DurableFn, Interrupted } from "./contract.js";
import { fromBytes, header, SnapshotError, toBytes } from "../snapshot/snapshot.js";
import { normalizeError } from "./errors.js";
import { hostGlobals } from "./extensions.js";
import { createBuiltins } from "./intrinsics.js";
import { Interpreter } from "./interpreter.js";
import { formatLocation, sourceLocation } from "./model.js";
import { CANCELLED, Driver, SUSPENDED } from "./driver.js";
import { Interruption } from "./signals.js";
import { Source } from "./source.js";
/**
 * A suspend that failed, leaving the run running: `running` names each host call that blocked it by its key and its
 * path (for example `sleep` or `store.get`). Empty when the state couldn't be saved or was too large.
 */
export class SuspendError extends Error {
    _tag = "SuspendError";
    name = "SuspendError";
    running;
    constructor(props) {
        super(props.message);
        this.running = props.running;
    }
}
/**
 * A program's one run: `start` makes it when `run()` is called, and a suspend waits for it. Running it twice rejects.
 * `suspend` throws a `RangeError` at once for an invalid `maxBytes`.
 */
export const makeProgram = (start) => {
    let claimed = false;
    const started = Promise.withResolvers();
    started.promise.catch(() => { });
    return {
        run: async (options) => {
            if (claimed)
                throw new Error("A program runs once; make another with runtime.program or runtime.resume.");
            claimed = true;
            const running = attempt(start);
            if (!running.ok) {
                started.reject(new SuspendError({ message: "The program didn't start.", running: [] }));
                throw running.error;
            }
            started.resolve(running.value);
            return running.value.run(options);
        },
        suspend: (maxBytes) => {
            checkMaxBytes(maxBytes);
            return started.promise.then((running) => running.suspend(maxBytes));
        },
    };
};
export const checkMaxBytes = (maxBytes) => {
    if (maxBytes !== undefined && (!Number.isSafeInteger(maxBytes) || maxBytes < 0)) {
        throw new RangeError("maxBytes must be a safe integer greater than or equal to 0.");
    }
};
/** Turns a suspended outcome into a failure, for callers that only run programs to their end. */
export const finishExecution = async (outcome) => {
    const ended = await outcome;
    if (ended.ok !== "suspended")
        return ended;
    return {
        ok: false,
        error: { kind: "ExecutionFailure", message: "The program suspended, which isn't supported here." },
        metadata: ended.state.header.metadata,
    };
};
/** A program ready to run on the VM: nothing runs until `run`. */
export const startProgram = (setup, code, bindings, runId = crypto.randomUUID()) => new Running(setup, 0, () => {
    if (code.trim().length === 0) {
        return { ok: false, error: { kind: "ParseError", message: "Code cannot be empty." }, metadata: null };
    }
    const parsed = parseProgram(code);
    if (!parsed.ok)
        return { ok: false, error: parsed.error, metadata: null };
    const run = { id: runId, metadata: null };
    const runtime = instantiate(setup, run, bindings);
    runtime.vm.hosts.runId = runId;
    runtime.vm.start(parsed.source);
    return [runtime, run];
});
/**
 * Restores a saved run into this runtime, under the limits it was saved with, ready to run as `startProgram`'s.
 * Fails with a `SnapshotError` when the state can't be read or belongs to another build, other host globals, or other
 * sources, or when a durable call it waits on has no durable function at its path any more.
 */
export const resumeProgram = (setup, saved) => {
    try {
        const state = saved instanceof Uint8Array ? fromBytes(saved) : saved;
        const saw = header(state);
        const resumed = {
            ...setup,
            limits: {
                timeoutMs: saw.limits.timeoutMs ?? undefined,
                maxOutputBytes: saw.limits.maxOutputBytes ?? undefined,
            },
        };
        const run = { id: saw.runId, metadata: saw.metadata };
        const fresh = instantiate(resumed, run);
        const snapshot = restoreInto(state, fresh.vm);
        for (const call of fresh.vm.calls()) {
            if (call.status !== "started")
                continue;
            if (call.path === undefined || !(fresh.hosts?.resolve(call.path) instanceof DurableFn)) {
                throw new SnapshotError(`The pending durable call ${call.key} (${call.label}) cannot resume because that function is no longer a durable function in this runtime.`);
            }
        }
        return new Running(resumed, snapshot.header.budget.activeMs, () => [fresh, run], true);
    }
    catch (error) {
        throw error instanceof SnapshotError ? error : new SnapshotError(String(error));
    }
};
// Sources restored recently, by text: the AST is never changed, so runs restored from the same program share it.
const restoredSources = new Map();
const restoreInto = (saved, vm) => vm.restore(saved, {
    parse: (code) => {
        const known = restoredSources.get(code);
        if (known !== undefined)
            return known;
        const parsed = parseProgram(code);
        if (!parsed.ok)
            throw new SnapshotError(`A saved source no longer parses: ${parsed.error.message}`);
        if (restoredSources.size >= 16)
            restoredSources.delete(restoredSources.keys().next().value);
        restoredSources.set(code, parsed.source);
        return parsed.source;
    },
    interruption: () => new Interruption(),
});
// A new runtime for a run: intrinsics, the host globals, the program's bindings, and its VM.
const instantiate = (setup, run, bindings) => {
    const ctx = new Interpreter({
        builtins: createBuiltins(),
        logs: [],
        modules: setup.modules,
        globals: (ctx) => [
            ...(setup.programGlobals?.(ctx) ?? []),
            ...(setup.globals === undefined ? [] : hostGlobals(ctx, setup.globals(run), setup.translate, setup.adapt)),
        ],
        bindings: bindings === undefined
            ? undefined
            : (ctx) => Object.entries(bindings).map(([name, value]) => [name, fromJson(ctx, value)]),
    });
    if (roundTrip)
        ctx.vm.tripEvery = ROUND_TRIP_TICKS;
    return ctx;
};
/**
 * The round-trip test mode: at every host stop and every slice, which come every few loop back-edges and calls, a run's
 * state is saved to bytes and restored into a brand-new runtime, which continues the run. It proves the VM's state is
 * plain data at every step. Internal: only the test suite turns it on (`bun run test:roundtrip`).
 */
let roundTrip = false;
export const setRoundTrip = (enabled) => {
    roundTrip = enabled;
};
const ROUND_TRIP_TICKS = 2;
const ROUND_TRIP_MAX = 200;
/** One run's state: the runtime it is in now (restoring swaps it), its driver, and how much active time it used. */
export class Running {
    setup;
    activeBefore;
    prepare;
    resuming;
    ctx;
    run_;
    driver;
    startedAt = 0;
    // Set once the program's body ends, and once a suspend saved the run: either way, `done` gets the outcome next.
    finished = false;
    suspended;
    trips = 0;
    // Checkpoints to let pass before the next round trip, so a large state is not saved at every one.
    skip = 0;
    started = Promise.withResolvers();
    done = Promise.withResolvers();
    constructor(setup, 
    /** Active milliseconds used before this run, by earlier ones of the same execution. */
    activeBefore, prepare, resuming = false) {
        this.setup = setup;
        this.activeBefore = activeBefore;
        this.prepare = prepare;
        this.resuming = resuming;
    }
    /** Makes the run's runtime and driver, then runs the program until it ends or is suspended. */
    async run(options) {
        this.done.promise.catch(() => { });
        try {
            const outcome = await this.begin(options);
            this.done.resolve(outcome);
            return outcome;
        }
        catch (error) {
            this.done.reject(error);
            throw error;
        }
        finally {
            this.started.resolve();
        }
    }
    begin(options) {
        const prepared = this.prepare();
        if (!Array.isArray(prepared)) {
            this.finished = true;
            return Promise.resolve(prepared);
        }
        const [ctx, run] = prepared;
        this.ctx = ctx;
        this.run_ = run;
        this.driver = new Driver(ctx.vm, options?.context);
        if (roundTrip)
            this.driver.checkpoint = () => this.trip();
        this.startedAt = Date.now();
        return this.execute(options?.signal);
    }
    /**
     * Saves the run's state and stops it, at once: `run` then returns the same `Suspended`. It rejects with a
     * `SuspendError`, leaving the run running, while a host call is in progress. A run that already ended gives its result.
     * Before the run has started, it waits for it.
     */
    async suspend(maxBytes) {
        await this.started.promise;
        if (this.finished)
            return this.done.promise;
        const saved = this.save(maxBytes);
        if (saved instanceof SuspendError)
            throw saved;
        this.stop(saved);
        return this.done.promise;
    }
    async execute(signal) {
        const limits = this.setup.limits;
        const logged = () => {
            const logs = this.ctx.logs;
            return logs.length > 0 ? { logs: [...logs] } : {};
        };
        const metadata = () => this.run_.metadata;
        const failed = (error) => ({ ok: false, error, ...logged(), metadata: metadata() });
        // Set only after copy-out so timeouts cannot report invalid values as completed.
        let returned;
        const driver = this.driver;
        const base = async () => {
            try {
                if (this.resuming)
                    driver.resume();
                this.started.resolve();
                const outcome = await driver.run();
                if (outcome === CANCELLED)
                    return CANCELLED;
                if (outcome === SUSPENDED)
                    return this.suspended;
                this.finished = true;
                if (!outcome.ok)
                    return failed(normalizeError(outcome.error));
                const result = outcome.value ?? null;
                const vm = this.ctx.vm;
                returned = { value: result, warnings: () => vm.diagnostics() };
                // Host work the program left running is interrupted, not awaited.
                await driver.interrupt();
                const warnings = vm.diagnostics();
                return {
                    ok: true,
                    value: result,
                    ...(warnings.length > 0 ? { warnings } : {}),
                    ...logged(),
                    metadata: metadata(),
                };
            }
            finally {
                await driver.interrupt();
            }
        };
        const timedOut = (timeoutMs) => {
            this.finished = true;
            if (this.suspended !== undefined)
                return this.suspended;
            if (returned === undefined) {
                return failed({ kind: "TimeoutExceeded", message: `Execution timed out after ${timeoutMs}ms.` });
            }
            // Keep the timeout warning first so truncation preserves it.
            return {
                ok: true,
                value: returned.value,
                warnings: [
                    {
                        kind: "TimeoutExceeded",
                        message: `The program returned, but background work was still running at the ${timeoutMs}ms timeout and was interrupted. Await all started promises.`,
                    },
                    ...returned.warnings(),
                ],
                ...logged(),
                metadata: metadata(),
            };
        };
        const timeoutMs = limits.timeoutMs;
        const stopped = Promise.withResolvers();
        const timer = timeoutMs === undefined
            ? undefined
            : setTimeout(() => stopped.resolve("timeout"), Math.max(0, timeoutMs - this.activeBefore));
        const onAbort = () => stopped.resolve("interrupt");
        if (signal?.aborted)
            onAbort();
        else
            signal?.addEventListener("abort", onAbort, { once: true });
        const running = base().then((outcome) => ({ outcome }), (error) => ({ error }));
        const first = await Promise.race([running, stopped.promise]).finally(() => {
            clearTimeout(timer);
            signal?.removeEventListener("abort", onAbort);
        });
        if (typeof first === "string") {
            driver.cancel();
            const late = first === "timeout" ? timedOut(timeoutMs) : undefined;
            await running;
            if (late === undefined)
                throw new Interrupted();
            return this.bound(late);
        }
        if ("error" in first) {
            if (first.error instanceof Interrupted)
                throw first.error;
            return this.bound(failed(normalizeError(first.error)));
        }
        // Only a cancelled run gives CANCELLED, and that is the other branch.
        return this.bound(first.outcome);
    }
    bound(result) {
        const maxOutputBytes = this.setup.limits.maxOutputBytes;
        return result.ok === "suspended" || maxOutputBytes === undefined ? result : boundOutput(result, maxOutputBytes);
    }
    // Suspends the run once its state is saved: the driver stops.
    stop(saved) {
        this.finished = true;
        this.suspended = saved;
        this.driver.detach();
    }
    /**
     * Saves the run's state, with no effect on the run: the calls that block a suspend, or the state as it is now. The
     * program shares this thread with the caller, so it is at a step boundary.
     */
    save(maxBytes) {
        const vm = this.ctx.vm;
        const running = this.driver.blocking();
        if (running.length > 0) {
            return new SuspendError({
                message: `The run can't be suspended while ${running.map((call) => call.path).join(", ")} ${running.length === 1 ? "is" : "are"} running.`,
                running,
            });
        }
        // Idempotent calls in flight are saved as queued so they run again on resume under the same key.
        const idempotent = vm.calls().filter((call) => call.status === "running");
        for (const call of idempotent)
            call.status = "queued";
        const restoreRunning = () => {
            for (const call of idempotent)
                call.status = "running";
        };
        const limits = this.setup.limits;
        const saved = attempt(() => vm.capture({
            limits: { timeoutMs: limits.timeoutMs ?? null, maxOutputBytes: limits.maxOutputBytes ?? null },
            activeMs: this.activeBefore + Date.now() - this.startedAt,
            metadata: this.run_.metadata,
            strict: false,
        }));
        if (!saved.ok) {
            restoreRunning();
            const error = saved.error;
            return new SuspendError({
                message: `The run's state couldn't be saved: ${error instanceof Error ? error.message : String(error)}`,
                running: [],
            });
        }
        const snapshot = saved.value.snapshot;
        if (maxBytes !== undefined) {
            const size = toBytes(snapshot).byteLength;
            if (size > maxBytes) {
                restoreRunning();
                return new SuspendError({
                    message: `The run's state takes ${size} bytes, more than the ${maxBytes}-byte limit, so it couldn't be suspended.`,
                    running: [],
                });
            }
        }
        return { ok: "suspended", state: snapshot };
    }
    // The round-trip test mode's checkpoint: saves the state to bytes and continues in a brand-new runtime, made with
    // the run's metadata as it would be on resume. States that hold live host values (a call waiting on what its host
    // function returned, a function a host function without `snapshot` hooks returned) can't round-trip, so they are
    // skipped; a value with no data form anywhere else is a codec gap and fails the run.
    trip() {
        const driver = this.driver;
        if (this.trips >= ROUND_TRIP_MAX) {
            this.ctx.vm.tripEvery = 0;
            return;
        }
        if (this.skip > 0) {
            this.skip--;
            return;
        }
        if (driver.holdsHostValues)
            return;
        this.trips++;
        const attempted = attempt(() => this.ctx.vm.capture({ metadata: this.run_.metadata, strict: true }));
        // A host function's `snapshot` hooks may refuse to save a value, which fails a suspend, not the run.
        if (!attempted.ok) {
            const error = attempted.error;
            if (error instanceof SnapshotError && error.message.startsWith("The host function "))
                return;
            throw error;
        }
        const saved = attempted.value;
        const bytes = toBytes(saved.snapshot);
        this.skip = Math.floor(saved.snapshot.records.length / 200 + bytes.byteLength / 100_000);
        if (saved.lost.length > 0)
            return;
        const restored = fromBytes(bytes);
        const run = { id: this.run_.id, metadata: header(restored).metadata };
        const fresh = instantiate(this.setup, run);
        restoreInto(restored, fresh.vm);
        this.ctx = fresh;
        this.run_ = run;
        driver.vm = fresh.vm;
    }
}
const attempt = (run) => {
    try {
        return { ok: true, value: run() };
    }
    catch (error) {
        return { ok: false, error };
    }
};
export const parseProgram = (code) => {
    try {
        const program = parse(code, {
            ecmaVersion: "latest",
            sourceType: "script",
            allowReturnOutsideFunction: true,
            allowAwaitOutsideFunction: true,
            // Imports bind globals by module name; scripts keep sloppy-mode semantics, which module source would make strict.
            allowImportExportEverywhere: true,
            locations: true,
        });
        const exported = program.body.find((statement) => statement.type.startsWith("Export"));
        if (exported) {
            const location = sourceLocation(exported);
            return {
                ok: false,
                error: {
                    kind: "ParseError",
                    message: `SyntaxError: Exports aren't available. Return the result instead.${formatLocation(location)}`,
                    location,
                },
            };
        }
        return { ok: true, program, source: new Source("main", code, program) };
    }
    catch (error) {
        // Only acorn's own syntax errors become a located ParseError; anything else keeps the generic failure path.
        if (!(error instanceof SyntaxError) || !isAcornError(error))
            throw error;
        return { ok: false, error: parseDiagnostic(error) };
    }
};
const isAcornError = (error) => {
    const loc = error.loc;
    return (typeof loc === "object" &&
        loc !== null &&
        typeof loc.line === "number" &&
        typeof loc.column === "number");
};
const parseDiagnostic = (error) => {
    const location = { line: error.loc.line, column: error.loc.column + 1 };
    const reason = error.message.replace(/ \(\d+:\d+\)$/, "");
    const feature = reason === "Unexpected character '@'"
        ? "Decorators are not supported."
        : /^Private field '#/.test(reason)
            ? "Private class members (#name) are not supported. Use a regular property instead."
            : undefined;
    const text = feature ?? `${reason.endsWith(".") ? reason : `${reason}.`} Code must be plain JavaScript written as a program body.`;
    return { kind: "ParseError", message: `SyntaxError: ${text}${formatLocation(location)}`, location };
};
const utf8ByteLength = (value) => new TextEncoder().encode(value).byteLength;
// Drop a replacement character produced by truncating inside a UTF-8 sequence.
const utf8Truncate = (value, maxBytes) => {
    const bytes = new TextEncoder().encode(value);
    if (bytes.byteLength <= maxBytes)
        return value;
    const text = new TextDecoder("utf-8").decode(bytes.slice(0, Math.max(0, maxBytes)));
    return text.endsWith("\uFFFD") ? text.slice(0, -1) : text;
};
// The longest prefix of `items` whose sizes add up to at most `budget` bytes.
const fitting = (items, budget, size) => {
    const kept = [];
    let used = 0;
    for (const item of items) {
        used += size(item);
        if (used > budget)
            break;
        kept.push(item);
    }
    return kept;
};
// Warnings have a separate budget so result data cannot starve diagnostics.
const boundOutput = (result, maxOutputBytes) => {
    const serialized = result.ok ? (JSON.stringify(result.value) ?? "null") : "";
    const valueBytes = result.ok ? utf8ByteLength(serialized) : 0;
    const valueTruncated = valueBytes > maxOutputBytes;
    const value = !result.ok
        ? null
        : valueTruncated
            ? `${utf8Truncate(serialized, maxOutputBytes)} [result truncated: ${valueBytes} bytes exceeds the ${maxOutputBytes}-byte output limit; return a smaller value]`
            : result.value;
    const warnings = result.ok ? (result.warnings ?? []) : [];
    const keptWarnings = fitting(warnings, maxOutputBytes, (warning) => utf8ByteLength(JSON.stringify(warning)) + 1);
    const warningsCut = keptWarnings.length < warnings.length;
    if (warningsCut) {
        keptWarnings.push({
            kind: "Truncated",
            message: `${warnings.length - keptWarnings.length} additional warnings omitted by the output limit.`,
        });
    }
    const logs = result.logs ?? [];
    const logBudget = Math.max(0, maxOutputBytes - Math.min(valueBytes, maxOutputBytes));
    const kept = fitting(logs, logBudget, (line) => utf8ByteLength(line) + 1);
    const logsCut = kept.length < logs.length;
    if (logsCut)
        kept.push(`[logs truncated: showing ${kept.length} of ${logs.length} lines]`);
    if (!valueTruncated && !warningsCut && !logsCut)
        return result;
    const warningsPart = keptWarnings.length > 0 ? { warnings: keptWarnings } : {};
    const logsPart = kept.length > 0 ? { logs: kept } : {};
    return result.ok
        ? { ok: true, value, ...warningsPart, ...logsPart, truncated: true, metadata: result.metadata }
        : { ok: false, error: result.error, ...logsPart, truncated: true, metadata: result.metadata };
};
