export * as Host from "./host-function.js";
import { Effect } from "effect";
import { DurableFn, Fn, Namespace, } from "../runtime/contract.js";
import { HostFailure } from "../runtime/model.js";
import { adapt, work } from "./work.js";
export { DurableFn, Fn, Namespace };
export { HostFailure as Failure };
/** A host function: `f` gets the program's arguments, as they crossed, and the call. */
export const fn = (f, options = {}) => new Fn((args, call) => {
    return adapt(f(args, call));
}, options.type ?? "sync", options.type === "async" && options.idempotent === true, options.snapshot, options.constructible === true, options.takesFunctions === true, f);
/**
 * A host function whose work keeps running across a suspend. `start` begins it and gives JSON data, kept in a saved
 * run; `wait(data)` runs right after, and again after a resume, for the result. `cancel(data)` runs only when the run
 * is interrupted, or ends with the work still running. The program always gets a promise.
 */
export const durableFn = (options) => new DurableFn((args, call) => work(Effect.suspend(() => options.start(args, call))), (data, call) => work(Effect.suspend(() => options.wait(data, call))), (data, call) => work(Effect.suspend(() => options.cancel(data, call))));
/**
 * A lazy object of host functions, for catalogs too large to build as objects. `keys(path)` lists the names under a
 * path, for `Object.keys` and `for...in`; `resolve(path)` gives the function a call reaches, or a failure (see
 * `missing`) the call throws. Any path can be read, so `ns.a.b` is a path whether or not anything is there.
 */
export const namespace = (options) => new Namespace(options.keys, options.resolve);
/** A failure with its own diagnostic `kind` and `suggestions`, to throw or fail with from a host function. */
export const fail = (kind, message, suggestions) => new HostFailure(kind, message, suggestions);
/** What `resolve` gives for a path with no function: calling it throws this failure. */
export const missing = (message, suggestions, kind = "ExecutionFailure") => new HostFailure(kind, message, suggestions);
