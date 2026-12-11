import { type Program } from "acorn";
import { type Json } from "../data.js";
import { type Call } from "./contract.js";
import { type Snapshot } from "../snapshot/snapshot.js";
import { Interpreter } from "./interpreter.js";
import type { Value } from "./objects.js";
import { type Diagnostic } from "./model.js";
import { Source } from "./source.js";
import type { Translate } from "../runtime.js";
/**
 * A suspend that failed, leaving the run running: `running` names each host call that blocked it by its key and its
 * path (for example `sleep` or `store.get`). Empty when the state couldn't be saved or was too large.
 */
export declare class SuspendError extends Error {
    readonly _tag = "SuspendError";
    readonly name = "SuspendError";
    readonly running: ReadonlyArray<{
        readonly key: string;
        readonly path: string;
    }>;
    constructor(props: {
        readonly message: string;
        readonly running: ReadonlyArray<{
            readonly key: string;
            readonly path: string;
        }>;
    });
}
/** How one run is started: `signal` interrupts it (it then rejects with `Interrupted`); `context` goes to host calls. */
export type RunOptions = {
    readonly signal?: AbortSignal | undefined;
    readonly context?: unknown;
};
/**
 * A program's one run: `start` makes it when `run()` is called, and a suspend waits for it. Running it twice rejects.
 * `suspend` throws a `RangeError` at once for an invalid `maxBytes`.
 */
export declare const makeProgram: <R>(start: () => Running<R>) => {
    run: (options?: RunOptions) => Promise<Outcome>;
    suspend: (maxBytes?: number) => Promise<Outcome>;
};
export declare const checkMaxBytes: (maxBytes: number | undefined) => void;
/** A run that ended: its value, or the diagnostic it failed with, plus its logs and its `run.metadata` at the end. */
export type Result = {
    readonly ok: true;
    readonly value: Json;
    readonly warnings?: ReadonlyArray<Diagnostic>;
    readonly logs?: ReadonlyArray<string>;
    readonly truncated?: boolean;
    readonly metadata: Json;
} | {
    readonly ok: false;
    readonly error: Diagnostic;
    readonly logs?: ReadonlyArray<string>;
    readonly truncated?: boolean;
    readonly metadata: Json;
};
/** A run stopped by `program.suspend`: its whole state, to resume with `Runtime.resume`. */
export type Suspended = {
    readonly ok: "suspended";
    readonly state: Snapshot;
};
/** How a run of a program ended: its result, or its saved state once suspended. */
export type Outcome = Result | Suspended;
/**
 * One run of a program, as its host globals see it. `metadata` is the host's own state for the run, as JSON: saved
 * with a suspended run and given back on resume, and in the run's result.
 */
export type Run = {
    readonly id: string;
    metadata: Json;
};
/** The budgets every run of a runtime gets. Time counts active time only, across every resume of a run. */
export type Limits = {
    readonly timeoutMs: number | undefined;
    readonly maxOutputBytes: number | undefined;
};
type Globals<R> = (ctx: Interpreter<R>) => ReadonlyArray<readonly [string, Value]>;
/** How a runtime runs programs: its limits and host globals, shared by every run it starts. */
export type Setup<R> = {
    readonly limits: Limits;
    readonly translate?: Required<Translate> | undefined;
    /** Turns what a plain host function (one inside a result, or among the globals) returned into a value, a Promise or `HostWork`. */
    readonly adapt?: ((value: unknown, call: Call) => unknown) | undefined;
    /** Each run's host globals (see `Host`): made when it starts, and again for a restored run. */
    readonly globals?: ((run: Run) => Readonly<Record<string, unknown>>) | undefined;
    /** Module names that load a global, beyond its own name; see `Runtime.Options`. */
    readonly modules?: Readonly<Record<string, string>> | undefined;
    /** Globals made as program values (a test harness), made again the same way for a restored run. */
    readonly programGlobals?: Globals<R> | undefined;
};
/** Turns a suspended outcome into a failure, for callers that only run programs to their end. */
export declare const finishExecution: (outcome: Promise<Outcome>) => Promise<Result>;
/** A program ready to run on the VM: nothing runs until `run`. */
export declare const startProgram: <R>(setup: Setup<R>, code: string, bindings?: Readonly<Record<string, Json>>, runId?: string) => Running<R>;
/**
 * Restores a saved run into this runtime, under the limits it was saved with, ready to run as `startProgram`'s.
 * Fails with a `SnapshotError` when the state can't be read or belongs to another build, other host globals, or other
 * sources, or when a durable call it waits on has no durable function at its path any more.
 */
export declare const resumeProgram: <R>(setup: Setup<R>, saved: Snapshot | Uint8Array | unknown) => Running<R>;
export declare const setRoundTrip: (enabled: boolean) => void;
/** One run's state: the runtime it is in now (restoring swaps it), its driver, and how much active time it used. */
export declare class Running<R> {
    private readonly setup;
    /** Active milliseconds used before this run, by earlier ones of the same execution. */
    private readonly activeBefore;
    private readonly prepare;
    private readonly resuming;
    private ctx;
    private run_;
    private driver;
    private startedAt;
    private finished;
    private suspended;
    private trips;
    private skip;
    private readonly started;
    private readonly done;
    constructor(setup: Setup<R>, 
    /** Active milliseconds used before this run, by earlier ones of the same execution. */
    activeBefore: number, prepare: () => readonly [Interpreter<R>, Run] | Result, resuming?: boolean);
    /** Makes the run's runtime and driver, then runs the program until it ends or is suspended. */
    run(options?: RunOptions): Promise<Outcome>;
    private begin;
    /**
     * Saves the run's state and stops it, at once: `run` then returns the same `Suspended`. It rejects with a
     * `SuspendError`, leaving the run running, while a host call is in progress. A run that already ended gives its result.
     * Before the run has started, it waits for it.
     */
    suspend(maxBytes: number | undefined): Promise<Outcome>;
    private execute;
    private bound;
    private stop;
    /**
     * Saves the run's state, with no effect on the run: the calls that block a suspend, or the state as it is now. The
     * program shares this thread with the caller, so it is at a step boundary.
     */
    private save;
    private trip;
}
export declare const parseProgram: (code: string) => {
    ok: true;
    program: Program;
    source: Source;
} | {
    ok: false;
    error: Diagnostic;
};
export {};
