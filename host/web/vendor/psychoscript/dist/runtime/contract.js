/**
 * Host work that starts only when the driver runs it, and that the run waits for when it stops it: `start` begins it
 * with the run's context, calls `done` once (possibly at once) when it ends, and may return a function that asks it to
 * stop. A blocking call that returns it makes the program wait for it.
 */
export class HostWork {
    start;
    constructor(start) {
        this.start = start;
    }
}
/**
 * The abort controller of the call that returned a Promise, for calls the VM makes before the driver adopts their work:
 * the driver aborts it when it stops the call.
 */
export const promiseControllers = new WeakMap();
/** A host failure that is a defect, not a failure the host meant: it gets the call's source location. */
export class HostDefect {
    error;
    constructor(error) {
        this.error = error;
    }
}
/** Host work, or a run, that was interrupted. */
export class Interrupted extends Error {
    name = "Interrupted";
    constructor() {
        super("Interrupted");
    }
}
/** A host function; see `Host.fn`. */
export class Fn {
    run;
    type;
    idempotent;
    snapshot;
    constructible;
    takesFunctions;
    source;
    constructor(run, type, idempotent, snapshot, constructible = false, takesFunctions = false, 
    /** The function the program sees the name and length of, when `run` wraps it. */
    source) {
        this.run = run;
        this.type = type;
        this.idempotent = idempotent;
        this.snapshot = snapshot;
        this.constructible = constructible;
        this.takesFunctions = takesFunctions;
        this.source = source;
    }
}
/** A host function whose work keeps running across a suspend; see `Host.durableFn`. Each part returns as `Fn.run`. */
export class DurableFn {
    start;
    wait;
    cancel;
    constructor(start, wait, cancel) {
        this.start = start;
        this.wait = wait;
        this.cancel = cancel;
    }
}
/** A lazy object of host functions, addressed by path; see `Host.namespace`. */
export class Namespace {
    keys;
    resolve;
    constructor(keys, resolve) {
        this.keys = keys;
        this.resolve = resolve;
    }
}
