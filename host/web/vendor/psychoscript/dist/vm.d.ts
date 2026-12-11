import type { Diagnostic } from "./runtime/model.js";
import type { Interpreter } from "./runtime/interpreter.js";
import { type AstNode } from "./runtime/model.js";
import { Arr, Fn, Obj, type Value } from "./runtime/objects.js";
import { type Completion } from "./runtime/signals.js";
import { Source } from "./runtime/source.js";
import type { HostCall, Stop } from "./scheduler.js";
import { VmScheduler } from "./async.js";
import type { Code } from "./code.js";
import { type CaptureOptions, type RestoreOptions } from "./snapshot.js";
import { HostCalls } from "./host.js";
import { Cell } from "./opcodes.js";
export declare const Mode: {
    readonly CALLER: 0;
    readonly ASYNC: 1;
    readonly GENERATOR: 2;
    readonly SETTLE: 3;
    readonly REJECT_ONLY: 4;
    readonly PROGRAM: 5;
    readonly BOUNDARY_OUT: 6;
    /**
     * Runs a program getter an iterator op met (`$vmRedo`), then runs the op again from its first word: its `target` is
     * `[pc, ...values the op had read]`, and the op replays those and the getter's value in order (see `redoRead`).
     */
    readonly REDO: 7;
    /** A class constructor run by `new`: hands the caller its result if that is an object, else its `this`. */
    readonly CONSTRUCT: 8;
};
export type FrameMode = (typeof Mode)[keyof typeof Mode];
/** Custom synchronous/async iterator state stored in a frame's hidden `%it` slot. */
export declare class CustomIter {
    readonly iterator: Obj;
    readonly next: Value;
    done: boolean;
    rawGen: boolean;
    constructor(iterator: Obj, next: Value);
}
/** Single uniform activation record for the bytecode VM. */
export declare class Frame {
    fn: Fn | null;
    cells: ReadonlyArray<Cell>;
    code: Code;
    pc: number;
    sp: number;
    regs: Array<unknown>;
    thisValue: Value;
    args: Array<Value> | undefined;
    mode: FrameMode;
    target: unknown;
    answer: unknown;
    origin: AstNode | undefined;
    counted: boolean;
    constructor(code: Code, regs: Array<unknown>);
}
/** Internal closure wrapper that does not touch `builtins.Function` or `nativeRule.sealed`. */
export declare class VmInternalFn {
    readonly code: Code;
    readonly boundArgs?: ReadonlyArray<Value> | undefined;
    constructor(code: Code, boundArgs?: ReadonlyArray<Value> | undefined);
}
/**
 * Runs a runtime's program code: the job stack, the job queue, promises, and host calls. `execute.ts` and the driver
 * use only its host surface:
 *
 * - **Starting.** Exactly one of `start(source)` (a new run) or `restore(saved, …)` (a saved one), once. Host call
 *   ids count up in program order.
 * - **Running.** `run()` is synchronous, runs no host work, and returns a `Stop`:
 *   - `host(calls)`: start these queued calls now (they are `queued`; the driver marks them `running`),
 *     then call `run()` again; `host([])` means wait until `ready` (a blocking call or the inbox has input) and call
 *     `run()` again;
 *   - `slice`: the time slice is over; yield to the host scheduler and call `run()` again;
 *   - `done(completion)`: the program's body ended; host calls may still be running (`diagnostics()` reports
 *     unhandled rejections);
 *   - `stuck(node)`: nothing is queued or running, and the body awaits something that can never settle.
 * - **Host calls.** `complete(id, completion)` reports how a handed-over call ended, at any time between `run()`s: a
 *   blocking call's outcome continues the job that made it; a concurrent call's waits in the inbox and settles its
 *   promise in a later job, in completion order. Unknown or completed ids are ignored. `call(id)`/`calls()` list the
 *   calls handed over and not completed, in the order they were made.
 * - **Snapshots.** `capture` and `restore` run only between `run()`s, synchronously. A capture changes nothing a
 *   later `run()` sees; it fails (throws) only on a codec gap. A state holding live host values (`calls()` with a call
 *   whose function or result is still live) can't be restored faithfully.
 */
export declare class Vm {
    readonly ctx: Interpreter<unknown>;
    readonly frames: Array<Frame>;
    private readonly pool;
    readonly sourceCodes: Map<string, readonly Code[]>;
    readonly templates: Map<string, Arr>;
    readonly intrinsics: Map<string, unknown>;
    readonly scheduler: VmScheduler;
    /** Host calls: queued, running, completed, and the blocking one the job on the stack waits on. */
    readonly hosts: HostCalls;
    depth: number;
    fuel: number;
    /** When the current slice began; -1 until the next `run` starts one. Host stops don't end a slice, only a yield does. */
    sliceStart: number;
    sliced: boolean;
    outcome: Completion | undefined;
    /** Round-trip test mode (task C): slice after this many fuel ticks, so the run is saved and restored all through. */
    tripEvery: number;
    /**
     * The reads an iterator op replays while it runs again after a getter (`Mode.REDO`). It never outlives the
     * `exec` turn the getter returned in, so it is never saved.
     */
    redo: {
        readonly frame: Frame;
        readonly pc: number;
        readonly values: ReadonlyArray<Value>;
        next: number;
    } | undefined;
    constructor(ctx: Interpreter<unknown>);
    private initIntrinsics;
    private getIntrinsic;
    /** Queues the program's body as the root frame. */
    start(source: Source): void;
    /**
     * Runs until it has to stop (`Stop`), in this order: hand over queued host calls; a due slice; continue the job a
     * completed blocking call waits on; wait while the job on the stack is blocked; continue a sliced job before any
     * other; the outcome; the next job; one inbox completion; wait for running calls; stuck.
     */
    run(): Stop;
    private resumeBlocked;
    /** Reports how host work handed over by a `host` stop ended. */
    complete(id: number, completion: Completion): void;
    /** Whether `run` has something to do: a blocking call's outcome, or one in the inbox while no job runs. */
    get ready(): boolean;
    /** A host call handed over and not yet completed, by id. */
    call(id: number): HostCall | undefined;
    /** The host calls handed over and not yet completed, in the order they were made. */
    calls(): Array<HostCall>;
    compact(): void;
    /** Unhandled rejections, in promise creation order, once inbox completions are delivered. */
    diagnostics(): Array<Diagnostic>;
    /** Saves the run's state as it is now. */
    capture(options: CaptureOptions): {
        readonly snapshot: import("./index.js").Snapshot;
        readonly lost: ReadonlyArray<string>;
    };
    /** Restores a saved state into this fresh VM, after checking it belongs to this build and runtime. */
    restore(saved: unknown, options: RestoreOptions): import("./index.js").Snapshot;
    deliverAnswer(frame: Frame): void;
    acquire(code: Code): Frame;
    release(frame: Frame): void;
    private codesOf;
    /**
     * Nearest non-internal frame's AST site, or the bottom internal frame's `origin` (§3.6). A failure the host
     * boundary's own walk raises (copying out the result) has no location: the call that
     * crosses reports it.
     */
    currentSite(): AstNode | undefined;
    /** The program frames on the stack as `stack` lines, innermost first, at most 10 as V8's `Error.stackTraceLimit`. */
    stackTrace(): string;
    private exec;
    private copyParams;
    private failCallDepth;
    private failStringLength;
    private execInstanceof;
    private plainArrayChain;
    private execBinopSlow;
    private execThrow;
    private execForIn;
    private onGeneratorStart;
    private onYield;
    private onResume;
    private onAwait;
    private onYstar;
    private onYstarResult;
    private failOpcode;
    private execRot;
    private failTdz;
    private failPut;
    private execGetGlobal;
    private execArgs;
    private execSetName;
    private execToKey;
    private execIn;
    private execNewArray;
    private execArrayAppend;
    private execDefineField;
    private execDefineAccessor;
    private execClass;
    private execSuperCall;
    private thisBinding;
    private execSuperBind;
    private execGetSuper;
    private execPutSuper;
    private execDefineMethod;
    private execSetFields;
    private execInitFields;
    private execCopyDataProps;
    private execCopyRest;
    private execRegExp;
    private execBinopNum;
    private execToNumericSlow;
    private execIncSlow;
    private execToStringSlow;
    private execConcat;
    private execThrowError;
    private execEndFinally;
    private execReturnSlow;
    private execCallSpread;
    private execNew;
    private execNewSpread;
    private constructClass;
    private execIterStepSlow;
    private execIterResult;
    private execIterClose;
    private execIterAppendAll;
    private readObjProp;
    /**
     * One property read of an iterator op that may meet a program getter: the value, or REDO once the getter is entered
     * (`Mode.REDO`), with the op's stack back as it found it (`sp0`) so it can run again from its first word. `reads` is
     * the op's reads so far this run; each value read is added to it. Running again, the op's reads replay in order.
     */
    redoRead(frame: Frame, target: Obj, key: string | symbol, receiver: Value, pc: number, sp0: number, reads: Array<Value>): Value | typeof REDO;
    private replaying;
    /**
     * Enters the program getter of a member read whose result goes at `at` (a method read keeps the receiver there and the
     * value above it), as a call from the instruction at `pc`. Returns the new sp when the getter answered at once, or
     * `GETTER_ENTERED`, `GETTER_FUEL` (entered, and the slice is over) or `GETTER_BLOCKED`.
     */
    private enterGetter;
    unwind(rawError: unknown): boolean;
    private finishProgram;
    private makeClosure;
    private getTemplateObject;
    private execImport;
    private execGetProp;
    private execGetElem;
    private readMember;
    private resolveMember;
    private execPutProp;
    private primitiveSetter;
    private execDeleteProp;
    private execDeleteElem;
    private execCheckBase;
    private execBinarySlow;
    private execUnarySlow;
    private execCallSlow;
    /**
     * Dispatches a call to `callee`. Returns `0` if synchronous value pushed, `1` if a frame was entered, `2` if the job
     * blocks on a host call.
     */
    private invokeCallable;
    private execConstruct;
    private settleNativeResult;
    private hostResult;
    /**
     * Enters the program function `fn`, from the call at `origin`. A frame in another `mode` than `CALLER` settles
     * `target`, and hands the caller `answer` when it ends.
     */
    pushFn(fn: Fn, thisValue: Value, args: Array<Value>, origin: AstNode | undefined, mode: FrameMode, target?: unknown, answer?: Value): void;
    private pushInternalCall;
    /** Runs an internal prelude function at the call `origin`; see `HostVm.pushInternal`. */
    pushInternal(code: Code, args: ReadonlyArray<unknown>, origin: AstNode | undefined, mode?: FrameMode, target?: unknown, answer?: Value): Frame;
    private execIterOpen;
    private execIterInit;
    private openWithMethod;
    private customIter;
    private execExtra;
    private execWide;
}
export declare const REDO: unique symbol;
export declare const REDO_ENTERED = -1;
