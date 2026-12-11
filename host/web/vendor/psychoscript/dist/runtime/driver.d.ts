import type { Vm } from "../vm.js";
import { type Completion } from "./signals.js";
/** What `Driver.run` returns once the run was suspended: its state is saved, and the VM stopped. */
export declare const SUSPENDED: unique symbol;
/** What `Driver.run` returns once `cancel` stopped it (a timeout, or the caller interrupting the run). */
export declare const CANCELLED: unique symbol;
/** For tests: `onPark` is called each time a run has nothing to do but wait on host calls in flight. */
export declare const parking: {
    onPark?: () => void;
};
/**
 * Runs the VM (see `Vm`): the only place program execution meets the host. It calls `vm.run` until the program ends,
 * and does what each stop asks: yields to the event loop for a slice, and starts the host calls the VM queued,
 * reporting each outcome back with `vm.complete`. Calls in flight live only here, by host call id, and never become
 * part of the VM's state.
 *
 * A durable call runs as two parts, `start` then `wait`, so suspending can detach the second and keep the JSON data
 * `start` gave. An idempotent call in flight is detached and aborted on suspend, and the call is saved as queued to run
 * again on resume. The VM can be swapped for a restored one between stops (the round-trip test mode does); an outcome
 * goes to whichever VM is current, by host call id.
 */
export declare class Driver {
    vm: Vm;
    /** The run's opaque context, given to every host call. */
    private readonly context;
    private readonly pending;
    private readonly detached;
    private wake;
    private stopping;
    private stopped;
    private suspending;
    private cancelled;
    private interrupted;
    /** Called at every slice and host stop, before queued calls start: the round-trip test mode swaps the VM. */
    checkpoint: (() => void) | undefined;
    constructor(vm: Vm, 
    /** The run's opaque context, given to every host call. */
    context: unknown);
    /**
     * Runs the VM until the program's body completes, then returns how it ended, `SUSPENDED` once the run was suspended
     * (see `detach`), or `CANCELLED` once cancelled. Host work it started may still be running; `interrupt` stops it.
     * Host work interrupted on its own that reaches the program's body, or blocking host work that is interrupted,
     * rejects with `Interrupted`.
     */
    run(): Promise<Completion | typeof SUSPENDED | typeof CANCELLED>;
    /**
     * The host calls that block a suspend now: every call in progress except an idempotent call, or a durable call in
     * `started`. A call queued but not started starts on resume, unless its arguments hold host functions, which
     * can't be saved.
     */
    blocking(): Array<{
        readonly key: string;
        readonly path: string;
    }>;
    /**
     * Whether the run holds live host values: a call whose function can't be found again, that waits on its result, or
     * whose arguments hold host functions.
     */
    get holdsHostValues(): boolean;
    /**
     * Stops the run to suspend it, once its state is saved: `run` returns `SUSPENDED` at its next step, and calls in
     * flight are detached, so ending them reports nothing.
     */
    detach(): void;
    /** Stops the run: `run` returns `CANCELLED` at its next step. */
    cancel(): void;
    /**
     * Stops host work still running, aborting each call and waiting for host work that can be waited on; a durable
     * call's work is cancelled unless the run was suspended.
     */
    interrupt(): Promise<void>;
    private stop;
    /** Starts calls that were queued (including idempotent ones) and waits on durable calls in `started`. */
    resume(): void;
    private launch;
    private wait;
    private function;
    private call;
    private begin;
    private report;
    private settled;
}
