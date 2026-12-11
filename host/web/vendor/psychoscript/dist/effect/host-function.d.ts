export * as Host from "./host-function.js";
import { Effect } from "effect";
import type { Json } from "../data.js";
import { type Call, DurableFn, type DurableCall, Fn, Namespace, type Snapshot, type Type } from "../runtime/contract.js";
import { HostFailure } from "../runtime/model.js";
export type { Call, DurableCall, Snapshot, Type };
export { DurableFn, Fn, Namespace };
export type Options = {
    readonly type?: "sync" | "sync-thenable";
    readonly idempotent?: false;
    readonly snapshot?: Snapshot | undefined;
    /**
     * Lets a program call the function with `new`, as it would a class. `new` calls it the same way a plain call
     * does, and the program gets what it returns.
     */
    readonly constructible?: boolean;
    /**
     * Lets the program pass back a function that was inside a result, on its own or inside an argument: it arrives
     * as the host function itself, and the run can't be suspended until the call completes. Without it, such a
     * function is treated like any other function in an argument (see `Runtime.Translate`).
     */
    readonly takesFunctions?: boolean;
} | {
    readonly type: "async";
    /**
     * Safe to run twice: a suspend interrupts a call in progress, and the resumed run calls it again with the same
     * key. Without it, a suspend fails while a call is in progress.
     */
    readonly idempotent?: boolean;
    readonly snapshot?: Snapshot | undefined;
    readonly constructible?: boolean;
    readonly takesFunctions?: boolean;
};
export { HostFailure as Failure };
type Requirements<A> = A extends Effect.Effect<infer _A, infer _E, infer R> ? R : never;
/** A host function: `f` gets the program's arguments, as they crossed, and the call. */
export declare const fn: <F extends (args: ReadonlyArray<any>, call: Call) => unknown>(f: F, options?: Options) => Fn<Requirements<ReturnType<F>>>;
/**
 * A host function whose work keeps running across a suspend. `start` begins it and gives JSON data, kept in a saved
 * run; `wait(data)` runs right after, and again after a resume, for the result. `cancel(data)` runs only when the run
 * is interrupted, or ends with the work still running. The program always gets a promise.
 */
export declare const durableFn: <Data extends Json, R = never>(options: {
    readonly start: (args: ReadonlyArray<any>, call: Call) => Effect.Effect<Data, unknown, R>;
    readonly wait: (data: Data, call: DurableCall) => Effect.Effect<unknown, unknown, R>;
    readonly cancel: (data: Data, call: DurableCall) => Effect.Effect<void, unknown, R>;
}) => DurableFn<R>;
/**
 * A lazy object of host functions, for catalogs too large to build as objects. `keys(path)` lists the names under a
 * path, for `Object.keys` and `for...in`; `resolve(path)` gives the function a call reaches, or a failure (see
 * `missing`) the call throws. Any path can be read, so `ns.a.b` is a path whether or not anything is there.
 */
export declare const namespace: <R = never>(options: {
    readonly keys: (path: ReadonlyArray<string>) => ReadonlyArray<string>;
    readonly resolve: (path: ReadonlyArray<string>) => Fn<R> | DurableFn<R> | HostFailure;
}) => Namespace<R>;
/** A failure with its own diagnostic `kind` and `suggestions`, to throw or fail with from a host function. */
export declare const fail: (kind: string, message: string, suggestions?: ReadonlyArray<string>) => HostFailure;
/** What `resolve` gives for a path with no function: calling it throws this failure. */
export declare const missing: (message: string, suggestions?: ReadonlyArray<string>, kind?: string) => HostFailure;
