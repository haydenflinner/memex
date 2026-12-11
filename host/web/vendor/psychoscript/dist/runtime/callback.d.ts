import { type Builtins } from "./intrinsics.js";
import { Callable, type NativeResult, type Value } from "./objects.js";
import { type Hints, Invoke } from "./signals.js";
/** Invoke(value, name), as the call to make: the method the value would find through its prototype. */
export declare const invokeMethod: (builtins: Builtins, value: Value, name: string, label: string) => Invoke;
/**
 * The conversions a built-in received, while it runs again after them: by ordinal, the order its `withPrimitives`
 * calls run in. The VM resets `count` before every built-in call.
 */
export declare const conversions: {
    count: number;
    replay: Array<Array<Value> | undefined> | undefined;
};
/**
 * Runs a native body on values after ToPrimitive, in order, with one hint for all positions or one per position.
 * Primitive values skip the conversion entirely. Otherwise the built-in asks the VM for the conversions (they
 * call program code, so they run as prelude code) and runs again from the start once they are done; this call then
 * receives them. So everything a built-in does before its last conversion must be repeatable: it reads, checks, and
 * throws, but changes nothing. State the body needs as it was before the conversions (a Date's time) goes in `values`.
 * With `coerce`, each value is also converted to a number or string (by its hint) before the next one is.
 */
export declare const withPrimitives: (hints: Hints, values: Array<Value>, body: (primitives: Array<Value>) => NativeResult, coerce?: boolean) => NativeResult;
/**
 * Runs a native body whose [[Get]]s may meet program getters. A getter not read yet gives `undefined` and is
 * recorded; if any were, the body's result (or failure, which a placeholder may have caused) is dropped for a
 * `Prefetch`: the VM runs those getters in program code, then the built-in again from the start, and the getters'
 * values are read from the table this time. So the body must be repeatable until it returns: it reads, checks and
 * allocates, but changes nothing it does not own. A body whose path depends on a read stops at `readsPending()`.
 */
export declare const withReads: (body: () => NativeResult) => NativeResult;
/** Whether a read in this `withReads` round met a getter not read yet, so what it gave is only a placeholder. */
export declare const readsPending: () => boolean;
/** Checks a callback argument: the callable it is, or the TypeError for one a callback site does not admit. */
export declare const requireCallback: (callback: Value, name: string) => Callable;
export declare const isSupportedCallback: (value: Value) => value is Callable;
