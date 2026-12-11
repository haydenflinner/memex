import type { Code } from "./code.js";
import { DurableFn, Fn } from "./runtime/contract.js";
import type { Interpreter } from "./runtime/interpreter.js";
import type { AstNode, Diagnostic } from "./runtime/model.js";
import { type PromiseObj, type Value } from "./runtime/objects.js";
import { type Completion, Prefetch } from "./runtime/signals.js";
import { HostCall, Resolving } from "./scheduler.js";
import { type FrameMode } from "./vm.js";
/** What host calls need from the promise scheduler. */
export type Promises = {
    newPromise(): PromiseObj;
    resolving(promise: PromiseObj, site?: AstNode): Resolving;
    /** Unhandled rejections, in promise creation order. */
    diagnostics(): Array<Diagnostic>;
};
/** A native's answer asking the VM to stop the job until the blocking host call it queued completes. */
export declare const BLOCK: unique symbol;
/** A host operation pushed an internal frame that produces its result. */
export declare const ENTERED: unique symbol;
/** A `Prefetch`: the arguments hold program getters to run first, and then the call is made again (`$vmReplay`). */
export type HostResult = Value | typeof BLOCK | typeof ENTERED | Prefetch;
/** What the VM gives host operations: its runtime, and a way to run an internal prelude function at the call. */
export type HostVm = {
    readonly ctx: Interpreter<unknown>;
    /**
     * Runs an internal prelude function at the call `origin`; its result is the call's. In another `mode` than `CALLER`,
     * it settles `target`, and the call's result is `answer`: in `REJECT_ONLY` mode, a failure in it rejects `target`.
     */
    pushInternal(code: Code, args: ReadonlyArray<unknown>, origin: AstNode | undefined, mode?: FrameMode, target?: unknown, answer?: Value): unknown;
};
/** Where a host function is, and how its calls are named and saved. */
export type HostTarget = {
    /** How the program names it in errors: for example `sleep` or `store.get`. */
    readonly label: string;
    /** Where it is among the run's host globals, so a resumed run can find it again; none inside a result. */
    readonly path: ReadonlyArray<string> | undefined;
    /** The host function whose `snapshot` hooks save the values this call returns, by label; see `Host.Snapshot`. */
    readonly owner: string | undefined;
};
type Delivery = {
    readonly call: HostCall;
    readonly completion: Completion;
};
/** Visited nodes a native fast path may spend before it hands the work to the prelude walk, which slices. */
export declare const VISIT_BUDGET = 2048;
/**
 * The host calls of one run: queued (written ahead, for the driver to start at the next stop), running, completed and
 * waiting in the inbox, and the blocking call the current job waits on. Ids count up in program order, and every call
 * of a host function takes one, so its key is `<runId>:<id>`.
 */
export declare class HostCalls {
    private readonly ctx;
    readonly promises: Promises;
    /** Names this run's host calls (`<runId>:<callId>`). */
    runId: string;
    queued: Array<HostCall>;
    readonly running: Map<number, HostCall>;
    readonly inbox: Array<Delivery>;
    nextID: number;
    /** The blocking call the job on the stack waits on. */
    blocked: HostCall | undefined;
    /** A completed blocking call's outcome, which continues the job on the stack before anything else runs. */
    input: {
        readonly call: HostCall;
        readonly completion: Completion;
    } | undefined;
    constructor(ctx: Interpreter<unknown>, promises: Promises);
    /**
     * Calls a host function from the program, which reached it as `callee`. Its arguments cross to the host now. An
     * `async` or durable function's call is queued and the program gets its promise; a failure crossing rejects it. Any
     * other is called now: its value crosses back at once, a Promise it returned is a promise, and an Effect blocks the
     * job until it completes. When the runtime awaits promises in arguments and one hasn't fulfilled, the call waits for
     * them (see `wait`) first.
     */
    call(fn: Fn<unknown> | DurableFn<unknown>, values: Array<Value>, site: AstNode | undefined, target: HostTarget, callee: Value): HostResult;
    private cross;
    private wait;
    private read;
    private pending;
    private queue;
    /** Continues the job stopped at a blocking call with its outcome. */
    resume(input: {
        readonly call: HostCall;
        readonly completion: Completion;
    }): HostResult;
    /** Hands the queued calls to the driver: they are running from now on. */
    handOver(): Array<HostCall>;
    complete(id: number, completion: Completion): void;
    /** Settles the oldest completed concurrent call's promise; false when the inbox is empty. */
    deliver(): boolean;
}
export {};
