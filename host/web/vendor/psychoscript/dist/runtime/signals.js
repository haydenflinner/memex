export const normal = (value) => ({ ok: true, value });
export const abrupt = (error) => ({ ok: false, error });
/**
 * Work a built-in hands to the VM, by name, with its arguments: VM-side TS or a prelude function runs it at the call,
 * and its result is the call's (see `Vm.settleNativeResult`).
 */
export class Push {
    kind;
    slots;
    constructor(kind, slots) {
        this.kind = kind;
        this.slots = slots;
    }
}
/** Continue a suspended generator's frame with `request`: what `next`/`return`/`throw` return once it can run. */
export class Resume {
    generator;
    request;
    constructor(generator, request) {
        this.generator = generator;
        this.request = request;
    }
}
/**
 * A built-in needs `values` converted to primitives (ToPrimitive with `hints`, in order) before it can go on: the
 * conversions run as prelude code, then the built-in runs again from the start, and its `ordinal`-th conversion
 * receives them. See `withPrimitives`.
 */
export class Convert {
    hints;
    values;
    ordinal;
    coerce;
    constructor(hints, values, ordinal, 
    /** Also apply ToNumber or ToString to each one before converting the next. */
    coerce) {
        this.hints = hints;
        this.values = values;
        this.ordinal = ordinal;
        this.coerce = coerce;
    }
}
/**
 * A built-in met program getters it cannot call (see `withReads`): the VM reads `reads` (receiver, key, receiver, key,
 * …) in program code, then runs the built-in again from the start, and its reads of them get those values.
 */
export class Prefetch {
    reads;
    constructor(reads) {
        this.reads = reads;
    }
}
/**
 * Host work that was interrupted on its own. It settles its promise like a rejection, but program code cannot catch
 * it: handlers, `catch`, and `finally` are skipped, an unobserved one is not reported, and one that reaches the
 * program's body interrupts the execution.
 */
export class Interruption {
}
/** A call a built-in hands on (`Function.prototype.call`, say): the VM makes it as the built-in's own result. */
export class Invoke {
    callable;
    thisValue;
    args;
    site;
    constructor(callable, thisValue, args, site) {
        this.callable = callable;
        this.thisValue = thisValue;
        this.args = args;
        this.site = site;
    }
}
/** Most activations one stack may hold, as the call-stack limit. */
export const MAX_CALL_DEPTH = 10_000;
