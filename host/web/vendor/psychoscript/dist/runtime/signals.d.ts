import type { AstNode, GeneratorRequestKind } from "./model.js";
import type { GeneratorObj, Value } from "./objects.js";
export type Completion = {
    readonly ok: true;
    readonly value: unknown;
} | {
    readonly ok: false;
    readonly error: unknown;
};
export declare const normal: (value: unknown) => Completion;
export declare const abrupt: (error: unknown) => Completion;
/**
 * Work a built-in hands to the VM, by name, with its arguments: VM-side TS or a prelude function runs it at the call,
 * and its result is the call's (see `Vm.settleNativeResult`).
 */
export declare class Push {
    readonly kind: PushKind;
    readonly slots: Array<unknown>;
    constructor(kind: PushKind, slots: Array<unknown>);
}
export type PushKind = "JSON.stringify" | "AsyncFromSyncIterator" | "Promise executor" | "Promise.try" | "Promise combinator";
/** Continue a suspended generator's frame with `request`: what `next`/`return`/`throw` return once it can run. */
export declare class Resume {
    readonly generator: GeneratorObj;
    readonly request: GeneratorRequest;
    constructor(generator: GeneratorObj, request: GeneratorRequest);
}
/**
 * A built-in needs `values` converted to primitives (ToPrimitive with `hints`, in order) before it can go on: the
 * conversions run as prelude code, then the built-in runs again from the start, and its `ordinal`-th conversion
 * receives them. See `withPrimitives`.
 */
export declare class Convert {
    readonly hints: Hints;
    readonly values: ReadonlyArray<Value>;
    readonly ordinal: number;
    /** Also apply ToNumber or ToString to each one before converting the next. */
    readonly coerce: boolean;
    constructor(hints: Hints, values: ReadonlyArray<Value>, ordinal: number, 
    /** Also apply ToNumber or ToString to each one before converting the next. */
    coerce: boolean);
}
/**
 * A built-in met program getters it cannot call (see `withReads`): the VM reads `reads` (receiver, key, receiver, key,
 * …) in program code, then runs the built-in again from the start, and its reads of them get those values.
 */
export declare class Prefetch {
    readonly reads: ReadonlyArray<Value>;
    constructor(reads: ReadonlyArray<Value>);
}
export type Hint = "number" | "string" | "default";
export type Hints = Hint | ReadonlyArray<Hint>;
/**
 * Host work that was interrupted on its own. It settles its promise like a rejection, but program code cannot catch
 * it: handlers, `catch`, and `finally` are skipped, an unobserved one is not reported, and one that reaches the
 * program's body interrupts the execution.
 */
export declare class Interruption {
}
/** A call a built-in hands on (`Function.prototype.call`, say): the VM makes it as the built-in's own result. */
export declare class Invoke {
    readonly callable: Value;
    readonly thisValue: Value;
    readonly args: Array<Value>;
    readonly site: AstNode | undefined;
    constructor(callable: Value, thisValue: Value, args: Array<Value>, site: AstNode | undefined);
}
/** What a generator body continues with: the `next`, `return`, or `throw` call that resumed it. */
export type GeneratorRequest = {
    readonly kind: GeneratorRequestKind;
    readonly value: Value;
};
/** Most activations one stack may hold, as the call-stack limit. */
export declare const MAX_CALL_DEPTH = 10000;
